//! The human-read closing notes of the dispatcher in the six forge languages (#1889): the notes
//! on an empty pull request and its issue (#1880) and the notes of `gitoodo worker close` (#1816,
//! #1880). Apart so the English spell check can skip them (`_typos.toml`). The automation marker
//! and the worker's summary stay as they are. `{name}` marks a variable.

use crate::forge_language::Locale;

pub(super) struct Texts {
    /// On the empty pull request; `{issue}`.
    pub empty_pull: &'static str,
    /// On the issue of an empty pull request, before the worker's summary; `{pull}`.
    pub empty_issue: &'static str,
    /// The summary of an empty pull request without a description.
    pub no_description: &'static str,
    /// An issue the worker found nothing to change for, before its summary; `{worker}`.
    pub nothing_to_change: &'static str,
    /// The result report of result work (a measurement, an audit), before it; `{worker}`.
    pub result_report: &'static str,
    /// An umbrella after its children, before the worker's summary; `{worker}`, `{children}`.
    pub umbrella_closed: &'static str,
}

pub(super) const fn texts(locale: Locale) -> &'static Texts {
    match locale {
        Locale::En => &EN,
        Locale::De => &DE,
        Locale::Es => &ES,
        Locale::Ar => &AR,
        Locale::Hi => &HI,
        Locale::ZhHans => &ZH,
    }
}

/// `text` with every `{name}` replaced by its value.
pub(super) fn fill(text: &str, vars: &[(&str, &str)]) -> String {
    vars.iter().fold(text.to_owned(), |out, (name, value)| {
        out.replace(&format!("{{{name}}}"), value)
    })
}

const EN: Texts = Texts {
    empty_pull: "**Nothing to merge.** This pull request changes no file against its base branch. \
                 Gitoodo does not merge it: it closes it and closes #{issue} with this \
                 description as the summary. The branch stays.",
    empty_issue: "The worker found nothing to change for this issue: its pull request #{pull} \
                  changes no file. Gitoodo closes the pull request and this issue without a \
                  merge. The worker's summary from the pull request:",
    no_description: "(The pull request has no description.)",
    nothing_to_change: "Worker {worker} found nothing to change for this issue and closes it \
                        without a pull request.",
    result_report: "**Result report** of worker {worker}. This issue asked for a result, not a \
                    code change: the report below is that result, and the worker closes the issue \
                    without a pull request.",
    umbrella_closed: "Worker {worker} checked this umbrella issue against its child issues \
                      ({children}) and closes it.",
};

const DE: Texts = Texts {
    empty_pull: "**Nichts zu mergen.** Dieser Pull-Request ändert keine Datei gegenüber seinem \
                 Basis-Branch. Gitoodo mergt ihn nicht, sondern schließt ihn und schließt \
                 #{issue} mit dieser Beschreibung als Zusammenfassung. Der Branch bleibt \
                 erhalten.",
    empty_issue: "Der Worker hat für dieses Issue nichts zu ändern gefunden: sein Pull-Request \
                  #{pull} ändert keine Datei. Gitoodo schließt den Pull-Request und dieses Issue \
                  ohne Merge. Die Zusammenfassung des Workers aus dem Pull-Request:",
    no_description: "(Der Pull-Request hat keine Beschreibung.)",
    nothing_to_change: "Worker {worker} hat für dieses Issue nichts zu ändern gefunden und \
                        schließt es ohne Pull-Request.",
    result_report: "**Ergebnisbericht** von Worker {worker}. Dieses Issue verlangte ein \
                    Ergebnis, keine Codeänderung: der Bericht unten ist dieses Ergebnis, und der \
                    Worker schließt das Issue ohne Pull-Request.",
    umbrella_closed: "Worker {worker} hat dieses Sammel-Issue mit seinen Unter-Issues \
                      ({children}) abgeglichen und schließt es.",
};

const ES: Texts = Texts {
    empty_pull: "**Nada que fusionar.** Esta pull request no cambia ningún archivo respecto a su \
                 rama base. Gitoodo no la fusiona: la cierra y cierra #{issue} con esta \
                 descripción como resumen. La rama se conserva.",
    empty_issue: "El worker no encontró nada que cambiar en esta incidencia: su pull request \
                  #{pull} no cambia ningún archivo. Gitoodo cierra la pull request y esta \
                  incidencia sin fusionar. El resumen del worker en la pull request:",
    no_description: "(La pull request no tiene descripción.)",
    nothing_to_change: "El worker {worker} no encontró nada que cambiar en esta incidencia y la \
                        cierra sin pull request.",
    result_report: "**Informe de resultados** del worker {worker}. Esta incidencia pedía un \
                    resultado, no un cambio de código: el informe de abajo es ese resultado, y el \
                    worker la cierra sin pull request.",
    umbrella_closed: "El worker {worker} comprobó esta incidencia general frente a sus \
                      incidencias hijas ({children}) y la cierra.",
};

const AR: Texts = Texts {
    empty_pull: "**لا شيء للدمج.** لا يغيّر طلب السحب هذا أي ملف مقارنةً بفرعه الأساسي. لا يدمجه \
                 Gitoodo، بل يغلقه ويغلق #{issue} مع هذا الوصف ملخصًا. يبقى الفرع كما هو.",
    empty_issue: "لم يجد العامل ما يغيّره في هذه المسألة: طلب السحب #{pull} الخاص به لا يغيّر أي \
                  ملف. يغلق Gitoodo طلب السحب وهذه المسألة دون دمج. ملخص العامل من طلب السحب:",
    no_description: "(ليس لطلب السحب وصف.)",
    nothing_to_change: "لم يجد العامل {worker} ما يغيّره في هذه المسألة، ويغلقها دون طلب سحب.",
    result_report: "**تقرير النتائج** من العامل {worker}. طلبت هذه المسألة نتيجةً لا تغييرًا في \
                    الشيفرة: التقرير أدناه هو تلك النتيجة، ويغلق العامل المسألة دون طلب سحب.",
    umbrella_closed: "راجع العامل {worker} هذه المسألة الجامعة مقابل مسائلها الفرعية ({children}) \
                      ويغلقها.",
};

const HI: Texts = Texts {
    empty_pull: "**मर्ज करने को कुछ नहीं।** यह पुल रिक्वेस्ट अपनी बेस ब्रांच की तुलना में कोई फ़ाइल नहीं \
                 बदलता। Gitoodo इसे मर्ज नहीं करता: वह इसे बंद करता है और इस विवरण को सारांश बनाकर \
                 #{issue} बंद करता है। ब्रांच बनी रहती है।",
    empty_issue: "वर्कर को इस इश्यू में बदलने के लिए कुछ नहीं मिला: उसका पुल रिक्वेस्ट #{pull} कोई \
                  फ़ाइल नहीं बदलता। Gitoodo पुल रिक्वेस्ट और यह इश्यू बिना मर्ज के बंद करता है। पुल \
                  रिक्वेस्ट से वर्कर का सारांश:",
    no_description: "(पुल रिक्वेस्ट में कोई विवरण नहीं है।)",
    nothing_to_change: "वर्कर {worker} को इस इश्यू में बदलने के लिए कुछ नहीं मिला, इसलिए वह इसे बिना \
                        पुल रिक्वेस्ट के बंद करता है।",
    result_report: "वर्कर {worker} की **परिणाम रिपोर्ट**। इस इश्यू ने कोड बदलाव नहीं, परिणाम माँगा \
                    था: नीचे की रिपोर्ट वही परिणाम है, और वर्कर इसे बिना पुल रिक्वेस्ट के बंद करता है।",
    umbrella_closed: "वर्कर {worker} ने इस अम्ब्रेला इश्यू को इसके चाइल्ड इश्यू ({children}) से मिलाकर \
                      जाँचा और इसे बंद करता है।",
};

const ZH: Texts = Texts {
    empty_pull: "**没有可合并的内容。** 此拉取请求相对其基础分支没有更改任何文件。Gitoodo 不会合并它，\
                 而是将其关闭，并以此描述作为摘要关闭 #{issue}。分支会保留。",
    empty_issue: "工作进程没有发现此议题需要更改的内容：它的拉取请求 #{pull} 没有更改任何文件。\
                  Gitoodo 不经合并即关闭该拉取请求和此议题。工作进程在拉取请求中的摘要：",
    no_description: "（该拉取请求没有描述。）",
    nothing_to_change: "工作进程 {worker} 没有发现此议题需要更改的内容，因此不创建拉取请求，直接关闭此议题。",
    result_report: "工作进程 {worker} 的**结果报告**。此议题要求的是结果而不是代码更改：下面的报告即为该结果，\
                    工作进程不创建拉取请求，直接关闭此议题。",
    umbrella_closed: "工作进程 {worker} 已根据子议题（{children}）核对此总议题，并将其关闭。",
};

#[cfg(test)]
mod tests {
    use super::super::dispatch::merge::{empty_issue_note, empty_pull_note};
    use super::super::umbrella::{Child, close_note, done_note};
    use super::*;

    #[test]
    fn every_language_keeps_its_variables() {
        for locale in Locale::ALL {
            let t = texts(locale);
            assert!(t.empty_pull.contains("#{issue}"), "{locale:?}");
            assert!(t.empty_issue.contains("#{pull}"), "{locale:?}");
            assert!(t.nothing_to_change.contains("{worker}"), "{locale:?}");
            assert!(t.result_report.contains("{worker}"), "{locale:?}");
            assert!(
                t.umbrella_closed.contains("{worker}") && t.umbrella_closed.contains("{children}"),
                "{locale:?}"
            );
            assert!(!t.no_description.contains('{'), "{locale:?}");
        }
    }

    /// #1889: the notes of an empty pull request in German and Arabic; the pull request's
    /// description is quoted as it is (markers defused).
    #[test]
    fn the_empty_pull_notes_follow_the_forge_language() {
        let description =
            "Schließt #56.\n\nKeine Codeänderung. <!-- gitoodo:question -->\n\nCloses #56";
        let de = empty_issue_note(Locale::De, 2129, description);
        assert!(
            de.starts_with(
                "Der Worker hat für dieses Issue nichts zu ändern gefunden: sein Pull-Request \
                 #2129 ändert keine Datei."
            ),
            "{de}"
        );
        assert!(
            de.contains("aus dem Pull-Request:\n\nSchließt #56.\n\nKeine Codeänderung. &lt;!--"),
            "{de}"
        );
        assert!(de.ends_with(crate::authorship::AUTO_MARKER), "{de}");
        assert!(
            empty_issue_note(Locale::De, 3, "")
                .contains("(Der Pull-Request hat keine Beschreibung.)")
        );
        let de_pull = empty_pull_note(Locale::De, 56);
        assert!(
            de_pull.starts_with("**Nichts zu mergen.**") && de_pull.contains("schließt #56 mit"),
            "{de_pull}"
        );
        assert!(de_pull.ends_with(crate::authorship::AUTO_MARKER));

        let ar = empty_issue_note(Locale::Ar, 2129, "Done.");
        assert!(
            ar.starts_with("لم يجد العامل ما يغيّره في هذه المسألة: طلب السحب #2129"),
            "{ar}"
        );
        assert!(ar.contains("\n\nDone.\n\n<!-- gitoodo:auto -->"), "{ar}");
        assert!(empty_issue_note(Locale::Ar, 3, "").contains("(ليس لطلب السحب وصف.)"));
        let ar_pull = empty_pull_note(Locale::Ar, 56);
        assert!(
            ar_pull.starts_with("**لا شيء للدمج.**") && ar_pull.contains("#56"),
            "{ar_pull}"
        );
        assert!(ar_pull.ends_with(crate::authorship::AUTO_MARKER));
    }

    /// #1889: the closing notes are written in the language on the forge; the worker's summary
    /// and the automation marker stay as they are.
    #[test]
    fn the_worker_close_notes_follow_the_forge_language() {
        let children = [
            Child {
                reference: "#3".into(),
                title: "Export".into(),
                open: false,
            },
            Child {
                reference: "o/x#9".into(),
                title: String::new(),
                open: false,
            },
        ];
        let summary = "Both children delivered the export.";
        let tail = format!("\n\n{summary}\n\n{}", crate::authorship::AUTO_MARKER);
        let cases = [
            (
                Locale::En,
                "Worker w1 checked this umbrella issue against its child issues (#3 `Export`, \
                 o/x#9) and closes it.",
                "Worker w1 found nothing to change for this issue and closes it without a pull \
                 request.",
            ),
            (
                Locale::De,
                "Worker w1 hat dieses Sammel-Issue mit seinen Unter-Issues (#3 `Export`, o/x#9) \
                 abgeglichen und schließt es.",
                "Worker w1 hat für dieses Issue nichts zu ändern gefunden und schließt es ohne \
                 Pull-Request.",
            ),
            (
                Locale::Ar,
                "راجع العامل w1 هذه المسألة الجامعة مقابل مسائلها الفرعية (#3 `Export`, o/x#9) \
                 ويغلقها.",
                "لم يجد العامل w1 ما يغيّره في هذه المسألة، ويغلقها دون طلب سحب.",
            ),
        ];
        for (locale, umbrella, done) in cases {
            assert_eq!(
                close_note(locale, &children, summary, "w1"),
                format!("{umbrella}{tail}"),
                "{locale:?}"
            );
            assert_eq!(
                done_note(locale, summary, "w1"),
                format!("{done}{tail}"),
                "{locale:?}"
            );
        }
        for locale in Locale::ALL {
            let note = done_note(locale, summary, "w1");
            assert!(note.contains("w1") && !note.contains('{'), "{locale:?}");
        }
    }
}
