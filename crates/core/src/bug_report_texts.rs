//! The human-read texts of a bug report's issue body in the six forge languages (#1852), apart so
//! the English spell check can skip them (`_typos.toml`).

use crate::forge_language::Locale;

/// The headings and fixed words of a bug report body in one forge language. `{reporter}` marks
/// the reporter's name.
pub(crate) struct Texts {
    pub happened: &'static str,
    pub environment: &'static str,
    pub frequency: &'static str,
    pub always: &'static str,
    pub sometimes: &'static str,
    pub once: &'static str,
    pub severity: &'static str,
    pub crash: &'static str,
    pub broken: &'static str,
    pub annoying: &'static str,
    pub cosmetic: &'static str,
    pub logs: &'static str,
    pub logs_summary: &'static str,
    pub source: &'static str,
    pub reported_by: &'static str,
    pub reported_externally: &'static str,
    pub original: &'static str,
    pub original_summary: &'static str,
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
    happened: "What happened",
    environment: "Environment",
    frequency: "Frequency",
    always: "always",
    sometimes: "sometimes",
    once: "happened once",
    severity: "Severity",
    crash: "crash or data loss",
    broken: "does not work, no workaround",
    annoying: "works with a workaround",
    cosmetic: "cosmetic",
    logs: "Logs",
    logs_summary: "Log excerpt",
    source: "Source",
    reported_by: "Reported externally by {reporter}.",
    reported_externally: "Reported externally.",
    original: "Original report",
    original_summary: "Text as pasted",
};

const DE: Texts = Texts {
    happened: "Was ist passiert?",
    environment: "Umgebung",
    frequency: "Häufigkeit",
    always: "immer",
    sometimes: "manchmal",
    once: "einmal",
    severity: "Schwere",
    crash: "Absturz oder Datenverlust",
    broken: "geht nicht, kein Umweg",
    annoying: "geht mit Umweg",
    cosmetic: "Schönheitsfehler",
    logs: "Logs",
    logs_summary: "Log-Auszug",
    source: "Quelle",
    reported_by: "Extern gemeldet von {reporter}.",
    reported_externally: "Extern gemeldet.",
    original: "Ursprüngliche Meldung",
    original_summary: "Text wie eingefügt",
};

const ES: Texts = Texts {
    happened: "Qué ha pasado",
    environment: "Entorno",
    frequency: "Frecuencia",
    always: "siempre",
    sometimes: "a veces",
    once: "una vez",
    severity: "Gravedad",
    crash: "cierre inesperado o pérdida de datos",
    broken: "no funciona, sin alternativa",
    annoying: "funciona con un rodeo",
    cosmetic: "solo estético",
    logs: "Registros",
    logs_summary: "Extracto del registro",
    source: "Origen",
    reported_by: "Notificado externamente por {reporter}.",
    reported_externally: "Notificado externamente.",
    original: "Informe original",
    original_summary: "Texto tal como se pegó",
};

const AR: Texts = Texts {
    happened: "ماذا حدث",
    environment: "البيئة",
    frequency: "التكرار",
    always: "دائمًا",
    sometimes: "أحيانًا",
    once: "مرة واحدة",
    severity: "الخطورة",
    crash: "تعطل أو فقدان بيانات",
    broken: "لا يعمل، دون بديل",
    annoying: "يعمل بطريقة بديلة",
    cosmetic: "شكلي فقط",
    logs: "السجلات",
    logs_summary: "مقتطف من السجل",
    source: "المصدر",
    reported_by: "أبلغ عنه {reporter} من الخارج.",
    reported_externally: "أُبلغ عنه من الخارج.",
    original: "البلاغ الأصلي",
    original_summary: "النص كما لُصق",
};

const HI: Texts = Texts {
    happened: "क्या हुआ",
    environment: "परिवेश",
    frequency: "कितनी बार",
    always: "हमेशा",
    sometimes: "कभी-कभी",
    once: "एक बार",
    severity: "गंभीरता",
    crash: "क्रैश या डेटा का नुकसान",
    broken: "काम नहीं करता, कोई दूसरा रास्ता नहीं",
    annoying: "दूसरे रास्ते से काम करता है",
    cosmetic: "केवल दिखावट",
    logs: "लॉग",
    logs_summary: "लॉग का अंश",
    source: "स्रोत",
    reported_by: "बाहर से {reporter} ने रिपोर्ट किया।",
    reported_externally: "बाहर से रिपोर्ट किया गया।",
    original: "मूल रिपोर्ट",
    original_summary: "चिपकाया गया पाठ",
};

const ZH: Texts = Texts {
    happened: "发生了什么",
    environment: "环境",
    frequency: "出现频率",
    always: "总是",
    sometimes: "有时",
    once: "仅一次",
    severity: "严重程度",
    crash: "崩溃或数据丢失",
    broken: "无法使用，没有替代办法",
    annoying: "可以绕过",
    cosmetic: "仅外观问题",
    logs: "日志",
    logs_summary: "日志摘录",
    source: "来源",
    reported_by: "由 {reporter} 在外部报告。",
    reported_externally: "在外部报告。",
    original: "原始报告",
    original_summary: "粘贴的原文",
};
