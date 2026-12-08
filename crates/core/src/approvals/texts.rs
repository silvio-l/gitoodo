//! Human-readable texts of the approval policy on the forge (#2135) in all six forge languages:
//! status checks, PR explanation note, approval question blocks, and policy proposal PRs.
//! Kept apart so the English spell check can skip them (`_typos.toml`).

use crate::forge_language::Locale;

pub(crate) struct Texts {
    pub proposal_title: &'static str,
    /// `{path}`, `{base}`.
    pub proposal_body: &'static str,
    pub note_heading: &'static str,
    pub mode_observe_prefix: &'static str,
    pub observe_banner: &'static str,
    /// `{branch}`, `{path}`.
    pub source_footer: &'static str,
    pub status_allowed: &'static str,
    /// Appended to `status_allowed`: `{count}` files went in only through the default block.
    pub status_unreviewed: &'static str,
    /// `{count}`, `{files}`.
    pub note_unreviewed: &'static str,
    pub status_manual: &'static str,
    /// `{reason}`.
    pub status_waiting: &'static str,
    /// `{reason}`.
    pub status_blocked: &'static str,
    /// `{by}`.
    pub status_rejected: &'static str,
    pub status_broken_policy: &'static str,
    pub status_broken_pr_policy: &'static str,
    pub status_pr_policy_valid: &'static str,
    pub verdict_allowed: &'static str,
    pub verdict_manual: &'static str,
    pub verdict_waiting_head: &'static str,
    pub verdict_blocked: &'static str,
    /// `{by}`.
    pub verdict_rejected: &'static str,
    pub broken_default_head: &'static str,
    pub pr_policy_valid_note: &'static str,
    pub pr_policy_broken_head: &'static str,
    /// `{count}`.
    pub wait_people_any: &'static str,
    /// `{count}`, `{from}`.
    pub wait_people_from: &'static str,
    pub exclude_authors: &'static str,
    /// `{purpose}`.
    pub because_rule: &'static str,
    pub because_default: &'static str,
    pub because_protected: &'static str,
    /// `{people}`.
    pub approved_by: &'static str,
    /// `{people}`.
    pub expired_note: &'static str,
    /// `{pull}`, `{files}`, `{added}`, `{removed}`, `{sample}`.
    pub ask_diff_summary: &'static str,
    pub ask_review_pass: &'static str,
    pub ask_review_fail: &'static str,
    pub ask_review_unknown: &'static str,
    /// `{reason}`.
    pub ask_reason_line: &'static str,
    /// `{pull}`.
    pub ask_question: &'static str,
    /// `{pull}`.
    pub ask_intro: &'static str,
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

const DE: Texts = Texts {
    proposal_title: "Freigabe-Richtlinie für Pull-Requests",
    proposal_body: "Legt `{path}` an: wer Pull-Requests in diesem Repository freigeben muss und \
                    wann Gitoodo selbst mergen darf. Gitoodo liest die Datei nur von `{base}`; \
                    sie gilt, sobald dieser Pull-Request gemergt ist.",
    note_heading: "Freigabe-Richtlinie",
    mode_observe_prefix: "Beobachtung: ",
    observe_banner: "Beobachtungsmodus (`mode: observe`): Gitoodo zeigt nur, was die Richtlinie \
                     entschieden hätte, und ändert am Merge nichts.",
    source_footer: "Richtlinie aus `{path}` auf dem Default-Branch `{branch}`.",
    status_allowed: "Freigabe-Richtlinie erfüllt – automatischer Merge erlaubt",
    status_unreviewed: "; {count} Datei(en) ohne Freigabe über den Standardblock",
    note_unreviewed: "{count} Datei(en) gingen nur über den Standardblock ohne Freigabe durch: {files}. Niemand hat sie angesehen; eine Regel oder `default: seats: 1` schließt diese Lücke.",
    status_manual: "Freigegeben – wartet auf manuellen Merge",
    status_waiting: "Wartet auf {reason}",
    status_blocked: "Blockiert ({reason})",
    status_rejected: "Freigabe abgelehnt von @{by}",
    status_broken_policy: "Freigabe-Richtlinie auf dem Default-Branch enthält Fehler",
    status_broken_pr_policy: "Änderung an .gitoodo/approvals.yml enthält Fehler",
    status_pr_policy_valid: "Neue .gitoodo/approvals.yml gültig (gilt nach Merge)",
    verdict_allowed: "Alle Freigabe-Regeln sind erfüllt. Gitoodo darf diesen Pull-Request mergen.",
    verdict_manual: "Alle nötigen Freigaben liegen vor, aber die Richtlinie verlangt einen \
                     manuellen Merge (`gitoodo: waits`).",
    verdict_waiting_head: "Dieser Pull-Request wartet noch auf Freigabe:",
    verdict_blocked: "Die Richtlinie blockiert diesen Pull-Request (`gitoodo: blocks`).",
    verdict_rejected: "Die Freigabe wurde von @{by} abgelehnt.",
    broken_default_head: "Die Richtlinie auf dem Default-Branch konnte nicht gelesen werden:",
    pr_policy_valid_note: "Die geänderte `.gitoodo/approvals.yml` in diesem Pull-Request ist \
                           gültig und gilt erst nach dem Merge.",
    pr_policy_broken_head: "Die geänderte `.gitoodo/approvals.yml` in diesem Pull-Request \
                            enthält Fehler (gilt erst nach dem Merge):",
    wait_people_any: "{count} Person(en)",
    wait_people_from: "{count} Person(en) aus {from}",
    exclude_authors: "ohne Autoren",
    because_rule: "Regel „{purpose}“",
    because_default: "Standardregel",
    because_protected: "geschützte Dateien",
    approved_by: "Bereits freigegeben von: {people}.",
    expired_note: "Frühere Freigaben nach geändertem Diff verfallen: {people}.",
    ask_diff_summary: "PR #{pull} ändert {files} Datei(en) (+{added}/−{removed}): {sample}.",
    ask_review_pass: "KI-Prüfung: bestanden.",
    ask_review_fail: "KI-Prüfung: wichtige Befunde offen.",
    ask_review_unknown: "KI-Prüfung: kein Ergebnis für diesen Stand.",
    ask_reason_line: "Freigabe nötig: {reason}.",
    ask_question: "Pull-Request #{pull} freigeben?",
    ask_intro: "Pull-Request #{pull} benötigt eine menschliche Freigabe nach der \
                Repository-Richtlinie.",
};

const EN: Texts = Texts {
    proposal_title: "Approval policy for pull requests",
    proposal_body: "Sets `{path}`: who must approve pull requests in this repository and when \
                    Gitoodo may merge on its own. Gitoodo reads it from `{base}` only, so it \
                    takes effect once this pull request is merged.",
    note_heading: "Approval policy",
    mode_observe_prefix: "Observe: ",
    observe_banner: "Observation mode (`mode: observe`): Gitoodo only shows what the policy would \
                     have decided and does not change the merge.",
    source_footer: "Policy read from `{path}` on the default branch `{branch}`.",
    status_allowed: "Approval policy satisfied – automatic merge allowed",
    status_unreviewed: "; {count} file(s) without approval via the default block",
    note_unreviewed: "{count} file(s) went in only through the default block without approval: {files}. Nobody looked at them; a rule or `default: seats: 1` closes this gap.",
    status_manual: "Approved – waiting for manual merge",
    status_waiting: "Waiting for {reason}",
    status_blocked: "Blocked ({reason})",
    status_rejected: "Approval refused by @{by}",
    status_broken_policy: "Approval policy on default branch has errors",
    status_broken_pr_policy: "Change to .gitoodo/approvals.yml has errors",
    status_pr_policy_valid: "New .gitoodo/approvals.yml is valid (applies after merge)",
    verdict_allowed: "All approval requirements are met. Gitoodo may merge this pull request.",
    verdict_manual: "All required approvals are in, but the policy requires a manual merge \
                     (`gitoodo: waits`).",
    verdict_waiting_head: "This pull request is waiting for approval:",
    verdict_blocked: "The policy blocks this pull request (`gitoodo: blocks`).",
    verdict_rejected: "Approval was refused by @{by}.",
    broken_default_head: "The approval policy on the default branch could not be read:",
    pr_policy_valid_note: "The updated `.gitoodo/approvals.yml` in this pull request is valid and \
                           will take effect after merge.",
    pr_policy_broken_head: "The updated `.gitoodo/approvals.yml` in this pull request has errors \
                            (applies only after merge):",
    wait_people_any: "{count} person(s)",
    wait_people_from: "{count} person(s) from {from}",
    exclude_authors: "excluding authors",
    because_rule: "rule “{purpose}”",
    because_default: "default rule",
    because_protected: "protected files",
    approved_by: "Already approved by: {people}.",
    expired_note: "Earlier approvals expired after diff changed: {people}.",
    ask_diff_summary: "PR #{pull} changes {files} file(s) (+{added}/-{removed}): {sample}.",
    ask_review_pass: "AI review: passed.",
    ask_review_fail: "AI review: important findings open.",
    ask_review_unknown: "AI review: no result for this revision.",
    ask_reason_line: "Approval needed: {reason}.",
    ask_question: "Approve pull request #{pull}?",
    ask_intro: "Pull request #{pull} requires human approval under the repository approval policy.",
};

const ES: Texts = Texts {
    proposal_title: "Política de aprobación para pull requests",
    proposal_body: "Define `{path}`: quién debe aprobar las pull requests de este repositorio y \
                    cuándo puede fusionarlas Gitoodo. Gitoodo solo la lee de `{base}`, así que \
                    entra en vigor al fusionar esta pull request.",
    note_heading: "Política de aprobación",
    mode_observe_prefix: "Observación: ",
    observe_banner: "Modo de observación (`mode: observe`): Gitoodo solo muestra lo que habría \
                     decidido la política y no cambia la fusión.",
    source_footer: "Política leída de `{path}` en la rama predeterminada `{branch}`.",
    status_allowed: "Política de aprobación cumplida – fusión automática permitida",
    status_unreviewed: "; {count} archivo(s) sin aprobación por el bloque predeterminado",
    note_unreviewed: "{count} archivo(s) pasaron solo por el bloque predeterminado sin aprobación: {files}. Nadie los revisó; una regla o `default: seats: 1` cierra este hueco.",
    status_manual: "Aprobada – esperando fusión manual",
    status_waiting: "Esperando a {reason}",
    status_blocked: "Bloqueada ({reason})",
    status_rejected: "Aprobación rechazada por @{by}",
    status_broken_policy: "La política de aprobación de la rama predeterminada tiene errores",
    status_broken_pr_policy: "El cambio en .gitoodo/approvals.yml tiene errores",
    status_pr_policy_valid: "La nueva .gitoodo/approvals.yml es válida (rige tras fusionar)",
    verdict_allowed: "Se cumplen todas las reglas de aprobación. Gitoodo puede fusionar esta pull request.",
    verdict_manual: "Todas las aprobaciones están listas, pero la política exige fusión manual (`gitoodo: waits`).",
    verdict_waiting_head: "Esta pull request espera aprobación:",
    verdict_blocked: "La política bloquea esta pull request (`gitoodo: blocks`).",
    verdict_rejected: "La aprobación fue rechazada por @{by}.",
    broken_default_head: "No se pudo leer la política de aprobación en la rama predeterminada:",
    pr_policy_valid_note: "El archivo `.gitoodo/approvals.yml` modificado en esta pull request es válido y regirá tras la fusión.",
    pr_policy_broken_head: "El archivo `.gitoodo/approvals.yml` modificado en esta pull request tiene errores:",
    wait_people_any: "{count} persona(s)",
    wait_people_from: "{count} persona(s) de {from}",
    exclude_authors: "sin autores",
    because_rule: "regla «{purpose}»",
    because_default: "regla predeterminada",
    because_protected: "archivos protegidos",
    approved_by: "Ya aprobada por: {people}.",
    expired_note: "Aprobaciones anteriores caducadas tras cambiar el diff: {people}.",
    ask_diff_summary: "PR #{pull} cambia {files} archivo(s) (+{added}/-{removed}): {sample}.",
    ask_review_pass: "Revisión IA: aprobada.",
    ask_review_fail: "Revisión IA: hallazgos importantes abiertos.",
    ask_review_unknown: "Revisión IA: sin resultado para esta revisión.",
    ask_reason_line: "Aprobación necesaria: {reason}.",
    ask_question: "¿Aprobar la pull request #{pull}?",
    ask_intro: "La pull request #{pull} requiere aprobación humana según la política del repositorio.",
};

const AR: Texts = Texts {
    proposal_title: "سياسة الموافقة لطلبات السحب",
    proposal_body: "تضبط `{path}`: من يجب أن يوافق على طلبات السحب في هذا المستودع ومتى يحق \
                    لـ Gitoodo الدمج تلقائيًا. يقرأها Gitoodo من `{base}` فقط، وتسري بعد دمج هذا الطلب.",
    note_heading: "سياسة الموافقة",
    mode_observe_prefix: "مراقبة: ",
    observe_banner: "وضع المراقبة (`mode: observe`): يعرض Gitoodo ما كانت ستقرره السياسة دون تغيير الدمج.",
    source_footer: "السياسة مقروءة من `{path}` على الفرع الافتراضي `{branch}`.",
    status_allowed: "سياسة الموافقة مستوفاة – الدمج التلقائي مسموح",
    status_unreviewed: "؛ {count} ملف دون موافقة عبر القاعدة الافتراضية",
    note_unreviewed: "مرّ {count} ملف عبر القاعدة الافتراضية فقط دون موافقة: {files}. لم يطّلع عليها أحد؛ تسد قاعدة أو `default: seats: 1` هذه الثغرة.",
    status_manual: "تمت الموافقة – بانتظار الدمج اليدوي",
    status_waiting: "بانتظار {reason}",
    status_blocked: "محظور ({reason})",
    status_rejected: "رفض @{by} الموافقة",
    status_broken_policy: "سياسة الموافقة على الفرع الافتراضي بها أخطاء",
    status_broken_pr_policy: "التعديل في .gitoodo/approvals.yml به أخطاء",
    status_pr_policy_valid: "ملف .gitoodo/approvals.yml الجديد صالح (يسري بعد الدمج)",
    verdict_allowed: "تم استيفاء جميع شروط الموافقة. يمكن لـ Gitoodo دمج هذا الطلب.",
    verdict_manual: "الموافقات المطلوبة مكتملة، لكن السياسة تتطلب دمجًا يدويًا (`gitoodo: waits`).",
    verdict_waiting_head: "ينتظر طلب السحب هذا الموافقة:",
    verdict_blocked: "تحظر السياسة هذا الطلب (`gitoodo: blocks`).",
    verdict_rejected: "رفض @{by} الموافقة.",
    broken_default_head: "تعذر قراءة سياسة الموافقة على الفرع الافتراضي:",
    pr_policy_valid_note: "ملف `.gitoodo/approvals.yml` المعدّل في هذا الطلب صالح ويسري بعد الدمج.",
    pr_policy_broken_head: "ملف `.gitoodo/approvals.yml` المعدّل في هذا الطلب به أخطاء:",
    wait_people_any: "{count} شخص",
    wait_people_from: "{count} شخص من {from}",
    exclude_authors: "باستثناء المؤلفين",
    because_rule: "القاعدة «{purpose}»",
    because_default: "القاعدة الافتراضية",
    because_protected: "ملفات محمية",
    approved_by: "وافق بالفعل: {people}.",
    expired_note: "انتهت صلاحية الموافقات السابقة بعد تغير الفروقات: {people}.",
    ask_diff_summary: "طلب السحب #{pull} يغيّر {files} ملف (+{added}/-{removed}): {sample}.",
    ask_review_pass: "مراجعة الذكاء الاصطناعي: نجحت.",
    ask_review_fail: "مراجعة الذكاء الاصطناعي: توجد ملاحظات مهمة مفتوحة.",
    ask_review_unknown: "مراجعة الذكاء الاصطناعي: لا توجد نتيجة لهذا الإصدار.",
    ask_reason_line: "الموافقة مطلوبة: {reason}.",
    ask_question: "هل توافق على طلب السحب #{pull}؟",
    ask_intro: "يتطلب طلب السحب #{pull} موافقة بشرية وفق سياسة المستودع.",
};

const HI: Texts = Texts {
    proposal_title: "पुल रिक्वेस्ट के लिए स्वीकृति नीति",
    proposal_body: "`{path}` तय करता है: इस रिपॉज़िटरी में पुल रिक्वेस्ट किसे स्वीकृत करनी है और \
                    Gitoodo कब अपने आप मर्ज कर सकता है। Gitoodo इसे केवल `{base}` से पढ़ता है, \
                    इसलिए यह मर्ज होने के बाद लागू होती है।",
    note_heading: "स्वीकृति नीति",
    mode_observe_prefix: "अवलोकन: ",
    observe_banner: "अवलोकन मोड (`mode: observe`): Gitoodo केवल दिखाता है कि नीति क्या निर्णय \
                     लेती, और मर्ज नहीं बदलता।",
    source_footer: "डिफ़ॉल्ट ब्रांच `{branch}` पर `{path}` से पढ़ी गई नीति।",
    status_allowed: "स्वीकृति नीति पूरी – स्वचालित मर्ज की अनुमति",
    status_unreviewed: "; डिफ़ॉल्ट ब्लॉक से {count} फ़ाइलें बिना स्वीकृति",
    note_unreviewed: "{count} फ़ाइलें केवल डिफ़ॉल्ट ब्लॉक से बिना स्वीकृति के गईं: {files}। किसी ने उन्हें नहीं देखा; कोई नियम या `default: seats: 1` यह कमी बंद करता है।",
    status_manual: "स्वीकृत – मैनुअल मर्ज की प्रतीक्षा",
    status_waiting: "प्रतीक्षा: {reason}",
    status_blocked: "अवरुद्ध ({reason})",
    status_rejected: "@{by} द्वारा स्वीकृति अस्वीकार",
    status_broken_policy: "डिफ़ॉल्ट ब्रांच की स्वीकृति नीति में त्रुटियाँ हैं",
    status_broken_pr_policy: ".gitoodo/approvals.yml में बदलाव में त्रुटियाँ हैं",
    status_pr_policy_valid: "नई .gitoodo/approvals.yml मान्य है (मर्ज के बाद लागू)",
    verdict_allowed: "सभी स्वीकृति नियम पूरे हैं। Gitoodo इस पुल रिक्वेस्ट को मर्ज कर सकता है।",
    verdict_manual: "सभी आवश्यक स्वीकृतियाँ मिल गई हैं, लेकिन नीति मैनुअल मर्ज माँगती है (`gitoodo: waits`)।",
    verdict_waiting_head: "यह पुल रिक्वेस्ट स्वीकृति की प्रतीक्षा में है:",
    verdict_blocked: "नीति इस पुल रिक्वेस्ट को रोकती है (`gitoodo: blocks`)।",
    verdict_rejected: "@{by} ने स्वीकृति अस्वीकार कर दी।",
    broken_default_head: "डिफ़ॉल्ट ब्रांच पर स्वीकृति नीति पढ़ी नहीं जा सकी:",
    pr_policy_valid_note: "इस पुल रिक्वेस्ट में बदली गई `.gitoodo/approvals.yml` मान्य है और मर्ज के बाद लागू होगी।",
    pr_policy_broken_head: "इस पुल रिक्वेस्ट में बदली गई `.gitoodo/approvals.yml` में त्रुटियाँ हैं:",
    wait_people_any: "{count} व्यक्ति",
    wait_people_from: "{from} से {count} व्यक्ति",
    exclude_authors: "लेखक छोड़कर",
    because_rule: "नियम “{purpose}”",
    because_default: "डिफ़ॉल्ट नियम",
    because_protected: "सुरक्षित फ़ाइलें",
    approved_by: "पहले ही स्वीकृत: {people}।",
    expired_note: "डिफ़ बदलने से पुरानी स्वीकृतियाँ समाप्त: {people}।",
    ask_diff_summary: "PR #{pull} ने {files} फ़ाइलें बदलीं (+{added}/-{removed}): {sample}।",
    ask_review_pass: "AI समीक्षा: पास।",
    ask_review_fail: "AI समीक्षा: महत्वपूर्ण बिंदु खुले हैं।",
    ask_review_unknown: "AI समीक्षा: इस स्थिति का कोई परिणाम नहीं।",
    ask_reason_line: "स्वीकृति आवश्यक: {reason}।",
    ask_question: "क्या पुल रिक्वेस्ट #{pull} को स्वीकृत करें?",
    ask_intro: "रिपॉज़िटरी की नीति के अनुसार पुल रिक्वेस्ट #{pull} को मानव स्वीकृति चाहिए।",
};

const ZH: Texts = Texts {
    proposal_title: "拉取请求审批策略",
    proposal_body: "设置 `{path}`：此仓库中谁必须审批拉取请求以及 Gitoodo 何时可以自动合并。\
                    Gitoodo 仅从 `{base}` 读取，因此合并后生效。",
    note_heading: "审批策略",
    mode_observe_prefix: "观察模式：",
    observe_banner: "观察模式（`mode: observe`）：Gitoodo 仅展示策略的判定结果，不改变合并行为。",
    source_footer: "策略来自默认分支 `{branch}` 上的 `{path}`。",
    status_allowed: "已满足审批策略 – 允许自动合并",
    status_unreviewed: "；{count} 个文件经默认规则未经审批",
    note_unreviewed: "{count} 个文件仅经默认规则、未经审批即通过：{files}。无人查看过它们；添加规则或 `default: seats: 1` 可堵住此漏洞。",
    status_manual: "已审批 – 等待手动合并",
    status_waiting: "等待 {reason}",
    status_blocked: "已阻止（{reason}）",
    status_rejected: "@{by} 拒绝了审批",
    status_broken_policy: "默认分支上的审批策略有错误",
    status_broken_pr_policy: ".gitoodo/approvals.yml 的更改有错误",
    status_pr_policy_valid: "新的 .gitoodo/approvals.yml 有效（合并后生效）",
    verdict_allowed: "所有审批规则均已满足，Gitoodo 可以合并此拉取请求。",
    verdict_manual: "所需审批已齐备，但策略要求手动合并（`gitoodo: waits`）。",
    verdict_waiting_head: "此拉取请求仍在等待审批：",
    verdict_blocked: "策略阻止合并此拉取请求（`gitoodo: blocks`）。",
    verdict_rejected: "@{by} 拒绝了审批。",
    broken_default_head: "无法读取默认分支上的审批策略：",
    pr_policy_valid_note: "此拉取请求中修改的 `.gitoodo/approvals.yml` 有效，将在合并后生效。",
    pr_policy_broken_head: "此拉取请求中修改的 `.gitoodo/approvals.yml` 存在错误：",
    wait_people_any: "{count} 人",
    wait_people_from: "来自 {from} 的 {count} 人",
    exclude_authors: "不含作者",
    because_rule: "规则“{purpose}”",
    because_default: "默认规则",
    because_protected: "受保护文件",
    approved_by: "已审批：{people}。",
    expired_note: "由于差异已更改，先前审批已失效：{people}。",
    ask_diff_summary: "PR #{pull} 修改了 {files} 个文件（+{added}/-{removed}）：{sample}。",
    ask_review_pass: "AI 审查：通过。",
    ask_review_fail: "AI 审查：存在未解决的重要问题。",
    ask_review_unknown: "AI 审查：当前版本尚无结果。",
    ask_reason_line: "需要审批：{reason}。",
    ask_question: "是否批准拉取请求 #{pull}？",
    ask_intro: "根据仓库审批策略，拉取请求 #{pull} 需要人工审批。",
};

pub(crate) fn fill(text: &str, vars: &[(&str, &str)]) -> String {
    vars.iter().fold(text.to_owned(), |out, (name, value)| {
        out.replace(&format!("{{{name}}}"), value)
    })
}
