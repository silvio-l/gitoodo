//! Writes prompts for other tools and for later (#1820): JSON (this app's format, which
//! `import` reads back), one Markdown file (readable, and read back too) and CSV (spreadsheets
//! and the many prompt tools that read a `title,prompt` table).

use super::Prompt;
use super::import::{JSON_FORMAT, MARKDOWN_MARKER};
use serde::{Deserialize, Serialize};

/// The file formats of an export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Format {
    Json,
    Markdown,
    Csv,
}

impl Format {
    /// The file extension, without the dot.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Markdown => "md",
            Self::Csv => "csv",
        }
    }
}

/// The export file's content.
#[must_use]
pub fn render(prompts: &[Prompt], format: Format) -> String {
    match format {
        Format::Json => json(prompts),
        Format::Markdown => markdown(prompts),
        Format::Csv => csv(prompts),
    }
}

#[derive(Serialize)]
struct JsonFile<'a> {
    format: &'static str,
    version: u32,
    prompts: Vec<JsonPrompt<'a>>,
}

#[derive(Serialize)]
struct JsonPrompt<'a> {
    title: &'a str,
    text: &'a str,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    tags: &'a [String],
}

fn json(prompts: &[Prompt]) -> String {
    let file = JsonFile {
        format: JSON_FORMAT,
        version: 1,
        prompts: prompts
            .iter()
            .map(|p| JsonPrompt {
                title: &p.title,
                text: &p.text,
                tags: &p.tags,
            })
            .collect(),
    };
    let mut out = serde_json::to_string_pretty(&file).unwrap_or_default();
    out.push('\n');
    out
}

/// A fence longer than every backtick run in `text`, so the text cannot close it.
fn fence_for(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat((longest + 1).max(3))
}

fn markdown(prompts: &[Prompt]) -> String {
    let mut out = format!("{MARKDOWN_MARKER}\n# Prompts\n");
    for prompt in prompts {
        let title = prompt.title.replace('\n', " ");
        out.push_str(&format!("\n## {title}\n"));
        if !prompt.tags.is_empty() {
            out.push_str(&format!(
                "<!-- tags: {} -->\n",
                prompt.tags.join(", ").replace("-->", "")
            ));
        }
        let fence = fence_for(&prompt.text);
        out.push_str(&format!("\n{fence}text\n{}\n{fence}\n", prompt.text));
    }
    out
}

fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

fn csv(prompts: &[Prompt]) -> String {
    let mut out = String::from("title,prompt,tags\n");
    for prompt in prompts {
        out.push_str(&format!(
            "{},{},{}\n",
            csv_field(&prompt.title),
            csv_field(&prompt.text),
            csv_field(&prompt.tags.join("; "))
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::import::parse;
    use super::*;

    fn prompts() -> Vec<Prompt> {
        vec![
            Prompt {
                id: "1".into(),
                title: "Review".into(),
                text: "Check this:\n```rust\nfn main() {}\n```\n## Steps, \"all\"".into(),
                tags: vec!["review".into(), "git".into()],
                used_ms: Some(5),
            },
            Prompt {
                id: "2".into(),
                title: "Plain".into(),
                text: "Just text".into(),
                tags: vec![],
                used_ms: None,
            },
        ]
    }

    #[test]
    fn every_format_reads_back_the_same_prompts() {
        for format in [Format::Json, Format::Markdown, Format::Csv] {
            let file = render(&prompts(), format);
            let name = format!("export.{}", format.extension());
            let back = parse(&name, &file).unwrap();
            assert_eq!(back.len(), 2, "{format:?}");
            for (found, want) in back.iter().zip(prompts()) {
                assert_eq!(found.title, want.title, "{format:?}");
                assert_eq!(found.text, want.text, "{format:?}");
                assert_eq!(found.tags, want.tags, "{format:?}");
            }
        }
    }

    #[test]
    fn json_names_its_format_and_leaves_out_ids() {
        let file = render(&prompts(), Format::Json);
        assert!(file.contains("\"format\": \"gitoodo-prompts\""));
        assert!(!file.contains("used_ms"));
        assert!(!file.contains("\"id\""));
    }
}
