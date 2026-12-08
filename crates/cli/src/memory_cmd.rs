//! `gitoodo memory list|show|add|edit|archive|remove|review [--json]` (#2071): the durable memory of
//! knowledge across repositories (`gitoodo_core::memory`), without the app. Local only, no forge.
//! `gitoodo memory optimize …` is the memory optimisation (#2074, [`optimize`]).

mod optimize;

use gitoodo_core::memory::{
    self, Edit, Entry, Filter, Kind, MemoryError, NewEntry, Origin, Scope, ScopeFilter, Status,
    Store, Version,
};
use std::io::{Read, Write as _};
use std::path::PathBuf;
use std::process::ExitCode;

/// Where an entry or a listing applies, as given on the command line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ScopeArg {
    /// Not given: everything (list) or global (add).
    #[default]
    Unset,
    Global,
    Repo {
        repo: String,
        account: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextArg {
    Given(String),
    Stdin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryCommand {
    List {
        scope: ScopeArg,
        kind: Option<Kind>,
        /// Empty: every status.
        statuses: Vec<Status>,
    },
    Show(i64),
    Add {
        scope: ScopeArg,
        kind: Kind,
        text: TextArg,
        origin: Origin,
        status: Option<Status>,
        pinned: bool,
    },
    Edit {
        id: i64,
        scope: ScopeArg,
        kind: Option<Kind>,
        text: Option<TextArg>,
        status: Option<Status>,
        pinned: Option<bool>,
        origin: Origin,
    },
    Archive {
        id: i64,
        origin: Origin,
    },
    Remove(i64),
    /// A note on an entry for the next optimisation run; an empty text withdraws it.
    Review {
        id: i64,
        text: TextArg,
    },
    Optimize(optimize::OptimizeCommand),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryArgs {
    pub command: MemoryCommand,
    pub json: bool,
}

fn choices<T: Copy>(all: &[T], word: fn(T) -> &'static str) -> String {
    all.iter().map(|v| word(*v)).collect::<Vec<_>>().join("|")
}

fn value<'a>(flags: &mut std::slice::Iter<'_, &'a str>, flag: &str) -> Result<&'a str, String> {
    flags
        .next()
        .copied()
        .ok_or_else(|| format!("{flag} needs a value"))
}

fn kind_of(word: &str) -> Result<Kind, String> {
    Kind::parse(word)
        .ok_or_else(|| format!("unknown kind {word} ({})", choices(Kind::ALL, Kind::as_str)))
}

fn status_of(word: &str) -> Result<Status, String> {
    Status::parse(word).ok_or_else(|| {
        format!(
            "unknown status {word} ({})",
            choices(Status::ALL, Status::as_str)
        )
    })
}

fn origin_of(word: &str) -> Result<Origin, String> {
    Origin::parse(word).ok_or_else(|| {
        format!(
            "unknown origin {word} ({})",
            choices(Origin::ALL, Origin::as_str)
        )
    })
}

fn id_of(word: Option<&&str>, sub: &str) -> Result<i64, String> {
    let word = word.ok_or_else(|| format!("memory {sub} needs an entry id"))?;
    word.trim_start_matches('#')
        .parse()
        .map_err(|_| format!("{word} is no entry id"))
}

/// Every flag the subcommands take, collected once; each subcommand refuses what it does not use.
#[derive(Default)]
struct Flags {
    json: bool,
    repo: Option<String>,
    account: Option<String>,
    global: bool,
    kind: Option<Kind>,
    status: Option<String>,
    text: Option<TextArg>,
    origin: Option<Origin>,
    pinned: Option<bool>,
    positional: Vec<String>,
    seen: Vec<&'static str>,
}

impl Flags {
    fn parse(words: &[&str]) -> Result<Self, String> {
        let mut out = Self::default();
        let mut it = words.iter();
        while let Some(word) = it.next() {
            let name: &'static str = match *word {
                "--json" => {
                    out.json = true;
                    "--json"
                }
                "--global" => {
                    out.global = true;
                    "--global"
                }
                "--repo" => {
                    out.repo = Some(value(&mut it, "--repo")?.to_owned());
                    "--repo"
                }
                "--account" => {
                    out.account = Some(value(&mut it, "--account")?.to_owned());
                    "--account"
                }
                "--kind" => {
                    out.kind = Some(kind_of(value(&mut it, "--kind")?)?);
                    "--kind"
                }
                "--status" => {
                    out.status = Some(value(&mut it, "--status")?.to_owned());
                    "--status"
                }
                "--origin" => {
                    out.origin = Some(origin_of(value(&mut it, "--origin")?)?);
                    "--origin"
                }
                "--text" => {
                    out.text = Some(TextArg::Given(value(&mut it, "--text")?.to_owned()));
                    "--text"
                }
                "--text-stdin" => {
                    out.text = Some(TextArg::Stdin);
                    "--text-stdin"
                }
                "--pin" | "--pinned" => {
                    out.pinned = Some(true);
                    "--pin"
                }
                "--unpin" => {
                    out.pinned = Some(false);
                    "--unpin"
                }
                other if other.starts_with("--") => return Err(format!("unknown option {other}")),
                other => {
                    out.positional.push(other.to_owned());
                    continue;
                }
            };
            if out.seen.contains(&name) {
                return Err(format!("{name} given twice"));
            }
            out.seen.push(name);
        }
        if out.global && out.repo.is_some() {
            return Err("--global and --repo exclude each other".into());
        }
        if out.account.is_some() && out.repo.is_none() {
            return Err("--account goes with --repo".into());
        }
        Ok(out)
    }

    fn only(&self, sub: &str, allowed: &[&str]) -> Result<(), String> {
        match self
            .seen
            .iter()
            .find(|f| **f != "--json" && !allowed.contains(f))
        {
            Some(flag) => Err(format!("memory {sub} takes no {flag}")),
            None => Ok(()),
        }
    }

    fn scope(&self) -> ScopeArg {
        match (&self.repo, self.global) {
            (Some(repo), _) => ScopeArg::Repo {
                repo: repo.clone(),
                account: self.account.clone(),
            },
            (None, true) => ScopeArg::Global,
            (None, false) => ScopeArg::Unset,
        }
    }
}

/// # Errors
/// A missing or unknown subcommand, a missing id or value, an unknown or misplaced option.
pub fn parse(words: &[&str]) -> Result<MemoryArgs, String> {
    let Some((sub, rest)) = words.split_first() else {
        return Err(
            "memory needs list, show, add, edit, archive, remove, review or optimize".into(),
        );
    };
    if *sub == "optimize" {
        let (command, json) = optimize::parse(rest)?;
        return Ok(MemoryArgs {
            command: MemoryCommand::Optimize(command),
            json,
        });
    }
    let flags = Flags::parse(rest)?;
    let mut positional = flags.positional.iter().map(String::as_str);
    let command = match *sub {
        "list" => {
            flags.only(
                "list",
                &["--repo", "--account", "--global", "--kind", "--status"],
            )?;
            let statuses = match flags.status.as_deref() {
                None => vec![Status::Active, Status::Proposed],
                Some("all") => Vec::new(),
                Some(word) => vec![status_of(word)?],
            };
            MemoryCommand::List {
                scope: flags.scope(),
                kind: flags.kind,
                statuses,
            }
        }
        "show" => {
            flags.only("show", &[])?;
            MemoryCommand::Show(id_of(positional.next().as_ref(), "show")?)
        }
        "add" => {
            flags.only(
                "add",
                &[
                    "--repo",
                    "--account",
                    "--global",
                    "--kind",
                    "--status",
                    "--origin",
                    "--text",
                    "--text-stdin",
                    "--pin",
                ],
            )?;
            let text = match (flags.text.clone(), positional.next()) {
                (Some(text), None) => text,
                (None, Some(text)) => TextArg::Given(text.to_owned()),
                (None, None) => return Err("memory add needs a text (or --text-stdin)".into()),
                (Some(_), Some(_)) => return Err("memory add takes one text".into()),
            };
            let status = flags.status.as_deref().map(status_of).transpose()?;
            if matches!(status, Some(Status::Archived | Status::Disputed)) {
                return Err("a new entry is active or proposed".into());
            }
            MemoryCommand::Add {
                scope: flags.scope(),
                kind: flags.kind.ok_or_else(|| {
                    format!(
                        "memory add needs --kind {}",
                        choices(Kind::ALL, Kind::as_str)
                    )
                })?,
                text,
                origin: flags.origin.unwrap_or(Origin::Human),
                status,
                pinned: flags.pinned.unwrap_or(false),
            }
        }
        "edit" => {
            flags.only(
                "edit",
                &[
                    "--repo",
                    "--account",
                    "--global",
                    "--kind",
                    "--status",
                    "--origin",
                    "--text",
                    "--text-stdin",
                    "--pin",
                    "--unpin",
                ],
            )?;
            MemoryCommand::Edit {
                id: id_of(positional.next().as_ref(), "edit")?,
                scope: flags.scope(),
                kind: flags.kind,
                text: flags.text.clone(),
                status: flags.status.as_deref().map(status_of).transpose()?,
                pinned: flags.pinned,
                origin: flags.origin.unwrap_or(Origin::Human),
            }
        }
        "archive" => {
            flags.only("archive", &["--origin"])?;
            MemoryCommand::Archive {
                id: id_of(positional.next().as_ref(), "archive")?,
                origin: flags.origin.unwrap_or(Origin::Human),
            }
        }
        "remove" => {
            flags.only("remove", &[])?;
            MemoryCommand::Remove(id_of(positional.next().as_ref(), "remove")?)
        }
        "review" => {
            flags.only("review", &["--text", "--text-stdin"])?;
            let id = id_of(positional.next().as_ref(), "review")?;
            let text = match (flags.text.clone(), positional.next()) {
                (Some(text), None) => text,
                (None, Some(text)) => TextArg::Given(text.to_owned()),
                (None, None) => {
                    return Err("memory review needs a note (or --text-stdin)".into());
                }
                (Some(_), Some(_)) => return Err("memory review takes one note".into()),
            };
            MemoryCommand::Review { id, text }
        }
        other => return Err(format!("unknown memory command {other}")),
    };
    if let Some(extra) = positional.next() {
        return Err(format!("unexpected argument {extra}"));
    }
    Ok(MemoryArgs {
        command,
        json: flags.json,
    })
}

/// What a command needs from outside the store: the account of a repository named without one,
/// and standard input.
pub trait Context {
    /// # Errors
    /// No configured account fits `repo`, or several do.
    fn account_for(&self, repo: &str) -> Result<String, String>;
    /// # Errors
    /// Standard input cannot be read.
    fn stdin(&mut self) -> Result<String, String>;
    /// The config and the state folder.
    ///
    /// # Errors
    /// A folder cannot be found.
    fn dirs(&self) -> Result<(PathBuf, PathBuf), String>;
}

pub(crate) struct Live;

impl Context for Live {
    fn account_for(&self, repo: &str) -> Result<String, String> {
        use gitoodo_core::orchestration::config::Config;
        let dir = gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?;
        let config = Config::load(&dir)?;
        let settings = gitoodo_core::store::settings::load_settings(&dir)
            .map_err(|e| e.to_string())?
            .settings;
        crate::version_cmd::account_of(&config, &settings.accounts, repo, None)
            .map(|a| a.id.clone())
    }

    fn stdin(&mut self) -> Result<String, String> {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| format!("cannot read standard input: {e}"))?;
        Ok(text)
    }

    fn dirs(&self) -> Result<(PathBuf, PathBuf), String> {
        Ok((
            gitoodo_core::paths::config_dir().map_err(|e| e.to_string())?,
            gitoodo_core::paths::state_dir().map_err(|e| e.to_string())?,
        ))
    }
}

fn scope_of(arg: &ScopeArg, ctx: &dyn Context) -> Result<Option<Scope>, String> {
    Ok(match arg {
        ScopeArg::Unset => None,
        ScopeArg::Global => Some(Scope::Global),
        ScopeArg::Repo { repo, account } => {
            let account = match account {
                Some(account) => account.clone(),
                None => ctx.account_for(repo)?,
            };
            Some(Scope::repo(&account, repo).map_err(|e| e.to_string())?)
        }
    })
}

fn text_of(arg: &TextArg, ctx: &mut dyn Context) -> Result<String, String> {
    match arg {
        TextArg::Given(text) => Ok(text.clone()),
        TextArg::Stdin => ctx.stdin(),
    }
}

fn err(e: &MemoryError) -> String {
    e.to_string()
}

/// Runs `args` against `store` and returns what goes to standard output.
///
/// # Errors
/// What went wrong, for standard error: a refused text, an unknown id, a failed write.
pub fn execute(
    store: &mut Store,
    args: &MemoryArgs,
    ctx: &mut dyn Context,
) -> Result<String, String> {
    let json = args.json;
    match &args.command {
        MemoryCommand::List {
            scope,
            kind,
            statuses,
        } => {
            let scope = match scope_of(scope, ctx)? {
                None => ScopeFilter::All,
                Some(Scope::Global) => ScopeFilter::Global,
                Some(Scope::Repo { account, repo }) => ScopeFilter::AppliesTo { account, repo },
            };
            let filter = Filter {
                scope,
                statuses: statuses.clone(),
                kind: *kind,
            };
            let entries = store.list(&filter).map_err(|e| err(&e))?;
            Ok(if json {
                pretty(&serde_json::json!({
                    "entries": entries,
                    "tokens": memory::total_tokens(&entries),
                }))
            } else {
                render_list(&entries)
            })
        }
        MemoryCommand::Show(id) => {
            let entry = store
                .get(*id)
                .map_err(|e| err(&e))?
                .ok_or_else(|| err(&MemoryError::NotFound(*id)))?;
            let history = store.history(*id).map_err(|e| err(&e))?;
            Ok(if json {
                pretty(&serde_json::json!({"entry": entry, "history": history}))
            } else {
                render_show(&entry, &history)
            })
        }
        MemoryCommand::Add {
            scope,
            kind,
            text,
            origin,
            status,
            pinned,
        } => {
            let new = NewEntry {
                scope: scope_of(scope, ctx)?.unwrap_or(Scope::Global),
                kind: *kind,
                text: text_of(text, ctx)?,
                origin: *origin,
                // A person's entry is in use at once; one from a worker or the optimisation
                // waits for approval.
                status: status.unwrap_or(if *origin == Origin::Human {
                    Status::Active
                } else {
                    Status::Proposed
                }),
                pinned: *pinned,
            };
            let entry = store.add(new).map_err(|e| err(&e))?;
            Ok(done(&entry, "added", json))
        }
        MemoryCommand::Edit {
            id,
            scope,
            kind,
            text,
            status,
            pinned,
            origin,
        } => {
            let edit = Edit {
                scope: scope_of(scope, ctx)?,
                kind: *kind,
                text: text.as_ref().map(|t| text_of(t, ctx)).transpose()?,
                status: *status,
                pinned: *pinned,
            };
            if edit == Edit::default() {
                return Err("memory edit needs something to change".into());
            }
            let entry = store.edit(*id, edit, *origin).map_err(|e| err(&e))?;
            Ok(done(&entry, "saved", json))
        }
        MemoryCommand::Archive { id, origin } => {
            let entry = store.archive(*id, *origin).map_err(|e| err(&e))?;
            Ok(done(&entry, "archived", json))
        }
        MemoryCommand::Optimize(command) => optimize::execute(store, command, json, ctx),
        MemoryCommand::Review { id, text } => {
            let text = text_of(text, ctx)?;
            store.review_entries(&[*id], &text).map_err(|e| err(&e))?;
            let entry = store
                .get(*id)
                .map_err(|e| err(&e))?
                .ok_or_else(|| err(&MemoryError::NotFound(*id)))?;
            Ok(if json {
                pretty(&serde_json::json!({ "entry": entry }))
            } else if entry.review.is_some() {
                format!(
                    "noted on #{id}; the next optimisation run answers it with a new proposal \
                     (`gitoodo memory optimize request` starts one now)"
                )
            } else {
                format!("note on #{id} withdrawn")
            })
        }
        MemoryCommand::Remove(id) => {
            store.remove(*id).map_err(|e| err(&e))?;
            Ok(if json {
                pretty(&serde_json::json!({"removed": id}))
            } else {
                format!("removed #{id} and its history")
            })
        }
    }
}

fn pretty(value: &serde_json::Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|e| e.to_string())
}

fn done(entry: &Entry, what: &str, json: bool) -> String {
    if json {
        pretty(&serde_json::json!({ "entry": entry }))
    } else {
        format!(
            "{what} #{} (version {}, {}, ~{} tokens)",
            entry.id,
            entry.version,
            entry.status.as_str(),
            entry.tokens
        )
    }
}

fn headline(entry: &Entry) -> String {
    let mut marks = vec![entry.kind.as_str().to_owned(), entry.scope.label()];
    if entry.status != Status::Active {
        marks.push(entry.status.as_str().to_owned());
    }
    if entry.pinned {
        marks.push("pinned".into());
    }
    format!(
        "#{} [{}] ~{} tokens",
        entry.id,
        marks.join(", "),
        entry.tokens
    )
}

fn render_list(entries: &[Entry]) -> String {
    if entries.is_empty() {
        return "no memory entries".into();
    }
    let mut out = Vec::new();
    for entry in entries {
        out.push(headline(entry));
        out.extend(entry.text.lines().map(|l| format!("    {l}")));
    }
    let count = entries.len();
    out.push(format!(
        "{count} {}, ~{} tokens",
        if count == 1 { "entry" } else { "entries" },
        memory::total_tokens(entries)
    ));
    out.join("\n")
}

fn render_show(entry: &Entry, history: &[Version]) -> String {
    let mut out = vec![headline(entry)];
    out.extend(entry.text.lines().map(|l| format!("    {l}")));
    out.push(format!(
        "origin {}, created {}, changed {}, used {} times{}",
        entry.origin.as_str(),
        entry.created,
        entry.updated,
        entry.use_count,
        entry
            .last_used
            .as_ref()
            .map(|at| format!(" (last {at})"))
            .unwrap_or_default()
    ));
    out.push(format!("proposed on {} distinct issues", entry.seen_in));
    if let Some(review) = &entry.review {
        out.push(format!("your note for the next optimisation run: {review}"));
    }
    out.push("history:".into());
    for v in history.iter().rev() {
        out.push(format!(
            "  v{} {} {} by {}: {}",
            v.version,
            v.at,
            v.change.as_str(),
            v.origin.as_str(),
            v.text.lines().next().unwrap_or_default()
        ));
        if let Some(note) = &v.note {
            out.push(format!("    {note}"));
        }
    }
    out.join("\n")
}

pub fn run(args: &MemoryArgs) -> ExitCode {
    let result = gitoodo_core::paths::config_dir()
        .map_err(|e| e.to_string())
        .and_then(|dir| Store::open_in(&dir).map_err(|e| err(&e)))
        .and_then(|mut store| execute(&mut store, args, &mut Live));
    match result {
        Ok(text) => {
            let _ = writeln!(std::io::stdout(), "{}", text.trim_end());
            ExitCode::SUCCESS
        }
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "gitoodo memory: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests;
