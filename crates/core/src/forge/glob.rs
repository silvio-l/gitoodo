//! Glob patterns as Gitea and Forgejo use them for branch protection rule names (separator `/`)
//! and for required status check contexts (no separator): `*` matches any run of characters
//! except the separator, `**` any run including it, `?` one character except the separator,
//! `{a,b}` one of the alternatives (not nested), `\` escapes the next character. Character
//! classes (`[...]`) are taken literally.

/// Whether `pattern` uses any glob syntax (a rule without any is matched by exact name).
#[must_use]
pub fn is_pattern(pattern: &str) -> bool {
    pattern.contains(['*', '?', '{', '\\'])
}

/// Whether `text` matches `pattern`; `separator` is the character `*` and `?` do not cross.
#[must_use]
pub fn matches(pattern: &str, text: &str, separator: Option<char>) -> bool {
    let text: Vec<char> = text.chars().collect();
    alternatives(pattern).iter().any(|p| {
        let p: Vec<char> = p.chars().collect();
        match_from(&p, &text, separator)
    })
}

/// Expands the first `{a,b}` group (recursively for later ones); an unclosed brace is literal.
fn alternatives(pattern: &str) -> Vec<String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 2,
            '{' => {
                let Some(close) = chars[i..].iter().position(|c| *c == '}').map(|p| p + i) else {
                    return vec![pattern.to_owned()];
                };
                let head: String = chars[..i].iter().collect();
                let tail: String = chars[close + 1..].iter().collect();
                let inner: String = chars[i + 1..close].iter().collect();
                return inner
                    .split(',')
                    .flat_map(|alt| alternatives(&format!("{head}{alt}{tail}")))
                    .collect();
            }
            _ => i += 1,
        }
    }
    vec![pattern.to_owned()]
}

fn match_from(p: &[char], t: &[char], sep: Option<char>) -> bool {
    let Some((&first, rest)) = p.split_first() else {
        return t.is_empty();
    };
    match first {
        '*' if rest.first() == Some(&'*') => {
            let rest = &rest[1..];
            (0..=t.len()).any(|skip| match_from(rest, &t[skip..], sep))
        }
        '*' => {
            for skip in 0..=t.len() {
                if match_from(rest, &t[skip..], sep) {
                    return true;
                }
                if skip < t.len() && Some(t[skip]) == sep {
                    return false;
                }
            }
            false
        }
        '?' => t
            .split_first()
            .is_some_and(|(c, tail)| Some(*c) != sep && match_from(rest, tail, sep)),
        '\\' if !rest.is_empty() => t
            .split_first()
            .is_some_and(|(c, tail)| *c == rest[0] && match_from(&rest[1..], tail, sep)),
        literal => t
            .split_first()
            .is_some_and(|(c, tail)| *c == literal && match_from(rest, tail, sep)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_rule_patterns() {
        let sep = Some('/');
        assert!(matches("dev", "dev", sep));
        assert!(!matches("dev", "develop", sep));
        assert!(matches("*", "dev", sep));
        assert!(!matches("*", "release/1.0", sep));
        assert!(matches("release/*", "release/1.0", sep));
        assert!(matches("**", "release/1.0", sep));
        assert!(matches("{main,dev}", "dev", sep));
        assert!(!matches("{main,dev}", "devx", sep));
        assert!(matches("d?v", "dev", sep));
        assert!(matches("de\\*", "de*", sep));
        assert!(!matches("de\\*", "dev", sep));
        assert!(is_pattern("release/*"));
        assert!(!is_pattern("dev"));
    }

    #[test]
    fn status_context_patterns_cross_slashes() {
        assert!(matches("ci/*", "ci/build/linux", None));
        assert!(matches("*", "ci / test (push)", None));
        assert!(!matches("ci/*", "lint", None));
    }
}
