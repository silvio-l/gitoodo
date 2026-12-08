//! `gitoodo knowledge list|show <name>|search <words> [--json]`: the person's reference documents
//! (`gitoodo_core::knowledge`), read-only. On this computer from the memory file; inside a worker
//! the dispatcher answers, and on a worker machine its service asks the main host, which holds
//! the memory, so a worker anywhere reads the same documents.
//!
//! `gitoodo knowledge discover [--json]`, `add <path> [--title <t>] [--alias <a>]…` and
//! `dismiss <path>` are the person's, on the main machine only: discover lists the files and
//! folders the agents' instruction files lead to (`gitoodo_core::knowledge::discover`), add adopts
//! one as a reference document, dismiss hides a proposal for good.

use gitoodo_core::knowledge::Query;
use gitoodo_core::memory::learn::WorkerMemory;
use std::io::Write as _;
use std::process::ExitCode;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnowledgeArgs {
    pub action: Action,
    pub json: bool,
}

/// What `gitoodo knowledge` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Reads documents; answered wherever the memory is.
    Query(Query),
    /// Lists the proposals of the discovery.
    Discover,
    /// Adopts a file or folder as a reference document.
    Add {
        path: String,
        title: Option<String>,
        aliases: Vec<String>,
    },
    /// Hides a proposal for good.
    Dismiss { path: String },
}

/// Parses the words after `gitoodo knowledge`.
///
/// # Errors
/// A missing or unknown subcommand, or a missing name or word.
pub fn parse(words: &[&str]) -> Result<KnowledgeArgs, String> {
    let json = words.contains(&"--json");
    let words: Vec<&str> = words.iter().copied().filter(|w| *w != "--json").collect();
    if words.first() == Some(&"add") {
        return parse_add(&words[1..]).map(|action| KnowledgeArgs { action, json });
    }
    if let Some(flag) = words.iter().find(|w| w.starts_with("--")) {
        return Err(format!("knowledge: unknown option {flag}"));
    }
    let query = match words.split_first() {
        Some((&"discover", [])) => {
            return Ok(KnowledgeArgs {
                action: Action::Discover,
                json,
            });
        }
        Some((&"dismiss", rest)) if !rest.is_empty() => {
            return Ok(KnowledgeArgs {
                action: Action::Dismiss {
                    path: rest.join(" "),
                },
                json,
            });
        }
        Some((&"list", [])) => Query::List,
        Some((&"show", rest)) if !rest.is_empty() => Query::Show {
            name: rest.join(" "),
        },
        Some((&"search", rest)) if !rest.is_empty() => Query::Search {
            words: rest.iter().map(|w| (*w).to_owned()).collect(),
        },
        Some((&"show", _)) => return Err("knowledge show needs the document's name".into()),
        Some((&"search", _)) => return Err("knowledge search needs words".into()),
        Some((&"dismiss", _)) => return Err("knowledge dismiss needs the path".into()),
        _ => {
            return Err(
                "knowledge needs list, show <name>, search <words>, discover, add <path> or \
                 dismiss <path>"
                    .into(),
            );
        }
    };
    Ok(KnowledgeArgs {
        action: Action::Query(query),
        json,
    })
}

/// `add <path> [--title <title>] [--alias <alias>]…`.
fn parse_add(words: &[&str]) -> Result<Action, String> {
    let mut path: Vec<&str> = Vec::new();
    let mut title = None;
    let mut aliases = Vec::new();
    let mut it = words.iter();
    while let Some(word) = it.next() {
        match *word {
            "--title" => {
                title = Some(
                    it.next()
                        .ok_or("knowledge add: --title needs a value")?
                        .to_string(),
                );
            }
            "--alias" => aliases.push(
                it.next()
                    .ok_or("knowledge add: --alias needs a value")?
                    .to_string(),
            ),
            flag if flag.starts_with("--") => {
                return Err(format!("knowledge: unknown option {flag}"));
            }
            part => path.push(part),
        }
    }
    if path.is_empty() {
        return Err("knowledge add needs the path of a file or folder".into());
    }
    Ok(Action::Add {
        path: path.join(" "),
        title,
        aliases,
    })
}

/// Where the answer comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// The memory file of this computer.
    Local,
    /// A worker of this computer's dispatcher: its broker answers.
    Dispatcher,
    /// A worker on a worker machine: the main host answers through this machine's service.
    MainHost,
}

/// A worker key and the environment decide: a worker machine has no memory of its own, and a
/// worker of the dispatcher may not open the memory file itself in a sandbox.
fn source(key: Option<&str>, satellite: bool, managed: bool) -> Source {
    match key {
        Some(_) if satellite => Source::MainHost,
        Some(_) if managed => Source::Dispatcher,
        _ => Source::Local,
    }
}

/// Discover, add and dismiss on this computer's memory; a worker may not.
fn person(action: &Action, json: bool) -> Result<String, String> {
    use gitoodo_core::knowledge::discover;
    if gitoodo_core::work_key::read_env_key().is_some() {
        return Err(
            "discover, add and dismiss are the person's, on the main machine; a worker reads \
             with list, show and search"
                .into(),
        );
    }
    let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
    let home = gitoodo_core::agent::detect::home_dir().ok_or("no home folder")?;
    let env = |key: &str| std::env::var(key).ok().filter(|v| !v.is_empty());
    let state = gitoodo_core::paths::state_dir().ok();
    let ctx = discover::context(&dir, state.as_deref(), &home, &env);
    let mut store = gitoodo_core::memory::Store::open_in(&dir).map_err(|e| e.to_string())?;
    match action {
        Action::Query(_) => Err("not a change".into()),
        Action::Discover => {
            let list = discover::proposals(&store, &ctx).map_err(|e| e.to_string())?;
            Ok(render_proposals(&list, json))
        }
        Action::Add {
            path,
            title,
            aliases,
        } => {
            let doc = discover::adopt(&mut store, &ctx, path, title.as_deref(), aliases)
                .map_err(|e| e.to_string())?;
            let left_out: Vec<&str> = doc
                .files
                .iter()
                .filter(|f| f.secret())
                .map(|f| f.path.as_str())
                .collect();
            let readable = doc.files.iter().filter(|f| f.skipped.is_none()).count();
            Ok(if json {
                serde_json::json!({
                    "id": doc.id, "title": doc.title, "aliases": doc.aliases,
                    "summary": doc.summary, "folder": doc.folder.is_some(), "tokens": doc.tokens,
                    "left_out": left_out,
                })
                .to_string()
            } else {
                format!(
                    "Added \"{}\" [#{}]{}. Every AI step lists it in its glossary from now on.{}",
                    doc.title,
                    doc.id,
                    if doc.folder.is_some() {
                        format!(" (folder, {readable} files)")
                    } else {
                        String::new()
                    },
                    if left_out.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "\nLeft out, unread, because they look like secrets: {}",
                            left_out.join(", ")
                        )
                    }
                )
            })
        }
        Action::Dismiss { path } => {
            discover::dismiss(&mut store, path).map_err(|e| e.to_string())?;
            Ok(format!(
                "Dismissed {path}; discover will not propose it again."
            ))
        }
    }
}

/// The proposals as text: path, kind, size, title and the chain of references.
fn render_proposals(list: &[gitoodo_core::knowledge::discover::Proposal], json: bool) -> String {
    use gitoodo_core::knowledge::discover::Kind;
    if json {
        return serde_json::to_string(list).unwrap_or_else(|_| "[]".into());
    }
    if list.is_empty() {
        return "No proposals: the instruction files lead to no file or folder that is not a \
                reference document yet."
            .into();
    }
    let mut out = String::new();
    for p in list {
        let what = match p.kind {
            Kind::File => format!("file, {} bytes", p.size),
            Kind::Folder => format!("folder, {} files, {} bytes", p.files, p.size),
        };
        out.push_str(&format!(
            "- {} ({what}): \"{}\"\n    found via {}\n",
            p.path,
            p.title,
            p.chain.join(" → ")
        ));
    }
    out.push_str(
        "Adopt one: `gitoodo knowledge add <path> [--title <t>] [--alias <a>]`; hide one: \
         `gitoodo knowledge dismiss <path>`.",
    );
    out
}

async fn answer(args: &KnowledgeArgs) -> Result<String, String> {
    let Action::Query(query) = &args.action else {
        return person(&args.action, args.json);
    };
    let key = gitoodo_core::work_key::read_env_key();
    let satellite = std::env::var_os(crate::satellite::SATELLITE_ENV).is_some();
    let memory = WorkerMemory::Knowledge {
        query: query.clone(),
        json: args.json,
    };
    match (
        source(key.as_deref(), satellite, crate::worker_broker::managed()),
        key,
    ) {
        (Source::MainHost, Some(key)) => crate::satellite::forward_memory(&key, memory).await,
        (Source::Dispatcher, Some(key)) => {
            let action = gitoodo_core::dispatcher_rpc::WorkerAction::Memory { memory };
            let result = crate::worker_broker::request(&key, action).await?;
            Ok(result
                .get("message")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned())
        }
        _ => {
            let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
            gitoodo_core::knowledge::answer(&dir, query, args.json)
        }
    }
}

pub async fn run(args: KnowledgeArgs) -> ExitCode {
    match answer(&args).await {
        Ok(text) => {
            let _ = writeln!(std::io::stdout(), "{}", text.trim_end());
            ExitCode::SUCCESS
        }
        Err(e) => {
            let e = e
                .strip_prefix(gitoodo_core::memory::learn::REFUSED)
                .unwrap_or(&e);
            let _ = writeln!(std::io::stderr(), "gitoodo knowledge: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subcommands_parse() {
        assert_eq!(
            parse(&["list", "--json"]).unwrap(),
            KnowledgeArgs {
                action: Action::Query(Query::List),
                json: true
            }
        );
        assert_eq!(
            parse(&["show", "Premium", "apps"]).unwrap().action,
            Action::Query(Query::Show {
                name: "Premium apps".into()
            })
        );
        assert_eq!(
            parse(&["search", "premium", "speed"]).unwrap().action,
            Action::Query(Query::Search {
                words: vec!["premium".into(), "speed".into()]
            })
        );
        assert!(parse(&["show"]).is_err());
        assert!(parse(&["search"]).is_err());
        assert!(parse(&[]).is_err());
        assert!(parse(&["list", "--all"]).is_err());
    }

    #[test]
    fn a_worker_asks_where_the_memory_is() {
        assert_eq!(source(None, true, true), Source::Local);
        assert_eq!(source(Some("k"), true, false), Source::MainHost);
        assert_eq!(source(Some("k"), false, true), Source::Dispatcher);
        assert_eq!(source(Some("k"), false, false), Source::Local);
    }

    /// What the main host gives a worker on a worker machine: the forwarded request travels as
    /// JSON and is answered from the main host's memory.
    #[test]
    fn a_forwarded_query_is_answered_from_the_main_hosts_memory() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = gitoodo_core::memory::Store::open_in(dir.path()).unwrap();
        store
            .add_document(
                &gitoodo_core::memory::documents::DocumentInput {
                    title: "Premium".into(),
                    summary: "What premium means here.".into(),
                    aliases: vec!["Premium-Qualität".into()],
                    text: "The full definition.".into(),
                    source: None,
                },
                gitoodo_core::memory::Origin::Human,
            )
            .unwrap();
        drop(store);
        let wire = serde_json::to_string(&WorkerMemory::Knowledge {
            query: Query::Show {
                name: "premium-qualität".into(),
            },
            json: false,
        })
        .unwrap();
        let memory: WorkerMemory = serde_json::from_str(&wire).unwrap();
        let shown = gitoodo_core::memory::learn::apply(
            dir.path(),
            ("a", "o/r"),
            ("a/o/r#1", "run"),
            &memory,
        )
        .unwrap();
        assert!(shown.contains("The full definition."), "{shown}");
        let missing = gitoodo_core::memory::learn::apply(
            dir.path(),
            ("a", "o/r"),
            ("a/o/r#1", "run"),
            &WorkerMemory::Knowledge {
                query: Query::Show {
                    name: "nothing".into(),
                },
                json: false,
            },
        )
        .unwrap_err();
        assert!(
            missing.starts_with(gitoodo_core::memory::learn::REFUSED),
            "{missing}"
        );
    }

    #[test]
    fn discover_add_and_dismiss_parse() {
        assert_eq!(parse(&["discover"]).unwrap().action, Action::Discover);
        assert_eq!(
            parse(&[
                "add",
                "~/notes/quality",
                "--title",
                "Quality",
                "--alias",
                "Qualität",
                "--alias",
                "QA"
            ])
            .unwrap()
            .action,
            Action::Add {
                path: "~/notes/quality".into(),
                title: Some("Quality".into()),
                aliases: vec!["Qualität".into(), "QA".into()],
            }
        );
        assert_eq!(
            parse(&["dismiss", "~/notes/old.md"]).unwrap().action,
            Action::Dismiss {
                path: "~/notes/old.md".into()
            }
        );
        assert!(parse(&["add"]).is_err());
        assert!(parse(&["add", "x", "--title"]).is_err());
        assert!(parse(&["add", "x", "--force"]).is_err());
        assert!(parse(&["dismiss"]).is_err());
        assert!(parse(&["discover", "x"]).is_err());
    }

    /// A worker on a worker machine reads one file of a folder document: the request travels to
    /// the main host, which reads the file from its folder.
    #[test]
    fn a_folder_file_is_read_through_the_main_host() {
        let notes = tempfile::tempdir().unwrap();
        std::fs::write(
            notes.path().join("premium.md"),
            "# Premium apps\n\nAnswer within 100 ms.\n",
        )
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut store = gitoodo_core::memory::Store::open_in(dir.path()).unwrap();
        store
            .add_folder_document(
                &gitoodo_core::memory::documents::DocumentInput {
                    title: "Quality".into(),
                    summary: "Quality notes.".into(),
                    ..Default::default()
                },
                notes.path(),
                &[],
                gitoodo_core::memory::Origin::Human,
            )
            .unwrap();
        drop(store);
        let wire = serde_json::to_string(&WorkerMemory::Knowledge {
            query: Query::Show {
                name: "Quality/premium.md".into(),
            },
            json: false,
        })
        .unwrap();
        let memory: WorkerMemory = serde_json::from_str(&wire).unwrap();
        let shown = gitoodo_core::memory::learn::apply(
            dir.path(),
            ("a", "o/r"),
            ("a/o/r#1", "run"),
            &memory,
        )
        .unwrap();
        assert!(shown.contains("Answer within 100 ms."), "{shown}");
        let index = gitoodo_core::memory::learn::apply(
            dir.path(),
            ("a", "o/r"),
            ("a/o/r#1", "run"),
            &WorkerMemory::Knowledge {
                query: Query::Show {
                    name: "Quality".into(),
                },
                json: false,
            },
        )
        .unwrap();
        assert!(index.contains("- premium.md: Premium apps"), "{index}");
    }
}
