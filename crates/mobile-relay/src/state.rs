use axum::http::StatusCode;
use gitoodo_mobile_protocol::crypto::Key;
use gitoodo_mobile_protocol::relay::{CallRequest, MAX_OUTSTANDING, RegisteredGrant, SealedReply};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, oneshot};

const WINDOW: Duration = Duration::from_secs(60);
const MAX_RATE_KEYS: usize = 200_000;
const CALLS_PER_CID: u32 = 300;
const ARRIVALS_PER_IP: u32 = 600;

#[derive(Default)]
struct Rate {
    entries: HashMap<String, (Instant, u32)>,
    pruned: Option<Instant>,
}

impl Rate {
    fn allow(&mut self, key: String, quota: u32) -> bool {
        let now = Instant::now();
        if self
            .pruned
            .is_none_or(|last| now.duration_since(last) >= WINDOW)
        {
            self.entries
                .retain(|_, (start, _)| now.duration_since(*start) < WINDOW);
            self.pruned = Some(now);
        }
        if self.entries.len() >= MAX_RATE_KEYS && !self.entries.contains_key(&key) {
            return false;
        }
        let (start, count) = self.entries.entry(key).or_insert((now, 0));
        if now.duration_since(*start) >= WINDOW {
            (*start, *count) = (now, 0);
        }
        if *count == quota {
            return false;
        }
        *count += 1;
        true
    }
}

pub(crate) type Snapshot = HashMap<String, RegisteredGrant>;

#[derive(Default)]
pub(crate) struct State {
    sessions: HashMap<String, Session>,
    addresses: Rate,
    computers: Rate,
    sequence: u64,
}

pub(crate) type Shared = Arc<Mutex<State>>;

pub(crate) fn lock(state: &Shared) -> MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_secs()).ok())
        .unwrap_or(i64::MAX)
}

impl State {
    pub(crate) fn allow_peer(&mut self, ip: IpAddr) -> bool {
        let ip = match ip {
            IpAddr::V6(ip) => ip.to_ipv4_mapped().map_or(IpAddr::V6(ip), IpAddr::V4),
            ip => ip,
        };
        self.addresses.allow(ip.to_string(), ARRIVALS_PER_IP)
    }

    pub(crate) fn allow_cid(&mut self, cid: String) -> bool {
        self.computers.allow(cid, CALLS_PER_CID)
    }

    fn next_id(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }

    pub(crate) fn install(
        state: &Shared,
        cid: String,
        grants: Snapshot,
        calls: mpsc::Sender<Outgoing>,
        replaced: oneshot::Sender<()>,
    ) -> SocketLease {
        let mut inner = lock(state);
        let id = inner.next_id();
        inner.sessions.insert(
            cid.clone(),
            Session {
                id,
                grants,
                calls,
                pending: HashMap::new(),
                _replaced: replaced,
            },
        );
        SocketLease(SessionKey {
            state: Arc::clone(state),
            cid,
            id,
        })
    }

    pub(crate) fn call(
        state: &Shared,
        cid: String,
        bearer: &Key,
        call: CallRequest,
    ) -> Result<(CallLease, oneshot::Receiver<SealedReply>), StatusCode> {
        let mut inner = lock(state);
        let request = inner.next_id();
        let session = inner.sessions.get_mut(&cid).ok_or(StatusCode::FORBIDDEN)?;
        let grant = session
            .grants
            .get(&call.d)
            .filter(|grant| grant.accepts(&call.d, bearer, now()))
            .ok_or(StatusCode::FORBIDDEN)?;
        if session.pending.len() >= MAX_OUTSTANDING {
            return Err(StatusCode::TOO_MANY_REQUESTS);
        }
        let seal = grant.clone();
        let (send, receive) = oneshot::channel();
        session
            .calls
            .try_send(Outgoing { request, call })
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => StatusCode::TOO_MANY_REQUESTS,
                mpsc::error::TrySendError::Closed(_) => StatusCode::SERVICE_UNAVAILABLE,
            })?;
        session
            .pending
            .insert(request, Pending { grant: seal, send });
        let session = SessionKey {
            state: Arc::clone(state),
            cid,
            id: session.id,
        };
        Ok((CallLease { session, request }, receive))
    }
}

pub(crate) struct Outgoing {
    pub request: u64,
    pub call: CallRequest,
}

struct Session {
    id: u64,
    grants: Snapshot,
    calls: mpsc::Sender<Outgoing>,
    pending: HashMap<u64, Pending>,
    _replaced: oneshot::Sender<()>,
}

struct Pending {
    grant: RegisteredGrant,
    send: oneshot::Sender<SealedReply>,
}

impl Pending {
    fn authorized(&self, grants: &Snapshot, at: i64) -> bool {
        grants.get(&self.grant.device).is_some_and(|grant| {
            grant.verifier == self.grant.verifier && at < self.grant.expires && at < grant.expires
        })
    }
}

struct SessionKey {
    state: Shared,
    cid: String,
    id: u64,
}

impl SessionKey {
    fn with_session<T>(&self, f: impl FnOnce(&mut Session) -> T) -> Option<T> {
        lock(&self.state)
            .sessions
            .get_mut(&self.cid)
            .filter(|session| session.id == self.id)
            .map(f)
    }
}

pub(crate) struct SocketLease(SessionKey);

impl SocketLease {
    pub(crate) fn update(&self, grants: Snapshot) -> bool {
        self.0
            .with_session(|session| {
                let at = now();
                session
                    .pending
                    .retain(|_, pending| pending.authorized(&grants, at));
                session.grants = grants;
            })
            .is_some()
    }

    pub(crate) fn active(&self, request: u64) -> bool {
        self.0
            .with_session(|session| {
                session
                    .pending
                    .get(&request)
                    .is_some_and(|pending| pending.authorized(&session.grants, now()))
            })
            .unwrap_or(false)
    }

    pub(crate) fn reply(&self, request: u64, reply: SealedReply) {
        self.0.with_session(|session| {
            if let Some(pending) = session.pending.remove(&request)
                && pending.authorized(&session.grants, now())
            {
                let _ = pending.send.send(reply);
            }
        });
    }
}

impl Drop for SocketLease {
    fn drop(&mut self) {
        let SessionKey { state, cid, id } = &self.0;
        let mut inner = lock(state);
        if inner
            .sessions
            .get(cid)
            .is_some_and(|session| session.id == *id)
        {
            inner.sessions.remove(cid);
        }
    }
}

pub(crate) struct CallLease {
    session: SessionKey,
    request: u64,
}

impl Drop for CallLease {
    fn drop(&mut self) {
        self.session
            .with_session(|session| session.pending.remove(&self.request));
    }
}
