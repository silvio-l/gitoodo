//! The rounds question of the review feedback (#1567, [`crate::review_feedback::question`]) in
//! every language on the forge. Kept apart so the English spell check can leave it out.

/// The human-read words of the rounds question in one language.
pub(crate) struct Texts {
    pub(crate) intro: &'static str,
    pub(crate) open: &'static str,
    pub(crate) ask: &'static str,
    pub(crate) go_on: &'static str,
    pub(crate) go_on_then: &'static str,
    pub(crate) take_over: &'static str,
    pub(crate) take_over_then: &'static str,
}

pub(crate) const fn texts(locale: crate::forge_language::Locale) -> Texts {
    use crate::forge_language::Locale;
    match locale {
        Locale::De => Texts {
            intro: "Der Worker hat die Review-Rückmeldung zu Pull Request #{pull} schon in {rounds} Runden bearbeitet, und es kam erneut Rückmeldung.",
            open: "Offen sind {count} Punkt(e) von {authors}; Gitoodo startet den Worker dafür erst wieder nach deiner Antwort.",
            ask: "Soll der Worker die neue Rückmeldung weiter abarbeiten?",
            go_on: "Weiter abarbeiten lassen",
            go_on_then: "der Worker bekommt die offenen Punkte und bis zu {max} weitere Runden",
            take_over: "Ich übernehme selbst",
            take_over_then: "Gitoodo startet für Review-Rückmeldung keinen Worker mehr; der Pull Request bleibt offen, bis du nacharbeitest und er gemergt ist",
        },
        Locale::Es => Texts {
            intro: "El worker ya trabajó la revisión del pull request #{pull} en {rounds} rondas y llegaron nuevos comentarios.",
            open: "Quedan {count} punto(s) de {authors}; Gitoodo no vuelve a iniciar el worker hasta tu respuesta.",
            ask: "¿Debe el worker seguir trabajando los nuevos comentarios?",
            go_on: "Que siga",
            go_on_then: "el worker recibe los puntos abiertos y hasta {max} rondas más",
            take_over: "Me encargo yo",
            take_over_then: "Gitoodo ya no inicia ningún worker por comentarios de revisión; el pull request queda abierto hasta que lo completes y se fusione",
        },
        Locale::Ar => Texts {
            intro: "عالج العامل ملاحظات المراجعة على طلب الدمج #{pull} في {rounds} جولات، ووصلت ملاحظات جديدة.",
            open: "بقيت {count} نقطة من {authors}؛ لن يبدأ Gitoodo العامل من جديد قبل إجابتك.",
            ask: "هل يواصل العامل معالجة الملاحظات الجديدة؟",
            go_on: "نعم، يواصل",
            go_on_then: "يحصل العامل على النقاط المفتوحة وحتى {max} جولات أخرى",
            take_over: "سأتولى الأمر بنفسي",
            take_over_then: "لن يبدأ Gitoodo عاملًا لملاحظات المراجعة بعد الآن؛ يبقى طلب الدمج مفتوحًا حتى تكمله ويُدمج",
        },
        Locale::Hi => Texts {
            intro: "वर्कर पुल रिक्वेस्ट #{pull} की समीक्षा प्रतिक्रिया पर {rounds} दौर काम कर चुका है, और नई प्रतिक्रिया आई है।",
            open: "{authors} के {count} बिंदु खुले हैं; आपके जवाब तक Gitoodo वर्कर को फिर से शुरू नहीं करेगा।",
            ask: "क्या वर्कर नई प्रतिक्रिया पर काम जारी रखे?",
            go_on: "जारी रखने दें",
            go_on_then: "वर्कर को खुले बिंदु और {max} और दौर तक मिलते हैं",
            take_over: "मैं खुद संभालूँगा",
            take_over_then: "Gitoodo समीक्षा प्रतिक्रिया के लिए अब कोई वर्कर शुरू नहीं करेगा; पुल रिक्वेस्ट खुला रहेगा जब तक आप उसे पूरा करके मर्ज न करें",
        },
        Locale::ZhHans => Texts {
            intro: "工作者已在 {rounds} 轮中处理了拉取请求 #{pull} 的评审意见，现在又有新的意见。",
            open: "{authors} 还有 {count} 条未处理；在你回答之前 Gitoodo 不会再次启动工作者。",
            ask: "要让工作者继续处理新的评审意见吗？",
            go_on: "继续处理",
            go_on_then: "工作者获得未处理的意见，最多再进行 {max} 轮",
            take_over: "我自己接手",
            take_over_then: "Gitoodo 不再为评审意见启动工作者；拉取请求保持打开，直到你完成并合并",
        },
        Locale::En => Texts {
            intro: "The worker already worked through the review feedback on pull request #{pull} in {rounds} rounds, and new feedback came in.",
            open: "{count} point(s) by {authors} are open; Gitoodo starts the worker for them only after your answer.",
            ask: "Should the worker go on with the new feedback?",
            go_on: "Let it go on",
            go_on_then: "the worker gets the open points and up to {max} more rounds",
            take_over: "I take over",
            take_over_then: "Gitoodo starts no worker for review feedback any more; the pull request stays open until you finish it and it is merged",
        },
    }
}
