//! The human-read line of the lease comment on an issue in the six forge languages (#1493),
//! apart so the English spell check can skip them (`_typos.toml`). The machine-readable lease
//! stays in the comment's hidden part.

use crate::forge_language::Locale;

/// The lines of one language. `{attempt}` and `{host}` mark variables.
struct Texts {
    working: &'static str,
    working_again: &'static str,
    done: &'static str,
    done_again: &'static str,
    withdrawn: &'static str,
    details: &'static str,
}

const fn texts(locale: Locale) -> &'static Texts {
    match locale {
        Locale::En => &EN,
        Locale::De => &DE,
        Locale::Es => &ES,
        Locale::Ar => &AR,
        Locale::Hi => &HI,
        Locale::ZhHans => &ZH,
    }
}

const EN: Texts = Texts {
    working: "Gitoodo is working on this ({host})",
    working_again: "Gitoodo is working on this (attempt {attempt}, {host})",
    done: "Gitoodo finished its work on this ({host})",
    done_again: "Gitoodo finished its work on this (attempt {attempt}, {host})",
    withdrawn: "Gitoodo stepped back: another installation took this issue first",
    details: "Details",
};

const DE: Texts = Texts {
    working: "Gitoodo arbeitet daran ({host})",
    working_again: "Gitoodo arbeitet daran (Versuch {attempt}, {host})",
    done: "Gitoodo hat die Arbeit daran abgeschlossen ({host})",
    done_again: "Gitoodo hat die Arbeit daran abgeschlossen (Versuch {attempt}, {host})",
    withdrawn: "Gitoodo hat sich zurückgezogen: eine andere Installation war schneller",
    details: "Details",
};

const ES: Texts = Texts {
    working: "Gitoodo está trabajando en esto ({host})",
    working_again: "Gitoodo está trabajando en esto (intento {attempt}, {host})",
    done: "Gitoodo terminó su trabajo en esto ({host})",
    done_again: "Gitoodo terminó su trabajo en esto (intento {attempt}, {host})",
    withdrawn: "Gitoodo se retiró: otra instalación tomó esta incidencia antes",
    details: "Detalles",
};

const AR: Texts = Texts {
    working: "يعمل Gitoodo على هذا ({host})",
    working_again: "يعمل Gitoodo على هذا (المحاولة {attempt}، {host})",
    done: "أنهى Gitoodo عمله على هذا ({host})",
    done_again: "أنهى Gitoodo عمله على هذا (المحاولة {attempt}، {host})",
    withdrawn: "تراجع Gitoodo: أخذت نسخة أخرى هذه المسألة أولًا",
    details: "التفاصيل",
};

const HI: Texts = Texts {
    working: "Gitoodo इस पर काम कर रहा है ({host})",
    working_again: "Gitoodo इस पर काम कर रहा है (प्रयास {attempt}, {host})",
    done: "Gitoodo ने इस पर अपना काम पूरा किया ({host})",
    done_again: "Gitoodo ने इस पर अपना काम पूरा किया (प्रयास {attempt}, {host})",
    withdrawn: "Gitoodo पीछे हट गया: किसी दूसरे इंस्टॉलेशन ने यह इश्यू पहले लिया",
    details: "विवरण",
};

const ZH: Texts = Texts {
    working: "Gitoodo 正在处理此议题（{host}）",
    working_again: "Gitoodo 正在处理此议题（第 {attempt} 次尝试，{host}）",
    done: "Gitoodo 已完成此议题的工作（{host}）",
    done_again: "Gitoodo 已完成此议题的工作（第 {attempt} 次尝试，{host}）",
    withdrawn: "Gitoodo 已退出：另一个安装先领取了此议题",
    details: "详情",
};

/// Where a lease stands, for its line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Working,
    Done,
    Withdrawn,
}

/// The visible part of a lease comment: one collapsed line in `locale` (the attempt from the
/// second one on, and the machine), unfolded the run's own note.
#[must_use]
pub fn body(locale: Locale, stage: Stage, attempt: usize, host: &str, note: &str) -> String {
    let texts = texts(locale);
    let line = match (stage, attempt > 1) {
        (Stage::Working, false) => texts.working,
        (Stage::Working, true) => texts.working_again,
        (Stage::Done, false) => texts.done,
        (Stage::Done, true) => texts.done_again,
        (Stage::Withdrawn, _) => texts.withdrawn,
    }
    .replace("{attempt}", &attempt.to_string())
    .replace("{host}", host);
    let note = note.trim();
    if note.is_empty() {
        return format!("{line}\n");
    }
    format!(
        "<details>\n<summary>{line}</summary>\n\n{}: {note}\n\n</details>\n",
        texts.details
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_calm_collapsed_line_per_lease_in_every_language() {
        let first = body(
            Locale::De,
            Stage::Working,
            1,
            "macbook",
            "Issue assigned to worker.",
        );
        assert_eq!(
            first,
            "<details>\n<summary>Gitoodo arbeitet daran (macbook)</summary>\n\n\
             Details: Issue assigned to worker.\n\n</details>\n"
        );
        let again = body(Locale::De, Stage::Done, 2, "macbook", "");
        assert_eq!(
            again,
            "Gitoodo hat die Arbeit daran abgeschlossen (Versuch 2, macbook)\n"
        );
        for locale in [
            Locale::En,
            Locale::Es,
            Locale::Ar,
            Locale::Hi,
            Locale::ZhHans,
        ] {
            let text = body(locale, Stage::Working, 3, "h1", "x");
            assert!(text.contains('3') && text.contains("h1"), "{locale:?}");
            assert!(!body(locale, Stage::Withdrawn, 1, "h1", "").contains("{"));
        }
    }
}
