//! `gitoodo host add|list|remove|role|install` (and `runner`, see `host_runner_cmd`): satellites in
//! `orchestration.json` (name and SSH target only; secrets never go there, the system `ssh` uses
//! the user's keys and agent). A machine added with `--test` (or set with `host role <name> test`)
//! is a test machine: it never runs an AI worker, its desktop stays free for desktop checks.

use gitoodo_core::orchestration::config::{
    Config, HostConfig, HostRole, validate_host_name, validate_ssh_target,
};
use gitoodo_core::orchestration::dispatch::satellite::Link;
use std::process::ExitCode;

#[derive(Debug, PartialEq, Eq)]
pub enum HostCommand {
    Add {
        name: String,
        ssh: String,
        role: HostRole,
    },
    List,
    /// Makes a machine a worker machine or a test machine.
    Role {
        name: String,
        role: HostRole,
    },
    Remove {
        name: String,
    },
    /// Copies this build's binary to the satellite (a configured name or an SSH target).
    Install {
        target: String,
    },
    /// `host runner …`: the machine as CI runner.
    Runner(crate::host_runner_cmd::RunnerCommand),
}

/// Parses the words after `host`.
///
/// # Errors
/// Unknown subcommand or wrong argument count.
pub fn parse(words: &[&str]) -> Result<HostCommand, String> {
    match words {
        ["add", name, ssh] => Ok(HostCommand::Add {
            name: (*name).to_owned(),
            ssh: (*ssh).to_owned(),
            role: HostRole::Worker,
        }),
        ["add", "--test", name, ssh] | ["add", name, ssh, "--test"] => Ok(HostCommand::Add {
            name: (*name).to_owned(),
            ssh: (*ssh).to_owned(),
            role: HostRole::Test,
        }),
        ["add", ..] => Err(ADD_USAGE.into()),
        ["role", name, role] => Ok(HostCommand::Role {
            name: (*name).to_owned(),
            role: HostRole::parse(role)?,
        }),
        ["role", ..] => Err(ROLE_USAGE.into()),
        ["list"] => Ok(HostCommand::List),
        ["remove", name] => Ok(HostCommand::Remove {
            name: (*name).to_owned(),
        }),
        ["remove", ..] => Err("usage: gitoodo host remove <name>".into()),
        ["install", target] => Ok(HostCommand::Install {
            target: (*target).to_owned(),
        }),
        ["install", ..] => Err("usage: gitoodo host install <name|ssh-target>".into()),
        ["runner", rest @ ..] => crate::host_runner_cmd::parse(rest).map(HostCommand::Runner),
        _ => Err("usage: gitoodo host add|list|remove|role|install|runner".into()),
    }
}

const ADD_USAGE: &str = "usage: gitoodo host add [--test] <name> <ssh-target>";
const ROLE_USAGE: &str = "usage: gitoodo host role <name> worker|test";

/// Applies an add or remove to `config` (pure; the caller saves).
///
/// # Errors
/// Invalid name or target, duplicate name, unknown host.
pub fn apply(config: &mut Config, command: &HostCommand) -> Result<(), String> {
    match command {
        HostCommand::Add { name, ssh, role } => {
            validate_host_name(name)?;
            validate_ssh_target(ssh)?;
            if let Some(owner) = config.satellite_named(name) {
                return Err(if owner == name {
                    format!("host {name} already exists")
                } else {
                    format!("{name} is a former name of the remote machine {owner}")
                });
            }
            if config.names_this_machine(name) {
                return Err(format!(
                    "{name} is this machine's name; rename it under Settings › Hosts first"
                ));
            }
            let mut host = HostConfig {
                name: name.clone(),
                ssh: ssh.clone(),
                ..HostConfig::default()
            };
            host.set_role(*role);
            config.hosts.push(host);
            Ok(())
        }
        HostCommand::Role { name, role } => config.set_host_role(name, *role),
        HostCommand::Remove { name } => {
            let before = config.hosts.len();
            config.hosts.retain(|h| &h.name != name);
            if config.hosts.len() == before {
                return Err(format!("unknown host {name}"));
            }
            Ok(())
        }
        HostCommand::List | HostCommand::Install { .. } | HostCommand::Runner(_) => Ok(()),
    }
}

pub async fn run(command: HostCommand) -> ExitCode {
    match run_inner(command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            crate::err(&format!("gitoodo host: {message}"));
            ExitCode::FAILURE
        }
    }
}

async fn run_inner(command: HostCommand) -> Result<(), String> {
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let mut config = Config::load(&dir)?;
    match &command {
        HostCommand::List => {
            if config.hosts.is_empty() {
                crate::out("no satellites configured (gitoodo host add <name> <ssh-target>)");
            }
            for h in &config.hosts {
                crate::out(&format!("{}\t{}\t{}", h.name, h.ssh, h.role.as_str()));
            }
            Ok(())
        }
        HostCommand::Add { name, ssh, role } => {
            apply(&mut config, &command)?;
            // The shell decides how the bridge is started (#958: Windows machines).
            let shell = gitoodo_core::satellite_host::detect_shell(
                &gitoodo_core::satellite_host::Tools::from_env(),
                &Link::key(ssh),
            )
            .await
            .map_err(|e| e.message)?;
            if let Some(host) = config.hosts.iter_mut().find(|h| &h.name == name) {
                host.shell = shell;
            }
            // Verify before saving: reachable and the same version, else a clear error.
            let link = Link::key(ssh).with_shell(shell);
            let (_session, facts) =
                gitoodo_core::satellite_client::hello(&link)
                    .await
                    .map_err(|e| {
                        format!("{e}; to install or upgrade there: gitoodo host install {ssh}")
                    })?;
            if let Some(host) = config.hosts.iter_mut().find(|h| &h.name == name) {
                host.note_platform(&facts.os);
            }
            config.save(&dir)?;
            let memory = if facts.free_memory_mb == u64::MAX {
                String::new()
            } else {
                format!(", {} MB free", facts.free_memory_mb)
            };
            if *role == HostRole::Test {
                crate::out(&format!(
                    "test machine {name} added ({} cores{memory}): it runs no AI workers; its desktop is free for desktop checks",
                    facts.cores
                ));
            } else {
                crate::out(&format!(
                    "host {name} added ({} cores{memory}, {} workers)",
                    facts.cores, facts.workers
                ));
            }
            Ok(())
        }
        HostCommand::Role { name, role } => {
            apply(&mut config, &command)?;
            config.save(&dir)?;
            crate::out(&match role {
                HostRole::Test => format!(
                    "{name} is a test machine: it runs no AI workers, gets no sign-in or setup of this computer, and its desktop is free for desktop checks"
                ),
                HostRole::Worker => {
                    format!("{name} is a worker machine: the coding agents ready there run workers")
                }
            });
            Ok(())
        }
        HostCommand::Remove { name } => {
            let removed = config.hosts.iter().find(|h| &h.name == name).cloned();
            apply(&mut config, &command)?;
            config.save(&dir)?;
            if let Some(host) = removed {
                record_drop(&host);
            }
            crate::out("host removed");
            Ok(())
        }
        HostCommand::Install { target } => {
            let link = match config.hosts.iter().find(|h| &h.name == target) {
                Some(host) => host.link(),
                None => {
                    validate_ssh_target(target)?;
                    let link = Link::key(target);
                    let shell = gitoodo_core::satellite_host::detect_shell(
                        &gitoodo_core::satellite_host::Tools::from_env(),
                        &link,
                    )
                    .await
                    .map_err(|e| e.message)?;
                    link.with_shell(shell)
                }
            };
            validate_ssh_target(&link.target)?;
            install(&link).await
        }
        HostCommand::Runner(runner) => crate::host_runner_cmd::run(runner).await,
    }
}

/// Records that the removed machine is owed a drop, as the app does on removal: the dispatcher
/// delivers it at the machine's next contact, which also ends its sleep lock (#2536) and takes
/// back what this computer carried there.
fn record_drop(host: &HostConfig) {
    use gitoodo_core::carry::{lifetime, revoke};
    let Ok(state_dir) = gitoodo_core::paths::state_dir() else {
        return;
    };
    if let Err(err) = revoke::add(
        &state_dir,
        revoke::Revocation::of(host, lifetime::now_secs()),
    ) {
        crate::err(&format!(
            "gitoodo host: the removal was not recorded for {}: {err}",
            host.name
        ));
    }
}

/// Copies this binary to the satellite, verifies its SHA-256 there and only then replaces the
/// installed one; the version handshake confirms the result.
async fn install(link: &Link) -> Result<(), String> {
    use gitoodo_core::orchestration::dispatch::satellite::REMOTE_BIN_DIR;
    use gitoodo_core::remote_build::BuildProgress;
    use gitoodo_core::satellite_host::{HostState, Tools};
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // As the settings' install: this build on the same system, otherwise the release build for
    // the machine's system, otherwise this build's source built there (#1465).
    let announced = std::sync::atomic::AtomicBool::new(false);
    let on_build = |progress: BuildProgress| {
        if matches!(progress, BuildProgress::Building { .. })
            && !announced.swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            crate::out(&format!(
                "{}: no release build for its system, building gitoodo there from source (takes minutes)",
                link.target
            ));
        }
    };
    let state = gitoodo_core::remote_version::update_with(
        &Tools::from_env(),
        link,
        Some(&exe),
        gitoodo_core::remote_version::RELEASE_DOWNLOAD,
        &on_build,
    )
    .await
    .map_err(|e| e.message)?;
    match state {
        HostState::Online { .. } => crate::out(&format!(
            "gitoodo {} installed on {}",
            env!("CARGO_PKG_VERSION"),
            link.target
        )),
        HostState::VersionMismatch { message, .. }
        | HostState::Unreachable { message, .. }
        | HostState::Protocol { message }
        | HostState::Missing { message } => crate::out(&format!(
            "installed to ~/{REMOTE_BIN_DIR}/gitoodo, but the check failed ({message}){}",
            if link.shell.is_windows() {
                ""
            } else {
                "; add ~/.local/bin to the PATH of non-interactive ssh"
            }
        )),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_apply_table() {
        assert_eq!(
            parse(&["add", "box", "me@box"]),
            Ok(HostCommand::Add {
                name: "box".into(),
                ssh: "me@box".into(),
                role: HostRole::Worker,
            })
        );
        for words in [
            ["add", "--test", "lab", "me@lab"],
            ["add", "lab", "me@lab", "--test"],
        ] {
            assert_eq!(
                parse(&words),
                Ok(HostCommand::Add {
                    name: "lab".into(),
                    ssh: "me@lab".into(),
                    role: HostRole::Test,
                })
            );
        }
        assert_eq!(
            parse(&["role", "lab", "worker"]),
            Ok(HostCommand::Role {
                name: "lab".into(),
                role: HostRole::Worker,
            })
        );
        assert!(parse(&["role", "lab", "ci"]).is_err());
        assert!(parse(&["role", "lab"]).is_err());
        assert!(parse(&["add", "box"]).is_err());
        assert!(parse(&["nope"]).is_err());
        assert_eq!(
            parse(&["install", "box"]),
            Ok(HostCommand::Install {
                target: "box".into()
            })
        );
        assert!(parse(&["install"]).is_err());
        let mut config = Config::default();
        let add = |n: &str, s: &str| HostCommand::Add {
            name: n.into(),
            ssh: s.into(),
            role: HostRole::Worker,
        };
        assert!(apply(&mut config, &add("box", "me@box")).is_ok());
        assert!(apply(&mut config, &add("box", "x@y")).is_err(), "duplicate");
        assert!(
            apply(&mut config, &add("local", "x@y")).is_err(),
            "reserved"
        );
        config.set_local_name("studio").unwrap();
        assert!(
            apply(&mut config, &add("studio", "x@y")).is_err(),
            "this machine's name (#750)"
        );
        assert!(
            apply(&mut config, &add("b2", "-oProxyCommand=x")).is_err(),
            "option injection"
        );
        assert!(
            apply(&mut config, &add("b3", "me:secret@box")).is_err(),
            "secret in target"
        );
        assert!(
            apply(
                &mut config,
                &HostCommand::Remove {
                    name: "nope".into()
                }
            )
            .is_err()
        );
        assert!(apply(&mut config, &HostCommand::Remove { name: "box".into() }).is_ok());
        assert!(config.hosts.is_empty());
        let lab = HostCommand::Add {
            name: "lab".into(),
            ssh: "me@lab".into(),
            role: HostRole::Test,
        };
        apply(&mut config, &lab).unwrap();
        assert!(config.hosts[0].is_test());
        assert_eq!(
            config.hosts[0].desktop,
            gitoodo_core::orchestration::config::DesktopUse::Always
        );
        let role = |n: &str, role| HostCommand::Role {
            name: n.into(),
            role,
        };
        apply(&mut config, &role("lab", HostRole::Worker)).unwrap();
        assert!(!config.hosts[0].is_test());
        assert!(apply(&mut config, &role("nope", HostRole::Test)).is_err());
    }
}
