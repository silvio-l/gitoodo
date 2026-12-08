//! Reads prompts from files (#1820): this app's own export (JSON, Markdown), the JSON and CSV
//! files prompt collections and snippet tools write, the command files coding agents read (a
//! Markdown file with front matter, or TOML with a `prompt` key) and plain text or Markdown, one
//! prompt per file. Nothing here touches the disk: the caller reads the file and hands over its
//! name and content.

use super::{Draft, MAX_PROMPTS};
use serde::Serialize;
use serde_json::{Map, Value};

/// Largest file an import reads, in bytes.
pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

/// Marker line of this app's Markdown export; a file with it holds many prompts.
pub const MARKDOWN_MARKER: &str = "<!-- gitoodo-prompts v1 -->";
/// `format` value of this app's JSON export.
pub const JSON_FORMAT: &str = "gitoodo-prompts";

/// Why a file gave no prompts; the app words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileProblem {
    /// Larger than `MAX_FILE_BYTES`.
    TooLarge,
    /// Not UTF-8 text (an image, a binary).
    NotText,
    /// Its JSON, CSV or TOML could not be read.
    Broken,
    /// Readable, but nothing in it looks like a prompt.
    NoPrompts,
    /// The file could not be read.
    Unreadable,
}

/// Keys that name a prompt, in the order they are tried.
const TITLE_KEYS: &[&str] = &[
    "title",
    "name",
    "act",
    "label",
    "trigger",
    "command",
    "shortcut",
    "abbreviation",
    "keyword",
    "description",
];
/// Keys that hold a prompt's text, in the order they are tried.
const TEXT_KEYS: &[&str] = &[
    "text",
    "prompt",
    "content",
    "body",
    "template",
    "snippet",
    "replace",
    "message",
    "instructions",
    "value",
];
/// Keys that hold tags or a category.
const TAG_KEYS: &[&str] = &[
    "tags",
    "labels",
    "categories",
    "category",
    "folder",
    "group",
];
/// Keys under which a file keeps its list of prompts.
const LIST_KEYS: &[&str] = &[
    "prompts",
    "items",
    "snippets",
    "templates",
    "entries",
    "matches",
    "commands",
    "data",
    "list",
];

/// Text content of a file: UTF-8 without a byte order mark.
///
/// # Errors
/// `NotText` when the bytes are no UTF-8 text.
pub fn decode(bytes: &[u8]) -> Result<String, FileProblem> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| FileProblem::NotText)?;
    if text.contains('\0') {
        return Err(FileProblem::NotText);
    }
    Ok(text.replace("\r\n", "\n"))
}

/// The prompts in a file named `name` (only its extension and stem are looked at).
///
/// # Errors
/// The file's format could not be read or it holds no prompt.
pub fn parse(name: &str, content: &str) -> Result<Vec<Draft>, FileProblem> {
    let (stem, ext) = split_name(name);
    let found = match ext.as_str() {
        "json" => parse_json(&stem, content)?,
        "csv" => parse_table(content, ','),
        "tsv" => parse_table(content, '\t'),
        "toml" => parse_toml(&stem, content)?,
        "md" | "markdown" | "txt" | "text" | "prompt" | "mdc" | "" => parse_text(&stem, content),
        _ => {
            let trimmed = content.trim_start();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                parse_json(&stem, content)?
            } else {
                parse_text(&stem, content)
            }
        }
    };
    let found: Vec<Draft> = found
        .into_iter()
        .filter(|d| !d.text.trim().is_empty())
        .take(MAX_PROMPTS)
        .collect();
    if found.is_empty() {
        return Err(FileProblem::NoPrompts);
    }
    Ok(found)
}

/// File stem and lower-case extension of a file name or path.
fn split_name(name: &str) -> (String, String) {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => (stem.to_owned(), ext.to_lowercase()),
        _ => (base.to_owned(), String::new()),
    }
}

fn parse_json(stem: &str, content: &str) -> Result<Vec<Draft>, FileProblem> {
    let value: Value = serde_json::from_str(content).map_err(|_| FileProblem::Broken)?;
    Ok(from_value(stem, &value))
}

fn parse_toml(stem: &str, content: &str) -> Result<Vec<Draft>, FileProblem> {
    let table: toml::Table = toml::from_str(content).map_err(|_| FileProblem::Broken)?;
    let value = serde_json::to_value(table).map_err(|_| FileProblem::Broken)?;
    Ok(from_value(stem, &value))
}

/// Prompts in a JSON (or TOML) value: a list, a list under a known key, a map of names to texts
/// or objects, or one prompt object. A single prompt without a title is named by `stem`.
fn from_value(stem: &str, value: &Value) -> Vec<Draft> {
    match value {
        Value::Array(items) => from_list(items),
        Value::Object(map) => {
            if let Some(items) = LIST_KEYS
                .iter()
                .find_map(|key| lookup(map, key).and_then(Value::as_array))
            {
                return from_list(items);
            }
            if let Some(mut one) = from_object(map, None) {
                // One prompt per file (an agent's command file): its name, as for Markdown, unless
                // the file names a title itself.
                one.title =
                    first_string(map, &["title", "name"]).unwrap_or_else(|| stem.to_owned());
                return vec![one];
            }
            from_named(map)
        }
        Value::String(text) => vec![Draft {
            title: stem.to_owned(),
            text: text.clone(),
            tags: vec![],
        }],
        _ => vec![],
    }
}

/// A map of names to texts (`{"Review": "Check …"}`) or to prompt objects.
fn from_named(map: &Map<String, Value>) -> Vec<Draft> {
    let mut out = Vec::new();
    for (name, value) in map {
        match value {
            Value::String(text) => out.push(Draft {
                title: name.clone(),
                text: text.clone(),
                tags: vec![],
            }),
            Value::Object(inner) => {
                if let Some(found) = from_object(inner, Some(name)) {
                    out.push(found);
                } else if let Some(items) = LIST_KEYS
                    .iter()
                    .find_map(|key| lookup(inner, key).and_then(Value::as_array))
                {
                    // A folder of a snippet tool: its name becomes a tag of its prompts.
                    out.extend(from_list(items).into_iter().map(|mut d| {
                        if !d.tags.iter().any(|t| t == name) {
                            d.tags.push(name.clone());
                        }
                        d
                    }));
                }
            }
            _ => {}
        }
    }
    out
}

fn from_list(items: &[Value]) -> Vec<Draft> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(Draft {
                title: String::new(),
                text: text.clone(),
                tags: vec![],
            }),
            Value::Object(map) => {
                if let Some(found) = from_object(map, None) {
                    out.push(found);
                } else if let Some(inner) = LIST_KEYS
                    .iter()
                    .find_map(|key| lookup(map, key).and_then(Value::as_array))
                {
                    // A nested group (folder): its name becomes a tag.
                    let group = first_string(map, TITLE_KEYS);
                    out.extend(from_list(inner).into_iter().map(|mut d| {
                        if let Some(group) = &group {
                            d.tags.push(group.clone());
                        }
                        d
                    }));
                }
            }
            _ => {}
        }
    }
    out
}

/// A value under `key`, matched without regard to case.
fn lookup<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    map.get(key).or_else(|| {
        map.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    })
}

fn first_string(map: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        lookup(map, key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    })
}

/// One prompt object: its text under a known key, its title (or `name`) and tags.
fn from_object(map: &Map<String, Value>, name: Option<&str>) -> Option<Draft> {
    let text_key = TEXT_KEYS
        .iter()
        .find(|key| lookup(map, key).and_then(Value::as_str).is_some())?;
    let text = lookup(map, text_key)?.as_str()?.to_owned();
    // The text's own key never names it ("prompt" may also be read as a title key elsewhere).
    let title_keys: Vec<&str> = TITLE_KEYS
        .iter()
        .copied()
        .filter(|k| k != text_key)
        .collect();
    let title = first_string(map, &title_keys)
        .or_else(|| name.map(str::to_owned))
        .unwrap_or_default();
    Some(Draft {
        title,
        text,
        tags: tags_of(map),
    })
}

fn tags_of(map: &Map<String, Value>) -> Vec<String> {
    let mut tags = Vec::new();
    for key in TAG_KEYS {
        match lookup(map, key) {
            Some(Value::String(s)) => tags.extend(split_tags(s)),
            Some(Value::Array(items)) => {
                tags.extend(items.iter().filter_map(Value::as_str).map(str::to_owned));
            }
            _ => {}
        }
    }
    tags
}

fn split_tags(s: &str) -> Vec<String> {
    s.split([',', ';', '|'])
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
        .collect()
}

/// Rows of a CSV or TSV text (RFC 4180: quoted fields may hold separators, quotes and newlines).
fn rows(content: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = content.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            quoted = true;
        } else if c == sep {
            row.push(std::mem::take(&mut field));
        } else if c == '\n' {
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else if c != '\r' {
            field.push(c);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|f| !f.trim().is_empty()));
    rows
}

fn column(header: &[String], keys: &[&str]) -> Option<usize> {
    keys.iter().find_map(|key| {
        header
            .iter()
            .position(|h| h.trim().eq_ignore_ascii_case(key))
    })
}

/// A table with a header row naming its columns; without a known text column the last column is
/// the text and the first (of two or more) the title.
fn parse_table(content: &str, sep: char) -> Vec<Draft> {
    let rows = rows(content, sep);
    let Some(header) = rows.first() else {
        return vec![];
    };
    let (text_at, title_at, tags_at, body) = match column(header, TEXT_KEYS) {
        Some(text_at) => {
            let title_keys: Vec<&str> = TITLE_KEYS
                .iter()
                .copied()
                .filter(|k| !header[text_at].trim().eq_ignore_ascii_case(k))
                .collect();
            (
                text_at,
                column(header, &title_keys),
                column(header, TAG_KEYS),
                &rows[1..],
            )
        }
        None => {
            let last = header.len().saturating_sub(1);
            (last, (last > 0).then_some(0), None, &rows[..])
        }
    };
    body.iter()
        .filter_map(|row| {
            let text = row.get(text_at)?.clone();
            let field = |at: Option<usize>| {
                at.and_then(|i| row.get(i))
                    .map(|s| s.trim().to_owned())
                    .unwrap_or_default()
            };
            Some(Draft {
                title: field(title_at),
                text,
                tags: split_tags(&field(tags_at)),
            })
        })
        .collect()
}

/// Front matter at the start of a Markdown file: its simple `key: value` lines (lists in `[a, b]`
/// or as `- item` lines) and the text after it.
fn front_matter(content: &str) -> (Vec<(String, Vec<String>)>, &str) {
    let Some(rest) = content.strip_prefix("---\n") else {
        return (vec![], content);
    };
    let Some(end) = rest.find("\n---\n").map(|at| (at, at + 5)).or_else(|| {
        rest.strip_suffix("\n---")
            .map(|head| (head.len(), rest.len()))
    }) else {
        return (vec![], content);
    };
    let mut fields: Vec<(String, Vec<String>)> = Vec::new();
    for line in rest[..end.0].lines() {
        let trimmed = line.trim();
        if let Some(item) = trimmed.strip_prefix("- ") {
            if let Some((_, values)) = fields.last_mut() {
                values.push(unquote(item));
            }
            continue;
        }
        let Some((key, value)) = trimmed.split_once(':') else {
            continue;
        };
        let value = value.trim();
        let values = if let Some(list) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
            list.split(',')
                .map(unquote)
                .filter(|v| !v.is_empty())
                .collect()
        } else if value.is_empty() {
            vec![]
        } else {
            vec![unquote(value)]
        };
        fields.push((key.trim().to_lowercase(), values));
    }
    (fields, &rest[end.1..])
}

fn unquote(value: &str) -> String {
    let v = value.trim();
    v.strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .or_else(|| v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
        .unwrap_or(v)
        .to_owned()
}

/// A Markdown or text file: this app's export holds many prompts; any other file is one prompt,
/// named by its front matter's title or else by the file name.
fn parse_text(stem: &str, content: &str) -> Vec<Draft> {
    if content.trim_start().starts_with(MARKDOWN_MARKER) {
        return parse_collection(content);
    }
    let (fields, body) = front_matter(content);
    let field = |keys: &[&str]| {
        keys.iter().find_map(|key| {
            fields
                .iter()
                .find(|(k, _)| k == key)
                .and_then(|(_, v)| v.first().cloned())
                .filter(|v| !v.is_empty())
        })
    };
    let title = field(&["title", "name"]).unwrap_or_else(|| stem.to_owned());
    let tags = fields
        .iter()
        .filter(|(k, _)| TAG_KEYS.contains(&k.as_str()))
        .flat_map(|(_, v)| v.iter().flat_map(|t| split_tags(t)))
        .collect();
    vec![Draft {
        title,
        text: body.trim_matches('\n').to_owned(),
        tags,
    }]
}

/// The fence a line opens: its character and length (three or more backticks or tildes).
fn fence(line: &str) -> Option<(char, usize)> {
    let c = line.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let len = line.chars().take_while(|&x| x == c).count();
    (len >= 3).then_some((c, len))
}

/// This app's Markdown export: `## Title`, an optional `<!-- tags: … -->` line and the text in a
/// fenced block (or, edited by hand, as the section's plain text).
fn parse_collection(content: &str) -> Vec<Draft> {
    struct Entry {
        title: String,
        tags: Vec<String>,
        plain: Vec<String>,
        fenced: Option<Vec<String>>,
    }
    let mut out: Vec<Entry> = Vec::new();
    let mut open: Option<(char, usize)> = None;
    for line in content.lines() {
        if let Some((c, len)) = open {
            let closes = fence(line).is_some_and(|(x, n)| x == c && n >= len)
                && line.trim_end().chars().all(|x| x == c);
            if closes {
                open = None;
            } else if let Some(Entry {
                fenced: Some(lines),
                ..
            }) = out.last_mut()
            {
                lines.push(line.to_owned());
            }
            continue;
        }
        if let Some(title) = line.strip_prefix("## ") {
            out.push(Entry {
                title: title.trim().to_owned(),
                tags: vec![],
                plain: vec![],
                fenced: None,
            });
            continue;
        }
        let Some(entry) = out.last_mut() else {
            continue;
        };
        if let Some(tags) = line
            .trim()
            .strip_prefix("<!-- tags:")
            .and_then(|t| t.strip_suffix("-->"))
        {
            entry.tags = split_tags(tags);
        } else if let Some(found) = fence(line) {
            open = Some(found);
            if entry.fenced.is_none() {
                entry.fenced = Some(vec![]);
            }
        } else {
            entry.plain.push(line.to_owned());
        }
    }
    out.into_iter()
        .map(|e| Draft {
            title: e.title,
            text: e
                .fenced
                .unwrap_or(e.plain)
                .join("\n")
                .trim_matches('\n')
                .to_owned(),
            tags: e.tags,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(found: &[Draft]) -> Vec<&str> {
        found.iter().map(|d| d.title.as_str()).collect()
    }

    #[test]
    fn plain_text_is_one_prompt_named_by_the_file() {
        let found = parse("notes/fix-tests.txt", "\nRun the tests and fix them.\n").unwrap();
        assert_eq!(titles(&found), ["fix-tests"]);
        assert_eq!(found[0].text, "Run the tests and fix them.");
    }

    #[test]
    fn agent_command_markdown_uses_front_matter() {
        let file = "---\ndescription: Review a pull request\ntags: [review, git]\n---\n\nReview $ARGUMENTS carefully.\n";
        let found = parse("review.md", file).unwrap();
        assert_eq!(titles(&found), ["review"]);
        assert_eq!(found[0].text, "Review $ARGUMENTS carefully.");
        assert_eq!(found[0].tags, ["review", "git"]);
        let named = parse(
            "x.md",
            "---\ntitle: \"Named\"\ntags:\n  - a\n  - b\n---\nBody",
        )
        .unwrap();
        assert_eq!(titles(&named), ["Named"]);
        assert_eq!(named[0].tags, ["a", "b"]);
    }

    #[test]
    fn agent_command_toml_reads_the_prompt_key() {
        let file =
            "description = \"Plan a change\"\nprompt = \"\"\"\nPlan it step by step.\n\"\"\"\n";
        let found = parse("plan.toml", file).unwrap();
        assert_eq!(titles(&found), ["plan"]);
        assert_eq!(found[0].text.trim(), "Plan it step by step.");
    }

    #[test]
    fn json_lists_maps_and_folders() {
        let list = r#"[{"act":"Linux Terminal","prompt":"Act as a terminal"},"Bare text"]"#;
        let found = parse("a.json", list).unwrap();
        assert_eq!(titles(&found), ["Linux Terminal", ""]);
        let wrapped = r#"{"prompts":[{"name":"A","content":"x","tags":["t"]}]}"#;
        let found = parse("b.json", wrapped).unwrap();
        assert_eq!(found[0].tags, ["t"]);
        let named = r#"{"Review":"Check it","Plan":{"text":"Plan it","category":"work"}}"#;
        let found = parse("c.json", named).unwrap();
        assert_eq!(found.len(), 2);
        assert!(
            found
                .iter()
                .any(|d| d.title == "Plan" && d.tags == ["work"])
        );
        let folders =
            r#"[{"name":"Git","snippets":[{"title":"Commit","snippet":"Write a commit"}]}]"#;
        let found = parse("d.json", folders).unwrap();
        assert_eq!(titles(&found), ["Commit"]);
        assert_eq!(found[0].tags, ["Git"]);
        let expander = r#"{"matches":[{"trigger":":fix","replace":"Fix the bug"}]}"#;
        assert_eq!(titles(&parse("e.json", expander).unwrap()), [":fix"]);
    }

    #[test]
    fn json_problems_are_named() {
        assert_eq!(parse("a.json", "{nope"), Err(FileProblem::Broken));
        assert_eq!(parse("a.json", r#"{"x":1}"#), Err(FileProblem::NoPrompts));
        assert_eq!(parse("a.txt", "  \n"), Err(FileProblem::NoPrompts));
    }

    #[test]
    fn csv_with_header_quotes_and_newlines() {
        let file = "\"act\",\"prompt\",\"tags\"\n\"Reviewer\",\"Say \"\"hi\"\",\nthen review\",\"a; b\"\nPlain,Text,\n";
        let found = parse("prompts.csv", file).unwrap();
        assert_eq!(titles(&found), ["Reviewer", "Plain"]);
        assert_eq!(found[0].text, "Say \"hi\",\nthen review");
        assert_eq!(found[0].tags, ["a", "b"]);
        let headless = parse("x.tsv", "One\tFirst text\nTwo\tSecond text\n").unwrap();
        assert_eq!(titles(&headless), ["One", "Two"]);
        assert_eq!(headless[1].text, "Second text");
    }

    #[test]
    fn own_markdown_export_reads_back() {
        let file = format!(
            "{MARKDOWN_MARKER}\n# Prompts\n\n## First\n<!-- tags: a, b -->\n\n````text\nUse ```code```\n## not a heading\n````\n\n## Second\n\nPlain body\n"
        );
        let found = parse("lib.md", &file).unwrap();
        assert_eq!(titles(&found), ["First", "Second"]);
        assert_eq!(found[0].text, "Use ```code```\n## not a heading");
        assert_eq!(found[0].tags, ["a", "b"]);
        assert_eq!(found[1].text, "Plain body");
    }

    #[test]
    fn decode_refuses_binary_and_strips_bom() {
        assert_eq!(decode(&[0xEF, 0xBB, 0xBF, b'h', b'i']).unwrap(), "hi");
        assert_eq!(decode(&[0xFF, 0xFE, 0x00]), Err(FileProblem::NotText));
    }
}
