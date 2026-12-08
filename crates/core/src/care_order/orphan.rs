//! Orphaned person pull requests (#2604): an open pull request nobody looks after any more.
//!
//! The dispatcher's hourly hygiene round looks at every open pull request of a repository whose
//! autopilot is on ([`RepoState::Active`](crate::orchestration::config::RepoState::Active)) that
//! is neither a worker's pull request nor in Gitoodo's care ([`super::outside`]), and never at a
//! draft or a fork. Such a pull request is orphaned when
//!
//! - its author's account was deleted ([`PullStatus::author_gone`]): nobody can answer for it, so
//!   Gitoodo adopts it by itself. It sets the care label with Gitoodo merging
//!   ([`super::MergeBy::Gitoodo`]) and leaves a short note ([`adopted_note`]) why and how to take
//!   it back (remove the label). From there the care order runs like any other: the pull request
//!   review, the approval policy and the merge gate all apply, and a stall asks a person as usual.
//!   A pull request Gitoodo adopted once is never adopted again, so removing the label stays the
//!   person's decision ([`Mark::Left`]); the note's marker ([`ADOPTED_MARKER`]) keeps that even
//!   when the state file is lost;
//! - its author still exists but nothing happened on it for [`NO_ACTIVITY`] (neither the forge's
//!   last update nor the head commit is newer, [`quiet`]): Gitoodo asks once per pull request and
//!   head commit ([`question`], id [`question_id`]) what should happen: take it over and merge,
//!   take it over with the person merging, close it, or leave it. It recommends taking it over
//!   when only failing checks or a conflict hold it up ([`recommendation`]), otherwise leaving it.
//!   The answer ([`answer_of`]) is applied by itself: the care label, closing, or
//!   [`Mark::Left`], which keeps Gitoodo from asking again until a new push changes the head.
//!
//! [`Book`] keeps what happened per pull request in `<state_dir>/orphan-pulls.json`, keyed by
//! [`WorkKey::pull`]; the app reads it to show the state on the pull request.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::{MergeBy, Own};
use crate::answer::{Answer, parse_marker_answer, parse_plain_answer};
use crate::forge_language::Locale;
use crate::model::{ChecksState, Comment, Mergeable, PullStatus};
use crate::orchestration::config::Profile;
use crate::question::{BlockKind, parse_questions};
use crate::question_render::{AskOption, AskQuestion, AskSpec, render_in};
use crate::work_key::WorkKey;

/// How long a living author's pull request may rest (no update on the forge, no new commit)
/// before Gitoodo asks what should happen with it.
pub const NO_ACTIVITY: time::Duration = time::Duration::days(3);

/// File name inside `<state_dir>`.
pub const FILE_NAME: &str = "orphan-pulls.json";

/// The marker in the note of an adoption: a pull request with it was adopted once, so Gitoodo
/// never adopts it again (a removed label is the person's decision).
pub const ADOPTED_MARKER: &str = "<!-- gitoodo:orphan-adopted -->";

/// Where an orphaned pull request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    /// Gitoodo took it over: by itself (deleted author) or on a person's answer.
    Adopted,
    /// The question what should happen is open.
    Asked,
    /// A person decided to leave it (the answer, or the removed label of an adoption).
    Left,
}

/// What Gitoodo did with one orphaned pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub mark: Mark,
    /// The head commit it was judged at; a new push asks again.
    pub head: String,
    /// The id of the question block while [`Mark::Asked`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    /// Unix seconds of the change.
    pub at: i64,
}

/// Every orphaned pull request Gitoodo acted on, keyed by [`WorkKey::pull`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    #[serde(default)]
    pub pulls: BTreeMap<String, Entry>,
}

/// Path of the file in `state_dir`.
#[must_use]
pub fn path_in(state_dir: &Path) -> PathBuf {
    state_dir.join(FILE_NAME)
}

/// The book's key of pull request `number` of `repo` on `account`.
#[must_use]
pub fn key(account: &str, repo: &str, number: u64) -> String {
    WorkKey::pull(account, repo, number).to_string()
}

impl Book {
    /// Loads the book; a missing or broken file is an empty one.
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read_to_string(path_in(state_dir))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Saves the book atomically.
    ///
    /// # Errors
    /// The state directory or file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(state_dir)?;
        let path = path_in(state_dir);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, &path)
    }

    /// Loads, changes and saves the book (only when `f` changed it).
    ///
    /// # Errors
    /// The book cannot be written.
    pub fn update<R>(state_dir: &Path, f: impl FnOnce(&mut Self) -> R) -> std::io::Result<R> {
        let mut book = Self::load(state_dir);
        let before = book.clone();
        let out = f(&mut book);
        if book != before {
            book.save(state_dir)?;
        }
        Ok(out)
    }

    /// The mark of pull request `number` of `repo` on `account`, for the app.
    #[must_use]
    pub fn mark(&self, account: &str, repo: &str, number: u64) -> Option<Mark> {
        self.pulls.get(&key(account, repo, number)).map(|e| e.mark)
    }

    /// Forgets the entries of `account`/`repo` whose pull requests are no longer open (`open`
    /// holds the open numbers); `true` when one went.
    pub fn keep_open(&mut self, account: &str, repo: &str, open: &[u64]) -> bool {
        let before = self.pulls.len();
        self.pulls.retain(|k, _| {
            WorkKey::parse(k).is_none_or(|w| {
                w.account != account
                    || w.repo != repo
                    || w.item.pull_number().is_none_or(|n| open.contains(&n))
            })
        });
        self.pulls.len() != before
    }
}

/// Whether Gitoodo looks at `pull` at all: a person's pull request outside its care
/// ([`super::outside`]), no draft and no fork.
#[must_use]
pub fn candidate(pull: &PullStatus, profile: &Profile, own: Own<'_>) -> bool {
    !pull.draft && !pull.fork && super::outside(pull, profile, own)
}

/// Whether nothing happened on a pull request for [`NO_ACTIVITY`] at `now`: neither its last
/// update (`updated`) nor its head commit (`head`) is newer. Without the forge's last update
/// nothing counts as quiet; a head without a date is judged by the update alone.
#[must_use]
pub fn quiet(
    updated: Option<OffsetDateTime>,
    head: Option<OffsetDateTime>,
    now: OffsetDateTime,
) -> bool {
    let Some(updated) = updated else {
        return false;
    };
    let last = head.map_or(updated, |head| head.max(updated));
    now - last >= NO_ACTIVITY
}

/// What the hygiene round does with a candidate ([`candidate`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Adopt it: care label with Gitoodo merging, and the note.
    Adopt,
    /// Ask the question with this id.
    Ask(String),
    /// Nothing (not orphaned, or already handled at this head).
    Skip,
}

/// The step for `pull` at head commit `head`, with what the book holds on it (`entry`). `quiet`
/// is [`quiet`] of the pull request; `adopted_before` whether its comments carry the
/// [`ADOPTED_MARKER`] (only asked for a deleted author's pull request without an entry).
#[must_use]
pub fn step(
    pull: &PullStatus,
    entry: Option<&Entry>,
    head: &str,
    quiet: bool,
    adopted_before: bool,
) -> Step {
    if pull.author_gone {
        // Adopted once, never again: a removed label is the person's decision.
        return if entry.is_some() || adopted_before {
            Step::Skip
        } else {
            Step::Adopt
        };
    }
    if entry.is_some_and(|e| e.head == head) || !quiet {
        return Step::Skip;
    }
    Step::Ask(question_id(pull.number, head))
}

/// The id of the question on pull request `number` at head commit `head`: one question per pull
/// request and head, so a repeated round never asks twice (`gitoodo ask` refuses a repeated id).
#[must_use]
pub fn question_id(number: u64, head: &str) -> String {
    let short: String = head.chars().take(12).collect();
    format!("orphan-pull-{number}-{short}")
}

/// The recommended option: taking it over and merging (`a`) when only failing checks or a merge
/// conflict hold it up, which Gitoodo repairs; otherwise leaving it (`d`).
#[must_use]
pub fn recommendation(pull: &PullStatus) -> &'static str {
    if pull.checks == ChecksState::Failure || pull.mergeable == Mergeable::Conflict {
        "a"
    } else {
        "d"
    }
}

/// A person's answer to the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Gitoodo takes it over with the given merge choice.
    TakeOver(MergeBy),
    /// Close the pull request.
    Close,
    /// Leave it until a new push.
    Leave,
}

/// The answer to question `id` in the pull request's `comments`: the first trusted answer by
/// hand after the question (`trusted` gets the login; Gitoodo's own comments never count).
#[must_use]
pub fn answer_of(
    comments: &[Comment],
    id: &str,
    trusted: &dyn Fn(&str) -> bool,
) -> Option<Decision> {
    let (at, block) = comments.iter().enumerate().find_map(|(at, c)| {
        parse_questions(&c.body)
            .into_iter()
            .find(|b| b.id == id)
            .map(|b| (at, b))
    })?;
    comments[at + 1..].iter().find_map(|c| {
        if !trusted(&c.author) || crate::authorship::is_automated(&c.body) {
            return None;
        }
        let answers = match parse_marker_answer(&c.body) {
            Some((answered, answers)) if answered == id => answers,
            Some(_) => return None,
            None => parse_plain_answer(&c.body, &block)?,
        };
        answers.into_iter().find_map(|a| match a {
            Answer::Choice { number: 1, keys } => match keys.first().map(String::as_str) {
                Some("a") => Some(Decision::TakeOver(MergeBy::Gitoodo)),
                Some("b") => Some(Decision::TakeOver(MergeBy::Person)),
                Some("c") => Some(Decision::Close),
                Some("d") => Some(Decision::Leave),
                _ => None,
            },
            _ => None,
        })
    })
}

/// The note on a deleted author's pull request Gitoodo adopted, in `locale`; `label` is the
/// repository's name of the care label with Gitoodo merging.
#[must_use]
pub fn adopted_note(locale: Locale, label: &str) -> String {
    let text = texts(locale).adopted.replace("{label}", label);
    crate::authorship::mark(&format!("{ADOPTED_MARKER}\n{text}"))
}

/// Whether one of `comments` is the note of an earlier adoption.
#[must_use]
pub fn adopted_before(comments: &[Comment]) -> bool {
    comments.iter().any(|c| c.body.contains(ADOPTED_MARKER))
}

/// The question on a living author's quiet pull request, question format v2
/// (`docs/question-format.md`) in `locale`, without an addressee: `gitoodo ask`'s routing names
/// the person like for every other question.
///
/// # Errors
/// The spec breaks the format (never for these texts).
pub fn question(pull: &PullStatus, id: &str, locale: Locale) -> Result<String, String> {
    let t = texts(locale);
    let fill = |text: &str| {
        text.replace("{pull}", &pull.number.to_string())
            .replace("{days}", &NO_ACTIVITY.whole_days().to_string())
    };
    let option = |label: &str, then: &str| AskOption {
        label: label.to_owned(),
        consequence: Some(then.to_owned()),
    };
    let spec = AskSpec {
        id: id.to_owned(),
        to: String::new(),
        name: None,
        context: vec![fill(t.quiet), t.nobody.to_owned()],
        deadline: None,
        questions: vec![AskQuestion {
            text: t.ask.to_owned(),
            kind: "single".to_owned(),
            options: vec![
                option(t.merge, t.merge_then),
                option(t.person, t.person_then),
                option(t.close, t.close_then),
                option(t.leave, t.leave_then),
            ],
            recommendation: Some(recommendation(pull).to_owned()),
        }],
    };
    render_in(&spec, BlockKind::Approval, locale)
}

/// The texts in one forge language.
struct Texts {
    adopted: &'static str,
    quiet: &'static str,
    nobody: &'static str,
    ask: &'static str,
    merge: &'static str,
    merge_then: &'static str,
    person: &'static str,
    person_then: &'static str,
    close: &'static str,
    close_then: &'static str,
    leave: &'static str,
    leave_then: &'static str,
}

const fn texts(locale: Locale) -> Texts {
    match locale {
        Locale::En => Texts {
            adopted: "Gitoodo has taken over this pull request: the account that opened it no longer exists, so nobody else looks after it. Gitoodo keeps it up to date, repairs failing checks and conflicts, and merges it once the review, the approval and the repository's rules allow. If you do not want that, remove the label `{label}`; Gitoodo then leaves it alone.",
            quiet: "Pull request #{pull} has had no activity for {days} days: no push, no comment.",
            nobody: "It is not in Gitoodo's care, so nobody is looking after it right now.",
            ask: "What should happen with this pull request?",
            merge: "Gitoodo takes over and merges",
            merge_then: "Gitoodo repairs checks and conflicts and merges once review and rules allow",
            person: "Gitoodo takes over, I merge",
            person_then: "Gitoodo gets it ready, you merge it yourself",
            close: "Close the pull request",
            close_then: "It is closed, the branch stays",
            leave: "Leave it",
            leave_then: "Nothing changes; Gitoodo asks again only after a new push",
        },
        // spellchecker:off (German and Spanish text)
        Locale::De => Texts {
            adopted: "Gitoodo hat diesen Pull Request übernommen: Das Konto, das ihn geöffnet hat, gibt es nicht mehr, also kümmert sich sonst niemand darum. Gitoodo hält ihn aktuell, behebt fehlschlagende Prüfungen und Konflikte und führt ihn zusammen, sobald Review, Freigabe und die Regeln des Repositorys es erlauben. Wer das nicht möchte, entfernt das Label `{label}`; dann lässt Gitoodo ihn in Ruhe.",
            quiet: "Am Pull Request #{pull} ist seit {days} Tagen nichts passiert: kein Push, kein Kommentar.",
            nobody: "Er ist nicht in Gitoodos Obhut, also kümmert sich gerade niemand darum.",
            ask: "Was soll mit diesem Pull Request passieren?",
            merge: "Gitoodo übernimmt und führt zusammen",
            merge_then: "Gitoodo behebt Prüfungen und Konflikte und führt zusammen, sobald Review und Regeln es erlauben",
            person: "Gitoodo übernimmt, ich führe zusammen",
            person_then: "Gitoodo macht ihn fertig, du führst selbst zusammen",
            close: "Pull Request schließen",
            close_then: "Er wird geschlossen, der Branch bleibt",
            leave: "Liegen lassen",
            leave_then: "Nichts ändert sich; Gitoodo fragt erst nach einem neuen Push wieder",
        },
        Locale::Es => Texts {
            adopted: "Gitoodo se ha hecho cargo de esta pull request: la cuenta que la abrió ya no existe, así que nadie más se ocupa de ella. Gitoodo la mantiene al día, repara las comprobaciones fallidas y los conflictos, y la fusiona cuando la revisión, la aprobación y las reglas del repositorio lo permitan. Si no lo quieres, quita la etiqueta `{label}`; entonces Gitoodo la deja en paz.",
            quiet: "La pull request #{pull} lleva {days} días sin actividad: ningún push, ningún comentario.",
            nobody: "No está al cuidado de Gitoodo, así que ahora mismo nadie se ocupa de ella.",
            ask: "¿Qué debe pasar con esta pull request?",
            merge: "Gitoodo se hace cargo y fusiona",
            merge_then: "Gitoodo repara comprobaciones y conflictos y fusiona cuando la revisión y las reglas lo permitan",
            person: "Gitoodo se hace cargo, yo fusiono",
            // spellchecker:on
            person_then: "Gitoodo la deja lista, tú la fusionas",
            close: "Cerrar la pull request",
            close_then: "Se cierra, la rama se queda",
            leave: "Dejarla así",
            leave_then: "Nada cambia; Gitoodo vuelve a preguntar solo tras un nuevo push",
        },
        Locale::Ar => Texts {
            adopted: "تولّى Gitoodo طلب الدمج هذا: الحساب الذي فتحه لم يعد موجودًا، فلا أحد غيره يعتني به. يُبقيه Gitoodo محدّثًا، ويصلح الفحوصات الفاشلة والتعارضات، ويدمجه حين تسمح المراجعة والموافقة وقواعد المستودع. إن لم ترد ذلك فأزل الوسم `{label}`؛ عندها يتركه Gitoodo وشأنه.",
            quiet: "لم يحدث شيء في طلب الدمج #{pull} منذ {days} أيام: لا دفع ولا تعليق.",
            nobody: "إنه ليس في رعاية Gitoodo، فلا أحد يعتني به الآن.",
            ask: "ماذا ينبغي أن يحدث لطلب الدمج هذا؟",
            merge: "يتولاه Gitoodo ويدمجه",
            merge_then: "يصلح Gitoodo الفحوصات والتعارضات ويدمج حين تسمح المراجعة والقواعد",
            person: "يتولاه Gitoodo، وأنا أدمج",
            person_then: "يجهّزه Gitoodo، وتدمجه أنت بنفسك",
            close: "إغلاق طلب الدمج",
            close_then: "يُغلق، ويبقى الفرع",
            leave: "اتركه",
            leave_then: "لا يتغير شيء؛ لا يسأل Gitoodo مجددًا إلا بعد دفع جديد",
        },
        Locale::Hi => Texts {
            adopted: "Gitoodo ने यह पुल रिक्वेस्ट संभाल ली है: जिस खाते ने इसे खोला था, वह अब मौजूद नहीं है, इसलिए कोई और इसकी देखभाल नहीं करता। Gitoodo इसे अद्यतन रखता है, विफल जाँचें और टकराव ठीक करता है, और समीक्षा, स्वीकृति और रिपॉज़िटरी के नियम अनुमति दें तो इसे मर्ज करता है। अगर आप यह नहीं चाहते, तो लेबल `{label}` हटा दें; तब Gitoodo इसे छोड़ देता है।",
            quiet: "पुल रिक्वेस्ट #{pull} पर {days} दिनों से कुछ नहीं हुआ: न कोई पुश, न कोई टिप्पणी।",
            nobody: "यह Gitoodo की देखभाल में नहीं है, इसलिए अभी कोई इसकी देखभाल नहीं कर रहा।",
            ask: "इस पुल रिक्वेस्ट का क्या होना चाहिए?",
            merge: "Gitoodo संभाले और मर्ज करे",
            merge_then: "Gitoodo जाँचें और टकराव ठीक करता है और समीक्षा व नियम अनुमति दें तो मर्ज करता है",
            person: "Gitoodo संभाले, मर्ज मैं करूँ",
            person_then: "Gitoodo इसे तैयार करता है, मर्ज आप खुद करते हैं",
            close: "पुल रिक्वेस्ट बंद करें",
            close_then: "यह बंद होती है, ब्रांच बनी रहती है",
            leave: "ऐसे ही छोड़ दें",
            leave_then: "कुछ नहीं बदलता; Gitoodo नए पुश के बाद ही फिर पूछता है",
        },
        Locale::ZhHans => Texts {
            adopted: "Gitoodo 已接手这个拉取请求：创建它的账号已不存在，没有其他人照看它。Gitoodo 会保持它为最新，修复失败的检查和冲突，并在评审、批准和仓库规则允许时合并它。如果你不想这样，请移除标签 `{label}`，之后 Gitoodo 就不再管它。",
            quiet: "拉取请求 #{pull} 已有 {days} 天没有动静：没有推送，也没有评论。",
            nobody: "它不在 Gitoodo 的照看之下，所以现在没有人照看它。",
            ask: "这个拉取请求应该怎么处理？",
            merge: "Gitoodo 接手并合并",
            merge_then: "Gitoodo 修复检查和冲突，在评审和规则允许时合并",
            person: "Gitoodo 接手，我来合并",
            person_then: "Gitoodo 把它准备好，由你自己合并",
            close: "关闭拉取请求",
            close_then: "它会被关闭，分支保留",
            leave: "保持原样",
            leave_then: "什么都不变；只有新的推送之后 Gitoodo 才会再问",
        },
    }
}

#[cfg(test)]
#[path = "orphan_tests.rs"]
mod tests;
