//! Version logic per repository and the version suggestion (release management rules 7 and 8,
//! #1142).
//!
//! Every repository has a [`VersionConfig`] in the app's configuration (never in the repository):
//! a [`Scheme`] (SemVer, calendar, build number, a free pattern or the repository's own script),
//! [`Raise`] rules that say which labels or native issue types raise which [`Part`], and the
//! [`Preset`]s for common label conventions. Without any configuration a repository uses SemVer
//! with every preset.
//!
//! The suggestion ([`plan`], [`suggest`]) applies the highest raise among the release's issues to
//! the last released version:
//!
//! - **The release's issues** are the issues of the next release milestone
//!   ([`super::release::next_release_milestone`]) plus the release scope (`release:next` and
//!   its dependencies), open or closed. Urgent issues are in through the assignment rule that
//!   wrote their release ([`super::assignment`]).
//! - **Raise of an issue**: each of its labels and its native issue type is looked up, first in
//!   the repository's own rules, then in the presets (an own rule for a name replaces the preset
//!   for that name); the issue raises the highest part found. An issue no rule matches raises
//!   [`VersionConfig::default_part`] (patch unless set otherwise), so a release always moves on.
//! - **Last released version**: the highest version that fits the scheme among the *closed*
//!   release milestones and the repository's tags. Neither source wins by kind: the higher version
//!   wins, so a tag made without a milestone counts as much as a milestone closed without a tag.
//!   On a tie the milestone's spelling is kept (its prefix, e.g. `v`). Pre-releases
//!   (`1.3.0-rc.1`) are never a last released version; build metadata (`+…`) is ignored. A forge
//!   whose tags cannot be read is used with its milestones only ([`Suggestion::tags_read`]).
//!   Tags are read without the repository's tag prefix ([`VersionConfig::tag_prefix`], #2086), so
//!   `v1.5.2` and `1.5.2` are both version 1.5.2; [`suggest_tag_prefix`] offers the prefix most
//!   tags have.
//! - **Before 1.0** (SemVer and patterns with major/minor): a major raise raises the minor part
//!   (`0.4.2` → `0.5.0`); minor and patch stay as they are. 1.0.0 is never suggested by itself:
//!   the user sets it by changing the suggestion.
//! - **No previous version**: SemVer `0.1.0` (plain numbers; a prefix only comes from an earlier
//!   release); a pattern with major and minor `0.1.0` in its
//!   form, one with only a major or a build number `1`; calendar today's period with counter 0.
//! - **Calendar** ignores the raise: the period of today (UTC) with counter 0, or the next
//!   counter while the last version is in the same period. A pattern without a counter (`N`)
//!   cannot release twice in one period: that is an error, not a guess.
//! - **Own script**: runs only in the user's local checkout (a plain clone, never a worktree),
//!   through [`crate::automations::command`] with the allow-listed environment and no token,
//!   [`SCRIPT_TIMEOUT`] and [`SCRIPT_OUTPUT_BYTES`]. Inputs: `GITOODO_LAST_VERSION`,
//!   `GITOODO_RELEASE_ISSUES` (path of a JSON file with the release's issues),
//!   `GITOODO_VERSION_RAISE` (`major`, `minor` or `patch`) and `GITOODO_REPO`. Its stdout must be
//!   exactly one line that is a version ([`crate::forge::release::release_version`]); anything
//!   else is a [`VersionFailure::Script`] with stdout and stderr, never a version.

use super::config::Profile;
use super::release;
use crate::answer::{AnswerError, find_repo};
use crate::automations::command::{self, Ended, Limits};
use crate::forge::ForgeAdapter;
use crate::forge::maintenance::{ManagedIssue, Milestone};
use crate::forge::release::{is_release_title, release_version};
use crate::model::IssueKind;
use crate::sync::SnapshotError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;
use time::Date;

/// How long the repository's script may run.
pub const SCRIPT_TIMEOUT: Duration = Duration::from_secs(60);
/// Bytes of stdout and of stderr each the script may write.
pub const SCRIPT_OUTPUT_BYTES: usize = 64 * 1024;
/// Longest version the script may print.
pub const MAX_VERSION_CHARS: usize = 100;
/// Longest pattern or script command in the config.
pub const MAX_CONFIG_CHARS: usize = 1000;
/// Own raise rules per repository.
pub const MAX_RAISES: usize = 200;
/// Characters of script output kept in a [`VersionFailure::Script`] or a suggestion's log.
pub const MAX_LOG_CHARS: usize = 2000;

// ---------------------------------------------------------------------------------------------
// Config
// ---------------------------------------------------------------------------------------------

/// The part of a version an issue raises, lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Patch,
    Minor,
    Major,
}

impl Part {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Patch => "patch",
            Self::Minor => "minor",
            Self::Major => "major",
        }
    }
}

/// What a raise rule looks at: a label or the forge's native issue type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Label,
    /// GitHub's organisation issue types, GitLab's `issue`/`incident`/`task`; Forgejo/Gitea has
    /// none, so only labels apply there.
    Type,
}

/// One rule: an issue with this label (or native type) raises `part`. Names compare without
/// regard to case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Raise {
    pub source: Source,
    pub name: String,
    pub part: Part,
}

/// Ready-made rules for common conventions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// Plain labels: `breaking`, `breaking-change` → major; `feature`, `enhancement` → minor;
    /// `bug`, `fix`, `bugfix` → patch.
    Plain,
    /// The same words behind a prefix: `type:`, `type::` (scoped labels), `type/`, `typ:`,
    /// `kind/`, `kind:` (`type:feature`, `kind/bug`).
    Prefixed,
    /// Native issue types: `Feature`, `Enhancement` → minor; `Bug`, `Incident` → patch;
    /// `Breaking`, `Breaking change` → major.
    IssueTypes,
}

impl Preset {
    pub const ALL: [Self; 3] = [Self::Plain, Self::Prefixed, Self::IssueTypes];

    /// The rules of this preset, for matching and for the settings to show.
    #[must_use]
    pub fn rules(self) -> Vec<Raise> {
        let label = |name: &str, part| Raise {
            source: Source::Label,
            name: name.to_owned(),
            part,
        };
        match self {
            Self::Plain => PLAIN_WORDS
                .iter()
                .map(|(name, part)| label(name, *part))
                .collect(),
            Self::Prefixed => LABEL_PREFIXES
                .iter()
                .flat_map(|prefix| {
                    PLAIN_WORDS
                        .iter()
                        .map(move |(name, part)| label(&format!("{prefix}{name}"), *part))
                })
                .collect(),
            Self::IssueTypes => TYPE_NAMES
                .iter()
                .map(|(name, part)| Raise {
                    source: Source::Type,
                    name: (*name).to_owned(),
                    part: *part,
                })
                .collect(),
        }
    }
}

const PLAIN_WORDS: [(&str, Part); 8] = [
    ("breaking", Part::Major),
    ("breaking-change", Part::Major),
    ("feature", Part::Minor),
    ("enhancement", Part::Minor),
    ("bug", Part::Patch),
    ("fix", Part::Patch),
    ("bugfix", Part::Patch),
    ("security", Part::Patch),
];

const LABEL_PREFIXES: [&str; 6] = ["type:", "type::", "type/", "typ:", "kind/", "kind:"];

const TYPE_NAMES: [(&str, Part); 6] = [
    ("Breaking", Part::Major),
    ("Breaking change", Part::Major),
    ("Feature", Part::Minor),
    ("Enhancement", Part::Minor),
    ("Bug", Part::Patch),
    ("Incident", Part::Patch),
];

/// How versions of a repository are written and counted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Scheme {
    /// `major.minor.patch`; a prefix of the last release (`v`, `Release `) is kept.
    #[default]
    Semver,
    /// A calendar version: `YYYY` (year), `YY` (two-digit year), `MM`/`M` (month, padded or
    /// not), `DD`/`D` (day), `N` (counter within the period, from 0), other characters as they
    /// are, e.g. `YYYY.MM`, `YYYY.MM.N`, `vYY.M.N`.
    Calendar { pattern: String },
    /// A build number counted up by one; a prefix of the last release (`build `) is kept.
    Build,
    /// A free pattern with `{major}`, `{minor}`, `{patch}` or `{n}` (build number) and fixed
    /// text around them, e.g. `v{major}.{minor}.{patch}`, `release-{major}.{minor}`, `build-{n}`.
    Pattern { pattern: String },
    /// The repository's own script prints the next version (see the module docs).
    Script { command: String },
}

impl Scheme {
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Semver => "semver",
            Self::Calendar { .. } => "calendar",
            Self::Build => "build",
            Self::Pattern { .. } => "pattern",
            Self::Script { .. } => "script",
        }
    }
}

/// The version logic of one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionConfig {
    #[serde(default)]
    pub scheme: Scheme,
    /// Own rules; for a name they have, the presets do not apply.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raises: Vec<Raise>,
    /// Presets in use; absent means all of them.
    #[serde(default = "all_presets")]
    pub presets: Vec<Preset>,
    /// What an issue raises that no rule matches.
    #[serde(default = "patch")]
    pub default_part: Part,
    /// What goes before the version in a release's tag (`v` makes `v1.5.6` of `1.5.6`); empty
    /// (the default) names the tag like the version. See [`tag_name`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tag_prefix: String,
}

fn all_presets() -> Vec<Preset> {
    Preset::ALL.to_vec()
}

const fn patch() -> Part {
    Part::Patch
}

impl Default for VersionConfig {
    fn default() -> Self {
        Self {
            scheme: Scheme::Semver,
            raises: Vec::new(),
            presets: all_presets(),
            default_part: Part::Patch,
            tag_prefix: String::new(),
        }
    }
}

/// Why a version config was refused. `field` names the place (`scheme.pattern`,
/// `raises[2].name`, `scheme.command`, `presets`); `code` is stable for the app's texts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionProblem {
    pub field: String,
    pub code: String,
    pub message: String,
}

fn problem(field: impl Into<String>, code: &str, message: impl Into<String>) -> VersionProblem {
    VersionProblem {
        field: field.into(),
        code: code.to_owned(),
        message: message.into(),
    }
}

/// Every problem of `config`; empty when it can be stored.
#[must_use]
pub fn validate(config: &VersionConfig) -> Vec<VersionProblem> {
    let mut problems = Vec::new();
    match &config.scheme {
        Scheme::Semver | Scheme::Build => {}
        Scheme::Calendar { pattern } => {
            if let Err(p) = Template::calendar(pattern) {
                problems.push(problem("scheme.pattern", p.0, p.1));
            }
        }
        Scheme::Pattern { pattern } => {
            if let Err(p) = Template::free(pattern) {
                problems.push(problem("scheme.pattern", p.0, p.1));
            }
        }
        Scheme::Script { command } => {
            if command.trim().is_empty() {
                problems.push(problem("scheme.command", "empty", "the command is empty"));
            } else if command.chars().count() > MAX_CONFIG_CHARS {
                problems.push(problem(
                    "scheme.command",
                    "too_long",
                    format!("the command is longer than {MAX_CONFIG_CHARS} characters"),
                ));
            }
        }
    }
    if config.raises.len() > MAX_RAISES {
        problems.push(problem(
            "raises",
            "too_many",
            format!("at most {MAX_RAISES} rules"),
        ));
    }
    let mut seen = BTreeSet::new();
    for (index, raise) in config.raises.iter().enumerate() {
        let name = raise.name.trim();
        let field = format!("raises[{index}].name");
        if name.is_empty() {
            problems.push(problem(field, "empty", "the name is empty"));
        } else if name.chars().count() > 100 || name.contains(['\n', '\r']) {
            problems.push(problem(field, "invalid", "the name is not a label or type"));
        } else if !seen.insert((raise.source, name.to_lowercase())) {
            problems.push(problem(
                field,
                "duplicate",
                format!("{name} has a rule already"),
            ));
        }
    }
    let presets: BTreeSet<_> = config.presets.iter().collect();
    if presets.len() != config.presets.len() {
        problems.push(problem("presets", "duplicate", "a preset is listed twice"));
    }
    if let Some((code, message)) = tag_prefix_problem(&config.tag_prefix) {
        problems.push(problem("tag_prefix", code, message));
    }
    problems
}

// ---------------------------------------------------------------------------------------------
// Tag prefix
// ---------------------------------------------------------------------------------------------

/// Longest tag prefix.
pub const MAX_TAG_PREFIX_CHARS: usize = 40;

/// Why `prefix` cannot go before a version in a tag name, as `(code, message)`.
fn tag_prefix_problem(prefix: &str) -> Option<(&'static str, String)> {
    if prefix.is_empty() {
        return None;
    }
    if prefix.chars().count() > MAX_TAG_PREFIX_CHARS {
        return Some((
            "too_long",
            format!("the tag prefix is longer than {MAX_TAG_PREFIX_CHARS} characters"),
        ));
    }
    if prefix.ends_with(|c: char| c.is_ascii_digit()) {
        return Some((
            "invalid",
            "the tag prefix cannot end with a digit".to_owned(),
        ));
    }
    crate::forge::release::tag_name_problem(&format!("{prefix}1.0.0")).map(|reason| {
        (
            "invalid",
            format!("the tag prefix cannot start a tag name: {reason}"),
        )
    })
}

/// `version` without the tag `prefix` when it starts with it (`v1.5.6` → `1.5.6` for `v`), so
/// a version typed or suggested with the prefix is not prefixed twice.
#[must_use]
pub fn without_tag_prefix<'a>(prefix: &str, version: &'a str) -> &'a str {
    if prefix.is_empty() {
        return version;
    }
    version
        .strip_prefix(prefix)
        .filter(|rest| release_version(rest) == Some(*rest))
        .unwrap_or(version)
}

/// The name of a release's tag: the `prefix` before the `version` (without the prefix it may
/// already have). An empty prefix names the tag like the version.
#[must_use]
pub fn tag_name(prefix: &str, version: &str) -> String {
    format!("{prefix}{}", without_tag_prefix(prefix, version))
}

/// The prefix most of the repository's version tags have (`v` for `v1.4.0`, `v1.5.0`, `1.3.0`),
/// to suggest in the settings; `None` when fewer than two tags have it, or when most version
/// tags have none. Never taken over by itself.
#[must_use]
pub fn suggest_tag_prefix<'a>(tags: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut versions = 0usize;
    for tag in tags {
        let tag = tag.trim();
        let Some(start) = tag.find(|c: char| c.is_ascii_digit()) else {
            continue;
        };
        let (prefix, rest) = tag.split_at(start);
        if release_version(rest) != Some(rest) {
            continue;
        }
        versions += 1;
        if !prefix.is_empty() {
            *counts.entry(prefix).or_default() += 1;
        }
    }
    let (prefix, count) = counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))?;
    (count >= 2 && count * 2 > versions && tag_prefix_problem(prefix).is_none())
        .then(|| prefix.to_owned())
}

// ---------------------------------------------------------------------------------------------
// Patterns
// ---------------------------------------------------------------------------------------------

/// A field of a pattern, in the order versions are compared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Field {
    Major,
    Minor,
    Patch,
    Build,
    Year,
    Month,
    Day,
    Counter,
}

/// How a field is written: `width` digits padded with zeros, or any number of digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Width {
    Exact(usize),
    Free,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Text(String),
    Field { field: Field, width: Width },
}

/// A compiled calendar or free pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Template {
    tokens: Vec<Token>,
}

type PatternProblem = (&'static str, String);

impl Template {
    fn calendar(pattern: &str) -> Result<Self, PatternProblem> {
        const NAMES: [(&str, Field, Width); 7] = [
            ("YYYY", Field::Year, Width::Exact(4)),
            ("YY", Field::Year, Width::Exact(2)),
            ("MM", Field::Month, Width::Exact(2)),
            ("DD", Field::Day, Width::Exact(2)),
            ("M", Field::Month, Width::Free),
            ("D", Field::Day, Width::Free),
            ("N", Field::Counter, Width::Free),
        ];
        let mut tokens = Vec::new();
        let mut rest = pattern.trim();
        'outer: while !rest.is_empty() {
            for (name, field, width) in NAMES {
                if let Some(after) = rest.strip_prefix(name) {
                    tokens.push(Token::Field { field, width });
                    rest = after;
                    continue 'outer;
                }
            }
            let c = rest.chars().next().unwrap_or_default();
            push_text(&mut tokens, c);
            rest = &rest[c.len_utf8()..];
        }
        let template = Self { tokens };
        template.check(true)?;
        Ok(template)
    }

    fn free(pattern: &str) -> Result<Self, PatternProblem> {
        let mut tokens = Vec::new();
        let mut rest = pattern.trim();
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix('{') {
                let Some(end) = after.find('}') else {
                    return Err(("unknown_field", "a `{` without its `}`".to_owned()));
                };
                let field = match &after[..end] {
                    "major" => Field::Major,
                    "minor" => Field::Minor,
                    "patch" => Field::Patch,
                    "n" => Field::Build,
                    other => {
                        return Err((
                            "unknown_field",
                            format!(
                                "{{{other}}} is not a field: use {{major}}, {{minor}}, {{patch}} or {{n}}"
                            ),
                        ));
                    }
                };
                tokens.push(Token::Field {
                    field,
                    width: Width::Free,
                });
                rest = &after[end + 1..];
                continue;
            }
            let c = rest.chars().next().unwrap_or_default();
            if c == '}' {
                return Err(("unknown_field", "a `}` without its `{`".to_owned()));
            }
            push_text(&mut tokens, c);
            rest = &rest[c.len_utf8()..];
        }
        let template = Self { tokens };
        template.check(false)?;
        Ok(template)
    }

    fn fields(&self) -> Vec<Field> {
        self.tokens
            .iter()
            .filter_map(|t| match t {
                Token::Field { field, .. } => Some(*field),
                Token::Text(_) => None,
            })
            .collect()
    }

    fn has(&self, field: Field) -> bool {
        self.fields().contains(&field)
    }

    fn check(&self, calendar: bool) -> Result<(), PatternProblem> {
        let fields = self.fields();
        let unique: BTreeSet<_> = fields.iter().collect();
        if unique.len() != fields.len() {
            return Err(("duplicate_field", "a field appears twice".to_owned()));
        }
        // Two fields need text between them, else `20261` cannot be read back.
        let mut previous_field = false;
        for token in &self.tokens {
            let is_field = matches!(token, Token::Field { .. });
            if is_field && previous_field {
                return Err((
                    "fields_together",
                    "two fields need a separator between them, e.g. a dot".to_owned(),
                ));
            }
            if let Token::Text(text) = token
                && text.chars().any(|c| c.is_ascii_digit())
            {
                return Err((
                    "digits_in_text",
                    "the fixed text must not contain digits".to_owned(),
                ));
            }
            previous_field = is_field;
        }
        if calendar {
            if !self.has(Field::Year) {
                return Err(("no_year", "a calendar pattern needs YYYY or YY".to_owned()));
            }
            if self.has(Field::Day) && !self.has(Field::Month) {
                return Err(("no_month", "a day needs a month (MM or M)".to_owned()));
            }
            if self.has(Field::Counter) && fields.last() != Some(&Field::Counter) {
                return Err(("counter_last", "the counter N must come last".to_owned()));
            }
        } else {
            let numbered = fields
                .iter()
                .any(|f| matches!(f, Field::Major | Field::Minor | Field::Patch));
            if self.has(Field::Build) && numbered {
                return Err((
                    "mixed_fields",
                    "use either {n} or {major}/{minor}/{patch}".to_owned(),
                ));
            }
            if fields.is_empty() {
                return Err((
                    "no_field",
                    "the pattern needs {major} or {n}, e.g. v{major}.{minor}.{patch}".to_owned(),
                ));
            }
            if numbered {
                let order: Vec<Field> = fields.clone();
                let allowed: [&[Field]; 3] = [
                    &[Field::Major],
                    &[Field::Major, Field::Minor],
                    &[Field::Major, Field::Minor, Field::Patch],
                ];
                if !allowed.contains(&order.as_slice()) {
                    return Err((
                        "field_order",
                        "the fields must be {major}, then {minor}, then {patch}".to_owned(),
                    ));
                }
            }
        }
        // The version must be a release title, else its milestone would not count as a release.
        let sample = self.render(&|field| match field {
            Field::Year => 2026,
            Field::Month => 11,
            Field::Day => 19,
            Field::Minor => 1,
            _ => 0,
        });
        if sample.chars().count() > MAX_VERSION_CHARS || !is_release_title(&sample) {
            return Err((
                "not_a_version",
                format!(
                    "{sample} is not read as a version; keep the fixed text to a prefix such as \
                     v or release- and dots between the fields"
                ),
            ));
        }
        Ok(())
    }

    fn render(&self, value: &dyn Fn(Field) -> u64) -> String {
        let mut out = String::new();
        for token in &self.tokens {
            match token {
                Token::Text(text) => out.push_str(text),
                Token::Field { field, width } => {
                    let mut number = value(*field);
                    if *field == Field::Year && *width == Width::Exact(2) {
                        number %= 100;
                    }
                    match width {
                        Width::Exact(n) => out.push_str(&format!("{number:0n$}")),
                        Width::Free => out.push_str(&number.to_string()),
                    }
                }
            }
        }
        out
    }

    /// The field values of `title` when it is written in this pattern (text compared without
    /// regard to case).
    fn read(&self, title: &str) -> Option<BTreeMap<Field, u64>> {
        let mut rest = title.trim();
        let mut values = BTreeMap::new();
        for token in &self.tokens {
            match token {
                Token::Text(text) => {
                    let head = rest.get(..text.len())?;
                    if !head.eq_ignore_ascii_case(text) {
                        return None;
                    }
                    rest = &rest[text.len()..];
                }
                Token::Field { field, width } => {
                    let digits = rest.chars().take_while(char::is_ascii_digit).count();
                    let take = match width {
                        Width::Exact(n) if digits >= *n => *n,
                        Width::Exact(_) => return None,
                        Width::Free if (1..=9).contains(&digits) => digits,
                        Width::Free => return None,
                    };
                    let mut number: u64 = rest[..take].parse().ok()?;
                    if *field == Field::Year && *width == Width::Exact(2) {
                        number += 2000;
                    }
                    values.insert(*field, number);
                    rest = &rest[take..];
                }
            }
        }
        rest.is_empty().then_some(values)
    }
}

fn push_text(tokens: &mut Vec<Token>, c: char) {
    if let Some(Token::Text(text)) = tokens.last_mut() {
        text.push(c);
    } else {
        tokens.push(Token::Text(c.to_string()));
    }
}

// ---------------------------------------------------------------------------------------------
// Reading versions
// ---------------------------------------------------------------------------------------------

/// Whether `title` is written the way the repository's `scheme` writes versions (#1499): the
/// release dialog warns before a rename leaves it. Pre-releases (`1.3.0-rc.1`) fit their base.
#[must_use]
pub fn fits_scheme(scheme: &Scheme, title: &str) -> bool {
    let base = title.trim().split(['-', '+']).next().unwrap_or_default();
    read_version(scheme, title).is_some() || read_version(scheme, base).is_some()
}

/// A released version read under a scheme: its comparison key and how to write the next one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Read {
    key: Vec<u64>,
    /// Text before the number for the lenient schemes (`v`, `Release `), kept for the next one.
    prefix: String,
    values: BTreeMap<Field, u64>,
}

/// The numbers of a release title and its prefix, without a pre-release (`None` then); build
/// metadata after `+` is dropped.
fn lenient(title: &str) -> Option<(Vec<u64>, String)> {
    let trimmed = title.trim();
    let rest = release_version(trimmed)?;
    let prefix = trimmed[..trimmed.len() - rest.len()].to_owned();
    let core = rest.split('+').next().unwrap_or_default();
    if core.contains('-') {
        return None;
    }
    let numbers = core
        .split('.')
        .map(str::parse)
        .collect::<Result<Vec<u64>, _>>()
        .ok()?;
    Some((numbers, prefix))
}

fn read_version(scheme: &Scheme, title: &str) -> Option<Read> {
    match scheme {
        Scheme::Semver => {
            let (mut numbers, prefix) = lenient(title)?;
            // A fourth number (`1.5.5.1`) is a fix of that release: it orders the releases, and
            // the next release counts up from its first three numbers.
            if numbers.len() > 4 {
                return None;
            }
            numbers.resize(4, 0);
            let values = BTreeMap::from([
                (Field::Major, numbers[0]),
                (Field::Minor, numbers[1]),
                (Field::Patch, numbers[2]),
            ]);
            Some(Read {
                key: numbers,
                prefix,
                values,
            })
        }
        Scheme::Build => {
            let (numbers, prefix) = lenient(title)?;
            let [n] = numbers.as_slice() else {
                return None;
            };
            Some(Read {
                key: vec![*n],
                prefix,
                values: BTreeMap::from([(Field::Build, *n)]),
            })
        }
        Scheme::Script { .. } => {
            let (mut numbers, prefix) = lenient(title)?;
            numbers.resize(4, 0);
            Some(Read {
                key: numbers,
                prefix,
                values: BTreeMap::new(),
            })
        }
        Scheme::Calendar { pattern } => {
            let template = Template::calendar(pattern).ok()?;
            read_template(&template, title)
        }
        Scheme::Pattern { pattern } => {
            let template = Template::free(pattern).ok()?;
            read_template(&template, title)
        }
    }
}

fn read_template(template: &Template, title: &str) -> Option<Read> {
    let values = template.read(title)?;
    if let Some(month) = values.get(&Field::Month)
        && !(1..=12).contains(month)
    {
        return None;
    }
    if let Some(day) = values.get(&Field::Day)
        && !(1..=31).contains(day)
    {
        return None;
    }
    Some(Read {
        key: values.values().copied().collect(),
        prefix: String::new(),
        values,
    })
}

/// Where the last released version was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Milestone,
    Tag,
    /// A closed milestone and a tag with the same version.
    Both,
}

/// The last released version: as written (a milestone title or tag name) and where it was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastVersion {
    pub version: String,
    pub origin: Origin,
}

/// The highest version under `scheme` among the closed release milestones and the tags (see
/// the module docs); with it, how it was read. A tag is read without the repository's tag
/// prefix ([`VersionConfig::tag_prefix`]), so `v1.5.2` and `1.5.2` are both version `1.5.2`.
fn last_released(
    config: &VersionConfig,
    milestones: &[Milestone],
    tags: &[String],
) -> Option<(LastVersion, Read)> {
    let scheme = &config.scheme;
    let closed = milestones
        .iter()
        .filter(|m| !m.open && is_release_title(&m.title))
        .map(|m| (m.title.as_str(), Origin::Milestone));
    let tagged = tags.iter().map(|t| {
        (
            without_tag_prefix(&config.tag_prefix, t.trim()),
            Origin::Tag,
        )
    });
    let mut best: Option<(LastVersion, Read)> = None;
    for (title, origin) in closed.chain(tagged) {
        let Some(read) = read_version(scheme, title) else {
            continue;
        };
        match &mut best {
            Some((last, top)) if top.key == read.key => {
                if last.origin != origin {
                    last.origin = Origin::Both;
                }
            }
            Some((_, top)) if top.key > read.key => {}
            _ => {
                best = Some((
                    LastVersion {
                        version: title.trim().to_owned(),
                        origin,
                    },
                    read,
                ));
            }
        }
    }
    best
}

// ---------------------------------------------------------------------------------------------
// Raise
// ---------------------------------------------------------------------------------------------

/// One issue of the release as the version logic sees it (and the script gets it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseIssue {
    pub number: u64,
    pub title: String,
    pub labels: Vec<String>,
    /// The forge's native issue type, if any.
    #[serde(rename = "type")]
    pub issue_type: Option<String>,
    pub open: bool,
    /// What this issue raises under the repository's rules.
    pub raise: Part,
    /// Whether a rule matched (`false`: the default part).
    pub matched: bool,
}

/// What `labels` and `issue_type` raise under `config`; `None` when no rule matches.
#[must_use]
pub fn issue_raise(
    config: &VersionConfig,
    labels: &[String],
    issue_type: Option<&str>,
) -> Option<Part> {
    let own = |source: Source, name: &str| {
        config
            .raises
            .iter()
            .find(|r| r.source == source && r.name.trim().eq_ignore_ascii_case(name.trim()))
            .map(|r| r.part)
    };
    let preset = |source: Source, name: &str| {
        config
            .presets
            .iter()
            .flat_map(|p| p.rules())
            .filter(|r| r.source == source && r.name.eq_ignore_ascii_case(name.trim()))
            .map(|r| r.part)
            .max()
    };
    let lookup = |source: Source, name: &str| own(source, name).or_else(|| preset(source, name));
    labels
        .iter()
        .filter_map(|l| lookup(Source::Label, l))
        .chain(issue_type.and_then(|t| lookup(Source::Type, t)))
        .max()
}

/// The release's issues with their raises.
#[must_use]
pub fn release_issues(config: &VersionConfig, issues: &[&ManagedIssue]) -> Vec<ReleaseIssue> {
    issues
        .iter()
        .map(|i| {
            let found = issue_raise(config, &i.issue.labels, i.issue_type.as_deref());
            ReleaseIssue {
                number: i.issue.number,
                title: i.issue.title.clone(),
                labels: i.issue.labels.clone(),
                issue_type: i.issue_type.clone(),
                open: i.issue.open,
                raise: found.unwrap_or(config.default_part),
                matched: found.is_some(),
            }
        })
        .collect()
}

/// The highest raise among `issues` and the issues whose rule asks for it (by number). Issues no
/// rule matches count with the default part but are not named; an empty release raises the
/// default part.
#[must_use]
pub fn highest_raise(config: &VersionConfig, issues: &[ReleaseIssue]) -> (Part, Vec<u64>) {
    let Some(top) = issues.iter().map(|i| i.raise).max() else {
        return (config.default_part, Vec::new());
    };
    let mut because: Vec<u64> = issues
        .iter()
        .filter(|i| i.matched && i.raise == top)
        .map(|i| i.number)
        .collect();
    because.sort_unstable();
    (top, because)
}

/// The issues of the next release of a repository: the issues of the next release milestone and
/// the release scope, open or closed; pulls never. The next release is the one the release view
/// shows: an open milestone whose version is among `tags` (with the tag `prefix`) is published
/// already and never the next one (#3020, #2990). Without `tags` none is skipped.
#[must_use]
pub fn release_members<'a>(
    issues: &'a [ManagedIssue],
    milestones: &[Milestone],
    tags: Option<&[String]>,
    prefix: &str,
    repo: &crate::model::Repo,
    profile: &Profile,
) -> Vec<&'a ManagedIssue> {
    let published = tags.map_or_else(Default::default, |t| {
        super::published::tagged_releases(t, prefix, milestones)
    });
    let upcoming = super::published::upcoming(milestones, &published);
    let next = release::next_release(&upcoming);
    let scope = release::scope(&release::inputs_of(issues, repo, profile), next);
    issues
        .iter()
        .filter(|i| i.issue.kind == IssueKind::Issue)
        .filter(|i| scope.contains_key(&i.issue.number))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The suggestion
// ---------------------------------------------------------------------------------------------

/// Why the suggested version is what it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Basis {
    /// No version was released yet: the first version of the scheme.
    First,
    /// `applied` raised on the last version because of `issues` (empty: the default part).
    /// `below_one`: a major raise before 1.0 raised the minor part.
    Raised {
        part: Part,
        applied: Part,
        issues: Vec<u64>,
        below_one: bool,
    },
    /// The build number counted up.
    Counted,
    /// Calendar: today's period; `same_period` when the counter moved on.
    Calendar { same_period: bool },
    /// Printed by the repository's script.
    Script,
}

/// The suggested next version of a repository with its reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    /// As the milestone title and tag would be written, e.g. `v1.5.0`.
    pub version: String,
    /// `semver`, `calendar`, `build`, `pattern` or `script`.
    pub scheme: String,
    /// The highest raise among the release's issues (also what a script got).
    pub raise: Part,
    /// The issues that ask for [`Self::raise`].
    pub because: Vec<u64>,
    pub basis: Basis,
    /// The reason in plain words, e.g. `minor because of #12, #15`.
    pub summary: String,
    pub last: Option<LastVersion>,
    /// How many issues the release has.
    pub issues: usize,
    /// `false` when the forge's tags could not be read (milestones only).
    pub tags_read: bool,
    /// What the script wrote to stderr, cut to [`MAX_LOG_CHARS`] (only for the script scheme).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_log: Option<String>,
}

/// Why there is no suggestion; shown to the user as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VersionFailure {
    /// The stored config is invalid.
    #[error("the version settings are invalid")]
    Config { problems: Vec<VersionProblem> },
    /// The scheme cannot write a new version (e.g. a calendar pattern without a counter twice in
    /// one period).
    #[error("{message}")]
    Conflict { message: String },
    /// The script cannot run here: no usable local checkout, or a caller that never runs scripts.
    #[error("{message}")]
    ScriptNotRun { message: String },
    /// The script failed, timed out or printed something that is not one version line.
    #[error("{message}")]
    Script {
        message: String,
        stdout: String,
        stderr: String,
    },
}

/// A suggestion request that failed: the forge, or a [`VersionFailure`] to show.
#[derive(Debug, thiserror::Error)]
pub enum VersionError {
    #[error(transparent)]
    Forge(#[from] AnswerError),
    #[error(transparent)]
    Failed(#[from] VersionFailure),
}

/// The pure part of a suggestion: a finished one, or what the repository's script needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Planned {
    Ready(Suggestion),
    Script {
        command: String,
        last: Option<LastVersion>,
        raise: Part,
        because: Vec<u64>,
        issues: Vec<ReleaseIssue>,
        tags_read: bool,
    },
}

/// The suggestion from the release's `issues`, the repository's milestones and tags (`None`:
/// unreadable) on `today`, without running anything.
///
/// # Errors
/// [`VersionFailure::Config`] for an invalid config, [`VersionFailure::Conflict`] when the
/// scheme cannot write a new version.
pub fn plan(
    config: &VersionConfig,
    issues: Vec<ReleaseIssue>,
    milestones: &[Milestone],
    tags: Option<&[String]>,
    today: Date,
) -> Result<Planned, VersionFailure> {
    let problems = validate(config);
    if !problems.is_empty() {
        return Err(VersionFailure::Config { problems });
    }
    let (raise, because) = highest_raise(config, &issues);
    let last = last_released(config, milestones, tags.unwrap_or_default());
    let count = issues.len();
    let tags_read = tags.is_some();
    if let Scheme::Script { command } = &config.scheme {
        return Ok(Planned::Script {
            command: command.clone(),
            last: last.map(|(l, _)| l),
            raise,
            because,
            issues,
            tags_read,
        });
    }
    let (version, basis) = next_version(&config.scheme, last.as_ref(), raise, &because, today)?;
    let summary = summary(&basis);
    Ok(Planned::Ready(Suggestion {
        version,
        scheme: config.scheme.kind().to_owned(),
        raise,
        because,
        basis,
        summary,
        last: last.map(|(l, _)| l),
        issues: count,
        tags_read,
        script_log: None,
    }))
}

fn raised(read: &Read, fields: &[Field], part: Part) -> (BTreeMap<Field, u64>, Part, bool) {
    let get = |f| read.values.get(&f).copied().unwrap_or(0);
    let has = |f| fields.contains(&f);
    let below_one = get(Field::Major) == 0 && part == Part::Major && has(Field::Minor);
    let mut applied = if below_one { Part::Minor } else { part };
    // A part the pattern lacks raises the lowest one it has.
    if applied == Part::Patch && !has(Field::Patch) {
        applied = Part::Minor;
    }
    if applied == Part::Minor && !has(Field::Minor) {
        applied = Part::Major;
    }
    let (major, minor, patch) = (get(Field::Major), get(Field::Minor), get(Field::Patch));
    let (major, minor, patch) = match applied {
        Part::Major => (major + 1, 0, 0),
        Part::Minor => (major, minor + 1, 0),
        Part::Patch => (major, minor, patch + 1),
    };
    let values = BTreeMap::from([
        (Field::Major, major),
        (Field::Minor, minor),
        (Field::Patch, patch),
    ]);
    (values, applied, below_one)
}

fn next_version(
    scheme: &Scheme,
    last: Option<&(LastVersion, Read)>,
    part: Part,
    because: &[u64],
    today: Date,
) -> Result<(String, Basis), VersionFailure> {
    let value = |values: &BTreeMap<Field, u64>| {
        let values = values.clone();
        move |f: Field| values.get(&f).copied().unwrap_or(0)
    };
    let raise_basis = |applied, below_one| Basis::Raised {
        part,
        applied,
        issues: because.to_vec(),
        below_one,
    };
    match scheme {
        Scheme::Semver => {
            let Some((_, read)) = last else {
                return Ok(("0.1.0".to_owned(), Basis::First));
            };
            let fields = [Field::Major, Field::Minor, Field::Patch];
            let (values, applied, below_one) = raised(read, &fields, part);
            let version = format!(
                "{}{}.{}.{}",
                read.prefix,
                values[&Field::Major],
                values[&Field::Minor],
                values[&Field::Patch]
            );
            Ok((version, raise_basis(applied, below_one)))
        }
        Scheme::Build => match last {
            None => Ok(("1".to_owned(), Basis::First)),
            Some((_, read)) => Ok((
                format!("{}{}", read.prefix, read.key[0] + 1),
                Basis::Counted,
            )),
        },
        Scheme::Pattern { pattern } => {
            let template =
                Template::free(pattern).map_err(|(code, message)| VersionFailure::Config {
                    problems: vec![problem("scheme.pattern", code, message)],
                })?;
            let fields = template.fields();
            if fields == [Field::Build] {
                let n = last.map_or(1, |(_, read)| read.values[&Field::Build] + 1);
                let basis = if last.is_some() {
                    Basis::Counted
                } else {
                    Basis::First
                };
                return Ok((template.render(&|_| n), basis));
            }
            let Some((_, read)) = last else {
                let first = if template.has(Field::Minor) {
                    BTreeMap::from([(Field::Minor, 1)])
                } else {
                    BTreeMap::from([(Field::Major, 1)])
                };
                return Ok((template.render(&value(&first)), Basis::First));
            };
            let (values, applied, below_one) = raised(read, &fields, part);
            Ok((
                template.render(&value(&values)),
                raise_basis(applied, below_one),
            ))
        }
        Scheme::Calendar { pattern } => {
            let template =
                Template::calendar(pattern).map_err(|(code, message)| VersionFailure::Config {
                    problems: vec![problem("scheme.pattern", code, message)],
                })?;
            let mut values = BTreeMap::from([
                (Field::Year, u64::try_from(today.year()).unwrap_or(0)),
                (Field::Month, u64::from(u8::from(today.month()))),
                (Field::Day, u64::from(today.day())),
                (Field::Counter, 0),
            ]);
            values.retain(|f, _| template.has(*f));
            let Some((last, read)) = last else {
                return Ok((template.render(&value(&values)), Basis::First));
            };
            let period = |v: &BTreeMap<Field, u64>| -> Vec<u64> {
                v.iter()
                    .filter(|(f, _)| **f != Field::Counter)
                    .map(|(_, n)| *n)
                    .collect()
            };
            let (now, then) = (period(&values), period(&read.values));
            if now < then {
                return Err(VersionFailure::Conflict {
                    message: format!(
                        "the last version {} is later than today's period",
                        last.version
                    ),
                });
            }
            if now == then {
                if !template.has(Field::Counter) {
                    return Err(VersionFailure::Conflict {
                        message: format!(
                            "{} was already released in this period and the pattern has no \
                             counter (N); add one, e.g. YYYY.MM.N",
                            last.version
                        ),
                    });
                }
                let counter = read.values.get(&Field::Counter).copied().unwrap_or(0) + 1;
                values.insert(Field::Counter, counter);
                return Ok((
                    template.render(&value(&values)),
                    Basis::Calendar { same_period: true },
                ));
            }
            Ok((
                template.render(&value(&values)),
                Basis::Calendar { same_period: false },
            ))
        }
        Scheme::Script { .. } => Err(VersionFailure::ScriptNotRun {
            message: "the script scheme is run by suggest".to_owned(),
        }),
    }
}

/// `#12, #15` (the first ten, then how many more).
fn issue_list(numbers: &[u64]) -> String {
    let shown: Vec<String> = numbers.iter().take(10).map(|n| format!("#{n}")).collect();
    let mut text = shown.join(", ");
    if numbers.len() > 10 {
        text.push_str(&format!(" and {} more", numbers.len() - 10));
    }
    text
}

/// The reason in plain English for the CLI, the chat and logs; the app writes its own texts from
/// [`Basis`].
#[must_use]
pub fn summary(basis: &Basis) -> String {
    match basis {
        Basis::First => "first release".to_owned(),
        Basis::Raised {
            part,
            applied,
            issues,
            below_one,
        } => {
            if issues.is_empty() {
                return format!("{}, no issue asks for more", applied.as_str());
            }
            let mut text = format!("{} because of {}", applied.as_str(), issue_list(issues));
            if *below_one {
                text.push_str(" (a breaking change before 1.0 raises the minor part)");
            } else if applied != part {
                text.push_str(&format!(" (the pattern has no {} part)", part.as_str()));
            }
            text
        }
        Basis::Counted => "next build number".to_owned(),
        Basis::Calendar { same_period: true } => "next in this period".to_owned(),
        Basis::Calendar { same_period: false } => "first in this period".to_owned(),
        Basis::Script => "printed by the repository's script".to_owned(),
    }
}

// ---------------------------------------------------------------------------------------------
// The repository's script
// ---------------------------------------------------------------------------------------------

/// Where the repository's script may run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptPlace {
    /// The user's local checkout ([`script_checkout`]).
    Checkout(PathBuf),
    /// Not here: why (no checkout, or a caller that never runs scripts such as the chat).
    Not(String),
}

/// The user's local checkout of `repo` where its script may run: the working copy
/// ([`super::config::Config::local_copy`]) when it exists, is a plain clone (its `.git` is a
/// folder, so never a linked worktree) and lies outside the workers' worktree folder.
///
/// # Errors
/// Why the script cannot run, in words for the user.
pub fn script_checkout(
    config: &super::config::Config,
    home: &Path,
    account: &str,
    base_url: &str,
    repo: &str,
) -> Result<PathBuf, String> {
    let copy = config.local_copy(home, account, base_url, repo);
    let worktrees = super::dispatch::worktree::expand_home(&config.dispatch.worktree_root, home);
    checkout_problem(&copy.path, &worktrees).map_or(Ok(copy.path), Err)
}

fn checkout_problem(path: &Path, worktrees: &Path) -> Option<String> {
    let shown = path.display();
    if !path.is_dir() {
        return Some(format!(
            "the script runs in the local checkout, and {shown} does not exist; set the \
             repository's local folder"
        ));
    }
    if !path.join(".git").is_dir() {
        return Some(format!(
            "the script runs only in a local clone, and {shown} is none (or a worktree)"
        ));
    }
    let inside = |a: &Path, b: &Path| {
        let a = a.canonicalize().unwrap_or_else(|_| a.to_path_buf());
        let b = b.canonicalize().unwrap_or_else(|_| b.to_path_buf());
        a.starts_with(b)
    };
    if !worktrees.as_os_str().is_empty() && inside(path, worktrees) {
        return Some(format!(
            "the script never runs in the workers' worktrees, and {shown} is one"
        ));
    }
    None
}

/// What the repository's script gets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptInput<'a> {
    pub repo: &'a str,
    pub last: Option<&'a LastVersion>,
    pub raise: Part,
    pub issues: &'a [ReleaseIssue],
}

/// Runs the script `command` in `cwd` with `input` (see the module docs) and returns the version
/// it printed and its stderr excerpt.
///
/// # Errors
/// [`VersionFailure::Script`] when it cannot start, exits with another code than 0, times out,
/// writes too much or prints anything but one version line.
pub async fn run_script(
    command: &str,
    cwd: &Path,
    input: &ScriptInput<'_>,
) -> Result<(String, String), VersionFailure> {
    let limits = Limits {
        timeout: SCRIPT_TIMEOUT,
        output_bytes: SCRIPT_OUTPUT_BYTES,
    };
    run_script_with(command, cwd, input, limits, |name| std::env::var_os(name)).await
}

/// [`run_script`] with its limits and the inherited environment given (for tests).
///
/// # Errors
/// As [`run_script`].
pub async fn run_script_with(
    command: &str,
    cwd: &Path,
    input: &ScriptInput<'_>,
    limits: Limits,
    inherit: impl Fn(&str) -> Option<OsString>,
) -> Result<(String, String), VersionFailure> {
    let fail = |message: String, stdout: &[u8], stderr: &[u8]| VersionFailure::Script {
        message,
        stdout: excerpt(stdout),
        stderr: excerpt(stderr),
    };
    let json = serde_json::to_vec_pretty(input.issues)
        .map_err(|e| fail(format!("the issues could not be written: {e}"), &[], &[]))?;
    let mut file = tempfile::Builder::new()
        .prefix("gitoodo-release-issues-")
        .suffix(".json")
        .tempfile()
        .map_err(|e| {
            fail(
                format!("the issues file could not be created: {e}"),
                &[],
                &[],
            )
        })?;
    std::io::Write::write_all(&mut file, &json).map_err(|e| {
        fail(
            format!("the issues file could not be written: {e}"),
            &[],
            &[],
        )
    })?;
    let extra = [
        (
            "GITOODO_LAST_VERSION",
            OsString::from(input.last.map(|l| l.version.as_str()).unwrap_or_default()),
        ),
        (
            "GITOODO_RELEASE_ISSUES",
            file.path().as_os_str().to_os_string(),
        ),
        (
            "GITOODO_VERSION_RAISE",
            OsString::from(input.raise.as_str()),
        ),
        ("GITOODO_REPO", OsString::from(input.repo)),
    ];
    let out = command::run_with(command, cwd, &extra, limits, inherit).await;
    drop(file);
    match out.ended {
        Ended::Exited(Some(0)) => {}
        Ended::Exited(Some(code)) => {
            return Err(fail(
                format!("the script exited with {code}"),
                &out.stdout,
                &out.stderr,
            ));
        }
        Ended::Exited(None) => {
            return Err(fail(
                "the script was stopped by a signal".to_owned(),
                &out.stdout,
                &out.stderr,
            ));
        }
        Ended::TimedOut => {
            return Err(fail(
                format!(
                    "the script ran longer than {} s and was stopped",
                    limits.timeout.as_secs()
                ),
                &[],
                &[],
            ));
        }
        Ended::TooLong => {
            return Err(fail(
                format!(
                    "the script wrote more than {} KiB and was stopped",
                    limits.output_bytes / 1024
                ),
                &out.stdout,
                &out.stderr,
            ));
        }
        Ended::NotStarted(err) => {
            return Err(fail(format!("the script could not start: {err}"), &[], &[]));
        }
    }
    let version =
        script_version(&out.stdout).map_err(|message| fail(message, &out.stdout, &out.stderr))?;
    Ok((version, excerpt(&out.stderr)))
}

/// The one version line of a script's stdout (a final line break allowed).
fn script_version(stdout: &[u8]) -> Result<String, String> {
    let Ok(text) = std::str::from_utf8(stdout) else {
        return Err("the script printed something that is not text".to_owned());
    };
    let text = text.strip_suffix('\n').unwrap_or(text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    if text.trim().is_empty() {
        return Err("the script printed no version".to_owned());
    }
    if text.contains(['\n', '\r']) {
        return Err("the script printed more than one line; print only the version".to_owned());
    }
    let line = text.trim();
    if line.chars().count() > MAX_VERSION_CHARS || !is_release_title(line) {
        let shown: String = line.chars().take(MAX_VERSION_CHARS).collect();
        return Err(format!(
            "the script printed {shown:?}, which is not a version"
        ));
    }
    Ok(line.to_owned())
}

fn excerpt(raw: &[u8]) -> String {
    let text = crate::automations::prompt::clean_excerpt(raw);
    let mut out: String = text.chars().take(MAX_LOG_CHARS).collect();
    if text.chars().count() > MAX_LOG_CHARS {
        out.push('…');
    }
    out
}

/// The title of the next release milestone when nothing may run (the background service's
/// hygiene asks whether to create it): the built-in suggestion from `issues`, `milestones` and
/// `tags`. Replaces the old "count up the last number" naming.
///
/// # Errors
/// Why there is no title to offer, for the service's notices: the script scheme (the service
/// never starts the repository's script; the user names that release in the app), an invalid
/// config or a [`VersionFailure::Conflict`].
pub fn service_title(
    config: &VersionConfig,
    issues: &[ManagedIssue],
    milestones: &[Milestone],
    tags: Option<&[String]>,
    repo: &crate::model::Repo,
    profile: &Profile,
    today: Date,
) -> Result<String, String> {
    let members = release_members(issues, milestones, tags, &config.tag_prefix, repo, profile);
    let members = release_issues(config, &members);
    match plan(config, members, milestones, tags, today) {
        Ok(Planned::Ready(suggestion)) => Ok(suggestion.version),
        Ok(Planned::Script { .. }) => Err(
            "the version comes from the repository's script, which runs only from the app"
                .to_owned(),
        ),
        Err(failure) => Err(failure.to_string()),
    }
}

// ---------------------------------------------------------------------------------------------
// From the forge
// ---------------------------------------------------------------------------------------------

async fn forge<T>(
    adapter: &dyn ForgeAdapter,
    result: Result<T, crate::forge::ForgeError>,
) -> Result<T, AnswerError> {
    match result {
        Ok(value) => Ok(value),
        Err(err) => Err(SnapshotError::from_forge(err, adapter).await.into()),
    }
}

/// The suggested next version of `full_name` under `config` on `today` (UTC): reads the issues,
/// milestones and tags from the forge, then [`plan`]s and, for the script scheme, runs the
/// script at `place`.
///
/// # Errors
/// [`VersionError::Forge`] when the forge cannot be read, else the [`VersionFailure`] to show.
pub async fn suggest(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    config: &VersionConfig,
    full_name: &str,
    place: &ScriptPlace,
    today: Date,
) -> Result<Suggestion, VersionError> {
    let problems = validate(config);
    if !problems.is_empty() {
        return Err(VersionFailure::Config { problems }.into());
    }
    let repo = find_repo(adapter, full_name)
        .await
        .map_err(AnswerError::from)?;
    suggest_in(adapter, profile, config, &repo, place, today).await
}

/// [`suggest`] for a repository already looked up.
///
/// # Errors
/// As [`suggest`].
pub async fn suggest_in(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    config: &VersionConfig,
    repo: &crate::model::Repo,
    place: &ScriptPlace,
    today: Date,
) -> Result<Suggestion, VersionError> {
    suggest_for(adapter, profile, config, repo, place, today, false).await
}

/// The version for a **new** release of `full_name` (release management rule 2: the app names
/// a new release from this suggestion). Without an open release it is the next one and gets
/// [`suggest`]. With open releases it comes after them: they count as released (the highest
/// is the base), and it has no issues yet, so the configured default part is raised.
///
/// # Errors
/// As [`suggest`].
pub async fn suggest_new(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    config: &VersionConfig,
    full_name: &str,
    place: &ScriptPlace,
    today: Date,
) -> Result<Suggestion, VersionError> {
    let problems = validate(config);
    if !problems.is_empty() {
        return Err(VersionFailure::Config { problems }.into());
    }
    let repo = find_repo(adapter, full_name)
        .await
        .map_err(AnswerError::from)?;
    suggest_for(adapter, profile, config, &repo, place, today, true).await
}

/// The milestones as the suggestion for a new release after the open ones sees them: every open
/// release counts as released. `None` while no release is open (the new one is the next).
#[must_use]
pub fn after_open_releases(milestones: &[Milestone]) -> Option<Vec<Milestone>> {
    release::open_releases(milestones).next()?;
    Some(
        milestones
            .iter()
            .cloned()
            .map(|mut m| {
                if is_release_title(&m.title) {
                    m.open = false;
                }
                m
            })
            .collect(),
    )
}

/// The day a calendar version for a release created after the open ones counts from: today,
/// unless an open release (counted as released here) is already in a later period; then that
/// period, so the new release follows it (`2026.12.1` after a planned `2026.12.0`) instead of
/// failing because the last version lies in the future. Other schemes keep today.
#[must_use]
pub fn new_release_day(
    config: &VersionConfig,
    milestones: &[Milestone],
    tags: &[String],
    today: Date,
) -> Date {
    if !matches!(config.scheme, Scheme::Calendar { .. }) {
        return today;
    }
    let Some((_, read)) = last_released(config, milestones, tags) else {
        return today;
    };
    let get = |f| read.values.get(&f).copied();
    let Some(year) = get(Field::Year) else {
        return today;
    };
    let year = if year < 100 { year + 2000 } else { year };
    let month = get(Field::Month).unwrap_or(1);
    let day = get(Field::Day).unwrap_or(1);
    let period = time::Month::try_from(u8::try_from(month).unwrap_or(1))
        .ok()
        .and_then(|m| {
            Date::from_calendar_date(i32::try_from(year).ok()?, m, u8::try_from(day).ok()?).ok()
        });
    match period {
        Some(at) if at > today => at,
        _ => today,
    }
}

async fn suggest_for(
    adapter: &dyn ForgeAdapter,
    profile: &Profile,
    config: &VersionConfig,
    repo: &crate::model::Repo,
    place: &ScriptPlace,
    today: Date,
    new: bool,
) -> Result<Suggestion, VersionError> {
    let problems = validate(config);
    if !problems.is_empty() {
        return Err(VersionFailure::Config { problems }.into());
    }
    let full_name = repo.full_name.as_str();
    let listed = adapter.managed_issues(repo).await;
    let issues = forge(adapter, listed).await?;
    let read = adapter.milestones(repo).await;
    let mut milestones = forge(adapter, read).await?;
    // Tags only add to the milestones: a forge that refuses them still gets a suggestion.
    let tags = adapter.tag_names(repo).await.ok();
    let mut members = release_members(
        &issues,
        &milestones,
        tags.as_deref(),
        &config.tag_prefix,
        repo,
        profile,
    );
    let mut today = today;
    if new && let Some(after) = after_open_releases(&milestones) {
        milestones = after;
        members.clear();
        today = new_release_day(
            config,
            &milestones,
            tags.as_deref().unwrap_or_default(),
            today,
        );
    }
    let members = release_issues(config, &members);
    match plan(config, members, &milestones, tags.as_deref(), today)? {
        Planned::Ready(suggestion) => Ok(suggestion),
        Planned::Script {
            command,
            last,
            raise,
            because,
            issues,
            tags_read,
        } => {
            let cwd = match place {
                ScriptPlace::Checkout(path) => path,
                ScriptPlace::Not(message) => {
                    return Err(VersionFailure::ScriptNotRun {
                        message: message.clone(),
                    }
                    .into());
                }
            };
            let input = ScriptInput {
                repo: full_name,
                last: last.as_ref(),
                raise,
                issues: &issues,
            };
            let (version, log) = run_script(&command, cwd, &input).await?;
            Ok(Suggestion {
                version,
                scheme: "script".to_owned(),
                raise,
                because,
                basis: Basis::Script,
                summary: summary(&Basis::Script),
                last,
                issues: issues.len(),
                tags_read,
                script_log: Some(log),
            })
        }
    }
}

/// One line for the CLI: `v1.5.0 (minor because of #12, #15; last v1.4.2 from a tag)`.
#[must_use]
pub fn render(suggestion: &Suggestion) -> String {
    let last = match &suggestion.last {
        None => "no earlier release".to_owned(),
        Some(last) => {
            let from = match last.origin {
                Origin::Milestone => "a closed milestone",
                Origin::Tag => "a tag",
                Origin::Both => "a closed milestone and a tag",
            };
            format!("last {} from {from}", last.version)
        }
    };
    let mut line = format!("{} ({}; {last})", suggestion.version, suggestion.summary);
    if !suggestion.tags_read {
        line.push_str("\nnote: the tags could not be read, only the milestones count");
    }
    line
}

#[cfg(test)]
mod tests;
