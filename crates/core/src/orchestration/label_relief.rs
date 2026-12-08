//! Labels nothing can fulfil never block an issue for good (#2520). A ready issue whose `host:` or
//! `os:` label asks for a machine or system the user does not have (an unknown name, a system no
//! worker machine runs, labels that contradict each other) waited calmly forever: issues adopted
//! from an older setup kept `host:` labels for machines that no longer exist, and whole
//! repositories stood still without anyone seeing why.
//!
//! Once such a wait has held for [`RELIEF_AFTER_SECS`] (and this dispatcher has watched it for
//! [`SETTLE_SECS`], so a machine that has not reported its system after a restart never counts
//! as missing), the dispatcher removes those labels and says so on the issue. The issue then runs
//! on the machines there are; a worker that really needs the other system hands it back as
//! usual. A label is removed at most once per issue ([`Relieved`]): when it comes back, it was
//! meant, and the wait stays with its notification for the person.

use crate::forge_language::Locale;
use crate::host_wait::WaitReason;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

/// How long a wait for a label nothing can fulfil holds before the labels go.
pub const RELIEF_AFTER_SECS: i64 = 60 * 60;
/// How long this dispatcher must have seen the wait itself before acting on it.
pub const SETTLE_SECS: i64 = 15 * 60;

const FILE: &str = "label-relief.json";

/// Whether `reason` comes from the issue's own `host:`/`os:` labels asking for what no machine
/// of the user is, rather than from a machine's state (offline, full, missing command).
#[must_use]
pub const fn relievable(reason: WaitReason) -> bool {
    matches!(
        reason,
        WaitReason::UnknownHost | WaitReason::NoPlatform | WaitReason::OsMismatch
    )
}

/// Whether a relievable wait is due: it held for [`RELIEF_AFTER_SECS`] since `since` and this
/// dispatcher has watched it since `seen` for [`SETTLE_SECS`].
#[must_use]
pub const fn due(since: i64, seen: i64, now: i64) -> bool {
    now - since >= RELIEF_AFTER_SECS && now - seen >= SETTLE_SECS
}

/// The labels of an issue that place it (`host:…`, `os:…`, any case), as on the forge.
#[must_use]
pub fn placing_labels(labels: &[String]) -> Vec<String> {
    labels
        .iter()
        .filter(|label| {
            let lower = label.to_ascii_lowercase();
            lower.starts_with("host:") || lower.starts_with("os:")
        })
        .cloned()
        .collect()
}

/// The labels already removed once, as `<issue key>|<label>` (lower case).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relieved {
    #[serde(default)]
    pub removed: BTreeSet<String>,
}

fn entry(key: &str, label: &str) -> String {
    format!("{key}|{}", label.to_ascii_lowercase())
}

impl Relieved {
    /// The record in `state_dir`; a missing or broken file is empty.
    #[must_use]
    pub fn load(state_dir: &Path) -> Self {
        std::fs::read(state_dir.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Writes the record to `state_dir`.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, state_dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(state_dir)?;
        let path = state_dir.join(FILE);
        let tmp = path.with_extension("json.tmp");
        std::fs::write(
            &tmp,
            serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?,
        )?;
        std::fs::rename(&tmp, &path)
    }

    /// Of `labels` on the issue `key`, those never removed before.
    #[must_use]
    pub fn fresh(&self, key: &str, labels: &[String]) -> Vec<String> {
        labels
            .iter()
            .filter(|label| !self.removed.contains(&entry(key, label)))
            .cloned()
            .collect()
    }

    /// Notes that `label` was removed from the issue `key`.
    pub fn note(&mut self, key: &str, label: &str) {
        self.removed.insert(entry(key, label));
    }
}

/// The comment on the issue in its forge language: which labels went, why, and what to do when
/// the system was really needed.
#[must_use]
pub fn comment(locale: Locale, labels: &[String]) -> String {
    let list = labels
        .iter()
        .map(|l| format!("`{l}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let text = match locale {
        // spellchecker:off (German and Spanish text)
        Locale::De => format!(
            "Gitoodo hat {list} entfernt: Keiner deiner Rechner erfüllt das, und das Issue hat \
             deshalb über eine Stunde nur gewartet. Es läuft jetzt auf den vorhandenen Rechnern. \
             Braucht es wirklich dieses System, richte einen passenden Worker-Rechner ein und \
             setze das Label wieder; ein zweites Mal entfernt Gitoodo es nicht."
        ),
        // spellchecker:on
        Locale::Es => format!(
            "Gitoodo quitó {list}: ninguna de tus máquinas lo cumple, así que la incidencia solo \
             esperó durante más de una hora. Ahora se ejecuta en las máquinas disponibles. Si de \
             verdad necesita ese sistema, configura una máquina de trabajo adecuada y vuelve a \
             poner la etiqueta; Gitoodo no la quitará una segunda vez."
        ),
        Locale::Ar => format!(
            "أزال Gitoodo {list}: لا يلبي أي من أجهزتك ذلك، لذا انتظرت المسألة أكثر من ساعة دون \
             عمل. تعمل الآن على الأجهزة المتاحة. إن كانت تحتاج هذا النظام فعلًا، فأعدّ جهاز عمل \
             مناسبًا وأعد وضع التسمية؛ لن يزيلها Gitoodo مرة ثانية."
        ),
        Locale::Hi => format!(
            "Gitoodo ने {list} हटा दिया: आपकी कोई भी मशीन इसे पूरा नहीं करती, इसलिए इश्यू एक \
             घंटे से ज़्यादा सिर्फ़ इंतज़ार करता रहा। अब यह उपलब्ध मशीनों पर चलता है। अगर इसे \
             सच में वही सिस्टम चाहिए, तो एक उपयुक्त वर्कर मशीन सेट करें और लेबल फिर से लगाएँ; \
             Gitoodo इसे दूसरी बार नहीं हटाएगा।"
        ),
        Locale::ZhHans => format!(
            "Gitoodo 移除了 {list}：你的机器都不满足该要求，因此这个议题已空等一个多小时。\
             现在它会在现有机器上运行。如果确实需要该系统，请设置合适的工作机器并重新加上该标签；\
             Gitoodo 不会再次移除它。"
        ),
        Locale::En => format!(
            "Gitoodo removed {list}: none of your machines fulfils it, so the issue only waited \
             for over an hour. It now runs on the machines there are. If it really needs that \
             system, set up a matching worker machine and put the label back; Gitoodo will not \
             remove it a second time."
        ),
    };
    format!("{text}\n\n<!-- gitoodo:auto -->")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_waits_the_labels_cause_are_relieved() {
        for reason in [
            WaitReason::UnknownHost,
            WaitReason::NoPlatform,
            WaitReason::OsMismatch,
        ] {
            assert!(relievable(reason), "{reason:?}");
        }
        for reason in [
            WaitReason::Offline,
            WaitReason::ToolMissing,
            WaitReason::LoginExpired,
            WaitReason::AtCapacity,
            WaitReason::DiskLow,
            WaitReason::UpdatePending,
        ] {
            assert!(!relievable(reason), "{reason:?}");
        }
    }

    #[test]
    fn a_wait_is_due_after_an_hour_and_a_settled_watch() {
        let now = 100_000;
        assert!(due(now - RELIEF_AFTER_SECS, now - SETTLE_SECS, now));
        assert!(!due(now - RELIEF_AFTER_SECS + 1, now - SETTLE_SECS, now));
        assert!(
            !due(now - 10 * RELIEF_AFTER_SECS, now - 60, now),
            "an old wait right after a restart waits for the machines to report"
        );
    }

    #[test]
    fn the_placing_labels_are_host_and_os_in_any_case() {
        let labels = [
            "ready".to_owned(),
            "host:ubu".to_owned(),
            "OS:linux".to_owned(),
            "hosting".to_owned(),
        ];
        assert_eq!(placing_labels(&labels), ["host:ubu", "OS:linux"]);
    }

    #[test]
    fn a_label_is_removed_once_and_the_record_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let key = "a/o/r#1";
        let labels = ["host:ubu".to_owned()];
        let mut relieved = Relieved::load(dir.path());
        assert_eq!(relieved.fresh(key, &labels), labels);
        relieved.note(key, "host:ubu");
        relieved.save(dir.path()).unwrap();
        let again = Relieved::load(dir.path());
        assert!(again.fresh(key, &["Host:UBU".to_owned()]).is_empty());
        assert_eq!(again.fresh("a/o/r#2", &labels), labels);
    }

    #[test]
    fn the_comment_names_the_labels_in_every_language() {
        let labels = ["host:ubu".to_owned()];
        for locale in [
            Locale::En,
            Locale::De,
            Locale::Es,
            Locale::Ar,
            Locale::Hi,
            Locale::ZhHans,
        ] {
            let text = comment(locale, &labels);
            assert!(text.contains("`host:ubu`"), "{locale:?}");
            assert!(text.ends_with("<!-- gitoodo:auto -->"), "{locale:?}");
        }
        assert!(comment(Locale::De, &labels).contains("entfernt"));
    }
}
