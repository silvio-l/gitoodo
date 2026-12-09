//! Starter approval policy from the repository's code owners file (#2384): teams that already
//! keep paths and owners in `CODEOWNERS` get one rule per assignment instead of typing them again.
//!
//! Every readable assignment becomes a rule with its path under `paths`, all its owners under
//! `from` and `seats: 1`; the policy starts in `mode: observe`. Blank lines and comments are
//! skipped. As in the code owners file a later line wins, so each rule leaves out the paths of
//! later lines in the same section that may name the same files, a later line with the same path
//! included (a line without owners only does that, so its files go back to `default`, which asks
//! one person as in the folder-based starter). GitLab sections, whose names may hold
//! spaces, apply side by side. Lines Gitoodo cannot carry over (negation, character classes,
//! escapes, owners that are no login or team, more than [`policy::MAX_RULES`] rules) are listed
//! in the starter as comments (a line without owners in a section whose header owners were
//! skipped is skipped as well) and in [`Import::skipped`] with their line number, while all other
//! rules stay.

use super::policy;
use serde::{Deserialize, Serialize};

/// Where forges look for the code owners file, in the order Gitoodo reads them (the first one
/// found wins).
pub const CANDIDATES: [&str; 6] = [
    ".github/CODEOWNERS",
    "CODEOWNERS",
    "docs/CODEOWNERS",
    ".gitlab/CODEOWNERS",
    ".forgejo/CODEOWNERS",
    ".gitea/CODEOWNERS",
];

/// Why a line of the code owners file did not become a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    /// The path uses syntax the policy cannot express (`!`, `[…]`, `\`, quotes, braces).
    Pattern,
    /// An owner is no `@login` or `@org/team` (an email address, a role like `@@developer`).
    Owner,
    /// The policy already holds [`policy::MAX_RULES`] rules.
    Limit,
}

/// One line of the code owners file that was not carried over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    pub line: usize,
    pub text: String,
    pub reason: SkipReason,
}

/// What the starter took from the code owners file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    /// The file on the default branch, e.g. `.github/CODEOWNERS`.
    pub path: String,
    /// How many rules the starter holds.
    pub rules: usize,
    pub skipped: Vec<Skipped>,
}

/// One readable assignment (or a line without owners, which only takes paths out of earlier ones).
struct Entry {
    line: usize,
    raw: String,
    path: String,
    owners: Vec<String>,
    section: usize,
}

/// The starter policy built from the code owners file at `path` with content `text`, or `None`
/// when no line could become a rule (the caller then shows the folder-based starter). The
/// [`Import`] is returned in both cases so the skipped lines can still be named.
#[must_use]
pub fn starter(path: &str, text: &str) -> (Option<String>, Import) {
    let mut skipped = Vec::new();
    let mut entries: Vec<Entry> = Vec::new();
    let mut section = 0;
    let mut defaults: Vec<String> = Vec::new();
    // The section header's owners could not be carried over: its lines without owners of their
    // own are skipped too, so they take no files out of earlier rules.
    let mut header_skipped = false;
    let mut rules = 0;
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut skip = |reason| {
            skipped.push(Skipped {
                line: number,
                text: trimmed.to_owned(),
                reason,
            });
        };
        if let Some(owners) = section_header(trimmed) {
            section += 1;
            defaults.clear();
            header_skipped = false;
            match logins(&owners) {
                Some(list) => defaults = list,
                None => {
                    header_skipped = true;
                    skip(SkipReason::Owner);
                }
            }
            continue;
        }
        let tokens = words(trimmed);
        let Some((&raw, owners)) = tokens.split_first() else {
            continue;
        };
        let Some(glob) = translate(raw) else {
            skip(SkipReason::Pattern);
            continue;
        };
        let Some(mut owners) = logins(owners) else {
            skip(SkipReason::Owner);
            continue;
        };
        if owners.is_empty() {
            if header_skipped {
                skip(SkipReason::Owner);
                continue;
            }
            owners.clone_from(&defaults);
        }
        if !owners.is_empty() {
            if rules == policy::MAX_RULES {
                skip(SkipReason::Limit);
                continue;
            }
            rules += 1;
        }
        entries.push(Entry {
            line: number,
            raw: raw.to_owned(),
            path: glob,
            owners,
            section,
        });
    }
    let import = Import {
        path: path.to_owned(),
        rules,
        skipped,
    };
    if rules == 0 {
        return (None, import);
    }
    (Some(render(&entries, &import)), import)
}

/// The words of `text` up to an inline comment.
fn words(text: &str) -> Vec<&str> {
    text.split_whitespace()
        .take_while(|t| !t.starts_with('#'))
        .collect()
}

/// The owners of a GitLab section header (`[Docs]`, `^[Development Team][2] @team`; names may
/// hold spaces), `None` for other lines.
fn section_header(line: &str) -> Option<Vec<&str>> {
    let name = line.strip_prefix('^').unwrap_or(line);
    let rest = name.strip_prefix('[')?;
    let close = rest.find(']')?;
    if rest[..close].trim().is_empty() {
        return None;
    }
    let mut tail = &rest[close + 1..];
    if let Some(count) = tail.strip_prefix('[') {
        let end = count.find(']')?;
        if end == 0 || !count[..end].chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        tail = &count[end + 1..];
    }
    if !(tail.is_empty() || tail.starts_with(char::is_whitespace)) {
        return None;
    }
    Some(words(tail))
}

/// The owners as `@login` / `@org/team`, `None` when one of them is neither.
fn logins(owners: &[&str]) -> Option<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for owner in owners {
        let name = owner.strip_prefix('@')?;
        let ok = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
            && !name.starts_with('/')
            && !name.ends_with('/');
        if !ok {
            return None;
        }
        let login = format!("@{name}");
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&login)) {
            out.push(login);
        }
    }
    Some(out)
}

/// The policy glob ([`policy::path_matches`]) naming what the code owners pattern `raw` names,
/// `None` for syntax it cannot express.
fn translate(raw: &str) -> Option<String> {
    if raw.starts_with('!') || raw.contains(['[', ']', '\\', '"', '{', '}']) {
        return None;
    }
    let dir = raw.ends_with('/');
    let core = raw.trim_end_matches('/');
    let rooted = core.starts_with('/');
    let core = core.trim_start_matches('/');
    if core.is_empty() || core == "*" || core == "**" {
        return Some("**".to_owned());
    }
    let mut rest = core;
    let mut deep = false;
    while let Some(next) = rest.strip_prefix("**/") {
        rest = next;
        deep = true;
    }
    if deep {
        if !rest.contains('/') {
            return Some(anywhere(rest, dir));
        }
        let tail = if dir { "/**" } else { "{,/**}" };
        return Some(format!("{{,**/}}{rest}{tail}"));
    }
    if rooted || core.contains('/') {
        return Some(format!("/{core}{}", if dir { "/" } else { "" }));
    }
    Some(anywhere(core, dir))
}

/// A name that may stand in any folder.
fn anywhere(name: &str, dir: bool) -> String {
    if dir && name.contains(['*', '?']) {
        format!("{{,**/}}{name}/**")
    } else {
        name.to_owned()
    }
}

/// Whether the globs `a` and `b` may name a common file; `false` only for two anchored globs
/// whose fixed beginnings part ways.
fn may_overlap(a: &str, b: &str) -> bool {
    let fixed = |p: &str| -> Option<String> {
        let anchored = p.starts_with('/') || (p.contains('/') && !p.starts_with('{'));
        anchored.then(|| {
            p.trim_start_matches('/')
                .chars()
                .take_while(|c| !matches!(c, '*' | '?' | '{'))
                .collect()
        })
    };
    match (fixed(a), fixed(b)) {
        (Some(a), Some(b)) => a.starts_with(&b) || b.starts_with(&a),
        _ => true,
    }
}

fn render(entries: &[Entry], import: &Import) -> String {
    let mut lines = vec![
        "# Approval policy for pull requests (read from the default branch only).".to_owned(),
        "# Starts in `observe`: Gitoodo reports its decision without blocking merges.".to_owned(),
        "# Switch to `mode: enforce` once the rules fit your repository.".to_owned(),
        format!(
            "# Rules taken from {}: one approval from the owners of each line.",
            import.path
        ),
        "# As there, a later line wins: a rule leaves out the paths of later lines.".to_owned(),
    ];
    if !import.skipped.is_empty() {
        lines.push(format!("# Not taken over from {}:", import.path));
        for skip in &import.skipped {
            lines.push(format!("#   line {}: {}", skip.line, skip.text));
        }
    }
    lines.extend([
        "version: 1".to_owned(),
        "mode: observe".to_owned(),
        String::new(),
        "# Files no rule names need one person, so nothing goes in unseen.".to_owned(),
        "default:".to_owned(),
        "  seats: 1".to_owned(),
        "  gitoodo: merges".to_owned(),
        String::new(),
        "rules:".to_owned(),
    ]);
    let quote = |s: &str| format!("\"{s}\"");
    for (index, entry) in entries.iter().enumerate() {
        if entry.owners.is_empty() {
            continue;
        }
        let mut paths = vec![entry.path.clone()];
        let mut dropped = Vec::new();
        for later in &entries[index + 1..] {
            let out = format!("!{}", later.path);
            // The same path later on takes all files: the rule then names none of them.
            if later.section == entry.section
                && may_overlap(&entry.path, &later.path)
                && !paths.contains(&out)
            {
                if paths.len() == policy::MAX_PATHS {
                    dropped.push(later.line.to_string());
                } else {
                    paths.push(out);
                }
            }
        }
        if !dropped.is_empty() {
            lines.push(format!(
                "  # More than {} paths: this rule also covers the files of line(s) {}.",
                policy::MAX_PATHS,
                dropped.join(", ")
            ));
        }
        let paths: Vec<String> = paths.iter().map(|p| quote(p)).collect();
        let from: Vec<String> = entry.owners.iter().map(|o| quote(o)).collect();
        lines.extend([
            format!(
                "  - purpose: \"Code owners of {} ({} line {})\"",
                entry.raw, import.path, entry.line
            ),
            format!("    paths: [{}]", paths.join(", ")),
            "    seats: 1".to_owned(),
            format!("    from: [{}]", from.join(", ")),
        ]);
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::approvals::gaps;

    const FILE: &str = "\
# Code owners

*                    @acme/core
/manual/               @alice @acme/docs   # docs team
*.md                 @alice

/src/billing/        @bob @acme/finance
!/src/billing/gen/   @bob
/src/legacy/
/src/mail/           mail@example.com
";

    fn rule(policy: &policy::Policy, line: usize) -> &policy::Rule {
        policy
            .rules
            .iter()
            .find(|r| r.purpose.ends_with(&format!(" line {line})")))
            .unwrap_or_else(|| panic!("no rule for line {line}"))
    }

    #[test]
    fn every_readable_assignment_becomes_a_rule_in_observe_mode() {
        let (text, import) = starter(".github/CODEOWNERS", FILE);
        let text = text.expect("rules");
        let policy = policy::parse(&text).expect("starter must parse");
        assert_eq!(policy.mode, policy::Mode::Observe);
        assert_eq!(policy.rules.len(), 4);
        assert_eq!(import.rules, 4);

        let docs = rule(&policy, 4);
        assert_eq!(docs.paths, vec!["/manual/", "!*.md"]);
        assert_eq!(docs.outcome.seats, 1);
        assert_eq!(docs.outcome.from, vec!["alice", "acme/docs"]);

        let billing = rule(&policy, 7);
        assert_eq!(billing.outcome.from, vec!["bob", "acme/finance"]);
        assert!(billing.covers("src/billing/pay.rs"));

        // The catch-all leaves out the files later lines own, as the code owners file does.
        let all = rule(&policy, 3);
        assert_eq!(all.outcome.from, vec!["acme/core"]);
        assert!(all.covers("Cargo.toml"));
        assert!(!all.covers("manual/guide.txt"));
        assert!(!all.covers("README.md"));
        assert!(!all.covers("src/billing/pay.rs"));
        // A line without owners frees its files from earlier rules.
        assert!(!all.covers("src/legacy/old.rs"));
        // An untransferable line takes nothing out, so its files keep the earlier owners.
        assert!(all.covers("src/mail/send.rs"));
        // `*.md` is later than `/manual/`, so it owns manual/readme.md.
        assert!(!docs.covers("manual/readme.md"));
        assert!(rule(&policy, 5).covers("manual/readme.md"));
    }

    #[test]
    fn files_no_rule_names_need_one_person() {
        let (text, _) = starter(".github/CODEOWNERS", FILE);
        let policy = policy::parse(&text.unwrap()).unwrap();
        // As the folder-based starter (#2372): nothing goes in unseen, not even `/src/legacy/`.
        assert_eq!(policy.default.as_ref().map(|d| d.seats), Some(1));
        let gaps = gaps::find(&policy, &gaps::Accounts::default());
        assert!(
            !gaps.iter().any(|g| matches!(
                g,
                gaps::Gap::Unreviewed {
                    block: gaps::Block::Default | gaps::Block::NoDefault
                }
            )),
            "{gaps:?}"
        );
    }

    #[test]
    fn lines_of_a_skipped_section_header_keep_their_files_with_earlier_rules() {
        let text = "[Docs] @@maintainer\n/manual/ @alice\n/manual/api/\n";
        let (text, import) = starter(".gitlab/CODEOWNERS", text);
        let lines: Vec<(usize, SkipReason)> =
            import.skipped.iter().map(|s| (s.line, s.reason)).collect();
        assert_eq!(lines, vec![(1, SkipReason::Owner), (3, SkipReason::Owner)]);
        let policy = policy::parse(&text.unwrap()).unwrap();
        let docs = rule(&policy, 2);
        assert_eq!(docs.paths, vec!["/manual/"]);
        assert!(docs.covers("manual/api/x.md"));
    }

    #[test]
    fn untransferable_lines_are_named_and_the_rest_stays() {
        let (text, import) = starter(".github/CODEOWNERS", FILE);
        assert_eq!(
            import.skipped,
            vec![
                Skipped {
                    line: 8,
                    text: "!/src/billing/gen/   @bob".into(),
                    reason: SkipReason::Pattern,
                },
                Skipped {
                    line: 10,
                    text: "/src/mail/           mail@example.com".into(),
                    reason: SkipReason::Owner,
                },
            ]
        );
        let text = text.unwrap();
        assert!(text.contains("#   line 8: !/src/billing/gen/"));
        assert!(text.contains("#   line 10: /src/mail/"));
    }

    #[test]
    fn a_file_without_assignments_yields_no_starter() {
        let (text, import) = starter(
            "CODEOWNERS",
            "# only comments\n\n[a] x\n/src/ @@developer\n",
        );
        assert!(text.is_none());
        assert_eq!(import.rules, 0);
        let lines: Vec<usize> = import.skipped.iter().map(|s| s.line).collect();
        assert_eq!(lines, vec![3, 4]);
        assert!(import.skipped.iter().all(|s| s.reason == SkipReason::Owner));
    }

    #[test]
    fn gitlab_sections_give_default_owners_and_keep_their_own_order() {
        let text = "[Docs] @acme/docs\n/manual/\n\n^[Backend][2] @acme/backend\n/manual/api/\n";
        let (text, _) = starter(".gitlab/CODEOWNERS", text);
        let policy = policy::parse(&text.unwrap()).unwrap();
        assert_eq!(policy.rules.len(), 2);
        let docs = rule(&policy, 2);
        assert_eq!(docs.outcome.from, vec!["acme/docs"]);
        // Sections apply side by side: the later section does not take files out.
        assert!(docs.covers("manual/api/x.md"));
        assert_eq!(rule(&policy, 5).outcome.from, vec!["acme/backend"]);
    }

    #[test]
    fn section_names_may_hold_spaces() {
        let text = "[Docs] @acme/docs\n/manual/\n\n^[Development Team][2] @acme/dev # devs\n/manual/api/\n/src/\n";
        let (text, import) = starter(".gitlab/CODEOWNERS", text);
        assert!(import.skipped.is_empty(), "{:?}", import.skipped);
        let policy = policy::parse(&text.unwrap()).unwrap();
        assert_eq!(policy.rules.len(), 3);
        // The new section does not take files out of the one before.
        assert_eq!(rule(&policy, 2).paths, vec!["/manual/"]);
        assert_eq!(rule(&policy, 5).outcome.from, vec!["acme/dev"]);
        assert_eq!(rule(&policy, 6).outcome.from, vec!["acme/dev"]);
        // A pattern with a character class is still no section header.
        assert!(section_header("[ab].md @x").is_none());
        assert!(section_header("[] @x").is_none());
    }

    #[test]
    fn a_later_line_with_the_same_path_takes_its_files() {
        let (text, _) = starter(
            "CODEOWNERS",
            "/manual/ @a\n/manual/ @b\n/src/legacy/ @x\n/src/legacy/\n",
        );
        let policy = policy::parse(&text.unwrap()).unwrap();
        assert!(!rule(&policy, 1).covers("manual/a.md"));
        assert!(rule(&policy, 2).covers("manual/a.md"));
        assert!(!rule(&policy, 3).covers("src/legacy/old.rs"));
    }

    #[test]
    fn exclusions_beyond_the_path_limit_are_named() {
        let mut text = String::from("* @a\n");
        for i in 0..policy::MAX_PATHS + 1 {
            text.push_str(&format!("/d{i}/\n"));
        }
        let (text, _) = starter("CODEOWNERS", &text);
        let text = text.unwrap();
        // The rule's own path and 99 exclusions fit; lines 101 and 102 do not.
        let (a, b) = (policy::MAX_PATHS + 1, policy::MAX_PATHS + 2);
        assert!(text.contains(&format!("covers the files of line(s) {a}, {b}.")));
        assert!(policy::parse(&text).is_ok());
    }

    #[test]
    fn patterns_keep_their_code_owners_meaning() {
        let cases: [(&str, &[&str], &[&str]); 7] = [
            ("*.js", &["a.js", "src/x/b.js"], &["a.ts"]),
            (
                "manual/",
                &["manual/a.md", "src/manual/b.md"],
                &["documents/a"],
            ),
            (
                "/build/logs/",
                &["build/logs/a", "build/logs/x/y"],
                &["src/build/logs/a"],
            ),
            (
                "manual/*",
                &["manual/a.md"],
                &["manual/x/b.md", "src/manual/a.md"],
            ),
            ("**/logs", &["logs/a", "x/y/logs/b"], &["blogs/a"]),
            (
                "apps/github",
                &["apps/github", "apps/github/x"],
                &["x/apps/github"],
            ),
            ("**/gen/*.rs", &["gen/a.rs", "x/gen/a.rs"], &["gen/x/a.rs"]),
        ];
        for (raw, yes, no) in cases {
            let glob = translate(raw).unwrap();
            for path in yes {
                assert!(
                    policy::path_matches(&glob, path),
                    "{raw} ({glob}) names {path}"
                );
            }
            for path in no {
                assert!(
                    !policy::path_matches(&glob, path),
                    "{raw} ({glob}) leaves {path}"
                );
            }
        }
        assert_eq!(translate("*").as_deref(), Some("**"));
        for raw in ["!x", "[ab].md", "a\\ b", "{a,b}"] {
            assert!(translate(raw).is_none(), "{raw}");
        }
    }

    #[test]
    fn disjoint_folders_do_not_list_each_other() {
        let (text, _) = starter("CODEOWNERS", "/manual/ @a\n/src/ @b\n");
        let policy = policy::parse(&text.unwrap()).unwrap();
        assert_eq!(rule(&policy, 1).paths, vec!["/manual/"]);
    }

    #[test]
    fn more_rules_than_allowed_are_named() {
        let text: String = (0..policy::MAX_RULES + 2)
            .map(|i| format!("/dir{i}/ @a\n"))
            .collect();
        let (text, import) = starter("CODEOWNERS", &text);
        let policy = policy::parse(&text.unwrap()).unwrap();
        assert_eq!(policy.rules.len(), policy::MAX_RULES);
        assert_eq!(import.skipped.len(), 2);
        assert!(import.skipped.iter().all(|s| s.reason == SkipReason::Limit));
    }
}
