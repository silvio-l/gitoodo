//! Merge guard for pull requests that change a repository promise (`.gitoodo/promises.md`) or
//! a promise's check (#2350): such a pull request is never merged automatically; Gitoodo posts a
//! short `kind="approval"` question showing the old and new rule and what it does not cover, and
//! waits for a trusted person's yes/no answer for that exact head commit.

use super::texts::{self, Texts};
use super::{FILE_PATH, MergeRule, Promise, Promises, mentioned_paths};
use crate::answer::{Answer, parse_marker_answer, parse_plain_answer};
use crate::authorship::is_automated;
use crate::forge_language::Locale;
use crate::model::Comment;
use crate::question::{BlockKind, QuestionBlock, QuestionKind, parse_questions};
use crate::question_render::{AskQuestion, AskSpec, render_in};
use std::collections::{BTreeMap, HashSet};

/// Id prefix of the `kind="approval"` question block Gitoodo asks for promise/check changes.
pub const QUESTION_PREFIX: &str = "promise-change-";

/// How one promise in `.gitoodo/promises.md` changed between base and PR head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleChange {
    Added { new: Promise },
    Removed { old: Promise },
    Modified { old: Promise, new: Promise },
}

/// A base-branch promise whose check/spec files were modified by the pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckChange {
    pub promise: Promise,
    pub files: Vec<String>,
}

/// All promise and check-file changes a pull request introduces.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub file_changed: bool,
    pub file_deleted: bool,
    pub merge_changed: Option<(MergeRule, MergeRule)>,
    pub rules: Vec<RuleChange>,
    pub checks: Vec<CheckChange>,
}

impl Changes {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        !self.file_changed && self.checks.is_empty()
    }
}

/// Computes the structured diff of promise rules (`base` vs `head`) and changed check files.
#[must_use]
pub fn diff(
    base: &Promises,
    head: &Promises,
    files: &[String],
    base_had_file: bool,
    file_deleted: bool,
) -> Changes {
    diff_with_embedded(
        base,
        head,
        files,
        base_had_file,
        file_deleted,
        &HashSet::new(),
    )
}

/// As [`diff`], including covered source files whose embedded tests changed.
#[must_use]
pub fn diff_with_embedded(
    base: &Promises,
    head: &Promises,
    files: &[String],
    base_had_file: bool,
    file_deleted: bool,
    embedded: &HashSet<String>,
) -> Changes {
    let file_changed = files.iter().any(|f| f == FILE_PATH);
    let checks = changed_checks(base, files, embedded);
    if !file_changed {
        return Changes {
            checks,
            ..Changes::default()
        };
    }
    let merge_changed = if (base_had_file && base.merge != head.merge)
        || (!base_had_file && head.merge == MergeRule::Allow)
    {
        Some((base.merge, head.merge))
    } else {
        None
    };
    let rules = diff_rules(&base.promises, &head.promises);
    Changes {
        file_changed,
        file_deleted,
        merge_changed,
        rules,
        checks,
    }
}

fn diff_rules(base: &[Promise], head: &[Promise]) -> Vec<RuleChange> {
    let mut matched_base = vec![false; base.len()];
    let mut matched_head = vec![false; head.len()];
    let mut out = Vec::new();

    // Pass 1: exact text match.
    for (bi, old) in base.iter().enumerate() {
        if let Some(hi) = head
            .iter()
            .enumerate()
            .find(|(hi, new)| !matched_head[*hi] && new.text == old.text)
            .map(|(hi, _)| hi)
        {
            matched_base[bi] = true;
            matched_head[hi] = true;
            if old != &head[hi] {
                out.push(RuleChange::Modified {
                    old: old.clone(),
                    new: head[hi].clone(),
                });
            }
        }
    }

    // Pass 2: pair reworded promises that share the same check command or overlapping paths.
    for (bi, old) in base.iter().enumerate() {
        if matched_base[bi] {
            continue;
        }
        if let Some(hi) = head
            .iter()
            .enumerate()
            .find(|(hi, new)| !matched_head[*hi] && same_target(old, new))
            .map(|(hi, _)| hi)
        {
            matched_base[bi] = true;
            matched_head[hi] = true;
            out.push(RuleChange::Modified {
                old: old.clone(),
                new: head[hi].clone(),
            });
        }
    }

    for (bi, old) in base.iter().enumerate() {
        if !matched_base[bi] {
            out.push(RuleChange::Removed { old: old.clone() });
        }
    }
    for (hi, new) in head.iter().enumerate() {
        if !matched_head[hi] {
            out.push(RuleChange::Added { new: new.clone() });
        }
    }
    out
}

fn same_target(a: &Promise, b: &Promise) -> bool {
    (!a.check.is_empty() && a.check == b.check)
        || a.paths.iter().any(|p| b.paths.iter().any(|q| q == p))
}

fn changed_checks(
    base: &Promises,
    files: &[String],
    embedded: &HashSet<String>,
) -> Vec<CheckChange> {
    let mut out = Vec::new();
    for promise in &base.promises {
        let hit: Vec<String> = files
            .iter()
            .filter(|f| {
                f.as_str() != FILE_PATH
                    && (changes_check(promise, f) || (embedded.contains(*f) && promise.covers(f)))
            })
            .cloned()
            .collect();
        if !hit.is_empty() {
            out.push(CheckChange {
                promise: promise.clone(),
                files: hit,
            });
        }
    }
    out
}

/// Whether a changed file `path` modifies the check or spec of `promise`:
/// - `path` is an exact file named in `promise.check` (e.g. `scripts/check.sh`, `specs/a.tla`), OR
/// - `path` is a test/spec/model file ([`is_check_file`]) that either falls under `promise.paths`
///   or matches a folder/test name mentioned in `promise.check`.
#[must_use]
pub fn changes_check(promise: &Promise, path: &str) -> bool {
    let norm = path.trim_start_matches("./");
    if promise
        .check
        .split_whitespace()
        .any(|word| word.trim_matches(['\'', '"']).trim_start_matches("./") == norm)
    {
        return true;
    }
    let mentioned = mentioned_paths(&promise.check);
    if mentioned
        .iter()
        .any(|m| has_file_extension(m) && (m == norm || norm.ends_with(&format!("/{m}"))))
    {
        return true;
    }
    if !is_check_file(norm) {
        return false;
    }
    if promise.covers(norm) {
        return true;
    }
    if mentioned.iter().any(|m| {
        let dir = m.trim_end_matches('/');
        !dir.is_empty() && (norm == dir || norm.starts_with(&format!("{dir}/")))
    }) {
        return true;
    }
    // Check if the command names the test file's stem (e.g. `cargo test charge_once` -> `tests/charge_once.rs`).
    let stem = file_stem(norm);
    stem.len() >= 3
        && promise
            .check
            .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
            .any(|tok| tok == stem)
}

fn has_file_extension(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && (1..=5).contains(&ext.len()))
}

fn file_stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let base = name.split('.').next().unwrap_or(name);
    base.strip_suffix("_test")
        .or_else(|| base.strip_suffix("_tests"))
        .or_else(|| base.strip_prefix("test_"))
        .unwrap_or(base)
}

/// Whether `path` is a test, spec, model or proof file.
#[must_use]
pub fn is_check_file(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    if [".tla", ".als", ".pml", ".dfy", ".lean"]
        .iter()
        .any(|ext| lower.ends_with(ext))
    {
        return true;
    }
    if lower.split('/').any(|seg| {
        matches!(
            seg,
            "tests" | "test" | "__tests__" | "spec" | "specs" | "tla" | "models" | "proofs"
        )
    }) {
        return true;
    }
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    name.contains(".test.")
        || name.contains(".spec.")
        || name.contains("_test.")
        || name.contains("_tests.")
        || name.starts_with("test_")
        || name.starts_with("tests.")
        || name.ends_with("test.java")
        || name.ends_with("test.kt")
        || name.ends_with("tests.swift")
        || name.ends_with("spec.rb")
}

/// Deterministic question id for pull request `pull` and commit `head_sha`.
#[must_use]
pub fn question_id(pull: u64, head_sha: &str) -> String {
    let id = format!("{QUESTION_PREFIX}{pull}-{head_sha}");
    if id.len() <= 64 {
        return id;
    }
    // The question format allows 64 characters, including for SHA-256 repositories.
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    let digest =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(id.as_bytes()));
    format!("{QUESTION_PREFIX}{digest}")
}

/// Prepared `kind="approval"` question block ready to post on the linked issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromiseAsk {
    pub id: String,
    pub body: String,
    pub summary: String,
}

/// Builds the short human approval question showing old/new rules and what they do not cover.
#[must_use]
pub fn build_question(
    pull: u64,
    head_sha: &str,
    human_to: &str,
    changes: &Changes,
    locale: Locale,
) -> Option<PromiseAsk> {
    if changes.is_empty() {
        return None;
    }
    let w = texts::of(locale);
    let id = question_id(pull, head_sha);
    let (bullets, short_summary, short_gap) = describe_changes(changes, w);
    let ctx_rule = clip_line(
        &w.change_ctx_rule
            .replace("{pull}", &pull.to_string())
            .replace("{summary}", &short_summary),
        220,
    );
    let ctx_gap = clip_line(&w.change_ctx_gap.replace("{gap}", &short_gap), 220);
    let question = w.change_question.replace("{pull}", &pull.to_string());

    let spec = AskSpec {
        id: id.clone(),
        to: human_to.to_owned(),
        name: None,
        context: vec![ctx_rule, ctx_gap],
        deadline: None,
        questions: vec![AskQuestion {
            text: question,
            kind: "yesno".to_owned(),
            options: Vec::new(),
            recommendation: None,
        }],
    };
    let block = render_in(&spec, BlockKind::Approval, locale).ok()?;
    let mut detail = vec![w.change_intro.replace("{pull}", &pull.to_string())];
    for bullet in bullets {
        detail.push(format!("- {bullet}"));
    }
    let body = format!("{}\n\n{block}", detail.join("\n"));
    Some(PromiseAsk {
        id,
        body,
        summary: short_summary,
    })
}

fn describe_changes(changes: &Changes, w: &Texts) -> (Vec<String>, String, String) {
    let mut bullets = Vec::new();
    let mut gaps = Vec::new();
    let mut first_summary = String::new();

    if let Some((old, new)) = changes.merge_changed {
        let line = w
            .merge_rule_changed
            .replace("{old}", merge_name(old))
            .replace("{new}", merge_name(new));
        let gap = if new == MergeRule::Allow {
            w.gap_merge_allow.to_owned()
        } else {
            w.gap_file_only.to_owned()
        };
        if first_summary.is_empty() {
            first_summary.clone_from(&line);
        }
        bullets.push(format!("{line} · {}: {gap}", w.not_covered_label));
        gaps.push(gap);
    }

    for rule in &changes.rules {
        let (summary, line, gap) = describe_rule(rule, w);
        if first_summary.is_empty() {
            first_summary = summary;
        }
        bullets.push(format!("{line} · {}: {gap}", w.not_covered_label));
        gaps.push(gap);
    }

    for check in &changes.checks {
        let files = check
            .files
            .iter()
            .map(|f| format!("`{f}`"))
            .collect::<Vec<_>>()
            .join(", ");
        let paths = fmt_paths(&check.promise.paths, w);
        let gap = w
            .gap_check_edited
            .replace("{check}", &check.promise.check)
            .replace("{paths}", &paths);
        let files_part = w.check_files_changed.replace("{files}", &files);
        let summary = format!("{} ({files_part})", check.promise.text);
        if first_summary.is_empty() {
            first_summary.clone_from(&summary);
        }
        bullets.push(format!(
            "{}: {} ({files_part}) · {}: {gap}",
            w.promise, check.promise.text, w.not_covered_label
        ));
        gaps.push(gap);
    }

    if bullets.is_empty() {
        let summary = format!("`{FILE_PATH}`");
        let gap = w.gap_file_only.to_owned();
        bullets.push(format!("{summary} · {}: {gap}", w.not_covered_label));
        gaps.push(gap);
        first_summary = summary;
    }

    let short_gap = gaps.first().cloned().unwrap_or_default();
    (bullets, first_summary, short_gap)
}

fn describe_rule(rule: &RuleChange, w: &Texts) -> (String, String, String) {
    match rule {
        RuleChange::Removed { old } => {
            let old_s = fmt_promise(old, w);
            let line = format!(
                "{}: {old_s} → {}: {}",
                w.old_label, w.new_label, w.removed_label
            );
            (
                format!("{}: {} → {}", w.old_label, old.text, w.removed_label),
                line,
                w.gap_removed.to_owned(),
            )
        }
        RuleChange::Added { new } => {
            let new_s = fmt_promise(new, w);
            let line = format!(
                "{}: {} → {}: {new_s}",
                w.old_label, w.none_label, w.new_label
            );
            let gap = gap_for_new(None, new, w);
            (
                format!(
                    "{}: {} → {}: {}",
                    w.old_label, w.none_label, w.new_label, new.text
                ),
                line,
                gap,
            )
        }
        RuleChange::Modified { old, new } => {
            let old_s = fmt_promise(old, w);
            let new_s = fmt_promise(new, w);
            let line = format!("{}: {old_s} → {}: {new_s}", w.old_label, w.new_label);
            let gap = gap_for_new(Some(old), new, w);
            let summary = if old.text == new.text {
                format!("{}: {old_s} → {}: {new_s}", w.old_label, w.new_label)
            } else {
                format!(
                    "{}: {} → {}: {}",
                    w.old_label, old.text, w.new_label, new.text
                )
            };
            (summary, line, gap)
        }
    }
}

fn gap_for_new(old: Option<&Promise>, new: &Promise, w: &Texts) -> String {
    let mut parts = Vec::new();
    if let Some(old) = old {
        let dropped: Vec<String> = old
            .paths
            .iter()
            .filter(|p| {
                if p.contains(['*', '?', '{']) {
                    !new.paths.contains(p)
                } else {
                    !new.covers(p.trim_start_matches('/'))
                }
            })
            .map(|p| format!("`{p}`"))
            .collect();
        if !dropped.is_empty() {
            parts.push(w.gap_dropped_paths.replace("{paths}", &dropped.join(", ")));
        }
    }
    if new.check.is_empty() {
        parts.push(w.gap_no_check.to_owned());
    }
    if new.paths.is_empty() {
        parts.push(w.gap_no_paths.to_owned());
    }
    if parts.is_empty() {
        let paths = fmt_paths(&new.paths, w);
        parts.push(
            w.gap_scope
                .replace("{paths}", &paths)
                .replace("{check}", &new.check),
        );
    }
    parts.join("; ")
}

fn fmt_promise(p: &Promise, w: &Texts) -> String {
    let check = if p.check.is_empty() {
        w.none_label.to_owned()
    } else {
        format!("`{}`", p.check)
    };
    let paths = fmt_paths(&p.paths, w);
    format!("\"{}\" ({}: {check}; {paths})", p.text, w.check)
}

fn fmt_paths(paths: &[String], w: &Texts) -> String {
    if paths.is_empty() {
        return w.none_label.to_owned();
    }
    paths
        .iter()
        .map(|p| format!("`{p}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

const fn merge_name(rule: MergeRule) -> &'static str {
    match rule {
        MergeRule::Hold => "hold",
        MergeRule::Allow => "allow",
    }
}

fn clip_line(text: &str, max: usize) -> String {
    let single = text.replace(['\r', '\n'], " ");
    let trimmed = single.trim();
    if trimmed.chars().count() <= max {
        return trimmed.to_owned();
    }
    let cut: String = trimmed.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

/// Human decision on a promise/check-change approval question for the current head commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerVerdict {
    /// No trusted human answered yet.
    Pending,
    /// At least one trusted person approved (and none rejected).
    Approved,
    /// A trusted person explicitly answered `no`.
    Rejected { by: String },
}

fn block_matches(block: &QuestionBlock, id: &str) -> bool {
    let [question] = block.questions.as_slice() else {
        return false;
    };
    block.kind == BlockKind::Approval
        && block.id == id
        && question.number == 1
        && question.kind == QuestionKind::Yesno
}

/// Checks whether Gitoodo (`actor`) already posted the promise-change approval question for
/// `(pull, head_sha)` and reads any trusted answers after it.
#[must_use]
pub fn check_answer(
    comments: &[Comment],
    actor: &str,
    pull: u64,
    head_sha: &str,
    trusted: &HashSet<String>,
) -> (bool, AnswerVerdict) {
    let target_id = question_id(pull, head_sha);
    let mut block_at = None;
    for (index, comment) in comments.iter().enumerate() {
        if actor.is_empty() || !comment.author.eq_ignore_ascii_case(actor) {
            continue;
        }
        for block in parse_questions(&comment.body) {
            if block_matches(&block, &target_id) {
                block_at = Some((index, block));
            }
        }
    }
    let Some((index, block)) = block_at else {
        return (false, AnswerVerdict::Pending);
    };

    let mut latest: BTreeMap<String, (String, bool)> = BTreeMap::new();
    let mut plain_allowed = true;
    for comment in &comments[index + 1..] {
        if !parse_questions(&comment.body).is_empty() {
            plain_allowed = false;
            continue;
        }
        if is_automated(&comment.body) {
            continue;
        }
        let lower = comment.author.to_ascii_lowercase();
        if !trusted.contains(&lower) {
            continue;
        }
        let answers = match parse_marker_answer(&comment.body) {
            Some((id, list)) if id == block.id => Some(list),
            Some(_) => None,
            None if plain_allowed => parse_plain_answer(&comment.body, &block),
            None => None,
        };
        let Some(answers) = answers else { continue };
        if let Some(yes) = answers.into_iter().find_map(|a| match a {
            Answer::Yesno { number: 1, yes } => Some(yes),
            _ => None,
        }) {
            latest.insert(lower, (comment.author.clone(), yes));
        }
    }

    if let Some((by, _)) = latest.values().find(|(_, yes)| !*yes) {
        return (true, AnswerVerdict::Rejected { by: by.clone() });
    }
    if latest.values().any(|(_, yes)| *yes) {
        return (true, AnswerVerdict::Approved);
    }
    (true, AnswerVerdict::Pending)
}

/// Localized rejection message for logs and `needs_human`.
#[must_use]
pub fn rejected_reason(by: &str, locale: Locale) -> String {
    texts::of(locale).rejected_reason.replace("{by}", by)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::promises::parse;

    const BASE: &str = "# Promises\n\
        - merge: hold\n\
        ## A customer is never charged twice\n\
        - check: cargo test -p shop charge_once\n\
        - paths: src/billing/**, src/checkout/*.rs\n";

    fn files(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn comment(id: u64, author: &str, body: &str) -> Comment {
        Comment {
            id,
            author: author.into(),
            body: body.into(),
            created_at: time::OffsetDateTime::UNIX_EPOCH,
            html_url: String::new(),
        }
    }

    #[test]
    fn detects_promise_file_changes_with_old_new_and_gaps() {
        let base = parse(BASE);
        let head = parse(
            "# Promises\n\
             - merge: allow\n\
             ## A customer is never charged twice\n\
             - check: cargo test -p shop charge_once\n\
             - paths: src/billing/**\n",
        );
        let changes = diff(&base, &head, &files(&[FILE_PATH]), true, false);
        assert!(!changes.is_empty());
        assert_eq!(
            changes.merge_changed,
            Some((MergeRule::Hold, MergeRule::Allow))
        );
        assert_eq!(changes.rules.len(), 1);
        assert!(matches!(changes.rules[0], RuleChange::Modified { .. }));

        let ask = build_question(42, "abcdef123456789", "silvio", &changes, Locale::De)
            .expect("question renders");
        assert_eq!(ask.id, "promise-change-42-abcdef123456789");
        assert!(ask.body.contains("Alt:"), "{}", ask.body);
        assert!(ask.body.contains("Neu:"), "{}", ask.body);
        assert!(ask.body.contains("Nicht abgedeckt:"), "{}", ask.body);
        assert!(
            ask.body.contains("src/checkout/*.rs"),
            "dropped path must be named: {}",
            ask.body
        );
        let blocks = parse_questions(&ask.body);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].kind, BlockKind::Approval);
        assert_eq!(blocks[0].questions[0].kind, QuestionKind::Yesno);
    }

    #[test]
    fn extending_a_literal_path_to_a_glob_keeps_coverage() {
        let new = parse(BASE).promises.remove(0);
        let mut old = new.clone();
        old.paths = files(&["src/billing/charge.rs"]);
        let gap = gap_for_new(Some(&old), &new, texts::of(Locale::En));
        assert!(!gap.contains("charge.rs"), "{gap}");
    }

    #[test]
    fn detects_changes_to_a_promises_check_but_ignores_normal_covered_code() {
        let base = parse(BASE);
        // Normal production code inside `src/billing/**` is checked by running the promise, not a
        // change to the promise's check itself.
        let normal = diff(
            &base,
            &base,
            &files(&["src/billing/charge.rs"]),
            true,
            false,
        );
        assert!(normal.is_empty(), "{normal:?}");

        // A test file inside `src/billing/**` or matching `charge_once` IS a check change.
        let edited_test = diff(
            &base,
            &base,
            &files(&["src/billing/tests.rs", "tests/charge_once.rs"]),
            true,
            false,
        );
        assert!(!edited_test.is_empty());
        assert_eq!(edited_test.checks.len(), 1);
        assert_eq!(
            edited_test.checks[0].files,
            ["src/billing/tests.rs", "tests/charge_once.rs"]
        );

        let ask = build_question(7, "111122223333", "silvio", &edited_test, Locale::En)
            .expect("question renders");
        assert!(ask.body.contains("src/billing/tests.rs"), "{}", ask.body);
        assert!(ask.body.contains("Not covered"), "{}", ask.body);
    }

    #[test]
    fn a_directly_invoked_check_script_can_have_no_extension() {
        let mut rule = parse(BASE).promises.remove(0);
        rule.check = "./scripts/verify".into();
        assert!(changes_check(&rule, "scripts/verify"));
        assert!(!changes_check(&rule, "src/verify"));
    }

    #[test]
    fn only_trusted_answers_on_the_current_head_decide() {
        let base = parse(BASE);
        let changes = diff(
            &base,
            &Promises::default(),
            &files(&[FILE_PATH]),
            true,
            true,
        );
        let head = "aaaa1111bbbbcccccccccccccccccccccccccccc";
        let later = "aaaa1111bbbbcccccccccccccccccccccccccccd";
        let ask = build_question(9, head, "silvio", &changes, Locale::De).unwrap();
        let trusted: HashSet<String> = ["silvio".into()].into();

        // No question yet.
        assert_eq!(
            check_answer(&[], "bot", 9, head, &trusted),
            (false, AnswerVerdict::Pending)
        );
        // Question posted, untrusted person says yes -> still pending!
        let comments = vec![comment(1, "bot", &ask.body), comment(2, "stranger", "1 ja")];
        assert_eq!(
            check_answer(&comments, "bot", 9, head, &trusted),
            (true, AnswerVerdict::Pending)
        );
        // Trusted person answers yes -> approved for this head, NOT for a later head!
        let mut approved = comments.clone();
        approved.push(comment(3, "silvio", "1 ja"));
        assert_eq!(
            check_answer(&approved, "bot", 9, head, &trusted),
            (true, AnswerVerdict::Approved)
        );
        assert_eq!(
            check_answer(&approved, "bot", 9, later, &trusted),
            (false, AnswerVerdict::Pending)
        );
        // Trusted person answers no -> rejected.
        let mut rejected = comments;
        rejected.push(comment(4, "silvio", "1 nein"));
        assert_eq!(
            check_answer(&rejected, "bot", 9, head, &trusted),
            (
                true,
                AnswerVerdict::Rejected {
                    by: "silvio".into()
                }
            )
        );
    }

    #[test]
    fn question_renders_in_all_six_locales() {
        let base = parse(BASE);
        let changes = diff(
            &base,
            &Promises::default(),
            &files(&[FILE_PATH]),
            true,
            true,
        );
        let head = "a".repeat(64);
        for locale in Locale::ALL {
            let ask = build_question(u64::MAX, &head, "silvio", &changes, locale)
                .unwrap_or_else(|| panic!("render failed for {locale:?}"));
            let blocks = parse_questions(&ask.body);
            assert_eq!(blocks.len(), 1, "{locale:?}");
            assert_eq!(blocks[0].kind, BlockKind::Approval, "{locale:?}");
        }
    }
}
