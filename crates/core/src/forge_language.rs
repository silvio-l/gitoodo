//! The language Gitoodo writes in on the forge (#980): the intake and approval questions, the
//! fixed lines of answers and tasks, and what the worker brief asks the agents to write in.
//!
//! The setting ("Language on the forge") is global in the app settings and can be overridden per
//! repository in the orchestration config. It never touches the machine-read parts of the
//! question format (`docs/question-format.md`): markers, `kind`, `Deadline:`, `Recommendation:`,
//! the kind suffixes and the answer tokens stay English, and every language is still read.
//!
//! "Language of the issue" detects the language from the issue's title and body
//! ([`detect`]). Detection is deliberately cautious: a text that is too short, mixed or not
//! clearly one of the six supported languages gives no result, and the app language is used.

use crate::store::settings::Language;
use serde::{Deserialize, Serialize};

/// One of the six languages Gitoodo writes in.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Locale {
    #[default]
    #[serde(rename = "en")]
    En,
    #[serde(rename = "de")]
    De,
    #[serde(rename = "es")]
    Es,
    #[serde(rename = "ar")]
    Ar,
    #[serde(rename = "hi")]
    Hi,
    #[serde(rename = "zh-Hans")]
    ZhHans,
}

impl Locale {
    pub const ALL: [Self; 6] = [
        Self::En,
        Self::De,
        Self::Es,
        Self::Ar,
        Self::Hi,
        Self::ZhHans,
    ];

    /// The code the app and the settings use (`zh-Hans` for Simplified Chinese).
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::De => "de",
            Self::Es => "es",
            Self::Ar => "ar",
            Self::Hi => "hi",
            Self::ZhHans => "zh-Hans",
        }
    }

    /// The English name, as the worker brief names the language.
    #[must_use]
    pub const fn english_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::De => "German",
            Self::Es => "Spanish",
            Self::Ar => "Arabic",
            Self::Hi => "Hindi",
            Self::ZhHans => "Simplified Chinese",
        }
    }

    /// The concrete language of an app language setting; `None` for "System".
    #[must_use]
    pub const fn of_language(language: Language) -> Option<Self> {
        match language {
            Language::En => Some(Self::En),
            Language::De => Some(Self::De),
            Language::Es => Some(Self::Es),
            Language::Ar => Some(Self::Ar),
            Language::Hi => Some(Self::Hi),
            Language::ZhHans => Some(Self::ZhHans),
            Language::System => None,
        }
    }

    /// Reads a code as [`Self::code`] writes it, any case; also `zh` and regional tags (`de-AT`).
    #[must_use]
    pub fn parse(code: &str) -> Option<Self> {
        let code = code.trim().to_ascii_lowercase();
        let base = code.split(['-', '_']).next().unwrap_or_default();
        match base {
            "en" => Some(Self::En),
            "de" => Some(Self::De),
            "es" => Some(Self::Es),
            "ar" => Some(Self::Ar),
            "hi" => Some(Self::Hi),
            "zh" if !code.contains("hant") => Some(Self::ZhHans),
            _ => None,
        }
    }
}

/// The setting "Language on the forge". Stored as `app`, `issue` or a language code.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ForgeLanguage {
    /// The language of each issue ([`detect`]); the app language when it is unclear.
    #[serde(rename = "issue")]
    Issue,
    #[serde(rename = "en")]
    En,
    #[serde(rename = "de")]
    De,
    #[serde(rename = "es")]
    Es,
    #[serde(rename = "ar")]
    Ar,
    #[serde(rename = "hi")]
    Hi,
    #[serde(rename = "zh-Hans")]
    ZhHans,
    /// The app's display language. Also catches unknown values (serde requires it last).
    #[default]
    #[serde(rename = "app", other)]
    App,
}

impl ForgeLanguage {
    /// The fixed language this choice stands for, if it is one.
    #[must_use]
    pub const fn fixed(self) -> Option<Locale> {
        match self {
            Self::En => Some(Locale::En),
            Self::De => Some(Locale::De),
            Self::Es => Some(Locale::Es),
            Self::Ar => Some(Locale::Ar),
            Self::Hi => Some(Locale::Hi),
            Self::ZhHans => Some(Locale::ZhHans),
            Self::App | Self::Issue => None,
        }
    }

    /// The language to write in: `app` is the app language, `issue` the text Gitoodo answers
    /// (title and body of the issue), read only for [`Self::Issue`].
    #[must_use]
    pub fn resolve(self, app: Locale, issue: &str) -> Locale {
        match self {
            Self::App => app,
            Self::Issue => detect(issue).unwrap_or(app),
            fixed => fixed.fixed().unwrap_or(app),
        }
    }

    /// The choice for one repository: its own override, else the global setting.
    #[must_use]
    pub fn effective(global: Self, repo: Option<Self>) -> Self {
        repo.unwrap_or(global)
    }
}

/// What a service needs to pick the language for one repository: the global choice and the
/// app language it falls back to. Built from the app settings ([`Self::from_settings`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForgeWriting {
    pub language: ForgeLanguage,
    pub app: Locale,
}

impl ForgeWriting {
    /// The global choice and the app language of `settings`.
    #[must_use]
    pub fn from_settings(settings: &crate::store::settings::Settings) -> Self {
        Self {
            language: settings.forge_language,
            app: settings.app_locale(),
        }
    }

    /// Reads the choice from the app settings in `dir` without touching the file: a missing,
    /// unreadable or broken file gives the defaults (app language, English), and nothing is moved
    /// aside as the full settings load would do with a broken file.
    #[must_use]
    pub fn read(dir: &std::path::Path) -> Self {
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Part {
            language: Option<Language>,
            forge_language: Option<ForgeLanguage>,
            window_language: Option<Language>,
        }
        let part = std::fs::read(dir.join(crate::store::settings::SETTINGS_FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
            .map(|value| {
                // Field by field, so one value of a newer version does not hide the others.
                let field = |name: &str| value.get(name).cloned().unwrap_or_default();
                Part {
                    language: serde_json::from_value(field("language")).ok().flatten(),
                    forge_language: serde_json::from_value(field("forge_language"))
                        .ok()
                        .flatten(),
                    window_language: serde_json::from_value(field("window_language"))
                        .ok()
                        .flatten(),
                }
            })
            .unwrap_or_default();
        let app = part
            .language
            .and_then(Locale::of_language)
            .or_else(|| part.window_language.and_then(Locale::of_language))
            .unwrap_or(Locale::En);
        Self {
            language: part.forge_language.unwrap_or_default(),
            app,
        }
    }

    /// The language for an issue of a repository with the override `repo`; `issue` is its title
    /// and body.
    #[must_use]
    pub fn locale(&self, repo: Option<ForgeLanguage>, issue: &str) -> Locale {
        ForgeLanguage::effective(self.language, repo).resolve(self.app, issue)
    }
}

/// Fewest words of a Latin-script text that [`detect`] decides on.
pub const MIN_WORDS: usize = 8;
/// Fewest function words of the winning language in a Latin-script text.
const MIN_HITS: usize = 3;
/// Fewest letters of an Arabic or Devanagari text, and Han characters of a Chinese one.
const MIN_LETTERS: usize = 12;
const MIN_HAN: usize = 6;
/// Share of the weighted letters the main script must have; below it the text counts as mixed.
const MAIN_SHARE: f64 = 0.7;

/// The language `text` is written in, or `None` when it is too short, mixed or none of the six.
///
/// Code (fenced and inline), HTML comments (Gitoodo's markers), links, mentions and issue
/// references are ignored. The script decides Arabic, Hindi (Devanagari) and Chinese (Han); a
/// Latin-script text is English, German or Spanish when at least [`MIN_WORDS`] words remain, at
/// least three of them are frequent function words of that language and it has at least twice
/// as many as the runner-up. Callers fall back to the app language on `None`.
#[must_use]
pub fn detect(text: &str) -> Option<Locale> {
    let prose = prose(text);
    let mut latin = 0usize;
    let mut arabic = 0usize;
    let mut devanagari = 0usize;
    let mut han = 0usize;
    for c in prose.chars() {
        match script(c) {
            Some(Script::Latin) => latin += 1,
            Some(Script::Arabic) => arabic += 1,
            Some(Script::Devanagari) => devanagari += 1,
            Some(Script::Han) => han += 1,
            None => {}
        }
    }
    // A Han character carries about a word; weigh it like three Latin letters.
    let weights = [
        (Script::Latin, latin as f64),
        (Script::Arabic, arabic as f64),
        (Script::Devanagari, devanagari as f64),
        (Script::Han, han as f64 * 3.0),
    ];
    let total: f64 = weights.iter().map(|(_, w)| w).sum();
    if total == 0.0 {
        return None;
    }
    let (main, weight) = weights
        .iter()
        .copied()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((Script::Latin, 0.0));
    if weight / total < MAIN_SHARE {
        return None;
    }
    match main {
        Script::Arabic => (arabic >= MIN_LETTERS).then_some(Locale::Ar),
        Script::Devanagari => (devanagari >= MIN_LETTERS).then_some(Locale::Hi),
        Script::Han => (han >= MIN_HAN).then_some(Locale::ZhHans),
        Script::Latin => latin_language(&prose),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Script {
    Latin,
    Arabic,
    Devanagari,
    Han,
}

fn script(c: char) -> Option<Script> {
    let code = u32::from(c);
    match code {
        0x41..=0x5A | 0x61..=0x7A | 0xC0..=0x24F if c.is_alphabetic() => Some(Script::Latin),
        0x600..=0x6FF | 0x750..=0x77F | 0x8A0..=0x8FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF
            if c.is_alphabetic() =>
        {
            Some(Script::Arabic)
        }
        0x900..=0x97F if c.is_alphabetic() || is_devanagari_sign(code) => Some(Script::Devanagari),
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => Some(Script::Han),
        _ => None,
    }
}

/// Devanagari vowel signs and the virama are marks, not letters, but belong to the word.
const fn is_devanagari_sign(code: u32) -> bool {
    matches!(code, 0x900..=0x903 | 0x93A..=0x94F | 0x962..=0x963)
}

/// The text without code, HTML comments, links, mentions and issue references.
fn prose(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if let Some(open) = fence {
            if trimmed.starts_with(open) {
                fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") {
            fence = Some("```");
            continue;
        }
        if trimmed.starts_with("~~~") {
            fence = Some("~~~");
            continue;
        }
        // Indented code (four spaces or a tab) is code too.
        if line.starts_with("    ") || line.starts_with('\t') {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    let out = strip_between(&out, "<!--", "-->");
    let out = strip_inline_code(&out);
    out.split_whitespace()
        .filter(|word| {
            !(word.contains("://")
                || word.starts_with("www.")
                || word.starts_with('@')
                || word.starts_with('#')
                || word.contains('/')
                || word.contains('_'))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_between(text: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(open) {
        out.push_str(&rest[..start]);
        match rest[start + open.len()..].find(close) {
            Some(end) => rest = &rest[start + open.len() + end + close.len()..],
            None => return out,
        }
        out.push(' ');
    }
    out.push_str(rest);
    out
}

fn strip_inline_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut inside = false;
    for c in text.chars() {
        if c == '`' {
            inside = !inside;
            out.push(' ');
        } else if !inside {
            out.push(c);
        }
    }
    out
}

/// Frequent function words that belong to one language only (words shared by two of them, such
/// as `in`, `was`, `no` or `a`, are left out).
const ENGLISH: &[&str] = &[
    "the", "and", "is", "are", "to", "of", "that", "this", "it", "with", "for", "be", "not",
    "should", "would", "when", "what", "which", "there", "they", "have", "has", "you", "we", "on",
    "from", "but", "can", "does", "do", "if", "or", "an", "at", "by", "after", "before", "it's",
    "doesn't", "don't", "into", "only", "also",
];
const GERMAN: &[&str] = &[
    "der", "die", "das", "und", "ist", "nicht", "ein", "eine", "einen", "zu", "mit", "auf", "für",
    "sich", "dem", "den", "des", "auch", "wird", "werden", "wenn", "dass", "oder", "aber", "bei",
    "noch", "nach", "wie", "soll", "sollte", "kann", "muss", "nur", "schon", "ich", "wir", "sie",
    "es", "im", "zum", "zur", "vom", "beim", "keine", "kein", "hat", "sind", "wurde", "jetzt",
];
const SPANISH: &[&str] = &[
    "el", "la", "los", "las", "y", "es", "que", "de", "del", "en", "un", "una", "por", "para",
    "con", "se", "su", "lo", "al", "como", "pero", "más", "esta", "este", "está", "son", "hay",
    "debe", "puede", "cuando", "también", "sin", "sobre", "muy", "ya", "porque", "nos", "le",
    "les", "fue", "ser", "tiene", "hacer",
];

fn latin_language(prose: &str) -> Option<Locale> {
    let words: Vec<String> = prose
        .split(|c: char| !(c.is_alphabetic() || c == '\''))
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.len() < MIN_WORDS {
        return None;
    }
    let count = |list: &[&str]| words.iter().filter(|w| list.contains(&w.as_str())).count();
    // Letters only one of the three languages uses count like a function word.
    let marks = |set: &[char]| prose.chars().filter(|c| set.contains(c)).count();
    let mut scores = [
        (Locale::En, count(ENGLISH)),
        (
            Locale::De,
            count(GERMAN) + marks(&['ä', 'ö', 'ü', 'ß', 'Ä', 'Ö', 'Ü']),
        ),
        (
            Locale::Es,
            count(SPANISH) + marks(&['ñ', 'Ñ', '¿', '¡', 'á', 'í', 'ó', 'ú', 'é']),
        ),
    ];
    // `es` and `die` are shared by Spanish/German and German/English; they stay in one list
    // each and the margin below keeps the shared words from tipping a close call.
    scores.sort_by_key(|a| std::cmp::Reverse(a.1));
    let (best, hits) = scores[0];
    let runner_up = scores[1].1;
    (hits >= MIN_HITS && hits >= runner_up * 2 && hits > runner_up).then_some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_mode_picks_its_language() {
        let german = "Die Liste lädt zu langsam, wenn das Repository mehr als tausend Issues hat \
                      und der Server weit weg ist.";
        assert_eq!(ForgeLanguage::App.resolve(Locale::Es, german), Locale::Es);
        assert_eq!(ForgeLanguage::En.resolve(Locale::Es, german), Locale::En);
        assert_eq!(ForgeLanguage::Issue.resolve(Locale::Es, german), Locale::De);
        assert_eq!(
            ForgeLanguage::Issue.resolve(Locale::Ar, "Fix it"),
            Locale::Ar
        );
        for (choice, locale) in [
            (ForgeLanguage::De, Locale::De),
            (ForgeLanguage::Es, Locale::Es),
            (ForgeLanguage::Ar, Locale::Ar),
            (ForgeLanguage::Hi, Locale::Hi),
            (ForgeLanguage::ZhHans, Locale::ZhHans),
        ] {
            assert_eq!(choice.resolve(Locale::En, german), locale);
            assert_eq!(choice.fixed(), Some(locale));
        }
    }

    #[test]
    fn a_repo_override_wins_over_the_global_choice() {
        let writing = ForgeWriting {
            language: ForgeLanguage::En,
            app: Locale::De,
        };
        assert_eq!(writing.locale(None, "x"), Locale::En);
        assert_eq!(writing.locale(Some(ForgeLanguage::App), "x"), Locale::De);
        assert_eq!(writing.locale(Some(ForgeLanguage::Hi), "x"), Locale::Hi);
        let spanish =
            "El botón no funciona cuando la lista está vacía y el usuario pulsa dos veces.";
        assert_eq!(
            writing.locale(Some(ForgeLanguage::Issue), spanish),
            Locale::Es
        );
    }

    #[test]
    fn the_setting_is_stored_as_codes_and_unknown_values_mean_app() {
        let codes = [
            (ForgeLanguage::App, "\"app\""),
            (ForgeLanguage::Issue, "\"issue\""),
            (ForgeLanguage::En, "\"en\""),
            (ForgeLanguage::ZhHans, "\"zh-Hans\""),
        ];
        for (value, json) in codes {
            assert_eq!(serde_json::to_string(&value).unwrap(), json);
            assert_eq!(serde_json::from_str::<ForgeLanguage>(json).unwrap(), value);
        }
        assert_eq!(
            serde_json::from_str::<ForgeLanguage>("\"fr\"").unwrap(),
            ForgeLanguage::App
        );
        assert_eq!(Locale::parse("de-AT"), Some(Locale::De));
        assert_eq!(Locale::parse("zh-Hant"), None);
        assert_eq!(Locale::parse("ZH-cn"), Some(Locale::ZhHans));
        for locale in Locale::ALL {
            assert_eq!(Locale::parse(locale.code()), Some(locale));
        }
    }

    #[test]
    fn detects_each_language_from_a_normal_issue() {
        let cases = [
            (
                "The settings page crashes when the list of accounts is empty. It should show a \
                 hint instead.",
                Locale::En,
            ),
            (
                "Die Einstellungen stürzen ab, wenn die Liste der Konten leer ist. Es sollte \
                 stattdessen ein Hinweis erscheinen.",
                Locale::De,
            ),
            (
                "La página de ajustes falla cuando la lista de cuentas está vacía. Debe mostrar \
                 un aviso en su lugar.",
                Locale::Es,
            ),
            (
                "تتعطل صفحة الإعدادات عندما تكون قائمة الحسابات فارغة. يجب أن تظهر رسالة بدلاً من ذلك.",
                Locale::Ar,
            ),
            (
                "खातों की सूची खाली होने पर सेटिंग्स पेज बंद हो जाता है। इसके बजाय एक संकेत दिखना चाहिए।",
                Locale::Hi,
            ),
            (
                "账户列表为空时设置页面会崩溃。应该改为显示提示。",
                Locale::ZhHans,
            ),
        ];
        for (text, locale) in cases {
            assert_eq!(detect(text), Some(locale), "{text}");
        }
    }

    #[test]
    fn short_mixed_or_foreign_text_gives_no_language() {
        for text in [
            "",
            "Fix it",
            "Bug: login",
            "Update deps",
            "```\nlet the = and; is to of;\n```",
            // Half German, half English: no clear winner.
            "Die Liste ist leer und the list is empty and der Server ist down and it is slow.",
            // French is none of the six.
            "Le bouton ne marche pas quand on clique deux fois sur la liste des comptes.",
            // Arabic and English in equal measure.
            "The list is empty and nothing loads at all القائمة فارغة ولا شيء يعمل",
            // Too few Han characters.
            "修复",
        ] {
            assert_eq!(detect(text), None, "{text:?}");
        }
    }

    #[test]
    fn code_markers_and_links_do_not_count() {
        // English code and a Gitoodo marker around a short German sentence: German wins.
        let text = "<!-- gitoodo:questions v2 id=\"a\" kind=\"worker\" -->\n\
                    Bitte die Funktion umbenennen, weil der Name nicht mehr passt und es \
                    verwirrt.\n\n```rust\nfn the_function_is_to_be_renamed_for_the_api() {}\n\
                    // this is the old one and it is not used\n```\n\
                    See https://example.com/the/docs/and/the/notes and `the is and of to`.";
        assert_eq!(detect(text), Some(Locale::De));
        // English technical words in a Chinese issue do not make it mixed.
        assert_eq!(
            detect("请把 API 的超时时间改为可配置，并在 README 中说明默认值。"),
            Some(Locale::ZhHans)
        );
    }

    #[test]
    fn the_services_read_the_choice_from_the_settings_file() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ForgeWriting::read(dir.path()), ForgeWriting::default());
        let file = dir.path().join(crate::store::settings::SETTINGS_FILE);
        std::fs::write(
            &file,
            r#"{"schema_version":3,"language":"system","window_language":"ar","forge_language":"issue"}"#,
        )
        .unwrap();
        let read = ForgeWriting::read(dir.path());
        assert_eq!(read.language, ForgeLanguage::Issue);
        assert_eq!(read.app, Locale::Ar);
        // A broken file gives the defaults and stays where it is.
        std::fs::write(&file, "{not json").unwrap();
        assert_eq!(ForgeWriting::read(dir.path()), ForgeWriting::default());
        assert!(file.exists());
        // The same as the full settings load.
        let settings = crate::store::settings::Settings {
            language: Language::Es,
            forge_language: ForgeLanguage::De,
            ..Default::default()
        };
        crate::store::settings::save_settings(dir.path(), &settings).unwrap();
        assert_eq!(
            ForgeWriting::read(dir.path()),
            ForgeWriting::from_settings(&settings)
        );
    }

    #[test]
    fn the_app_locale_follows_the_setting_then_the_window() {
        let mut settings = crate::store::settings::Settings::default();
        assert_eq!(settings.app_locale(), Locale::En, "nothing known: English");
        settings.window_language = Some(Language::Hi);
        assert_eq!(settings.app_locale(), Locale::Hi);
        settings.language = Language::De;
        assert_eq!(settings.app_locale(), Locale::De);
        assert_eq!(ForgeWriting::from_settings(&settings).app, Locale::De);
    }
}
