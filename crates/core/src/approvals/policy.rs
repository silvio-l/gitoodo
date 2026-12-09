//! The approval policy file (#2135, `docs/orchestrator/approvals.md`): what it says, read into
//! [`Policy`], with every mistake reported as "line n: cause".
//!
//! ```yaml
//! mode: enforce                # observe (default): only show what the policy would decide
//! default:                     # files no rule names (without it: Gitoodo merges, as before)
//!   seats: 0
//!   gitoodo: merges
//! rules:
//!   - purpose: Documentation may go in on its own
//!     paths: ["docs/**", "*.md", "!docs/security.md"]
//!     seats: 0
//!     gitoodo: merges
//!     override:
//!       - if: review != pass
//!         seats: 1
//!   - purpose: Billing needs two people, never the author
//!     paths: [src/billing/**]
//!     seats: 2
//!     from: ["@alice", "@acme/finance"]
//!     exclude_authors: true
//! ```

use super::condition::{self, Condition};
use super::yaml::{self, Node, Value};
use serde::{Deserialize, Serialize};

/// The most rules, paths per rule and overrides per rule a policy may have.
pub const MAX_RULES: usize = 100;
pub const MAX_PATHS: usize = 100;
pub const MAX_OVERRIDES: usize = 20;
/// The most people one rule may ask for.
pub const MAX_SEATS: u32 = 10;

/// Whether the policy decides the merge or only shows what it would decide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Gitoodo shows the decision on the pull request and merges as before (the default for a
    /// new file).
    #[default]
    Observe,
    /// The decision holds: Gitoodo merges only what it allows.
    Enforce,
}

/// What Gitoodo may do with the pull request, from the most to the least it may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    /// Gitoodo merges once the people the rule asks for approved.
    #[default]
    Merges,
    /// Gitoodo does not merge: a person merges by hand (after the approvals the rule asks for).
    Waits,
    /// Nobody should merge it: the status check fails.
    Blocks,
}

impl Action {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Merges => "merges",
            Self::Waits => "waits",
            Self::Blocks => "blocks",
        }
    }
}

/// Who must approve: `seats` people, from `from` when it names any (logins, or `org/team`), never
/// an author of the pull request when `exclude_authors`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Outcome {
    pub seats: u32,
    #[serde(default)]
    pub from: Vec<String>,
    #[serde(default)]
    pub exclude_authors: bool,
    pub gitoodo: Action,
}

/// A change of a rule's outcome under a condition. Fields left out keep the rule's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Override {
    /// The condition as written.
    #[serde(rename = "if")]
    pub when: String,
    #[serde(skip)]
    pub condition: Option<Condition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seats: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exclude_authors: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gitoodo: Option<Action>,
    pub line: usize,
}

impl Override {
    /// `base` with this override's fields.
    #[must_use]
    pub fn apply(&self, base: &Outcome) -> Outcome {
        Outcome {
            seats: self.seats.unwrap_or(base.seats),
            from: self.from.clone().unwrap_or_else(|| base.from.clone()),
            exclude_authors: self.exclude_authors.unwrap_or(base.exclude_authors),
            gitoodo: self.gitoodo.unwrap_or(base.gitoodo),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub purpose: String,
    /// Globs; one starting with `!` takes files out again.
    pub paths: Vec<String>,
    #[serde(flatten)]
    pub outcome: Outcome,
    #[serde(default)]
    pub overrides: Vec<Override>,
    pub line: usize,
}

impl Rule {
    /// Whether the rule names `path`: one of its patterns matches it and none of its `!`
    /// patterns does.
    #[must_use]
    pub fn covers(&self, path: &str) -> bool {
        let mut hit = false;
        for pattern in &self.paths {
            if let Some(out) = pattern.strip_prefix('!') {
                if path_matches(out, path) {
                    return false;
                }
            } else if path_matches(pattern, path) {
                hit = true;
            }
        }
        hit
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    pub mode: Mode,
    /// For files no rule names; `None`: Gitoodo merges them as before.
    pub default: Option<Outcome>,
    pub rules: Vec<Rule>,
    /// Paths the file adds to the protected ones.
    #[serde(default)]
    pub protected: Vec<String>,
}

/// One mistake in the file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// A file that could not be read completely: its mistakes and, where it was readable, its mode
/// (an observing policy stays harmless even when broken).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Broken {
    pub mode: Option<Mode>,
    pub problems: Vec<Problem>,
}

/// Whether the glob `pattern` names `path` (both relative to the repository's top, `/`
/// separated): `*` stays in one folder, `**` crosses folders, a pattern without `/` names a file
/// of that name in any folder, a leading `/` anchors at the top and a trailing `/` names
/// everything in the folder.
#[must_use]
pub fn path_matches(pattern: &str, path: &str) -> bool {
    let pattern = pattern.trim();
    let path = path.trim_start_matches("./");
    let anchored = pattern.starts_with('/');
    let mut pattern = pattern.trim_start_matches('/').to_owned();
    if pattern.ends_with('/') {
        pattern.push_str("**");
    }
    if pattern.is_empty() {
        return false;
    }
    let glob = |p: &str, t: &str| crate::forge::glob::matches(p, t, Some('/'));
    if glob(&pattern, path) {
        return true;
    }
    // `dir/**` names the folder's files at any depth; `dir` alone names the folder too.
    if !pattern.contains(['*', '?', '{']) && path.starts_with(&format!("{pattern}/")) {
        return true;
    }
    if !anchored && !pattern.contains('/') {
        let name = path.rsplit('/').next().unwrap_or(path);
        return glob(&pattern, name) || path.split('/').any(|part| part == pattern && part != name);
    }
    false
}

/// Reads `text`.
///
/// # Errors
/// [`Broken`] with every mistake found, each with its line.
pub fn parse(text: &str) -> Result<Policy, Broken> {
    let node = match yaml::parse(text) {
        Ok(node) => node,
        Err(err) => {
            return Err(Broken {
                mode: mode_line(text),
                problems: vec![Problem {
                    line: err.line,
                    message: err.message,
                }],
            });
        }
    };
    let mut problems = Vec::new();
    let mut policy = Policy {
        mode: Mode::Observe,
        default: None,
        rules: Vec::new(),
        protected: Vec::new(),
    };
    let mut mode_read = None;
    let entries = match &node.value {
        Value::Map(entries) => entries.clone(),
        Value::Empty => Vec::new(),
        _ => {
            problems.push(problem(
                node.line,
                "the file must start with keys like `mode:` and `rules:`",
            ));
            Vec::new()
        }
    };
    for (key, line, value) in &entries {
        match key.as_str() {
            "version" => match word(value).as_deref() {
                Some("1") => {}
                _ => problems.push(problem(*line, "`version` is 1 (or left out)")),
            },
            "mode" => match word(value).as_deref() {
                Some("observe") => mode_read = Some(Mode::Observe),
                Some("enforce") => mode_read = Some(Mode::Enforce),
                _ => problems.push(problem(*line, "`mode` is `observe` or `enforce`")),
            },
            "default" => {
                policy.default = Some(outcome_of(value, "default", &mut problems));
            }
            "protected" => policy.protected = paths_of(value, "protected", &mut problems),
            "rules" => match &value.value {
                Value::List(items) => {
                    if items.len() > MAX_RULES {
                        problems.push(problem(
                            value.line,
                            format!("at most {MAX_RULES} rules are allowed"),
                        ));
                    }
                    for item in items.iter().take(MAX_RULES) {
                        if let Some(rule) = rule_of(item, &mut problems) {
                            policy.rules.push(rule);
                        }
                    }
                }
                Value::Empty => {}
                _ => problems.push(problem(*line, "`rules` is a list of rules (`- purpose: …`)")),
            },
            other => problems.push(problem(
                *line,
                format!(
                    "unknown key `{other}`: the file knows version, mode, default, protected and rules"
                ),
            )),
        }
    }
    policy.mode = mode_read.unwrap_or_default();
    if problems.is_empty() {
        Ok(policy)
    } else {
        problems.sort_by_key(|p| p.line);
        Err(Broken {
            mode: mode_read.or_else(|| mode_line(text)),
            problems,
        })
    }
}

/// The mode of a file the YAML reader refused, from a top-level `mode:` line.
fn mode_line(text: &str) -> Option<Mode> {
    text.lines().find_map(|l| {
        let rest = l.strip_prefix("mode:")?;
        match rest.split('#').next()?.trim().trim_matches(['"', '\'']) {
            "observe" => Some(Mode::Observe),
            "enforce" => Some(Mode::Enforce),
            _ => None,
        }
    })
}

fn problem(line: usize, message: impl Into<String>) -> Problem {
    Problem {
        line,
        message: message.into(),
    }
}

fn word(node: &Node) -> Option<String> {
    match &node.value {
        Value::Scalar { text, .. } => Some(text.trim().to_owned()),
        _ => None,
    }
}

fn rule_of(node: &Node, problems: &mut Vec<Problem>) -> Option<Rule> {
    let Value::Map(entries) = &node.value else {
        problems.push(problem(
            node.line,
            "a rule is a block of keys starting with `- purpose: …`",
        ));
        return None;
    };
    let mut purpose = None;
    let mut paths = None;
    let mut overrides = Vec::new();
    for (key, line, value) in entries {
        match key.as_str() {
            "purpose" => match word(value) {
                Some(text) if !text.is_empty() => purpose = Some(text),
                _ => problems.push(problem(*line, "`purpose` says in words why the rule exists")),
            },
            "paths" => paths = Some(paths_of(value, "paths", problems)),
            "override" | "overrides" => match &value.value {
                Value::List(items) => {
                    if items.len() > MAX_OVERRIDES {
                        problems.push(problem(
                            *line,
                            format!("at most {MAX_OVERRIDES} overrides per rule"),
                        ));
                    }
                    for item in items.iter().take(MAX_OVERRIDES) {
                        if let Some(o) = override_of(item, problems) {
                            overrides.push(o);
                        }
                    }
                }
                _ => problems.push(problem(*line, "`override` is a list of `- if: …` blocks")),
            },
            "seats" | "from" | "exclude_authors" | "gitoodo" => {}
            other => problems.push(problem(
                *line,
                format!(
                    "unknown key `{other}` in a rule: a rule knows purpose, paths, seats, from, exclude_authors, gitoodo and override"
                ),
            )),
        }
    }
    let outcome = outcome_fields(entries, node.line, problems, 1);
    let Some(purpose) = purpose else {
        problems.push(problem(node.line, "the rule has no `purpose`"));
        return None;
    };
    let paths = paths.unwrap_or_default();
    if paths.iter().all(|p| p.starts_with('!')) {
        problems.push(problem(
            node.line,
            format!("the rule `{purpose}` names no path (`paths: [\"docs/**\"]`)"),
        ));
        return None;
    }
    Some(Rule {
        purpose,
        paths,
        outcome,
        overrides,
        line: node.line,
    })
}

fn override_of(node: &Node, problems: &mut Vec<Problem>) -> Option<Override> {
    let Value::Map(entries) = &node.value else {
        problems.push(problem(
            node.line,
            "an override is a block starting with `- if: …`",
        ));
        return None;
    };
    let mut when = None;
    let mut out = Override {
        when: String::new(),
        condition: None,
        seats: None,
        from: None,
        exclude_authors: None,
        gitoodo: None,
        line: node.line,
    };
    for (key, line, value) in entries {
        match key.as_str() {
            "if" => match word(value) {
                Some(text) => match condition::parse(&text) {
                    Ok(c) => {
                        out.condition = Some(c);
                        when = Some(text);
                    }
                    Err(err) => problems.push(problem(*line, format!("`if`: {err}"))),
                },
                None => problems.push(problem(*line, "`if` is one line like `review = pass`")),
            },
            "seats" => out.seats = seats_of(value, problems),
            "from" => out.from = Some(people_of(value, problems)),
            "exclude_authors" => out.exclude_authors = flag_of(value, problems),
            "gitoodo" => out.gitoodo = action_of(value, problems),
            other => problems.push(problem(
                *line,
                format!(
                    "unknown key `{other}` in an override: it knows if, seats, from, exclude_authors and gitoodo"
                ),
            )),
        }
    }
    let Some(when) = when else {
        if !entries.iter().any(|(k, _, _)| k == "if") {
            problems.push(problem(node.line, "the override has no `if`"));
        }
        return None;
    };
    out.when = when;
    if out.seats.is_none()
        && out.from.is_none()
        && out.exclude_authors.is_none()
        && out.gitoodo.is_none()
    {
        problems.push(problem(
            node.line,
            "the override changes nothing: give seats, from, exclude_authors or gitoodo",
        ));
    }
    Some(out)
}

fn outcome_of(node: &Node, name: &str, problems: &mut Vec<Problem>) -> Outcome {
    let Value::Map(entries) = &node.value else {
        problems.push(problem(
            node.line,
            format!("`{name}` is a block with seats and gitoodo"),
        ));
        return Outcome::default();
    };
    for (key, line, _) in entries {
        if !matches!(
            key.as_str(),
            "seats" | "from" | "exclude_authors" | "gitoodo"
        ) {
            problems.push(problem(
                *line,
                format!("unknown key `{key}` in `{name}`: it knows seats, from, exclude_authors and gitoodo"),
            ));
        }
    }
    outcome_fields(entries, node.line, problems, 0)
}

/// The outcome keys of a rule or of `default`; `seats` left out is `default_seats`.
fn outcome_fields(
    entries: &[(String, usize, Node)],
    line: usize,
    problems: &mut Vec<Problem>,
    default_seats: u32,
) -> Outcome {
    let get = |name: &str| {
        entries
            .iter()
            .find(|(k, _, _)| k == name)
            .map(|(_, _, v)| v)
    };
    let outcome = Outcome {
        seats: get("seats")
            .and_then(|v| seats_of(v, problems))
            .unwrap_or(default_seats),
        from: get("from")
            .map(|v| people_of(v, problems))
            .unwrap_or_default(),
        exclude_authors: get("exclude_authors")
            .and_then(|v| flag_of(v, problems))
            .unwrap_or(false),
        gitoodo: get("gitoodo")
            .and_then(|v| action_of(v, problems))
            .unwrap_or_default(),
    };
    if !outcome.from.is_empty()
        && outcome.seats == 0
        && get("seats").is_some()
        && outcome.gitoodo != Action::Blocks
    {
        problems.push(problem(
            line,
            "`from` names people, but `seats` is 0: nobody is asked",
        ));
    }
    outcome
}

fn seats_of(node: &Node, problems: &mut Vec<Problem>) -> Option<u32> {
    match word(node).map(|w| w.parse::<u32>()) {
        Some(Ok(n)) if n <= MAX_SEATS => Some(n),
        _ => {
            problems.push(problem(
                node.line,
                format!("`seats` is a whole number from 0 to {MAX_SEATS}"),
            ));
            None
        }
    }
}

fn flag_of(node: &Node, problems: &mut Vec<Problem>) -> Option<bool> {
    match word(node).as_deref() {
        Some("true" | "yes") => Some(true),
        Some("false" | "no") => Some(false),
        _ => {
            problems.push(problem(node.line, "`exclude_authors` is `true` or `false`"));
            None
        }
    }
}

fn action_of(node: &Node, problems: &mut Vec<Problem>) -> Option<Action> {
    match word(node).as_deref() {
        Some("merges") => Some(Action::Merges),
        Some("waits") => Some(Action::Waits),
        Some("blocks") => Some(Action::Blocks),
        _ => {
            problems.push(problem(
                node.line,
                "`gitoodo` is `merges`, `waits` or `blocks`",
            ));
            None
        }
    }
}

fn strings(node: &Node, name: &str, problems: &mut Vec<Problem>) -> Vec<(String, usize)> {
    match &node.value {
        Value::Scalar { text, .. } => vec![(text.trim().to_owned(), node.line)],
        Value::List(items) => items
            .iter()
            .filter_map(|item| match &item.value {
                Value::Scalar { text, .. } => Some((text.trim().to_owned(), item.line)),
                _ => {
                    problems.push(problem(
                        item.line,
                        format!("an entry of `{name}` is one text"),
                    ));
                    None
                }
            })
            .collect(),
        _ => {
            problems.push(problem(
                node.line,
                format!("`{name}` is a list like [\"a\", \"b\"]"),
            ));
            Vec::new()
        }
    }
}

fn paths_of(node: &Node, name: &str, problems: &mut Vec<Problem>) -> Vec<String> {
    let list = strings(node, name, problems);
    if list.len() > MAX_PATHS {
        problems.push(problem(
            node.line,
            format!("at most {MAX_PATHS} entries in `{name}`"),
        ));
    }
    let mut out = Vec::new();
    for (path, line) in list.into_iter().take(MAX_PATHS) {
        if path.trim_start_matches('!').trim().is_empty() {
            problems.push(problem(line, format!("an empty path in `{name}`")));
        } else if path.contains('\\') && !path.contains("\\*") && !path.contains("\\?") {
            problems.push(problem(line, format!("`{path}`: paths use `/`, not `\\`")));
        } else {
            out.push(path);
        }
    }
    out
}

fn people_of(node: &Node, problems: &mut Vec<Problem>) -> Vec<String> {
    let mut out = Vec::new();
    for (entry, line) in strings(node, "from", problems) {
        let login = entry.trim_start_matches('@').trim().to_owned();
        let ok = !login.is_empty()
            && login
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
            && !login.starts_with('/')
            && !login.ends_with('/');
        if ok {
            out.push(login);
        } else {
            problems.push(problem(
                line,
                format!("`{entry}` is no login or team (`@alice`, `@acme/finance`)"),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = "mode: enforce\ndefault:\n  seats: 1\nrules:\n  - purpose: Docs\n    paths: [\"manual/**\", \"*.md\", \"!manual/security.md\"]\n    seats: 0\n    override:\n      - if: review != pass\n        seats: 1\n  - purpose: Billing\n    paths: src/billing/\n    seats: 2\n    from: [\"@alice\", \"@acme/finance\"]\n    exclude_authors: true\n    gitoodo: waits\n";

    #[test]
    fn reads_the_example() {
        let policy = parse(EXAMPLE).unwrap();
        assert_eq!(policy.mode, Mode::Enforce);
        assert_eq!(policy.default.as_ref().unwrap().seats, 1);
        assert_eq!(policy.rules.len(), 2);
        let docs = &policy.rules[0];
        assert_eq!(docs.outcome.seats, 0);
        assert_eq!(docs.overrides[0].seats, Some(1));
        assert_eq!(docs.overrides[0].line, 9);
        let billing = &policy.rules[1];
        assert_eq!(billing.outcome.from, vec!["alice", "acme/finance"]);
        assert!(billing.outcome.exclude_authors);
        assert_eq!(billing.outcome.gitoodo, Action::Waits);
        assert_eq!(billing.line, 11);
    }

    #[test]
    fn a_new_file_observes() {
        let policy = parse("rules:\n  - purpose: a\n    paths: [x]\n").unwrap();
        assert_eq!(policy.mode, Mode::Observe);
        assert_eq!(policy.rules[0].outcome.seats, 1);
        assert_eq!(policy.rules[0].outcome.gitoodo, Action::Merges);
        assert_eq!(parse("").unwrap().rules.len(), 0);
    }

    #[test]
    fn path_matching() {
        let rule = &parse(EXAMPLE).unwrap().rules[0];
        assert!(rule.covers("manual/guide/intro.md"));
        assert!(rule.covers("README.md"));
        assert!(rule.covers("src/deep/notes.md"));
        assert!(!rule.covers("manual/security.md"));
        assert!(!rule.covers("src/main.rs"));
        let billing = &parse(EXAMPLE).unwrap().rules[1];
        assert!(billing.covers("src/billing/a/b.rs"));
        assert!(!billing.covers("src/billingx.rs"));
        assert!(path_matches("/Cargo.toml", "Cargo.toml"));
        assert!(!path_matches("/Cargo.toml", "crates/x/Cargo.toml"));
        assert!(path_matches("Cargo.toml", "crates/x/Cargo.toml"));
        assert!(path_matches(".github", ".github/workflows/ci.yml"));
        assert!(path_matches("src/*.rs", "src/a.rs"));
        assert!(!path_matches("src/*.rs", "src/a/b.rs"));
        assert!(path_matches("src/**/*.rs", "src/a/b.rs"));
        assert!(path_matches("*.{yml,yaml}", "ci/x.yaml"));
    }

    #[test]
    fn every_mistake_has_its_line() {
        let text = "mode: strict\nrules:\n  - purpose: a\n    paths: [x]\n    seats: many\n    color: red\n  - paths: [y]\n  - purpose: c\n    paths: [\"!z\"]\n  - purpose: d\n    paths: [d]\n    override:\n      - if: review is good\n        seats: 0\n      - if: lines > 3\n    gitoodo: maybe\nextra: 1\n";
        let broken = parse(text).unwrap_err();
        let lines: Vec<usize> = broken.problems.iter().map(|p| p.line).collect();
        assert_eq!(lines, vec![1, 5, 6, 7, 8, 13, 15, 16, 17], "{broken:#?}");
        assert!(
            broken.problems[0]
                .message
                .contains("`observe` or `enforce`")
        );
        assert!(broken.problems[1].message.contains("whole number"));
        assert!(broken.problems[2].message.contains("unknown key `color`"));
        assert!(broken.problems[3].message.contains("no `purpose`"));
        assert!(broken.problems[4].message.contains("names no path"));
        assert!(broken.problems[5].message.contains("`if`"));
        assert!(broken.problems[6].message.contains("changes nothing"));
        assert_eq!(broken.mode, None);
        assert_eq!(
            broken.problems[0].to_string(),
            "line 1: `mode` is `observe` or `enforce`"
        );
    }

    #[test]
    fn a_broken_file_keeps_its_mode_where_readable() {
        let broken = parse("mode: enforce\nrules:\n\t- x\n").unwrap_err();
        assert_eq!(broken.mode, Some(Mode::Enforce));
        assert_eq!(broken.problems[0].line, 3);
        let broken = parse("mode: observe\nrules: 5\n").unwrap_err();
        assert_eq!(broken.mode, Some(Mode::Observe));
    }

    #[test]
    fn people_are_logins_or_teams() {
        let broken =
            parse("rules:\n  - purpose: a\n    paths: [x]\n    from: [\"@ok\", \"not ok\"]\n")
                .unwrap_err();
        assert_eq!(broken.problems[0].line, 4);
        assert!(broken.problems[0].message.contains("no login or team"));
    }
}
