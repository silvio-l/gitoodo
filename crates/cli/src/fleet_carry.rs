//! "Take my setup along" on the main host's side of a poll (`gitoodo_core::carry`): after the
//! other requests, the machine says what it holds of this computer's carried setup
//! (`SetupState`); what changed goes there (missing file contents in parts, the manifest, the
//! commit), then the credentials by stamp, and a revoke for each one switched off or no longer
//! referenced. A machine switched off (or not the same person's, without the user's choice)
//! gets a drop of everything it held. An older satellite refuses `SetupState`, and nothing is
//! carried to it.

use gitoodo_core::carry::{
    self, CredentialGrant, Discovered, HostStatus, TargetReport, sha256_hex, stamp,
};
use gitoodo_core::dispatcher_rpc::{Reply, Request};
use gitoodo_core::satellite_client::Session;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The user's choice for one machine (`HostConfig::carry*`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub on: Option<bool>,
    pub prefer: bool,
    pub off: Vec<String>,
}

/// What this computer carries, as the dispatcher discovered it last.
#[derive(Debug, Clone, Default)]
pub struct CarryOffer {
    /// This dispatcher's main host id: the folder name of the carried setup there.
    pub source: String,
    /// This computer's identity fingerprints (`carry::identity`).
    pub identity: Vec<String>,
    pub found: Arc<Discovered>,
    pub choices: BTreeMap<String, Choice>,
}

/// Whether a machine with these fingerprints belongs to the same person.
#[must_use]
pub fn same_user(ours: &[String], theirs: &[String]) -> bool {
    theirs.iter().any(|f| ours.contains(f))
}

async fn call(session: &mut Session, request: &Request) -> Result<Reply, String> {
    match session.call(request).await? {
        Reply::Error { message } => Err(message),
        reply => Ok(reply),
    }
}

async fn send_blob(session: &mut Session, source: &str, bytes: &[u8]) -> Result<(), String> {
    use base64::Engine as _;
    let sha = sha256_hex(bytes);
    let mut offset = 0;
    loop {
        let end = (offset + carry::BLOB_PART).min(bytes.len());
        let last = end == bytes.len();
        call(
            session,
            &Request::SetupBlob {
                source: source.to_owned(),
                sha256: sha.clone(),
                offset: offset as u64,
                data: base64::engine::general_purpose::STANDARD.encode(&bytes[offset..end]),
                last,
            },
        )
        .await?;
        if last {
            return Ok(());
        }
        offset = end;
    }
}

fn status(on: bool, same: bool, report: &TargetReport, in_sync: bool) -> HostStatus {
    HostStatus {
        on,
        same_user: same,
        in_sync,
        held: report.holds(),
        prefer: report.prefer,
        credentials: report.credentials.iter().map(|c| c.id.clone()).collect(),
        skipped: report.skipped.clone(),
        missing: report.missing.clone(),
        unset: Vec::new(),
        store: report.store.clone(),
        error: None,
    }
}

/// The credentials to send and to revoke for `report`: every referenced credential not
/// switched off whose value here differs from the stamp held there, and every held one that is
/// switched off, no longer referenced or no longer has a value here.
#[must_use]
pub fn credential_order(
    found: &Discovered,
    choice: &Choice,
    report: &TargetReport,
) -> (Vec<CredentialGrant>, Vec<String>) {
    let wanted: BTreeMap<&str, &gitoodo_core::agent::login_transfer::Secret> = found
        .manifest
        .credentials
        .iter()
        .filter(|c| !choice.off.contains(&c.id))
        .filter_map(|c| {
            let value = found.values.iter().find(|(id, _)| *id == c.id)?;
            Some((c.id.as_str(), &value.1))
        })
        .collect();
    let grants = wanted
        .iter()
        .filter_map(|(id, secret)| {
            let stamp = stamp(secret.expose());
            let held = report
                .credentials
                .iter()
                .any(|h| h.id == *id && h.stamp == stamp);
            (!held).then(|| CredentialGrant {
                id: (*id).to_owned(),
                stamp,
                secret: (*secret).clone(),
            })
        })
        .collect();
    let revoke = report
        .credentials
        .iter()
        .filter(|h| !wanted.contains_key(h.id.as_str()))
        .map(|h| h.id.clone())
        .collect();
    (grants, revoke)
}

/// The sync with one machine in an open session; `None` when the machine does not know the
/// requests (older build: the session is over). While carrying is on, the status names the
/// credential variables that do not go along because this computer sets them nowhere.
pub async fn sync(session: &mut Session, offer: &CarryOffer, name: &str) -> Option<HostStatus> {
    let mut status = sync_files(session, offer, name).await?;
    if status.on {
        let off = offer
            .choices
            .get(name)
            .map(|c| c.off.clone())
            .unwrap_or_default();
        status.unset = offer.found.manifest.unset(&off);
    }
    Some(status)
}

async fn sync_files(session: &mut Session, offer: &CarryOffer, name: &str) -> Option<HostStatus> {
    let source = offer.source.clone();
    let Ok(Reply::SetupState(mut report)) = call(
        session,
        &Request::SetupState {
            source: source.clone(),
        },
    )
    .await
    else {
        return None;
    };
    let same = same_user(&offer.identity, &report.identity);
    let choice = offer.choices.get(name).cloned().unwrap_or_default();
    let on = choice.on.unwrap_or(same);
    let held = report.holds();
    if !on || offer.found.manifest.is_empty() {
        if held {
            match call(session, &Request::SetupDrop { source }).await {
                Ok(_) => {
                    tracing::info!(event = "dispatch.setup_dropped", host = %name, "the carried setup was removed from the worker machine");
                    report = TargetReport::default();
                }
                Err(message) => {
                    let mut s = status(on, same, &report, false);
                    s.error = Some(message);
                    return Some(s);
                }
            }
        }
        return Some(status(
            on,
            same,
            &report,
            !on || offer.found.manifest.is_empty(),
        ));
    }
    let result: Result<(), String> = async {
        let manifest = offer.found.manifest.clone().without_credentials(&choice.off);
        let bytes = manifest.to_bytes();
        let hash = sha256_hex(&bytes);
        if report.hash.as_deref() != Some(hash.as_str()) || report.prefer != choice.prefer {
            let mut sent = 0;
            for file in &manifest.files {
                if report.blobs.contains(&file.sha256) {
                    continue;
                }
                let Some(content) = offer.found.blobs.get(&file.sha256) else {
                    return Err(format!("the content of {} is gone here", file.rel));
                };
                send_blob(session, &source, content).await?;
                report.blobs.push(file.sha256.clone());
                sent += 1;
            }
            send_blob(session, &source, &bytes).await?;
            if let Reply::SetupState(next) = call(
                session,
                &Request::SetupCommit {
                    source: source.clone(),
                    manifest: hash,
                    prefer: choice.prefer,
                },
            )
            .await?
            {
                report = next;
            }
            tracing::info!(event = "dispatch.setup_sent", host = %name, files = manifest.files.len(), sent, "this computer's setup is on the worker machine");
        }
        let (grants, revoke) = credential_order(&offer.found, &choice, &report);
        if !grants.is_empty() || !revoke.is_empty() {
            let (taken, revoked) = (grants.len(), revoke.len());
            if let Reply::SetupState(next) = call(
                session,
                &Request::SetupCredentials {
                    source: source.clone(),
                    grants,
                    revoke,
                },
            )
            .await?
            {
                report = next;
            }
            tracing::info!(event = "dispatch.setup_credentials_sent", host = %name, taken, revoked, "carried credentials updated on the worker machine");
        }
        Ok(())
    }
    .await;
    let manifest_hash = offer
        .found
        .manifest
        .clone()
        .without_credentials(&choice.off)
        .hash();
    let in_sync = report.hash.as_deref() == Some(manifest_hash.as_str());
    let mut s = status(on, same, &report, in_sync);
    if let Err(message) = result {
        tracing::warn!(event = "dispatch.setup_failed", host = %name, error = %message, "the setup could not be carried to the worker machine");
        s.error = Some(message);
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gitoodo_core::agent::login_transfer::Secret;
    use gitoodo_core::carry::{CredentialKind, CredentialRef, HeldCredential, Manifest};

    fn found() -> Discovered {
        let cred = |id: &str| CredentialRef {
            id: id.into(),
            kind: CredentialKind::Env,
            env: id.into(),
            file: None,
            program: None,
        };
        Discovered {
            manifest: Manifest {
                credentials: vec![cred("A_TOKEN"), cred("B_TOKEN"), cred("C_TOKEN")],
                ..Manifest::default()
            },
            blobs: BTreeMap::new(),
            values: vec![
                ("A_TOKEN".into(), Secret::new("value-a-1")),
                ("B_TOKEN".into(), Secret::new("value-b-2")),
            ],
        }
    }

    #[test]
    fn credentials_go_by_stamp_and_a_switched_off_one_is_revoked() {
        let found = found();
        let report = TargetReport {
            credentials: vec![
                HeldCredential {
                    id: "A_TOKEN".into(),
                    stamp: stamp("value-a-1"),
                },
                HeldCredential {
                    id: "B_TOKEN".into(),
                    stamp: stamp("old"),
                },
                HeldCredential {
                    id: "GONE".into(),
                    stamp: stamp("x"),
                },
            ],
            ..TargetReport::default()
        };
        let (grants, revoke) = credential_order(&found, &Choice::default(), &report);
        assert_eq!(
            grants.iter().map(|g| g.id.as_str()).collect::<Vec<_>>(),
            vec!["B_TOKEN"]
        );
        assert_eq!(revoke, vec!["GONE"]);
        let off = Choice {
            off: vec!["A_TOKEN".into()],
            ..Choice::default()
        };
        let (_, revoke) = credential_order(&found, &off, &report);
        assert_eq!(revoke, vec!["A_TOKEN", "GONE"]);
        // Requests and the status carry no value.
        let request = Request::SetupCredentials {
            source: "m".into(),
            grants,
            revoke: vec![],
        };
        assert!(!format!("{request:?}").contains("value-b-2"));
        let status = serde_json::to_string(&status(true, true, &report, true)).unwrap();
        assert!(!status.contains("value-"));
    }

    #[test]
    fn the_same_person_is_known_by_a_shared_fingerprint() {
        let ours = carry::identity(Some("silvio"), Some("a@b.org"));
        let theirs = carry::identity(Some("silvi"), Some("A@b.org"));
        assert!(same_user(&ours, &theirs));
        assert!(!same_user(&ours, &carry::identity(Some("x"), Some("y@z"))));
        assert!(!same_user(&ours, &[]));
    }
}
