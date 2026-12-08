//! The human-read texts of the pull request that proposes house rules (#2137) in the six forge
//! languages. Apart so the English spell check can skip them (`_typos.toml`). `{path}` and
//! `{base}` mark variables.

use crate::forge_language::Locale;

pub(crate) struct Texts {
    pub title: &'static str,
    /// `{path}`, `{base}`.
    pub body: &'static str,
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
    title: "House rules for pull requests",
    body: "Sets `{path}`: how Gitoodo looks after pull requests in this repository (checks that \
           count, flaky checks, generated files, review comments, base branch updates). Gitoodo \
           reads it from `{base}` only, so it counts once this is merged.",
};

const DE: Texts = Texts {
    title: "Hausregeln für Pull-Requests",
    body: "Legt `{path}` an: wie Gitoodo Pull-Requests in diesem Repository betreut (zählende \
           Checks, wackelige Checks, generierte Dateien, Review-Kommentare, Hereinholen des \
           Basis-Branches). Gitoodo liest die Datei nur von `{base}`; sie gilt, sobald dieser \
           Pull-Request gemergt ist.",
};

const ES: Texts = Texts {
    title: "Reglas de la casa para las pull requests",
    body: "Establece `{path}`: cómo atiende Gitoodo las pull requests de este repositorio \
           (comprobaciones que cuentan, comprobaciones inestables, archivos generados, \
           comentarios de revisión, actualización con la rama base). Gitoodo solo lo lee de \
           `{base}`, así que rige en cuanto se fusione esta pull request.",
};

const AR: Texts = Texts {
    title: "قواعد المستودع لطلبات السحب",
    body: "يضبط `{path}`: كيف يرعى Gitoodo طلبات السحب في هذا المستودع (الفحوصات المعتمدة، \
           الفحوصات المتقلبة، الملفات المولدة، تعليقات المراجعة، جلب الفرع الأساسي). يقرأه \
           Gitoodo من `{base}` فقط، فيسري بمجرد دمج طلب السحب هذا.",
};

const HI: Texts = Texts {
    title: "पुल रिक्वेस्ट के लिए रिपॉज़िटरी के नियम",
    body: "`{path}` तय करता है: Gitoodo इस रिपॉज़िटरी में पुल रिक्वेस्ट की देखभाल कैसे करता है \
           (गिनी जाने वाली जाँचें, अस्थिर जाँचें, जनरेट की गई फ़ाइलें, समीक्षा टिप्पणियाँ, बेस \
           ब्रांच लाना)। Gitoodo इसे केवल `{base}` से पढ़ता है, इसलिए यह इस पुल रिक्वेस्ट के मर्ज \
           होते ही लागू होता है।",
};

const ZH: Texts = Texts {
    title: "拉取请求的 Repo 规则",
    body: "设置 `{path}`：Gitoodo 在此 Repo 中如何照看拉取请求（计入的检查、不稳定的检查、生成的文件、\
           评审评论、合入基础分支）。Gitoodo 只从 `{base}` 读取它，因此合并此拉取请求后即生效。",
};

/// `text` with every `{name}` replaced by its value.
pub(crate) fn fill(text: &str, vars: &[(&str, &str)]) -> String {
    vars.iter().fold(text.to_owned(), |out, (name, value)| {
        out.replace(&format!("{{{name}}}"), value)
    })
}
