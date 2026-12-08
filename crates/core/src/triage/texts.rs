//! What triage writes on the forge, in the six forge languages: the collapsed triage note, the
//! questions it asks and the notes after a duplicate answer. Only what a person reads is
//! translated; ids, markers and the question format's fixed parts stay English
//! (`docs/question-format.md`). `{name}` marks a variable.

use crate::forge_language::Locale;

pub struct Texts {
    /// The note's one-line summary; `{type}`, `{priority}`, `{size}`.
    pub summary: &'static str,
    /// bug, feature, chore, docs, question, report.
    pub kinds: [&'static str; 6],
    /// S, M, L.
    pub sizes: [&'static str; 3],
    /// `{reason}`.
    pub why: &'static str,
    pub ready: &'static str,
    /// One technical choice the worker makes itself; `{decision}`.
    pub worker_decides: &'static str,
    /// `{question}`.
    pub needs_decision: &'static str,
    /// `{list}`.
    pub depends: &'static str,
    /// `{old}`.
    pub duplicate: &'static str,
    /// `{labels}`.
    pub labels: &'static str,
    pub footer: &'static str,
    /// After the footer when the user's own triage rules applied.
    pub own_rules: &'static str,
    pub reply: &'static str,
    /// After a question's reason when it asks for one free value; `{value}`.
    pub needed: &'static str,
    /// First context line of the decision question.
    pub decision_context: &'static str,
    /// The duplicate question's lines; `{number}`, `{title}`, `{summary}`.
    pub dup_this: &'static str,
    pub dup_other: &'static str,
    /// `{overlap}`, `{difference}`.
    pub dup_compare: &'static str,
    /// `{new}`, `{old}`.
    pub dup_question: &'static str,
    pub dup_yes: &'static str,
    /// `{new}`, `{old}`.
    pub dup_yes_then: &'static str,
    pub dup_no: &'static str,
    /// `{new}`.
    pub dup_no_then: &'static str,
    pub dup_merge: &'static str,
    /// `{new}`, `{old}`.
    pub dup_merge_then: &'static str,
    /// On the closed duplicate; `{old}`.
    pub closed_duplicate: &'static str,
    /// On the older issue, above the merged content; `{new}`.
    pub merged_from: &'static str,
    /// On the merged, closed issue; `{old}`.
    pub merged_into: &'static str,
}

#[must_use]
pub const fn texts(locale: Locale) -> &'static Texts {
    match locale {
        Locale::En => &EN,
        Locale::De => &DE,
        Locale::Es => &ES,
        Locale::Ar => &AR,
        Locale::Hi => &HI,
        Locale::ZhHans => &ZH,
    }
}

/// `text` with every `{name}` of `vars` filled in.
#[must_use]
pub fn fill(text: &str, vars: &[(&str, &str)]) -> String {
    vars.iter().fold(text.to_owned(), |out, (name, value)| {
        out.replace(&format!("{{{name}}}"), value)
    })
}

const EN: Texts = Texts {
    summary: "Triage: {type}, priority {priority}, size {size}",
    kinds: [
        "bug",
        "feature",
        "chore",
        "documentation",
        "question",
        "result report",
    ],
    sizes: ["small", "medium", "large"],
    why: "Priority: {reason}",
    ready: "Ready for a worker.",
    worker_decides: "The worker decides: {decision}",
    needs_decision: "Waits for a decision: {question}",
    depends: "Can only start after {list}.",
    duplicate: "May duplicate #{old}; asked below.",
    labels: "Labels set: {labels}",
    footer: "Set by Gitoodo's triage with a small model. Change or remove a label and your choice \
             stays.",
    own_rules: "Own triage rules were applied.",
    reply: "Answer here; a worker starts once it is answered.",
    needed: "Needed: {value}",
    decision_context: "A worker cannot start on this issue yet: it needs a decision first.",
    dup_this: "This issue #{number} ({title}): {summary}",
    dup_other: "Earlier issue #{number} ({title}): {summary}",
    dup_compare: "Both: {overlap} Differs: {difference}",
    dup_question: "Is #{new} a duplicate of #{old}?",
    dup_yes: "Duplicate",
    dup_yes_then: "close #{new}, refer to #{old}",
    dup_no: "Not a duplicate",
    dup_no_then: "both stay open, #{new} goes to a worker",
    dup_merge: "Merge",
    dup_merge_then: "#{old} gets the content of #{new}, #{new} is closed",
    closed_duplicate: "Closed as a duplicate of #{old}, as answered above.",
    merged_from: "Merged from #{new}, as answered there:",
    merged_into: "Merged into #{old}, as answered above; the content is there now.",
};

const DE: Texts = Texts {
    summary: "Triage: {type}, Priorität {priority}, Größe {size}",
    kinds: [
        "Fehler",
        "Funktion",
        "Wartung",
        "Dokumentation",
        "Frage",
        "Ergebnisbericht",
    ],
    sizes: ["klein", "mittel", "groß"],
    why: "Priorität: {reason}",
    ready: "Bereit für einen Worker.",
    worker_decides: "Der Worker entscheidet: {decision}",
    needs_decision: "Wartet auf eine Entscheidung: {question}",
    depends: "Kann erst nach {list} beginnen.",
    duplicate: "Möglicherweise ein Duplikat von #{old}; Frage unten.",
    labels: "Gesetzte Labels: {labels}",
    footer: "Gesetzt von der Triage von Gitoodo mit einem kleinen Modell. Änderst oder \
             entfernst du ein Label, gilt deine Wahl.",
    own_rules: "Eigene Triage-Regeln wurden angewendet.",
    reply: "Antworte hier; danach beginnt ein Worker.",
    needed: "Gebraucht wird: {value}",
    decision_context: "Ein Worker kann hier noch nicht beginnen: Erst ist eine Entscheidung \
                       nötig.",
    dup_this: "Dieses Issue #{number} ({title}): {summary}",
    dup_other: "Älteres Issue #{number} ({title}): {summary}",
    dup_compare: "Gemeinsam: {overlap} Unterschied: {difference}",
    dup_question: "Ist #{new} ein Duplikat von #{old}?",
    dup_yes: "Duplikat",
    dup_yes_then: "#{new} schließen, auf #{old} verweisen",
    dup_no: "Kein Duplikat",
    dup_no_then: "beide bleiben offen, #{new} geht an einen Worker",
    dup_merge: "Zusammenführen",
    dup_merge_then: "#{old} bekommt den Inhalt von #{new}, #{new} wird geschlossen",
    closed_duplicate: "Als Duplikat von #{old} geschlossen, wie oben beantwortet.",
    merged_from: "Aus #{new} übernommen, wie dort beantwortet:",
    merged_into: "In #{old} zusammengeführt, wie oben beantwortet; der Inhalt steht jetzt dort.",
};

const ES: Texts = Texts {
    summary: "Triaje: {type}, prioridad {priority}, tamaño {size}",
    kinds: [
        "error",
        "funcionalidad",
        "mantenimiento",
        "documentación",
        "pregunta",
        "informe de resultados",
    ],
    sizes: ["pequeño", "mediano", "grande"],
    why: "Prioridad: {reason}",
    ready: "Listo para un worker.",
    worker_decides: "El worker decide: {decision}",
    needs_decision: "Espera una decisión: {question}",
    depends: "Solo puede empezar después de {list}.",
    duplicate: "Puede ser un duplicado de #{old}; pregunta abajo.",
    labels: "Etiquetas puestas: {labels}",
    footer: "Puesto por el triaje de Gitoodo con un modelo pequeño. Si cambias o quitas una \
             etiqueta, se mantiene tu elección.",
    own_rules: "Se aplicaron reglas de triaje propias.",
    reply: "Responde aquí; un worker empieza cuando esté respondido.",
    needed: "Se necesita: {value}",
    decision_context: "Un worker aún no puede empezar con este issue: primero hace falta una \
                       decisión.",
    dup_this: "Este issue #{number} ({title}): {summary}",
    dup_other: "Issue anterior #{number} ({title}): {summary}",
    dup_compare: "En común: {overlap} Diferencia: {difference}",
    dup_question: "¿Es #{new} un duplicado de #{old}?",
    dup_yes: "Duplicado",
    dup_yes_then: "cerrar #{new}, remitir a #{old}",
    dup_no: "No es un duplicado",
    dup_no_then: "ambos siguen abiertos, #{new} va a un worker",
    dup_merge: "Fusionar",
    dup_merge_then: "#{old} recibe el contenido de #{new}, #{new} se cierra",
    closed_duplicate: "Cerrado como duplicado de #{old}, según la respuesta de arriba.",
    merged_from: "Fusionado desde #{new}, según la respuesta allí:",
    merged_into: "Fusionado en #{old}, según la respuesta de arriba; el contenido está allí \
                  ahora.",
};

const AR: Texts = Texts {
    summary: "الفرز: {type}، الأولوية {priority}، الحجم {size}",
    kinds: ["خلل", "ميزة", "صيانة", "توثيق", "سؤال", "تقرير نتائج"],
    sizes: ["صغير", "متوسط", "كبير"],
    why: "الأولوية: {reason}",
    ready: "جاهز لعامل.",
    worker_decides: "يقرر العامل: {decision}",
    needs_decision: "ينتظر قرارًا: {question}",
    depends: "لا يمكن البدء إلا بعد {list}.",
    duplicate: "قد يكون تكرارًا لـ #{old}؛ السؤال أدناه.",
    labels: "التسميات المضافة: {labels}",
    footer: "أضافها فرز Gitoodo بنموذج صغير. إذا غيّرت تسمية أو أزلتها فاختيارك هو الذي يبقى.",
    own_rules: "طُبّقت قواعد فرز مخصّصة.",
    reply: "أجب هنا؛ يبدأ عامل بعد الإجابة.",
    needed: "المطلوب: {value}",
    decision_context: "لا يستطيع عامل البدء في هذه المسألة بعد: يلزم قرار أولًا.",
    dup_this: "هذه المسألة #{number} ({title}): {summary}",
    dup_other: "المسألة السابقة #{number} ({title}): {summary}",
    dup_compare: "المشترك: {overlap} الفرق: {difference}",
    dup_question: "هل #{new} تكرار لـ #{old}؟",
    dup_yes: "تكرار",
    dup_yes_then: "أغلق #{new} وأحِل إلى #{old}",
    dup_no: "ليس تكرارًا",
    dup_no_then: "تبقى الاثنتان مفتوحتين، وتذهب #{new} إلى عامل",
    dup_merge: "دمج",
    dup_merge_then: "تحصل #{old} على محتوى #{new}، وتُغلق #{new}",
    closed_duplicate: "أُغلقت كتكرار لـ #{old} كما أُجيب أعلاه.",
    merged_from: "مدموج من #{new} كما أُجيب هناك:",
    merged_into: "دُمجت في #{old} كما أُجيب أعلاه؛ المحتوى هناك الآن.",
};

const HI: Texts = Texts {
    summary: "ट्रायेज: {type}, प्राथमिकता {priority}, आकार {size}",
    kinds: ["बग", "फ़ीचर", "रखरखाव", "दस्तावेज़", "सवाल", "परिणाम रिपोर्ट"],
    sizes: ["छोटा", "मध्यम", "बड़ा"],
    why: "प्राथमिकता: {reason}",
    ready: "वर्कर के लिए तैयार।",
    worker_decides: "वर्कर तय करता है: {decision}",
    needs_decision: "फ़ैसले का इंतज़ार: {question}",
    depends: "{list} के बाद ही शुरू हो सकता है।",
    duplicate: "शायद #{old} का डुप्लिकेट; सवाल नीचे है।",
    labels: "लगाए गए लेबल: {labels}",
    footer: "Gitoodo के ट्रायेज ने छोटे मॉडल से लगाया। कोई लेबल बदलें या हटाएँ, तो आपकी पसंद \
             बनी रहती है।",
    own_rules: "अपने ट्रायेज नियम लागू किए गए।",
    reply: "यहाँ जवाब दें; जवाब के बाद वर्कर शुरू करता है।",
    needed: "चाहिए: {value}",
    decision_context: "वर्कर अभी इस इश्यू पर शुरू नहीं कर सकता: पहले एक फ़ैसला चाहिए।",
    dup_this: "यह इश्यू #{number} ({title}): {summary}",
    dup_other: "पहले का इश्यू #{number} ({title}): {summary}",
    dup_compare: "दोनों में: {overlap} अंतर: {difference}",
    dup_question: "क्या #{new}, #{old} का डुप्लिकेट है?",
    dup_yes: "डुप्लिकेट",
    dup_yes_then: "#{new} बंद करें, #{old} का हवाला दें",
    dup_no: "डुप्लिकेट नहीं",
    dup_no_then: "दोनों खुले रहते हैं, #{new} वर्कर को जाता है",
    dup_merge: "मिलाएँ",
    dup_merge_then: "#{old} को #{new} की सामग्री मिलती है, #{new} बंद होता है",
    closed_duplicate: "ऊपर के जवाब के अनुसार #{old} के डुप्लिकेट के रूप में बंद किया गया।",
    merged_from: "वहाँ के जवाब के अनुसार #{new} से मिलाया गया:",
    merged_into: "ऊपर के जवाब के अनुसार #{old} में मिलाया गया; सामग्री अब वहाँ है।",
};

const ZH: Texts = Texts {
    summary: "分诊：{type}，优先级 {priority}，规模 {size}",
    kinds: ["缺陷", "功能", "维护", "文档", "问题", "结果报告"],
    sizes: ["小", "中", "大"],
    why: "优先级：{reason}",
    ready: "可以交给工作者。",
    worker_decides: "由工作者决定：{decision}",
    needs_decision: "等待决定：{question}",
    depends: "只能在 {list} 之后开始。",
    duplicate: "可能与 #{old} 重复；问题见下方。",
    labels: "已设置标签：{labels}",
    footer: "由 Gitoodo 分诊用小模型设置。修改或删除标签后，以你的选择为准。",
    own_rules: "已应用自定义分诊规则。",
    reply: "请在此回答；回答后工作者开始处理。",
    needed: "需要：{value}",
    decision_context: "工作者还不能开始处理此 issue：需要先做一个决定。",
    dup_this: "本 issue #{number}（{title}）：{summary}",
    dup_other: "较早的 issue #{number}（{title}）：{summary}",
    dup_compare: "相同：{overlap} 不同：{difference}",
    dup_question: "#{new} 是 #{old} 的重复吗？",
    dup_yes: "重复",
    dup_yes_then: "关闭 #{new}，指向 #{old}",
    dup_no: "不是重复",
    dup_no_then: "两者都保持打开，#{new} 交给工作者",
    dup_merge: "合并",
    dup_merge_then: "#{old} 获得 #{new} 的内容，#{new} 被关闭",
    closed_duplicate: "按上方回答，作为 #{old} 的重复关闭。",
    merged_from: "按那里的回答，从 #{new} 合并而来：",
    merged_into: "按上方回答，已合并到 #{old}；内容现在在那里。",
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Every text of every language keeps the variables of the English one.
    #[test]
    fn every_language_keeps_the_variables() {
        let vars = |t: &Texts| -> Vec<(&'static str, Vec<String>)> {
            let fields = [
                ("summary", t.summary),
                ("why", t.why),
                ("worker_decides", t.worker_decides),
                ("needed", t.needed),
                ("needs_decision", t.needs_decision),
                ("depends", t.depends),
                ("duplicate", t.duplicate),
                ("labels", t.labels),
                ("dup_this", t.dup_this),
                ("dup_other", t.dup_other),
                ("dup_compare", t.dup_compare),
                ("dup_question", t.dup_question),
                ("dup_yes_then", t.dup_yes_then),
                ("dup_no_then", t.dup_no_then),
                ("dup_merge_then", t.dup_merge_then),
                ("closed_duplicate", t.closed_duplicate),
                ("merged_from", t.merged_from),
                ("merged_into", t.merged_into),
            ];
            fields
                .iter()
                .map(|(name, text)| {
                    let mut found: Vec<String> = text
                        .split('{')
                        .skip(1)
                        .filter_map(|p| p.split_once('}').map(|(v, _)| v.to_owned()))
                        .collect();
                    found.sort();
                    (*name, found)
                })
                .collect()
        };
        let en = vars(&EN);
        for locale in Locale::ALL {
            assert_eq!(vars(texts(locale)), en, "{locale:?}");
            let t = texts(locale);
            assert!(t.kinds.iter().chain(&t.sizes).all(|w| !w.is_empty()));
        }
    }
}
