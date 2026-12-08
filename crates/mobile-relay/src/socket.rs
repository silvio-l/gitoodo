use crate::state::{self, Outgoing, Shared, Snapshot, SocketLease};
use axum::extract::ws::{Message, WebSocket};
use gitoodo_mobile_protocol::crypto::{self, Key};
use gitoodo_mobile_protocol::relay::{
    CallFrame, GrantSnapshot, MAX_OUTSTANDING, ReplyFrame, SnapshotReady,
};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Duration, Instant, interval_at, timeout};

const MAX_GRANTS: usize = 64;
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const HEARTBEAT: Duration = Duration::from_secs(20);

pub(crate) fn device_id(id: &str) -> bool {
    id.len() == 22 && crypto::decode(id).is_ok_and(|bytes| bytes.len() == 16)
}

pub(crate) fn ciphertext(value: &str) -> bool {
    value.len() >= 38
        && value.len() % 4 != 1
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn snapshot(message: GrantSnapshot) -> Option<Snapshot> {
    if message.grants.len() > MAX_GRANTS {
        return None;
    }
    let mut grants = Snapshot::new();
    for grant in message.grants {
        if !device_id(&grant.device)
            || Key::from_text(&grant.verifier).is_err()
            || grants.insert(grant.device.clone(), grant).is_some()
        {
            return None;
        }
    }
    Some(grants)
}

async fn first_snapshot(ws: &mut WebSocket) -> Option<Snapshot> {
    loop {
        match ws.recv().await?.ok()? {
            Message::Text(text) => return snapshot(serde_json::from_str(text.as_str()).ok()?),
            Message::Ping(_) | Message::Pong(_) => {}
            _ => return None,
        }
    }
}

pub(crate) async fn run(mut ws: WebSocket, state: Shared, cid: String) {
    let Ok(Some(grants)) = timeout(SNAPSHOT_TIMEOUT, first_snapshot(&mut ws)).await else {
        return;
    };
    let (send, receive) = mpsc::channel(MAX_OUTSTANDING);
    let (replace, replaced) = oneshot::channel();
    let lease = state::State::install(&state, cid, grants, send, replace);
    tokio::select! {
        _ = replaced => {}
        _ = relay(&mut ws, &lease, receive) => {}
    }
    drop(lease);
    let _ = send_message(&mut ws, Message::Close(None)).await;
}

async fn send_message(ws: &mut WebSocket, message: Message) -> Option<()> {
    timeout(WRITE_TIMEOUT, ws.send(message)).await.ok()?.ok()
}

async fn ready(ws: &mut WebSocket) -> Option<()> {
    let text = serde_json::to_string(&SnapshotReady { ready: true }).ok()?;
    send_message(ws, Message::Text(text.into())).await
}

async fn relay(
    ws: &mut WebSocket,
    lease: &SocketLease,
    mut outgoing: mpsc::Receiver<Outgoing>,
) -> Option<()> {
    ready(ws).await?;
    let mut heartbeat = interval_at(Instant::now() + HEARTBEAT, HEARTBEAT);
    let mut waiting_for_pong = false;
    loop {
        tokio::select! {
            incoming = ws.recv() => match incoming?.ok()? {
                Message::Text(text) => receive_text(ws, lease, text.as_str()).await?,
                Message::Pong(_) => waiting_for_pong = false,
                Message::Ping(_) => {}
                _ => return None,
            },
            outgoing = outgoing.recv() => {
                let Outgoing { request, call } = outgoing?;
                if lease.active(request) {
                    let text = serde_json::to_string(&CallFrame { request: request.to_string(), call }).ok()?;
                    send_message(ws, Message::Text(text.into())).await?;
                }
            }
            _ = heartbeat.tick() => {
                if waiting_for_pong {
                    return None;
                }
                send_message(ws, Message::Ping(Default::default())).await?;
                waiting_for_pong = true;
            }
        }
    }
}

async fn receive_text(ws: &mut WebSocket, lease: &SocketLease, text: &str) -> Option<()> {
    if let Ok(update) = serde_json::from_str::<GrantSnapshot>(text) {
        if !lease.update(snapshot(update)?) {
            return None;
        }
        return ready(ws).await;
    }
    let frame: ReplyFrame = serde_json::from_str(text).ok()?;
    if !ciphertext(&frame.reply.c) {
        return None;
    }
    let request: u64 = frame.request.parse().ok()?;
    lease.reply(request, frame.reply);
    Some(())
}
