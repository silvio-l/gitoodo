//! The conditions of an `override` (#2135): one line over facts of the pull request, joined with
//! `and` and `or` (`and` binds first). Every fact may be unknown (the review has not finished, or
//! does not run), so a condition answers yes, no or "cannot tell" ([`None`]); the caller then
//! takes the stricter result.
//!
//! ```text
//! review = pass            review != pass          review = fail
//! lines > 200              files <= 3              added >= 10        removed = 0
//! author = @alice          author != @bob          author in [@a, @b] author not in [@a]
//! branch = main            branch != release/*     path = docs/**     path != *.md
//! ```
//!
//! `lines`, `files`, `added`, `removed` and `path` speak about the files of the rule the
//! condition belongs to; `author` holds when one of the pull request's authors matches; `branch`
//! is the branch the pull request merges into (a glob).

use super::Facts;
use crate::forge::glob;

/// A parsed condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    Or(Vec<Condition>),
    And(Vec<Condition>),
    Review { pass: bool, negated: bool },
    Count { what: Count, op: Op, value: u64 },
    Author { logins: Vec<String>, negated: bool },
    Branch { pattern: String, negated: bool },
    Path { pattern: String, negated: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Count {
    /// Added and removed lines.
    Lines,
    Files,
    Added,
    Removed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Op {
    const fn holds(self, left: u64, right: u64) -> bool {
        match self {
            Self::Eq => left == right,
            Self::Ne => left != right,
            Self::Lt => left < right,
            Self::Le => left <= right,
            Self::Gt => left > right,
            Self::Ge => left >= right,
        }
    }
}

/// The files of the rule a condition is evaluated for: path, added and removed lines.
pub type Scope<'a> = &'a [&'a super::FileChange];

/// Reads `text`; the error says what is wrong in words a person can act on.
///
/// # Errors
/// An unknown fact, operator or value.
pub fn parse(text: &str) -> Result<Condition, String> {
    let tokens = tokenize(text)?;
    if tokens.is_empty() {
        return Err("the condition is empty".into());
    }
    let mut ors = Vec::new();
    for part in split_words(&tokens, "or") {
        let mut and_parts = Vec::new();
        for atom in split_words(part, "and") {
            and_parts.push(atom_of(atom)?);
        }
        ors.push(if and_parts.len() == 1 {
            and_parts.remove(0)
        } else {
            Condition::And(and_parts)
        });
    }
    Ok(if ors.len() == 1 {
        ors.remove(0)
    } else {
        Condition::Or(ors)
    })
}

fn split_words<'a>(tokens: &'a [String], word: &str) -> Vec<&'a [String]> {
    tokens
        .split(|t| t.eq_ignore_ascii_case(word))
        .collect::<Vec<_>>()
}

fn tokenize(text: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '[' {
            let mut list = String::new();
            for d in chars.by_ref() {
                list.push(d);
                if d == ']' {
                    break;
                }
            }
            if !list.ends_with(']') {
                return Err("a list `[ … ]` in the condition is not closed".into());
            }
            tokens.push(list);
        } else if matches!(c, '=' | '!' | '<' | '>') {
            let mut op = String::new();
            op.push(c);
            chars.next();
            if chars.peek() == Some(&'=') {
                op.push('=');
                chars.next();
            }
            tokens.push(op);
        } else {
            let mut word = String::new();
            while let Some(&d) = chars.peek() {
                if d.is_whitespace() || matches!(d, '=' | '<' | '>' | '[') {
                    break;
                }
                if d == '!' && chars.clone().nth(1) == Some('=') {
                    break;
                }
                word.push(d);
                chars.next();
            }
            tokens.push(word);
        }
    }
    Ok(tokens)
}

fn op_of(token: &str) -> Option<Op> {
    Some(match token {
        "=" | "==" => Op::Eq,
        "!=" => Op::Ne,
        "<" => Op::Lt,
        "<=" => Op::Le,
        ">" => Op::Gt,
        ">=" => Op::Ge,
        _ => return None,
    })
}

fn equality(token: Option<&String>, fact: &str) -> Result<bool, String> {
    match token.map(String::as_str) {
        Some("=" | "==") => Ok(false),
        Some("!=") => Ok(true),
        Some(other) => Err(format!("`{fact}` takes `=` or `!=`, not `{other}`")),
        None => Err(format!("`{fact}` needs `=` or `!=` and a value")),
    }
}

fn login(text: &str) -> String {
    text.trim()
        .trim_matches(['"', '\''])
        .trim_start_matches('@')
        .to_owned()
}

fn atom_of(tokens: &[String]) -> Result<Condition, String> {
    let Some(fact) = tokens.first() else {
        return Err("`and`/`or` without a condition on one side".into());
    };
    let fact_lower = fact.to_ascii_lowercase();
    let rest = &tokens[1..];
    let value = |at: usize| -> Result<&String, String> {
        rest.get(at)
            .ok_or_else(|| format!("`{fact}` needs a value after the operator"))
    };
    let atom = match fact_lower.as_str() {
        "review" => {
            let negated = equality(rest.first(), "review")?;
            let pass = match value(1)?.to_ascii_lowercase().as_str() {
                "pass" | "passed" => true,
                "fail" | "failed" => false,
                other => {
                    return Err(format!("`review` is `pass` or `fail`, not `{other}`"));
                }
            };
            ensure_end(rest, 2)?;
            Condition::Review { pass, negated }
        }
        "lines" | "files" | "added" | "removed" => {
            let what = match fact_lower.as_str() {
                "lines" => Count::Lines,
                "files" => Count::Files,
                "added" => Count::Added,
                _ => Count::Removed,
            };
            let op = rest
                .first()
                .and_then(|t| op_of(t))
                .ok_or_else(|| format!("`{fact}` needs one of = != < <= > >= and a number"))?;
            let number = value(1)?;
            let value = number
                .parse::<u64>()
                .map_err(|_| format!("`{fact}` compares with a whole number, not `{number}`"))?;
            ensure_end(rest, 2)?;
            Condition::Count { what, op, value }
        }
        "author" => {
            let (negated, list_at) = match rest.first().map(String::as_str) {
                Some("=" | "==") => (false, None),
                Some("!=") => (true, None),
                Some(w) if w.eq_ignore_ascii_case("in") => (false, Some(1)),
                Some(w)
                    if w.eq_ignore_ascii_case("not")
                        && rest.get(1).is_some_and(|t| t.eq_ignore_ascii_case("in")) =>
                {
                    (true, Some(2))
                }
                _ => {
                    return Err("`author` takes `=`, `!=`, `in [ … ]` or `not in [ … ]`".into());
                }
            };
            let (logins, end) = match list_at {
                None => (vec![login(value(1)?)], 2),
                Some(at) => {
                    let list = value(at)?;
                    let Some(inner) = list.strip_prefix('[').and_then(|l| l.strip_suffix(']'))
                    else {
                        return Err("`author in` needs a list like `[@alice, @bob]`".into());
                    };
                    let logins: Vec<String> = inner
                        .split(',')
                        .map(login)
                        .filter(|l| !l.is_empty())
                        .collect();
                    if logins.is_empty() {
                        return Err("the list after `author in` is empty".into());
                    }
                    (logins, at + 1)
                }
            };
            if logins.iter().any(String::is_empty) {
                return Err("`author` needs a login".into());
            }
            ensure_end(rest, end)?;
            Condition::Author { logins, negated }
        }
        "branch" | "path" => {
            let negated = equality(rest.first(), &fact_lower)?;
            let pattern = value(1)?.trim_matches(['"', '\'']).to_owned();
            ensure_end(rest, 2)?;
            if fact_lower == "branch" {
                Condition::Branch { pattern, negated }
            } else {
                Condition::Path { pattern, negated }
            }
        }
        _ => {
            return Err(format!(
                "unknown fact `{fact}`: use review, lines, files, added, removed, author, branch or path"
            ));
        }
    };
    Ok(atom)
}

fn ensure_end(rest: &[String], end: usize) -> Result<(), String> {
    match rest.get(end) {
        None => Ok(()),
        Some(extra) => Err(format!(
            "unexpected `{extra}`: join conditions with `and` or `or`"
        )),
    }
}

impl Condition {
    /// Whether the condition holds for `facts` and the rule's files `scope`; `None` when a fact
    /// it needs is unknown and the rest does not decide it.
    #[must_use]
    pub fn eval(&self, facts: &Facts, scope: Scope<'_>) -> Option<bool> {
        match self {
            Self::Or(parts) => {
                let mut unknown = false;
                for part in parts {
                    match part.eval(facts, scope) {
                        Some(true) => return Some(true),
                        Some(false) => {}
                        None => unknown = true,
                    }
                }
                if unknown { None } else { Some(false) }
            }
            Self::And(parts) => {
                let mut unknown = false;
                for part in parts {
                    match part.eval(facts, scope) {
                        Some(false) => return Some(false),
                        Some(true) => {}
                        None => unknown = true,
                    }
                }
                if unknown { None } else { Some(true) }
            }
            Self::Review { pass, negated } => facts.review.map(|r| (r == *pass) != *negated),
            Self::Count { what, op, value } => {
                let count = match what {
                    Count::Files => scope.len() as u64,
                    Count::Lines => scope.iter().map(|f| f.added + f.removed).sum(),
                    Count::Added => scope.iter().map(|f| f.added).sum(),
                    Count::Removed => scope.iter().map(|f| f.removed).sum(),
                };
                Some(op.holds(count, *value))
            }
            Self::Author { logins, negated } => {
                if facts.authors.is_empty() {
                    return None;
                }
                let any = facts
                    .authors
                    .iter()
                    .any(|a| logins.iter().any(|l| l.eq_ignore_ascii_case(a)));
                Some(any != *negated)
            }
            Self::Branch { pattern, negated } => {
                if facts.branch.is_empty() {
                    return None;
                }
                Some(glob::matches(pattern, &facts.branch, Some('/')) != *negated)
            }
            Self::Path { pattern, negated } => {
                let any = scope.iter().any(|f| {
                    f.paths()
                        .any(|path| super::policy::path_matches(pattern, path))
                });
                Some(any != *negated)
            }
        }
    }

    /// Whether the condition reads the review's result.
    #[must_use]
    pub fn uses_review(&self) -> bool {
        match self {
            Self::Or(parts) | Self::And(parts) => parts.iter().any(Self::uses_review),
            Self::Review { .. } => true,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Facts, FileChange};
    use super::*;

    fn facts(review: Option<bool>) -> Facts {
        Facts {
            files: vec![
                FileChange::new("internal-notes", 120, 4),
                FileChange::new("internal-notes", 3, 1),
            ],
            authors: vec!["alice".into()],
            branch: "main".into(),
            review,
        }
    }

    fn eval(text: &str, review: Option<bool>) -> Option<bool> {
        let facts = facts(review);
        let scope: Vec<&FileChange> = facts.files.iter().collect();
        parse(text).unwrap().eval(&facts, &scope)
    }

    #[test]
    fn path_conditions_include_the_source_of_a_rename() {
        let mut facts = facts(None);
        facts.files[0].old_path = Some("src/billing/report.md".into());
        let scope = [&facts.files[0]];
        for (op, expected) in [("=", true), ("!=", false)] {
            let condition = parse(&format!("path {op} src/billing/**")).unwrap();
            assert_eq!(condition.eval(&facts, &scope), Some(expected));
        }
    }

    #[test]
    fn facts_and_operators() {
        assert_eq!(eval("review = pass", Some(true)), Some(true));
        assert_eq!(eval("review != pass", Some(true)), Some(false));
        assert_eq!(eval("review = fail", Some(false)), Some(true));
        assert_eq!(eval("review = pass", None), None);
        assert_eq!(eval("lines > 100", None), Some(true));
        assert_eq!(eval("lines>=128", None), Some(true));
        assert_eq!(eval("lines > 128", None), Some(false));
        assert_eq!(eval("files = 2", None), Some(true));
        assert_eq!(eval("added < 10", None), Some(false));
        assert_eq!(eval("removed <= 5", None), Some(true));
        assert_eq!(eval("author = @Alice", None), Some(true));
        assert_eq!(eval("author != alice", None), Some(false));
        assert_eq!(eval("author in [@bob, @alice]", None), Some(true));
        assert_eq!(eval("author not in [@bob]", None), Some(true));
        assert_eq!(eval("branch = main", None), Some(true));
        assert_eq!(eval("branch != release/*", None), Some(true));
        assert_eq!(eval("path = internal-notes", None), Some(true));
        assert_eq!(eval("path != *.md", None), Some(false));
    }

    #[test]
    fn unknown_facts_stay_unknown_unless_the_rest_decides() {
        assert_eq!(eval("review = pass and lines < 10", None), Some(false));
        assert_eq!(eval("review = pass and lines > 10", None), None);
        assert_eq!(eval("review = pass or lines > 10", None), Some(true));
        assert_eq!(eval("review = pass or lines < 10", None), None);
        // `and` binds before `or`.
        assert_eq!(
            eval("files = 9 and lines > 1 or branch = main", None),
            Some(true)
        );
        assert!(parse("review = pass or lines > 1").unwrap().uses_review());
        assert!(!parse("lines > 1").unwrap().uses_review());
    }

    #[test]
    fn mistakes_are_explained() {
        for (text, words) in [
            ("", "empty"),
            ("reviews = pass", "unknown fact"),
            ("review = good", "`pass` or `fail`"),
            ("review > pass", "`=` or `!=`"),
            ("lines > many", "whole number"),
            ("lines", "needs one of"),
            ("author in [@a", "not closed"),
            ("author in []", "empty"),
            ("author like @a", "`author` takes"),
            ("lines > 1 files > 2", "unexpected"),
            ("lines > 1 and", "without a condition"),
        ] {
            let err = parse(text).unwrap_err();
            assert!(err.contains(words), "{text:?}: {err}");
        }
    }
}
