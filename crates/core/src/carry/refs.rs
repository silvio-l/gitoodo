//! References read out of carried texts (scripts, hook commands, instructions): paths below the
//! home folder, the commands a line runs, the files a script sources and the variables it reads.
//! Plain text scanning, no shell is run; whatever is found is checked against the file system
//! before anything is carried.

/// The ways a text names the home folder, besides its absolute path.
const HOME_TOKENS: [&str; 6] = [
    "$HOME/",
    "${HOME}/",
    "~/",
    "$env:USERPROFILE\\",
    "%USERPROFILE%\\",
    "$USERPROFILE/",
];

/// Characters that end a path in a text.
fn path_end(c: char) -> bool {
    c.is_whitespace() || "\"'`)(;|&<>,}{][*?".contains(c)
}

/// The spellings of `home` in a text: as given, with `/` for `\` and the other way round.
#[must_use]
pub fn home_spellings(home: &str) -> Vec<String> {
    let home = home.trim_end_matches(['/', '\\']);
    let mut out = vec![format!("{home}/"), format!("{home}\\")];
    let slashed = home.replace('\\', "/");
    out.push(format!("{slashed}/"));
    let back = home.replace('/', "\\");
    out.push(format!("{back}\\"));
    out.sort();
    out.dedup();
    out.retain(|s| s.len() > 2);
    out
}

/// A reference to a path below the home folder: where it starts and ends in the text and its
/// home-relative path (`/` separated).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HomeRef {
    pub start: usize,
    pub end: usize,
    pub rel: String,
}

/// Every reference to a path below `home` in `text` (`$HOME/x`, `${HOME}/x`, `~/x`, the
/// absolute home path, `%USERPROFILE%\x`), in order. `~` counts only at the start of a word.
#[must_use]
pub fn home_refs(text: &str, home: &str) -> Vec<HomeRef> {
    let mut tokens: Vec<String> = HOME_TOKENS.iter().map(|t| (*t).to_owned()).collect();
    tokens.extend(home_spellings(home));
    let mut found: Vec<HomeRef> = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let hit = tokens
            .iter()
            .filter(|t| rest.starts_with(t.as_str()))
            .max_by_key(|t| t.len());
        let Some(token) = hit else {
            at += rest.chars().next().map_or(1, char::len_utf8);
            continue;
        };
        if token == "~/" {
            let before = text[..at].chars().next_back();
            if before.is_some_and(|c| !(c.is_whitespace() || "\"'=:(`".contains(c))) {
                at += 1;
                continue;
            }
        }
        let path_start = at + token.len();
        let len = text[path_start..]
            .find(path_end)
            .unwrap_or(text.len() - path_start);
        let raw = &text[path_start..path_start + len];
        let rel = raw
            .replace('\\', "/")
            .trim_end_matches(['.', ':', '/'])
            .to_owned();
        let end = path_start + raw.trim_end_matches(['.', ':', '/', '\\']).len();
        if super::safe_rel(&rel) {
            found.push(HomeRef {
                start: at,
                end,
                rel,
            });
        }
        at = path_start + len.max(1);
    }
    found
}

/// The home-relative paths of [`home_refs`].
#[must_use]
pub fn home_paths(text: &str, home: &str) -> Vec<String> {
    let mut out: Vec<String> = home_refs(text, home).into_iter().map(|r| r.rel).collect();
    out.sort();
    out.dedup();
    out
}

/// Words that start a command without being the command.
const PREFIX_WORDS: [&str; 16] = [
    "if", "then", "do", "else", "elif", "while", "until", "!", "exec", "command", "env", "time",
    "nohup", "sudo", "{", "xargs",
];

/// The names of the programs `text` runs: the first word of each command (after `|`, `&&`,
/// `||`, `;`, `$(`, a backtick or `(`), with leading `NAME=value` assignments and words such
/// as `if` or `exec` skipped. Only plain names count, not paths. For Markdown (`markdown`),
/// only code spans and fenced blocks are read.
#[must_use]
pub fn commands(text: &str, markdown: bool) -> Vec<String> {
    let code = if markdown {
        markdown_code(text)
    } else {
        text.to_owned()
    };
    let mut out: Vec<String> = Vec::new();
    for line in code.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let line = line.split(" #").next().unwrap_or(line);
        let mut parts = vec![line.to_owned()];
        for sep in ["&&", "||", "|", ";", "$(", "`", "("] {
            parts = parts
                .iter()
                .flat_map(|p| p.split(sep).map(str::to_owned).collect::<Vec<_>>())
                .collect();
        }
        for part in parts {
            if let Some(name) = first_command(&part) {
                out.push(name);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn first_command(part: &str) -> Option<String> {
    for word in part.split_whitespace() {
        let word = word.trim_matches(|c| c == '"' || c == '\'');
        // `command -v x`, `env -i x`: the option belongs to the prefix word.
        if word.is_empty() || PREFIX_WORDS.contains(&word) || word.starts_with('-') {
            continue;
        }
        if word.contains('=') && !word.starts_with('=') {
            continue;
        }
        let plain = word.len() <= 64
            && word
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c))
            && word.chars().next().is_some_and(|c| c.is_ascii_alphabetic());
        return plain.then(|| word.to_owned());
    }
    None
}

/// The code of a Markdown text: inline code spans and fenced blocks, one per line.
fn markdown_code(text: &str) -> String {
    let mut out = String::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let mut parts = line.split('`');
        parts.next();
        while let Some(code) = parts.next() {
            out.push_str(code);
            out.push('\n');
            parts.next();
        }
    }
    out
}

/// The words a script sources (`. file`, `source file`), as written.
#[must_use]
pub fn sourced(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        for part in line.split(['&', '|', ';']) {
            let mut words = part.split_whitespace();
            while let Some(word) = words.next() {
                if word == "." || word == "source" {
                    if let Some(file) = words.next() {
                        out.push(file.trim_matches(|c| c == '"' || c == '\'').to_owned());
                    }
                    break;
                }
                if !(word.contains('=') || PREFIX_WORDS.contains(&word) || word == "set") {
                    break;
                }
                if word == "set" {
                    // `set -a; . file`: the option word follows.
                    words.next();
                }
            }
        }
    }
    out
}

/// The environment variables `text` reads: `$NAME`, `${NAME…}`, `$env:NAME`, `%NAME%`,
/// `os.environ["NAME"]`, `os.getenv("NAME")`, `process.env.NAME`, `ENV["NAME"]`.
#[must_use]
pub fn variables(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let name_at = |s: &str| -> Option<String> {
        let name: String = s
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        (!name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit())).then_some(name)
    };
    for (marker, skip) in [
        ("${", 2),
        ("$env:", 5),
        ("process.env.", 12),
        ("os.environ[\"", 12),
        ("os.environ['", 12),
        ("os.environ.get(\"", 16),
        ("os.environ.get('", 16),
        ("os.getenv(\"", 11),
        ("os.getenv('", 11),
        ("ENV[\"", 5),
        ("ENV['", 5),
        ("%", 1),
        ("$", 1),
    ] {
        let mut from = 0;
        while let Some(at) = text[from..].find(marker) {
            let start = from + at + skip;
            if let Some(name) = name_at(&text[start..]) {
                let closed = marker != "%" || text[start + name.len()..].starts_with('%');
                if closed {
                    out.push(name);
                }
            }
            from = from + at + marker.len();
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The program a script starts with (`#!/bin/sh` → `/bin/sh`, `#!/usr/bin/env -S bash -e` →
/// `bash`); `None` without a `#!` line.
#[must_use]
pub fn interpreter(text: &str) -> Option<String> {
    let line = text.lines().next()?.strip_prefix("#!")?.trim();
    let mut words = line.split_whitespace();
    let first = words.next()?;
    if first.ends_with("/env") || first == "env" {
        return words
            .find(|w| !w.starts_with('-') && !w.contains('='))
            .map(str::to_owned);
    }
    Some(first.to_owned())
}

/// The program a hook command line runs first (assignments skipped), as written.
#[must_use]
pub fn command_program(command: &str) -> Option<String> {
    command
        .split_whitespace()
        .map(|w| w.trim_matches(|c| c == '"' || c == '\''))
        .find(|w| !w.is_empty() && !(w.contains('=') && !w.starts_with('/')) && *w != "exec")
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_references_in_every_spelling() {
        let text = r#"mode=full; [ -f "$HOME/.git-hooks/config-hook.sh" ] && . "${HOME}/.claude/hooks/lib/py.sh"
run ~/.claude/bin/labctl; cat /Users/a/.config/x.env, a~/not
C:\Users\a\.git-hooks\pre-push %USERPROFILE%\bin\tool.ps1"#;
        let mut paths = home_paths(text, "/Users/a");
        paths.extend(home_paths(text, r"C:\Users\a"));
        for want in [
            ".git-hooks/config-hook.sh",
            ".claude/hooks/lib/py.sh",
            ".claude/bin/labctl",
            ".config/x.env",
            ".git-hooks/pre-push",
            "bin/tool.ps1",
        ] {
            assert!(paths.iter().any(|p| p == want), "{want} in {paths:?}");
        }
        assert!(!paths.iter().any(|p| p == "not"));
    }

    #[test]
    fn commands_sources_and_variables() {
        let script = "#!/bin/sh\nX=1 gitleaks git --staged || exit 1\nif command -v tea >/dev/null; then tea issues; fi\nset -a; . \"$HOME/.config/f/claude.env\"; set +a\ncurl -H \"Authorization: token ${FORGEJO_TOKEN:-}\" $API_URL | jq .x\n";
        let cmds = commands(script, false);
        for want in ["gitleaks", "tea", "curl", "jq", "exit"] {
            assert!(cmds.iter().any(|c| c == want), "{want} in {cmds:?}");
        }
        assert_eq!(sourced(script), vec!["$HOME/.config/f/claude.env"]);
        let vars = variables(script);
        assert!(vars.contains(&"FORGEJO_TOKEN".to_owned()));
        assert!(vars.contains(&"API_URL".to_owned()));
        let md = "Run `labctl ssh ubu` first.\n```sh\ngh pr list\n```\nNo code here: rm";
        assert_eq!(commands(md, true), vec!["gh", "labctl"]);
        assert_eq!(
            interpreter("#!/usr/bin/env -S bash -e\n").as_deref(),
            Some("bash")
        );
        assert_eq!(interpreter("#!/bin/sh\n").as_deref(), Some("/bin/sh"));
        assert_eq!(
            command_program("_GUARDS_CONFIG_HOOK=1 sh \"$HOME/.git-hooks/pre-commit\"").as_deref(),
            Some("sh")
        );
    }
}
