//! The texts of the question about a dialog nobody answered (`dialog_question`), in every forge
//! language.

use crate::forge_language::Locale;

/// The parts of the question; `{agent}`, `{minutes}`, `{text}` and `{label}` are filled in.
pub(crate) struct Texts {
    pub(crate) intro: &'static str,
    pub(crate) shown: &'static str,
    pub(crate) after: &'static str,
    pub(crate) choose: &'static str,
    pub(crate) answer: &'static str,
    pub(crate) goes_on: &'static str,
}

/// The texts in `locale`.
pub(crate) const fn texts(locale: Locale) -> &'static Texts {
    match locale {
        Locale::En => &Texts {
            intro: "The {agent} worker on this issue waited {minutes} minutes at a dialog in its session that nobody answered; it is paused until you answer.",
            shown: "The dialog shows: “{text}”",
            after: "Your answer reaches the worker when it resumes its session; it acts on it instead of the dialog.",
            choose: "Which choice should the worker take in the dialog?",
            answer: "What should the worker answer in the dialog?",
            goes_on: "The worker goes on with “{label}”.",
        },
        Locale::De => &Texts {
            intro: "Der {agent}-Worker dieses Issues hat {minutes} Minuten an einem Dialog in seiner Sitzung gewartet, den niemand beantwortet hat; er pausiert, bis du antwortest.",
            shown: "Der Dialog zeigt: „{text}“",
            after: "Deine Antwort erreicht den Worker, wenn er seine Sitzung fortsetzt; er handelt danach statt nach dem Dialog.",
            choose: "Welche Auswahl soll der Worker im Dialog treffen?",
            answer: "Was soll der Worker im Dialog antworten?",
            goes_on: "Der Worker macht mit „{label}“ weiter.",
        },
        Locale::Es => &Texts {
            intro: "El worker de {agent} de este issue esperó {minutes} minutos en un diálogo de su sesión que nadie respondió; queda en pausa hasta que respondas.",
            shown: "El diálogo muestra: «{text}»",
            after: "Tu respuesta llega al worker cuando reanuda su sesión; actúa según ella en lugar del diálogo.",
            choose: "¿Qué opción debe elegir el worker en el diálogo?",
            answer: "¿Qué debe responder el worker en el diálogo?",
            goes_on: "El worker sigue con «{label}».",
        },
        Locale::Ar => &Texts {
            intro: "انتظر عامل {agent} في هذه المسألة {minutes} دقيقة عند نافذة حوار في جلسته لم يُجب عنها أحد؛ وهو متوقف مؤقتًا حتى تجيب.",
            shown: "تعرض نافذة الحوار: «{text}»",
            after: "تصل إجابتك إلى العامل عندما يستأنف جلسته؛ فيعمل بها بدلًا من نافذة الحوار.",
            choose: "أي خيار يجب أن يختاره العامل في نافذة الحوار؟",
            answer: "بماذا يجب أن يجيب العامل في نافذة الحوار؟",
            goes_on: "يتابع العامل بـ«{label}».",
        },
        Locale::Hi => &Texts {
            intro: "इस इश्यू का {agent} वर्कर अपने सत्र के एक डायलॉग पर {minutes} मिनट रुका रहा, जिसका किसी ने जवाब नहीं दिया; आपके जवाब तक वह रुका रहेगा।",
            shown: "डायलॉग दिखाता है: “{text}”",
            after: "जब वर्कर अपना सत्र फिर शुरू करता है, आपका जवाब उस तक पहुँचता है; वह डायलॉग के बजाय उसी के अनुसार काम करता है।",
            choose: "वर्कर को डायलॉग में कौन-सा विकल्प चुनना चाहिए?",
            answer: "वर्कर को डायलॉग में क्या जवाब देना चाहिए?",
            goes_on: "वर्कर “{label}” के साथ आगे बढ़ता है।",
        },
        Locale::ZhHans => &Texts {
            intro: "此 Issue 的 {agent} Worker 在其会话中的一个对话框前等待了 {minutes} 分钟，无人回答；在你回答之前它会暂停。",
            shown: "对话框显示：“{text}”",
            after: "Worker 恢复会话时会收到你的回答，并按回答行事，而不是按对话框。",
            choose: "Worker 应在对话框中选择哪一项？",
            answer: "Worker 应在对话框中回答什么？",
            goes_on: "Worker 选择“{label}”继续。",
        },
    }
}
