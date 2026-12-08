//! The human-read texts of the context optimisation's pull request (#2241) in the six forge
//! languages. Apart so the English spell check can skip them (`_typos.toml`). `{name}` marks a
//! variable.

use crate::forge_language::Locale;

pub(crate) struct Texts {
    /// `{before}`, `{after}`.
    pub title: &'static str,
    pub intro: &'static str,
    pub file: &'static str,
    pub before: &'static str,
    pub after: &'static str,
    pub total: &'static str,
    /// Under the table: how tokens are counted.
    pub estimate: &'static str,
    pub changes: &'static str,
    pub add: &'static str,
    pub replace: &'static str,
    pub merge: &'static str,
    pub remove: &'static str,
    /// `{items}`.
    pub items: &'static str,
    /// `{notes}`.
    pub from_notes: &'static str,
    pub was: &'static str,
    pub now: &'static str,
    pub taken: &'static str,
    pub not_taken: &'static str,
    pub refused: &'static str,
    /// Heading of the contradictions the session found and left to a person.
    pub conflicts: &'static str,
    /// Under that heading: nothing of it was changed.
    pub conflicts_note: &'static str,
    /// Title of the issue a run opens when it found contradictions but changed no file.
    pub conflicts_title: &'static str,
    pub footer: &'static str,
}

pub(crate) const fn texts(locale: Locale) -> &'static Texts {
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
    title: "Agent context: {before} → {after} tokens",
    intro: "Gitoodo's context optimisation curated this repository's agent context files point by \
            point: it took the repository notes workers collected, merged duplicates and shortened \
            or removed outdated items. It never changes security, trust or check rules and writes \
            secrets only by where they are found. Gitoodo does not merge this pull request: it \
            follows the repository's approval rules, or a person merges it.",
    file: "File",
    before: "Tokens before",
    after: "Tokens after",
    total: "Total",
    estimate: "Tokens are estimated (about four characters each).",
    changes: "Changes",
    add: "added",
    replace: "replaced",
    merge: "merged",
    remove: "removed",
    items: "items {items}",
    from_notes: "from notes {notes}",
    was: "Before",
    now: "After",
    taken: "Notes taken",
    not_taken: "Notes not taken",
    refused: "Proposals Gitoodo refused",
    conflicts: "Contradictions for a person",
    conflicts_note: "Gitoodo changed none of these items: decide which one holds and edit the files.",
    conflicts_title: "Agent context: contradictions to decide",
    footer: "The next run of this repository waits until this pull request is merged or closed.",
};

const DE: Texts = Texts {
    title: "Agenten-Kontext: {before} → {after} Token",
    intro: "Die Kontext-Optimierung von Gitoodo hat die Agenten-Kontextdateien dieses Repositorys \
            Punkt für Punkt gepflegt: Sie hat die Repository-Notizen der Worker übernommen, \
            Doppeltes zusammengeführt und Veraltetes gekürzt oder entfernt. Sicherheits-, \
            Vertrauens- und Prüfregeln ändert sie nie, Geheimnisse nennt sie nur mit ihrem \
            Fundort. Gitoodo mergt diesen Pull-Request nicht: Er folgt den Freigaberegeln des \
            Repositorys, sonst mergt ihn ein Mensch.",
    file: "Datei",
    before: "Token vorher",
    after: "Token nachher",
    total: "Gesamt",
    estimate: "Token sind geschätzt (etwa vier Zeichen je Token).",
    changes: "Änderungen",
    add: "ergänzt",
    replace: "ersetzt",
    merge: "zusammengeführt",
    remove: "entfernt",
    items: "Punkte {items}",
    from_notes: "aus Notizen {notes}",
    was: "Vorher",
    now: "Nachher",
    taken: "Übernommene Notizen",
    not_taken: "Nicht übernommene Notizen",
    refused: "Von Gitoodo abgelehnte Vorschläge",
    conflicts: "Widersprüche für einen Menschen",
    conflicts_note: "Gitoodo hat keinen dieser Punkte geändert: Entscheide, welcher gilt, und passe die Dateien an.",
    conflicts_title: "Agenten-Kontext: Widersprüche zu entscheiden",
    footer: "Der nächste Lauf für dieses Repository wartet, bis dieser Pull-Request gemergt oder \
             geschlossen ist.",
};

const ES: Texts = Texts {
    title: "Contexto de agentes: {before} → {after} tokens",
    intro: "La optimización de contexto de Gitoodo cuidó punto por punto los archivos de contexto \
            de agentes de este repositorio: incorporó las notas del repositorio que reunieron los \
            workers, unió duplicados y acortó o quitó lo obsoleto. Nunca cambia reglas de \
            seguridad, confianza ni comprobación, y de los secretos solo indica dónde se \
            encuentran. Gitoodo no fusiona esta pull request: sigue las reglas de aprobación del \
            repositorio o la fusiona una persona.",
    file: "Archivo",
    before: "Tokens antes",
    after: "Tokens después",
    total: "Total",
    estimate: "Los tokens son estimados (unos cuatro caracteres cada uno).",
    changes: "Cambios",
    add: "añadido",
    replace: "reemplazado",
    merge: "unido",
    remove: "quitado",
    items: "puntos {items}",
    from_notes: "de las notas {notes}",
    was: "Antes",
    now: "Después",
    taken: "Notas incorporadas",
    not_taken: "Notas no incorporadas",
    refused: "Propuestas que Gitoodo rechazó",
    conflicts: "Contradicciones para una persona",
    conflicts_note: "Gitoodo no cambió ninguno de estos puntos: decide cuál vale y edita los archivos.",
    conflicts_title: "Contexto de agentes: contradicciones por decidir",
    footer: "La próxima ejecución de este repositorio espera a que esta pull request se fusione o \
             se cierre.",
};

const AR: Texts = Texts {
    title: "سياق الوكلاء: {before} ← {after} رمزًا",
    intro: "اعتنى تحسين السياق في Gitoodo بملفات سياق الوكلاء في هذا المستودع نقطةً نقطة: أخذ \
            ملاحظات المستودع التي جمعها العمّال، ودمج المكرر، واختصر القديم أو حذفه. لا يغيّر \
            أبدًا قواعد الأمان أو الثقة أو الفحص، ولا يذكر الأسرار إلا بمكان وجودها. لا يدمج \
            Gitoodo طلب السحب هذا: فهو يتبع قواعد الموافقة في المستودع، وإلا يدمجه شخص.",
    file: "الملف",
    before: "الرموز قبل",
    after: "الرموز بعد",
    total: "المجموع",
    estimate: "الرموز تقديرية (نحو أربعة أحرف لكل رمز).",
    changes: "التغييرات",
    add: "أُضيف",
    replace: "استُبدل",
    merge: "دُمج",
    remove: "حُذف",
    items: "النقاط {items}",
    from_notes: "من الملاحظات {notes}",
    was: "قبل",
    now: "بعد",
    taken: "الملاحظات المأخوذة",
    not_taken: "الملاحظات غير المأخوذة",
    refused: "مقترحات رفضها Gitoodo",
    conflicts: "تناقضات يقرر فيها شخص",
    conflicts_note: "لم يغيّر Gitoodo أيًّا من هذه البنود: قرّر أيّها يصحّ وعدّل الملفات.",
    conflicts_title: "سياق الوكلاء: تناقضات بانتظار القرار",
    footer: "ينتظر التشغيل التالي لهذا المستودع حتى يُدمج طلب السحب هذا أو يُغلق.",
};

const HI: Texts = Texts {
    title: "एजेंट संदर्भ: {before} → {after} टोकन",
    intro: "Gitoodo के संदर्भ अनुकूलन ने इस रिपॉज़िटरी की एजेंट संदर्भ फ़ाइलों को बिंदु-दर-बिंदु \
            सँवारा: वर्करों के जुटाए रिपॉज़िटरी नोट्स लिए, दोहराव मिलाए और पुराने बिंदु छोटे किए या \
            हटाए। यह सुरक्षा, भरोसे या जाँच के नियम कभी नहीं बदलता और राज़ केवल उनकी जगह से \
            बताता है। Gitoodo इस पुल रिक्वेस्ट को मर्ज नहीं करता: यह रिपॉज़िटरी के स्वीकृति \
            नियमों का पालन करता है, वरना कोई व्यक्ति इसे मर्ज करता है।",
    file: "फ़ाइल",
    before: "पहले टोकन",
    after: "बाद में टोकन",
    total: "कुल",
    estimate: "टोकन अनुमानित हैं (लगभग चार अक्षर प्रति टोकन)।",
    changes: "बदलाव",
    add: "जोड़ा",
    replace: "बदला",
    merge: "मिलाया",
    remove: "हटाया",
    items: "बिंदु {items}",
    from_notes: "नोट्स {notes} से",
    was: "पहले",
    now: "बाद में",
    taken: "लिए गए नोट्स",
    not_taken: "न लिए गए नोट्स",
    refused: "Gitoodo द्वारा अस्वीकार किए गए प्रस्ताव",
    conflicts: "किसी व्यक्ति के लिए विरोधाभास",
    conflicts_note: "Gitoodo ने इनमें से कोई बिंदु नहीं बदला: तय करें कि कौन-सा सही है और फ़ाइलें बदलें।",
    conflicts_title: "एजेंट संदर्भ: तय करने के लिए विरोधाभास",
    footer: "इस रिपॉज़िटरी का अगला रन तब तक रुकता है जब तक यह पुल रिक्वेस्ट मर्ज या बंद न हो।",
};

const ZH: Texts = Texts {
    title: "智能体上下文：{before} → {after} 个 token",
    intro: "Gitoodo 的上下文优化逐条整理了此 Repo 的智能体上下文文件：采纳了 worker 收集的 Repo \
            笔记，合并重复内容，精简或删除过时条目。它从不更改安全、信任或检查规则，机密只写明其存放位置。\
            Gitoodo 不会合并此拉取请求：它遵循 Repo 的批准规则，否则由人合并。",
    file: "文件",
    before: "之前 token",
    after: "之后 token",
    total: "合计",
    estimate: "token 为估算值（约每四个字符一个）。",
    changes: "更改",
    add: "新增",
    replace: "替换",
    merge: "合并",
    remove: "删除",
    items: "条目 {items}",
    from_notes: "来自笔记 {notes}",
    was: "之前",
    now: "之后",
    taken: "已采纳的笔记",
    not_taken: "未采纳的笔记",
    refused: "Gitoodo 拒绝的提议",
    conflicts: "需要人来决定的矛盾",
    conflicts_note: "Gitoodo 没有修改其中任何一项：请决定哪一项成立并修改文件。",
    conflicts_title: "代理上下文：待决定的矛盾",
    footer: "此 Repo 的下一次运行会等到此拉取请求被合并或关闭。",
};

/// `text` with every `{name}` replaced by its value.
pub(crate) fn fill(text: &str, vars: &[(&str, &str)]) -> String {
    vars.iter().fold(text.to_owned(), |out, (name, value)| {
        out.replace(&format!("{{{name}}}"), value)
    })
}
