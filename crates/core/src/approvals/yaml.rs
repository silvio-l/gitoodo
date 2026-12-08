//! The part of YAML the approval policy uses (#2135), read with the line of every value so a
//! mistake is reported as "line 12: …": block mappings and lists by indentation, flow lists on
//! one line (`[a, "b"]`), plain, `"double"` and `'single'` quoted scalars and `#` comments.
//! Anything beyond that (anchors, tags, block scalars `|`/`>`, flow mappings, tabs in the
//! indentation, several documents) is refused with its line instead of being guessed.

/// A value with the line (1-based) it starts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub line: usize,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A scalar; `quoted` when it was written in quotes (never a number or a word then).
    Scalar {
        text: String,
        quoted: bool,
    },
    List(Vec<Node>),
    /// Keys in their order, each with its line.
    Map(Vec<(String, usize, Node)>),
    /// A key without a value (`key:` with nothing below).
    Empty,
}

/// Why the text could not be read, at `line`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlError {
    pub line: usize,
    pub message: String,
}

fn fail<T>(line: usize, message: impl Into<String>) -> Result<T, YamlError> {
    Err(YamlError {
        line,
        message: message.into(),
    })
}

#[derive(Debug, Clone)]
struct Line {
    number: usize,
    indent: usize,
    text: String,
}

/// Reads `source`. An empty document is [`Value::Empty`] at line 1.
///
/// # Errors
/// The first construct outside the supported part, or a broken indentation.
pub fn parse(source: &str) -> Result<Node, YamlError> {
    let mut lines = Vec::new();
    for (index, raw) in source.lines().enumerate() {
        let number = index + 1;
        let text = strip_comment(raw, number)?;
        if text.trim().is_empty() {
            continue;
        }
        let lead: String = text.chars().take_while(|c| c.is_whitespace()).collect();
        if lead.contains('\t') {
            return fail(number, "tabs are not allowed for indentation; use spaces");
        }
        let trimmed = text.trim().to_owned();
        if trimmed == "---" && lines.is_empty() {
            continue;
        }
        if trimmed == "---" || trimmed == "..." {
            return fail(number, "only one document is allowed in the file");
        }
        lines.push(Line {
            number,
            indent: lead.chars().count(),
            text: trimmed,
        });
    }
    if lines.is_empty() {
        return Ok(Node {
            line: 1,
            value: Value::Empty,
        });
    }
    let mut reader = Reader { lines, at: 0 };
    let indent = reader.lines[0].indent;
    let node = reader.block(indent)?;
    if let Some(rest) = reader.lines.get(reader.at) {
        return fail(
            rest.number,
            "this line is indented differently from the lines above it",
        );
    }
    Ok(node)
}

/// The line without its comment: `#` at the start or after a space, outside quotes.
fn strip_comment(raw: &str, number: usize) -> Result<String, YamlError> {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    let mut previous = ' ';
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match quote {
            Some('"') if c == '\\' => {
                out.push(c);
                if let Some(next) = chars.next() {
                    out.push(next);
                }
                previous = 'x';
                continue;
            }
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '#' && previous.is_whitespace() => break,
            None if (c == '"' || c == '\'') && starts_value(&out) => quote = Some(c),
            None => {}
        }
        out.push(c);
        previous = c;
    }
    if quote.is_some() {
        return fail(number, "a quote is not closed on this line");
    }
    Ok(out)
}

/// Whether a quote at the end of `before` starts a scalar (after indentation, `- `, `: `, `[`,
/// `,`), so an apostrophe inside a plain word is no quote.
fn starts_value(before: &str) -> bool {
    let t = before.trim_end();
    t.is_empty() || t.ends_with(':') || t.ends_with('-') || t.ends_with('[') || t.ends_with(',')
}

struct Reader {
    lines: Vec<Line>,
    at: usize,
}

impl Reader {
    fn peek(&self) -> Option<&Line> {
        self.lines.get(self.at)
    }

    /// The block that starts at the current line, which has `indent`.
    fn block(&mut self, indent: usize) -> Result<Node, YamlError> {
        let line = self.peek().cloned().ok_or(YamlError {
            line: 0,
            message: "the file ends where a value is expected".into(),
        })?;
        if is_item(&line.text) {
            self.list(indent)
        } else {
            self.map(indent)
        }
    }

    fn list(&mut self, indent: usize) -> Result<Node, YamlError> {
        let first = self.lines[self.at].number;
        let mut items = Vec::new();
        while let Some(line) = self.peek().cloned() {
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return fail(
                    line.number,
                    "this line is indented more than the list item above it",
                );
            }
            if !is_item(&line.text) {
                break;
            }
            let rest = line.text[1..].trim_start().to_owned();
            if rest.is_empty() {
                self.at += 1;
                match self.peek() {
                    Some(next) if next.indent > indent => {
                        let inner = next.indent;
                        items.push(self.block(inner)?);
                    }
                    _ => items.push(Node {
                        line: line.number,
                        value: Value::Empty,
                    }),
                }
                continue;
            }
            // The item's content starts after "- "; a mapping or list there continues on the
            // lines indented to that column.
            let column = indent + (line.text.chars().count() - rest.chars().count());
            if is_item(&rest) || split_key(&rest, line.number)?.is_some() {
                self.lines[self.at] = Line {
                    number: line.number,
                    indent: column,
                    text: rest,
                };
                items.push(self.block(column)?);
            } else {
                self.at += 1;
                items.push(scalar_or_flow(&rest, line.number)?);
                if let Some(next) = self.peek()
                    && next.indent > indent
                {
                    return fail(
                        next.number,
                        "this line is indented below a list item that already has a value",
                    );
                }
            }
        }
        Ok(Node {
            line: first,
            value: Value::List(items),
        })
    }

    fn map(&mut self, indent: usize) -> Result<Node, YamlError> {
        let first = self.lines[self.at].number;
        let mut entries: Vec<(String, usize, Node)> = Vec::new();
        while let Some(line) = self.peek().cloned() {
            if line.indent < indent {
                break;
            }
            if line.indent > indent {
                return fail(
                    line.number,
                    "this line is indented more than the key above it",
                );
            }
            if is_item(&line.text) {
                if entries.is_empty() {
                    return fail(line.number, "a list item where a key is expected");
                }
                break;
            }
            let Some((key, rest)) = split_key(&line.text, line.number)? else {
                return fail(
                    line.number,
                    format!("expected `key: value`, found `{}`", clip(&line.text)),
                );
            };
            if entries.iter().any(|(k, _, _)| *k == key) {
                return fail(line.number, format!("the key `{key}` appears twice"));
            }
            self.at += 1;
            let value = if rest.is_empty() {
                match self.peek() {
                    Some(next) if next.indent > indent => {
                        let inner = next.indent;
                        self.block(inner)?
                    }
                    // A list may sit at the key's own indentation.
                    Some(next) if next.indent == indent && is_item(&next.text) => {
                        self.list(indent)?
                    }
                    _ => Node {
                        line: line.number,
                        value: Value::Empty,
                    },
                }
            } else {
                let node = scalar_or_flow(&rest, line.number)?;
                if let Some(next) = self.peek()
                    && next.indent > indent
                {
                    return fail(
                        next.number,
                        format!("this line is indented below `{key}`, which already has a value"),
                    );
                }
                node
            };
            entries.push((key, line.number, value));
        }
        Ok(Node {
            line: first,
            value: Value::Map(entries),
        })
    }
}

fn is_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

fn clip(text: &str) -> String {
    let mut out: String = text.chars().take(40).collect();
    if text.chars().count() > 40 {
        out.push('…');
    }
    out
}

/// `key: rest` (or `key:`) of a line, the key unquoted; `None` when the line is no key.
fn split_key(text: &str, line: usize) -> Result<Option<(String, String)>, YamlError> {
    if text.starts_with('"') || text.starts_with('\'') {
        let quote = text.chars().next().unwrap_or('"');
        let Some(end) = text[1..].find(quote).map(|p| p + 1) else {
            return Ok(None);
        };
        let after = &text[end + 1..];
        let Some(rest) = after.strip_prefix(':') else {
            return Ok(None);
        };
        if !(rest.is_empty() || rest.starts_with(' ')) {
            return Ok(None);
        }
        return Ok(Some((text[1..end].to_owned(), rest.trim().to_owned())));
    }
    if text.starts_with('[') || text.starts_with('{') {
        return Ok(None);
    }
    let position = text
        .match_indices(':')
        .map(|(i, _)| i)
        .find(|&i| text[i + 1..].is_empty() || text[i + 1..].starts_with(' '));
    let Some(i) = position else {
        return Ok(None);
    };
    let key = text[..i].trim();
    if key.is_empty() {
        return fail(line, "a key is missing before `:`");
    }
    Ok(Some((key.to_owned(), text[i + 1..].trim().to_owned())))
}

fn scalar_or_flow(text: &str, line: usize) -> Result<Node, YamlError> {
    let value = match text.chars().next() {
        Some('[') => Value::List(flow_list(text, line)?),
        Some('{') => {
            return fail(
                line,
                "`{ … }` is not supported here; write the keys on their own lines",
            );
        }
        Some('|' | '>') => {
            return fail(
                line,
                "multi-line text (`|` or `>`) is not supported; write it on one line",
            );
        }
        Some('&' | '*' | '!') => {
            return fail(
                line,
                "anchors, aliases and tags (`&`, `*`, `!`) are not supported",
            );
        }
        _ => scalar(text, line)?,
    };
    Ok(Node { line, value })
}

fn scalar(text: &str, line: usize) -> Result<Value, YamlError> {
    let text = text.trim();
    if let Some(inner) = text.strip_prefix('"') {
        let Some(body) = inner.strip_suffix('"') else {
            return fail(line, "text after the closing quote");
        };
        let mut out = String::new();
        let mut chars = body.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => out.push(other),
                    None => return fail(line, "a `\\` at the end of quoted text"),
                }
            } else if c == '"' {
                return fail(line, "text after the closing quote");
            } else {
                out.push(c);
            }
        }
        return Ok(Value::Scalar {
            text: out,
            quoted: true,
        });
    }
    if let Some(inner) = text.strip_prefix('\'') {
        let Some(body) = inner.strip_suffix('\'') else {
            return fail(line, "text after the closing quote");
        };
        if body.replace("''", "").contains('\'') {
            return fail(line, "text after the closing quote");
        }
        return Ok(Value::Scalar {
            text: body.replace("''", "'"),
            quoted: true,
        });
    }
    Ok(Value::Scalar {
        text: text.to_owned(),
        quoted: false,
    })
}

/// `[a, "b, c", d]` on one line.
fn flow_list(text: &str, line: usize) -> Result<Vec<Node>, YamlError> {
    let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) else {
        return fail(line, "a list in `[ … ]` must close on the same line");
    };
    let mut items = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        match quote {
            Some('"') if c == '\\' => {
                current.push(c);
                if let Some(next) = chars.next() {
                    current.push(next);
                }
                continue;
            }
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '[' || c == '{' => {
                return fail(
                    line,
                    "nested lists or maps inside `[ … ]` are not supported",
                );
            }
            None if c == ',' => {
                items.push(flow_item(&current, line)?);
                current.clear();
                continue;
            }
            None => {}
        }
        current.push(c);
    }
    if !current.trim().is_empty() || !items.is_empty() {
        items.push(flow_item(&current, line)?);
    }
    Ok(items)
}

fn flow_item(text: &str, line: usize) -> Result<Node, YamlError> {
    if text.trim().is_empty() {
        return fail(line, "an empty entry in `[ … ]` (two commas in a row?)");
    }
    Ok(Node {
        line,
        value: scalar(text, line)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(node: &Node) -> &str {
        match &node.value {
            Value::Scalar { text, .. } => text,
            other => panic!("not a scalar: {other:?}"),
        }
    }

    fn get<'a>(node: &'a Node, key: &str) -> &'a Node {
        match &node.value {
            Value::Map(entries) => &entries.iter().find(|(k, _, _)| k == key).unwrap().2,
            other => panic!("not a map: {other:?}"),
        }
    }

    #[test]
    fn reads_maps_lists_and_lines() {
        let doc = parse(
            "# policy\nmode: observe\nrules:\n  - purpose: Docs # why\n    paths: [\"docs/**\", '*.md']\n    seats: 0\n  - purpose: \"Billing: two\"\n    paths:\n      - src/billing/**\n      - '!src/billing/README.md'\n",
        )
        .unwrap();
        assert_eq!(text(get(&doc, "mode")), "observe");
        let Value::List(rules) = &get(&doc, "rules").value else {
            panic!()
        };
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].line, 4);
        assert_eq!(text(get(&rules[0], "purpose")), "Docs");
        let Value::List(paths) = &get(&rules[0], "paths").value else {
            panic!()
        };
        assert_eq!(text(&paths[1]), "*.md");
        assert_eq!(text(get(&rules[1], "purpose")), "Billing: two");
        let Value::List(paths) = &get(&rules[1], "paths").value else {
            panic!()
        };
        assert_eq!(paths[1].line, 10);
        assert_eq!(text(&paths[1]), "!src/billing/README.md");
    }

    #[test]
    fn a_list_may_sit_at_the_keys_indentation() {
        let doc = parse("rules:\n- purpose: a\n  seats: 1\n- purpose: b\n").unwrap();
        let Value::List(rules) = &get(&doc, "rules").value else {
            panic!()
        };
        assert_eq!(rules.len(), 2);
        assert_eq!(text(get(&rules[0], "seats")), "1");
    }

    #[test]
    fn mistakes_name_their_line() {
        let cases = [
            ("a: 1\n\tb: 2\n", 2, "tabs"),
            ("a: 1\na: 2\n", 2, "twice"),
            ("a: |\n  x\n", 1, "multi-line"),
            ("a: [x, y\n", 1, "close"),
            ("a: 1\n   b: 2\n", 2, "indented"),
            ("a: \"x\n", 1, "quote"),
            ("just text\n", 1, "key: value"),
            ("a: {b: 1}\n", 1, "not supported"),
            ("a: &x 1\n", 1, "anchors"),
            ("a: 1\n---\nb: 2\n", 2, "one document"),
        ];
        for (source, line, words) in cases {
            let err = parse(source).unwrap_err();
            assert_eq!(err.line, line, "{source:?}: {err:?}");
            assert!(err.message.contains(words), "{source:?}: {err:?}");
        }
    }

    #[test]
    fn comments_and_quotes() {
        let doc = parse("a: \"x # y\" # gone\nb: it's fine\nc: 'it''s'\n").unwrap();
        assert_eq!(text(get(&doc, "a")), "x # y");
        assert_eq!(text(get(&doc, "b")), "it's fine");
        assert_eq!(text(get(&doc, "c")), "it's");
        assert_eq!(parse("# only a comment\n").unwrap().value, Value::Empty);
    }
}
