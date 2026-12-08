//! Detection of version 2 question cards; the contract lives in docs/question-format.md.

use serde::{Deserialize, Serialize};

/// Public, versioned URL of docs/question-format.md (#703); the same text as
/// `QUESTION_FORMAT_URL` in `src/question/specUrl.ts`, checked by `tests/spec-url.test.ts`.
pub const QUESTION_FORMAT_URL: &str = "https://gitoodo.com/spec/questions/v2/";

/// How a block was recognised; the card shows a hint for everything but `Strict`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// Exact version 2 block between markers.
    Strict,
    /// Marked block that deviates from the exact grammar but is still unambiguous.
    Tolerant,
    /// No markers: a numbered question list found in running text.
    Unmarked,
}

/// Most questions an exactly read block may carry.
const MAX_QUESTIONS: usize = 4;
/// Most questions a tolerantly read block may carry.
const TOLERANT_MAX_QUESTIONS: usize = 5;
/// Context lines kept from a tolerantly read block; further lines are dropped.
const MAX_CONTEXT: usize = 3;

/// Who asks and why; set by the `kind` attribute of the opening marker (unmarked cards: `Worker`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum BlockKind {
    Worker,
    Approval,
    Clarification,
}

impl BlockKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Worker => "worker",
            Self::Approval => "approval",
            Self::Clarification => "clarification",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        [Self::Worker, Self::Approval, Self::Clarification]
            .into_iter()
            .find(|kind| kind.as_str() == value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuestionBlock {
    pub version: u8,
    pub id: String,
    pub kind: BlockKind,
    pub origin: Origin,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mention: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub addressee: Option<String>,
    pub context: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadline: Option<String>,
    pub questions: Vec<Question>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestionKind {
    Single,
    Multiple,
    Yesno,
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub number: usize,
    pub kind: QuestionKind,
    pub text: String,
    #[serde(default)]
    pub recommended: Vec<String>,
    /// Present only for choice questions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<QuestionOption>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOption {
    pub key: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consequence: Option<String>,
}

/// Words that mean yes (`true`) or no (`false`) in the supported app languages (en, de, es, ar,
/// hi, zh-Hans); the caller lowercases. Keep in sync with `YES_WORDS`/`NO_WORDS` in `src/question/parse.ts`.
#[must_use]
pub(crate) fn yes_no_word(word: &str) -> Option<bool> {
    const YES: [&str; 9] = ["yes", "ja", "sí", "si", "نعم", "हाँ", "हां", "是", "好"];
    const NO: [&str; 7] = ["no", "nein", "لا", "नहीं", "नही", "否", "不"];
    if YES.contains(&word) {
        Some(true)
    } else if NO.contains(&word) {
        Some(false)
    } else {
        None
    }
}

/// Words that ask for an explanation instead of an answer; the caller lowercases. Keep in sync
/// with `EXPLAIN_WORDS` in `src/question/parse.ts`.
pub(crate) fn explain_word(word: &str) -> bool {
    [
        "explain",
        "erklären",
        "erklaeren",
        "explicar",
        "اشرح",
        "समझाएं",
        "解释",
    ]
    .contains(&word)
}

/// Words that give an own answer to a choice ("none of these fits"); the caller lowercases. Keep
/// in sync with `OTHER_WORDS` in `src/question/parse.ts`.
pub(crate) fn other_word(word: &str) -> bool {
    [
        "other",
        "anders",
        "andere",
        "otro",
        "otra",
        "أخرى",
        "آخر",
        "अन्य",
        "其他",
    ]
    .contains(&word)
}

pub(crate) fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// The `id` and `kind` of a valid version 2 opening marker.
fn opening(marker: &str) -> Option<(&str, BlockKind)> {
    let attrs = marker.strip_prefix("gitoodo:questions")?;
    if !attrs.starts_with(char::is_whitespace) {
        return None;
    }
    let (version, rest) = attrs
        .trim()
        .strip_prefix('v')?
        .split_once(char::is_whitespace)?;
    if version != "2" {
        return None;
    }
    let (id, rest) = rest.trim_start().strip_prefix("id=\"")?.split_once('"')?;
    let kind = rest.trim().strip_prefix("kind=\"")?.strip_suffix('"')?;
    let kind = BlockKind::parse(kind)?;
    (id.len() <= 64 && identifier(id)).then_some((id, kind))
}

/// Finds cards in comment order: strict blocks, tolerantly read marked blocks, then unmarked
/// question lists. Invalid cards are ignored independently; the first occurrence of an id wins.
/// No network or Markdown renderer is needed.
#[must_use]
pub fn parse_questions(body: &str) -> Vec<QuestionBlock> {
    let text = strip_fences(body);
    let (mut blocks, outside) = marked_blocks(&text);
    for block in unmarked_blocks(&outside) {
        if !blocks.iter().any(|b| b.id == block.id) {
            blocks.push(block);
        }
    }
    blocks
}

fn is_questions_marker(marker: &str) -> bool {
    marker
        .strip_prefix("gitoodo:questions")
        .is_some_and(|tail| tail.is_empty() || tail.starts_with(char::is_whitespace))
}

/// The closing marker after `from`: byte range of the comment, if it is the next comment.
fn closing_after(text: &str, from: usize) -> Option<(usize, usize)> {
    let close = from + text[from..].find("<!--")?;
    let inner = close + 4;
    let end = inner + text[inner..].find("-->")?;
    (text[inner..end].trim() == "/gitoodo:questions").then_some((close, end + 3))
}

/// Marked blocks (strict, else tolerant) and the text outside all marker regions. A region runs
/// from an opening marker to its closing marker, or to the end when it is never closed, so
/// broken or unsupported blocks never turn into unmarked cards.
fn marked_blocks(text: &str) -> (Vec<QuestionBlock>, String) {
    let mut blocks = Vec::<QuestionBlock>::new();
    let mut spans = Vec::<(usize, usize)>::new();
    let mut cursor = 0;
    while let Some(found) = text[cursor..].find("<!--") {
        let start = cursor + found;
        let content = start + 4;
        let Some(len) = text[content..].find("-->") else {
            break;
        };
        let end = content + len;
        cursor = content;
        // A later opening can still be valid when an earlier comment is broken.
        if text[content..end].contains("<!--") {
            continue;
        }
        let marker = text[content..end].trim();
        cursor = end + 3;
        if !is_questions_marker(marker) {
            continue;
        }
        let Some((close, close_end)) = closing_after(text, cursor) else {
            spans.push((start, text.len()));
            continue;
        };
        spans.push((start, close_end));
        let Some((id, kind)) = opening(marker) else {
            continue;
        };
        if !blocks.iter().any(|block| block.id == id)
            && let Some(block) = parse_content(id, kind, &text[cursor..close])
                .or_else(|| parse_tolerant_content(id, kind, &text[cursor..close]))
        {
            blocks.push(block);
        }
        cursor = close_end;
    }
    (blocks, outside(text, spans))
}

fn outside(text: &str, mut spans: Vec<(usize, usize)>) -> String {
    spans.sort_unstable();
    let mut result = String::new();
    let mut copied = 0;
    for (start, end) in spans {
        if start > copied {
            result.push_str(&text[copied..start]);
            result.push_str("\n#\n");
        }
        copied = copied.max(end);
    }
    result.push_str(&text[copied..]);
    result
}

pub(crate) fn fence(line: &str) -> Option<&str> {
    let trimmed = line.trim_start_matches(' ');
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let marker = trimmed.chars().next()?;
    if marker != '`' && marker != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|c| *c == marker).count();
    (count >= 3).then(|| &trimmed[..count])
}

pub(crate) fn strip_fences(body: &str) -> String {
    let normalized = body.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<_> = normalized.split('\n').collect();
    let mut result = String::new();
    let mut index = 0;
    while index < lines.len() {
        if let Some(marker) = fence(lines[index])
            && let Some(end) = (index + 1..lines.len()).find(|&i| {
                let line = lines[i];
                let trimmed = line.trim_start_matches(' ');
                line.len() - trimmed.len() <= 3
                    && trimmed.strip_prefix(marker).is_some_and(|tail| {
                        tail.trim_end_matches([' ', '\t'])
                            .bytes()
                            .all(|c| c == marker.as_bytes()[0])
                    })
            })
        {
            index = end + 1;
            continue;
        }
        result.push_str(lines[index]);
        result.push('\n');
        index += 1;
    }
    result
}

fn headline(line: &str) -> Option<(&str, &str)> {
    let (number, text) = line.trim_start().split_once('.')?;
    if number.is_empty()
        || !number.bytes().all(|b| b.is_ascii_digit())
        || !text.starts_with(char::is_whitespace)
        || text.trim().is_empty()
    {
        return None;
    }
    Some((number, text.trim()))
}

fn header(line: &str) -> Option<(String, String)> {
    let (login, rest) = line.strip_prefix('@')?.split_once(char::is_whitespace)?;
    let (name, _) = rest.trim_start().strip_prefix("**")?.split_once("**")?;
    (identifier(login) && !name.trim().is_empty()).then(|| (login.into(), name.trim().into()))
}

fn deadline(line: &str) -> Option<&str> {
    valid_date(line.strip_prefix("Deadline:")?.trim())
}

fn valid_date(date: &str) -> Option<&str> {
    (date.len() == 10
        && date.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        }))
    .then_some(date)
}

fn parse_content(id: &str, kind: BlockKind, inner: &str) -> Option<QuestionBlock> {
    let lines: Vec<_> = inner
        .lines()
        .map(str::trim_end)
        .filter(|s| !s.trim().is_empty())
        .collect();
    let mut block = QuestionBlock {
        version: 2,
        id: id.into(),
        kind,
        origin: Origin::Strict,
        mention: None,
        addressee: None,
        context: Vec::new(),
        deadline: None,
        questions: Vec::new(),
    };
    let mut index = 0;
    if let Some((login, name)) = lines.first().and_then(|line| header(line)) {
        block.mention = Some(login);
        block.addressee = Some(name);
        index += 1;
    }
    while index < lines.len() && headline(lines[index]).is_none() {
        let line = lines[index].trim();
        if let Some(date) = deadline(line) {
            if block.deadline.replace(date.into()).is_some() {
                return None;
            }
        } else {
            block.context.push(line.into());
        }
        index += 1;
    }
    if block.context.len() > 3 {
        return None;
    }
    while index < lines.len() {
        let (number, text) = headline(lines[index])?;
        let expected = block.questions.len() + 1;
        if expected > MAX_QUESTIONS || number.parse::<usize>().ok()? != expected {
            return None;
        }
        index += 1;
        let start = index;
        while index < lines.len() && headline(lines[index]).is_none() {
            index += 1;
        }
        block
            .questions
            .push(parse_question(expected, text, &lines[start..index])?);
    }
    (!block.questions.is_empty()).then_some(block)
}

fn split_dash(text: &str) -> (&str, Option<String>) {
    split_separator(text, false)
}

/// Splits text and consequence at the first separator: en dash or hyphen between whitespace; the
/// tolerant reading also accepts an em dash and a colon followed by whitespace.
fn split_separator(text: &str, tolerant: bool) -> (&str, Option<String>) {
    for (index, c) in text.char_indices() {
        let after = &text[index + c.len_utf8()..];
        let dash = (c == '–' || c == '-' || (tolerant && c == '—'))
            && text[..index].ends_with(char::is_whitespace)
            && after.starts_with(char::is_whitespace);
        let colon = tolerant && c == ':' && index > 0 && after.starts_with(char::is_whitespace);
        if dash || colon {
            let consequence = after.trim();
            return (
                text[..index].trim(),
                (!consequence.is_empty()).then(|| consequence.into()),
            );
        }
    }
    (text.trim(), None)
}

fn parse_question(number: usize, headline: &str, body: &[&str]) -> Option<Question> {
    let mut kind = QuestionKind::Single;
    let mut text = headline;
    for (suffix, candidate) in [
        ("(yes/no)", QuestionKind::Yesno),
        ("(multiple)", QuestionKind::Multiple),
        ("(text)", QuestionKind::Text),
    ] {
        if let Some(prefix) = headline.strip_suffix(suffix)
            && prefix.ends_with(char::is_whitespace)
        {
            kind = candidate;
            text = prefix.trim();
        }
    }
    if text.is_empty() {
        return None;
    }
    let mut options = Vec::new();
    let mut recommendation = None;
    for line in body {
        let line = line.trim_start();
        if let Some(raw) = line.strip_prefix("Recommendation:") {
            if recommendation.is_some() || raw.trim().is_empty() {
                return None;
            }
            let values: Vec<String> = split_dash(raw.trim_start())
                .0
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase)
                .collect();
            if values.is_empty() {
                return None;
            }
            recommendation = Some(values);
        } else {
            let (key, label) = line.split_once(')')?;
            if recommendation.is_some()
                || !label.starts_with(char::is_whitespace)
                || key != ["a", "b", "c", "d"].get(options.len()).copied()?
            {
                return None;
            }
            let (label, consequence) = split_dash(label.trim_start());
            if label.is_empty() {
                return None;
            }
            options.push(QuestionOption {
                key: key.into(),
                label: label.into(),
                consequence,
            });
        }
    }
    let recommended = recommendation.unwrap_or_default();
    valid_shape(kind, &options, &recommended).then(|| Question {
        number,
        kind,
        text: text.into(),
        recommended,
        options: matches!(kind, QuestionKind::Single | QuestionKind::Multiple).then_some(options),
    })
}

/// Whether options and recommendation fit the question kind.
fn valid_shape(kind: QuestionKind, options: &[QuestionOption], recommended: &[String]) -> bool {
    match kind {
        QuestionKind::Text => options.is_empty() && recommended.is_empty(),
        QuestionKind::Yesno => {
            options.is_empty()
                && recommended.len() <= 1
                && recommended.iter().all(|r| r == "yes" || r == "no")
        }
        QuestionKind::Single | QuestionKind::Multiple => {
            (2..=4).contains(&options.len())
                && (kind == QuestionKind::Multiple || recommended.len() <= 1)
                && recommended.iter().enumerate().all(|(i, r)| {
                    !recommended[..i].contains(r) && options.iter().any(|o| &o.key == r)
                })
        }
    }
}

// Tolerant reading: the rules are in docs/question-format.md ("Tolerant reading").

/// Strips one leading list bullet (`- `, `* `, `+ `); `**bold**` is not a bullet.
fn bullet_free(line: &str) -> &str {
    let trimmed = line.trim_start();
    for bullet in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(bullet) {
            return rest.trim_start();
        }
    }
    trimmed
}

/// A question line: optional `#` heading, optional bold, optional `Frage`, one to three digits,
/// `.` or `)` (`:` only after `Frage`), matching bold close, whitespace and a non-empty text.
fn tolerant_headline(line: &str) -> Option<(usize, &str)> {
    let mut rest = line.trim_start();
    if rest.starts_with('#') {
        let hashes = rest.bytes().take_while(|b| *b == b'#').count();
        rest = rest[hashes..].strip_prefix(char::is_whitespace)?;
        if hashes > 6 {
            return None;
        }
        rest = rest.trim_start();
    }
    let bold = rest.strip_prefix("**");
    rest = bold.unwrap_or(rest);
    let frage = rest
        .get(.."frage".len())
        .is_some_and(|head| head.eq_ignore_ascii_case("frage"))
        && rest["frage".len()..].starts_with(char::is_whitespace);
    if frage {
        rest = rest["frage".len()..].trim_start();
    }
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if !(1..=3).contains(&digits) {
        return None;
    }
    let number = rest[..digits].parse().ok()?;
    let mut tail = rest[digits..].chars();
    match tail.next()? {
        '.' | ')' => {}
        ':' if frage => {}
        _ => return None,
    }
    let mut tail = tail.as_str();
    if bold.is_some() {
        tail = tail.strip_prefix("**")?;
    }
    if !tail.starts_with(char::is_whitespace) || tail.trim().is_empty() {
        return None;
    }
    Some((number, tail.trim()))
}

/// An option line `a)`, `a.`, `(a)`, `**a)**` (optionally bulleted); letters a to h so that too
/// many options are detected instead of being read as stray text.
fn tolerant_option(line: &str) -> Option<(char, &str)> {
    let plain = bullet_free(line);
    let (key, rest) = if let Some(inner) = plain.strip_prefix("**") {
        let mut chars = inner.chars();
        let key = chars.next()?;
        (
            key,
            chars
                .as_str()
                .strip_prefix(['.', ')'])?
                .strip_prefix("**")?,
        )
    } else if let Some(inner) = plain.strip_prefix('(') {
        let mut chars = inner.chars();
        let key = chars.next()?;
        (key, chars.as_str().strip_prefix(')')?)
    } else {
        let mut chars = plain.chars();
        let key = chars.next()?;
        (key, chars.as_str().strip_prefix(['.', ')'])?)
    };
    let key = key.to_ascii_lowercase();
    if !('a'..='h').contains(&key)
        || !rest.starts_with(char::is_whitespace)
        || rest.trim().is_empty()
    {
        return None;
    }
    Some((key, rest.trim()))
}

const RECOMMENDATION_KEYWORDS: [&str; 5] = [
    "empfehlung",
    "empfohlen",
    "vorschlag",
    "recommendation",
    "recommended",
];

/// The text after a recommendation keyword (any case, bulleted, bold) without the reason; `None`
/// for other lines.
fn tolerant_recommendation(line: &str) -> Option<String> {
    let plain = bullet_free(line).replace('*', "");
    let plain = plain.trim_start();
    let separator = |c: char| c == ':' || c.is_whitespace();
    for keyword in RECOMMENDATION_KEYWORDS {
        let Some(head) = plain.get(..keyword.len()) else {
            continue;
        };
        let rest = &plain[keyword.len()..];
        if head.eq_ignore_ascii_case(keyword) && rest.starts_with(separator) {
            return Some(
                split_separator(rest.trim_start_matches(separator), true)
                    .0
                    .to_owned(),
            );
        }
    }
    None
}

/// Recommendation keys: `b`, `ab`, `1c`, `c)`, `ja`, `yes`, `j`; a leading question number must
/// match. Unusable tokens are kept as they are so that the shape check rejects them.
fn recommendation_values(raw: &str, number: usize) -> Option<Vec<String>> {
    let lower = raw.to_lowercase();
    let mut text = lower
        .trim()
        .trim_start_matches('(')
        .trim_end_matches([')', '.', ':'])
        .trim();
    let digits = text.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 {
        if text[..digits].parse::<usize>().ok()? != number {
            return None;
        }
        text = text[digits..].trim_start_matches(|c: char| c == ':' || c.is_whitespace());
    }
    let mut values = Vec::new();
    for token in text
        .split(|c: char| c == ',' || c.is_whitespace())
        .map(|t| t.trim_matches(['(', ')', '.']))
        .filter(|t| !t.is_empty())
    {
        match token {
            "j" => values.push("yes".to_owned()),
            "n" => values.push("no".to_owned()),
            _ if yes_no_word(token).is_some() => values.push(
                if yes_no_word(token) == Some(true) {
                    "yes"
                } else {
                    "no"
                }
                .to_owned(),
            ),
            _ => {
                let letters: Vec<char> = token.chars().collect();
                let keys = letters.len() <= 4
                    && letters
                        .iter()
                        .enumerate()
                        .all(|(i, c)| ('a'..='h').contains(c) && !letters[..i].contains(c));
                if keys {
                    values.extend(letters.iter().map(char::to_string));
                } else {
                    values.push(token.to_owned());
                }
            }
        }
    }
    Some(values)
}

fn usable_recommendation(values: &[String]) -> bool {
    !values.is_empty()
        && values
            .iter()
            .all(|v| matches!(v.as_str(), "a" | "b" | "c" | "d" | "yes" | "no"))
}

fn tolerant_deadline(line: &str) -> Option<String> {
    let plain = bullet_free(line).replace('*', "");
    let plain = plain.trim();
    for keyword in ["deadline:", "frist:"] {
        if let Some(head) = plain.get(..keyword.len())
            && head.eq_ignore_ascii_case(keyword)
        {
            return valid_date(plain[head.len()..].trim()).map(str::to_owned);
        }
    }
    None
}

/// A first line `@login ...`; the addressee is the text after `Frage an`, else the login.
fn tolerant_header(line: &str) -> Option<(String, String)> {
    let (login, rest) = line
        .trim_start()
        .strip_prefix('@')?
        .split_once(char::is_whitespace)?;
    if !identifier(login) {
        return None;
    }
    let name = rest
        .split_once("Frage an ")
        .map(|(_, after)| after.trim_start_matches('*'))
        .or_else(|| rest.trim_start().strip_prefix("**"))
        .and_then(|after| {
            after
                .split(['*', '('])
                .next()
                .map(str::trim)
                .filter(|name| !name.is_empty())
        });
    Some((login.into(), name.unwrap_or(login).into()))
}

fn kind_suffix(headline: &str) -> (&str, Option<QuestionKind>) {
    let lower = headline.to_ascii_lowercase();
    for (suffix, kind) in [
        ("(ja/nein)", QuestionKind::Yesno),
        ("(sí/no)", QuestionKind::Yesno),
        ("(j/n)", QuestionKind::Yesno),
        ("(yes/no)", QuestionKind::Yesno),
        ("(multiple)", QuestionKind::Multiple),
        ("(mehrfach)", QuestionKind::Multiple),
        ("(mehrfachauswahl)", QuestionKind::Multiple),
        ("(text)", QuestionKind::Text),
        ("(freitext)", QuestionKind::Text),
    ] {
        if let Some(prefix) = lower.strip_suffix(suffix)
            && prefix.ends_with(char::is_whitespace)
        {
            return (headline[..prefix.len()].trim(), Some(kind));
        }
    }
    (headline, None)
}

type Collected = (Vec<QuestionOption>, Vec<String>);

/// Options (strictly in order, wrapped lines continue the option) and the first usable
/// recommendation; other lines are ignored.
fn collect_body(number: usize, body: &[&str]) -> Option<Collected> {
    let mut raw = Vec::<(char, String)>::new();
    let mut recommended: Option<Vec<String>> = None;
    let mut open = false;
    for line in body {
        if let Some((key, rest)) = tolerant_option(line) {
            let expected = b'a'.checked_add(u8::try_from(raw.len()).ok()?)?;
            if key != char::from(expected) {
                return None;
            }
            raw.push((key, rest.into()));
            open = true;
        } else if let Some(text) = tolerant_recommendation(line) {
            if recommended.is_none()
                && let Some(values) = recommendation_values(&text, number)
                && usable_recommendation(&values)
            {
                recommended = Some(values);
            }
            open = false;
        } else if open && line.starts_with(char::is_whitespace) && !line.trim().is_empty() {
            if let Some((_, text)) = raw.last_mut() {
                text.push(' ');
                text.push_str(line.trim());
            }
        } else {
            open = false;
        }
    }
    let mut options = Vec::new();
    for (key, text) in &raw {
        let (label, consequence) = split_separator(text, true);
        if label.is_empty() {
            return None;
        }
        options.push(QuestionOption {
            key: key.to_string(),
            label: label.into(),
            consequence,
        });
    }
    Some((options, recommended.unwrap_or_default()))
}

/// Kind, recommendation and whether the shape itself marks this as a question (not just a numbered line).
fn infer_kind(
    options: &[QuestionOption],
    recommended: Vec<String>,
) -> Option<(QuestionKind, Vec<String>, bool)> {
    match options.len() {
        0 if recommended.is_empty() => Some((QuestionKind::Text, recommended, false)),
        0 if matches!(recommended.as_slice(), [one] if one == "yes" || one == "no") => {
            Some((QuestionKind::Yesno, recommended, true))
        }
        0 | 1 => None,
        _ => {
            let kind = if recommended.len() > 1 {
                QuestionKind::Multiple
            } else {
                QuestionKind::Single
            };
            Some((kind, recommended, true))
        }
    }
}

fn tolerant_question(number: usize, headline: &str, body: &[&str]) -> Option<(Question, bool)> {
    let (text, suffix) = kind_suffix(headline);
    if text.is_empty() {
        return None;
    }
    let (options, recommended) = collect_body(number, body)?;
    let (kind, recommended, qualified) = match suffix {
        Some(QuestionKind::Text) => (QuestionKind::Text, Vec::new(), true),
        Some(kind) => (kind, recommended, true),
        None => infer_kind(&options, recommended)?,
    };
    valid_shape(kind, &options, &recommended).then(|| {
        (
            Question {
                number,
                kind,
                text: text.into(),
                recommended,
                options: matches!(kind, QuestionKind::Single | QuestionKind::Multiple)
                    .then_some(options),
            },
            qualified,
        )
    })
}

/// Splits lines starting at question 1 into numbered questions; a headline with another number
/// than the next expected one is an ordinary body line.
fn tolerant_questions(lines: &[&str]) -> Option<Vec<(Question, bool)>> {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in lines {
        match tolerant_headline(line) {
            Some((number, text)) if number == groups.len() + 1 => groups.push((text, Vec::new())),
            _ => groups.last_mut()?.1.push(line),
        }
    }
    if groups.is_empty() || groups.len() > TOLERANT_MAX_QUESTIONS {
        return None;
    }
    groups
        .iter()
        .enumerate()
        .map(|(index, (text, body))| tolerant_question(index + 1, text, body))
        .collect()
}

fn parse_tolerant_content(id: &str, kind: BlockKind, inner: &str) -> Option<QuestionBlock> {
    let lines: Vec<&str> = inner
        .lines()
        .map(str::trim_end)
        .filter(|s| !s.trim().is_empty())
        .collect();
    let first = lines
        .iter()
        .position(|line| matches!(tolerant_headline(line), Some((1, _))))?;
    let mut block = QuestionBlock {
        version: 2,
        id: id.into(),
        kind,
        origin: Origin::Tolerant,
        mention: None,
        addressee: None,
        context: Vec::new(),
        deadline: None,
        questions: Vec::new(),
    };
    let mut head = &lines[..first];
    if let Some((login, name)) = head.first().and_then(|line| tolerant_header(line)) {
        block.mention = Some(login);
        block.addressee = Some(name);
        head = &head[1..];
    }
    for line in head {
        if let Some(date) = tolerant_deadline(line) {
            block.deadline.get_or_insert(date);
        } else if block.context.len() < MAX_CONTEXT {
            block.context.push(line.trim().into());
        }
    }
    block.questions = tolerant_questions(&lines[first..])?
        .into_iter()
        .map(|(question, _)| question)
        .collect();
    Some(block)
}

fn is_question_line(line: &str) -> bool {
    tolerant_headline(line).is_some()
        || tolerant_option(line).is_some()
        || tolerant_recommendation(line).is_some()
}

/// A group runs over blank lines, question, option and recommendation lines and indented lines
/// wrapping an option; any other line ends it.
fn group_end(lines: &[&str], start: usize) -> usize {
    let mut end = start + 1;
    let mut open = false;
    for (index, line) in lines.iter().enumerate().skip(end) {
        if line.trim().is_empty() {
            open = false;
        } else if is_question_line(line) {
            open = tolerant_option(line).is_some();
            end = index + 1;
        } else if open && line.starts_with(char::is_whitespace) {
            end = index + 1;
        } else {
            break;
        }
    }
    end
}

/// FNV-1a 64 over the normalised question texts: stable across polls, valid as a block id.
fn derived_id(questions: &[Question]) -> String {
    let joined = questions
        .iter()
        .map(|q| {
            q.text
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in joined.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("u-{hash:016x}")
}

fn unmarked_block(lines: &[&str]) -> Option<QuestionBlock> {
    let parsed = tolerant_questions(lines)?;
    let asked = parsed.iter().all(|(q, _)| q.text.ends_with(['?', '？']));
    if !asked || !parsed.iter().any(|(_, qualified)| *qualified) {
        return None;
    }
    let questions: Vec<Question> = parsed.into_iter().map(|(question, _)| question).collect();
    Some(QuestionBlock {
        version: 2,
        id: derived_id(&questions),
        kind: BlockKind::Worker,
        origin: Origin::Unmarked,
        mention: None,
        addressee: None,
        context: Vec::new(),
        deadline: None,
        questions,
    })
}

/// Question lists in running text without markers.
fn unmarked_blocks(text: &str) -> Vec<QuestionBlock> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    let mut blocks = Vec::<QuestionBlock>::new();
    let mut index = 0;
    while index < lines.len() {
        if !matches!(tolerant_headline(lines[index]), Some((1, _))) {
            index += 1;
            continue;
        }
        let end = group_end(&lines, index);
        if let Some(block) = unmarked_block(&lines[index..end]) {
            if !blocks.iter().any(|b| b.id == block.id) {
                blocks.push(block);
            }
            index = end;
        } else {
            index += 1;
        }
    }
    blocks
}

#[cfg(test)]
mod tests;
