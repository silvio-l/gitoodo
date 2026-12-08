//! The human-read texts of the intake in the six forge languages (#980). Only what a person
//! reads is translated; ids, markers, `kind`, the kind suffixes and the answer tokens stay as the
//! question format fixes them (`docs/question-format.md`). `{name}` marks a variable.

use crate::forge_language::Locale;

pub(super) struct Texts {
    /// First context line of an approval question on a foreign contribution.
    pub thanks_review: &'static str,
    /// The author's permission could not be checked; `{author}`.
    pub reason_unknown: &'static str,
    /// The author has no write access; `{author}`.
    pub reason_no_access: &'static str,
    pub short_body: &'static str,
    /// The approval question; `{title}`.
    pub work_on: &'static str,
    pub follow_up: &'static str,
    /// `{parent}`: `#n`, or `owner/repo#n` for a parent in another repository.
    pub follow_up_of: &'static str,
    /// `{parent}`.
    pub part_of: &'static str,
    /// `{what}` is one of the three above.
    pub worker_text: &'static str,
    pub no_closes: &'static str,
    pub thanks_short: &'static str,
    pub reply_here: &'static str,
    pub what_to_do: &'static str,
    /// `{to}`.
    pub refusal: &'static str,
    pub no_milestone: &'static str,
    pub snooze: &'static str,
    /// `{title}`.
    pub create_milestone: &'static str,
    /// The status note after the milestone was created; `{title}`.
    pub milestone_created: &'static str,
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

/// `text` with every `{name}` of `vars` filled in.
pub(super) fn fill(text: &str, vars: &[(&str, &str)]) -> String {
    vars.iter().fold(text.to_owned(), |out, (name, value)| {
        out.replace(&format!("{{{name}}}"), value)
    })
}

const EN: Texts = Texts {
    thanks_review: "Thanks for opening this! A maintainer decides before an AI agent works on it; \
                    the answer will be posted here.",
    reason_unknown: "Gitoodo could not confirm that the author (`{author}`) may write to this \
                     repository, so it waits for a maintainer's approval. Own bot accounts can be \
                     added to the trusted authors in Gitoodo.",
    reason_no_access: "The author (`{author}`) has no write access to this repository, so \
                       Gitoodo waits for a maintainer's approval. Own bot accounts can be added to \
                       the trusted authors in Gitoodo.",
    short_body: "The description is short; yes also means it is clear enough to start.",
    work_on: "Should Gitoodo work on \"{title}\"?",
    follow_up: "A Gitoodo worker proposed this follow-up.",
    follow_up_of: "A Gitoodo worker proposed this follow-up while working on {parent}.",
    part_of: "A Gitoodo worker split #{parent} into parts before implementing it; this is one of \
              them, and #{parent} waits until all parts are closed.",
    worker_text: "{what} Its text comes from the worker, so a maintainer decides before an AI \
                  agent works on it; the answer will be posted here.",
    no_closes: "No closes it; yes makes it ready for a worker.",
    thanks_short: "Thanks for opening this! The description is still too short for an AI agent \
                   to start.",
    reply_here: "Reply here in your own words; work can start once it is clear.",
    what_to_do: "What should be done? Describe the goal and when it is done.",
    refusal: "Thanks for the contribution. @{to} decided that Gitoodo will not work on this, so \
              this issue is closed. If something changed, reopen it and the question is asked \
              again.",
    no_milestone: "This repository has open issues but no open milestone.",
    snooze: "Answering no snoozes this question for 28 days.",
    create_milestone: "Create the next milestone \"{title}\"?",
    milestone_created: "gitoodo: created milestone {title}.",
};

const DE: Texts = Texts {
    thanks_review: "Danke für dein Issue! Bevor ein KI-Agent daran arbeitet, entscheidet jemand \
                    aus dem Maintainer-Team; die Antwort erscheint hier.",
    reason_unknown: "Gitoodo konnte nicht bestätigen, dass der Autor (`{author}`) in dieses \
                     Repository schreiben darf, und wartet deshalb auf eine Freigabe aus dem \
                     Maintainer-Team. Eigene Bot-Konten lassen sich in Gitoodo als \
                     vertrauenswürdige Autoren eintragen.",
    reason_no_access: "Der Autor (`{author}`) hat keinen Schreibzugriff auf dieses Repository, \
                       deshalb wartet Gitoodo auf eine Freigabe aus dem Maintainer-Team. Eigene \
                       Bot-Konten lassen sich in Gitoodo als vertrauenswürdige Autoren eintragen.",
    short_body: "Die Beschreibung ist kurz; Ja heißt auch, dass sie für den Start klar genug ist.",
    work_on: "Soll Gitoodo an „{title}“ arbeiten?",
    follow_up: "Ein Gitoodo-Worker hat dieses Folge-Issue vorgeschlagen.",
    follow_up_of: "Ein Gitoodo-Worker hat dieses Folge-Issue bei der Arbeit an {parent} \
                   vorgeschlagen.",
    part_of: "Ein Gitoodo-Worker hat #{parent} vor der Umsetzung in Teile zerlegt; dies ist einer \
              davon, und #{parent} wartet, bis alle Teile geschlossen sind.",
    worker_text: "{what} Der Text stammt vom Worker, deshalb entscheidet jemand aus dem \
                  Maintainer-Team, bevor ein KI-Agent daran arbeitet; die Antwort erscheint hier.",
    no_closes: "Nein schließt es; Ja gibt es für einen Worker frei.",
    thanks_short: "Danke für dein Issue! Die Beschreibung ist noch zu kurz, damit ein KI-Agent \
                   anfangen kann.",
    reply_here: "Antworte hier in eigenen Worten; die Arbeit beginnt, sobald es klar ist.",
    what_to_do: "Was soll getan werden? Beschreibe das Ziel und wann es erledigt ist.",
    refusal: "Danke für den Beitrag. @{to} hat entschieden, dass Gitoodo nicht daran arbeitet, \
              deshalb ist dieses Issue geschlossen. Wenn sich etwas geändert hat, öffne es erneut, \
              dann wird die Frage noch einmal gestellt.",
    no_milestone: "Dieses Repository hat offene Issues, aber keinen offenen Meilenstein.",
    snooze: "Mit Nein ruht diese Frage 28 Tage lang.",
    create_milestone: "Den nächsten Meilenstein „{title}“ anlegen?",
    milestone_created: "gitoodo: Meilenstein {title} angelegt.",
};

const ES: Texts = Texts {
    thanks_review: "¡Gracias por abrir esto! Una persona responsable del proyecto decide antes de \
                    que un agente de IA trabaje en ello; la respuesta se publicará aquí.",
    reason_unknown: "Gitoodo no pudo confirmar que el autor (`{author}`) pueda escribir en este \
                     repositorio, así que espera la aprobación de una persona responsable. Las \
                     cuentas de bot propias se pueden añadir a los autores de confianza en Gitoodo.",
    reason_no_access: "El autor (`{author}`) no tiene acceso de escritura a este repositorio, así \
                       que Gitoodo espera la aprobación de una persona responsable. Las cuentas de \
                       bot propias se pueden añadir a los autores de confianza en Gitoodo.",
    short_body: "La descripción es breve; sí significa también que es lo bastante clara para \
                 empezar.",
    work_on: "¿Debe Gitoodo trabajar en «{title}»?",
    follow_up: "Un worker de Gitoodo propuso esta tarea de seguimiento.",
    follow_up_of: "Un worker de Gitoodo propuso esta tarea de seguimiento mientras trabajaba en \
                   {parent}.",
    part_of: "Un worker de Gitoodo dividió #{parent} en partes antes de implementarlo; esta es una \
              de ellas, y #{parent} espera hasta que todas las partes estén cerradas.",
    worker_text: "{what} Su texto viene del worker, así que una persona responsable decide antes \
                  de que un agente de IA trabaje en ello; la respuesta se publicará aquí.",
    no_closes: "No lo cierra; sí lo deja listo para un worker.",
    thanks_short: "¡Gracias por abrir esto! La descripción todavía es demasiado breve para que un \
                   agente de IA empiece.",
    reply_here: "Responde aquí con tus propias palabras; el trabajo empieza en cuanto quede claro.",
    what_to_do: "¿Qué hay que hacer? Describe el objetivo y cuándo está terminado.",
    refusal: "Gracias por la contribución. @{to} decidió que Gitoodo no trabajará en esto, así \
              que este issue queda cerrado. Si algo cambió, vuelve a abrirlo y la pregunta se hará \
              de nuevo.",
    no_milestone: "Este repositorio tiene issues abiertos pero ningún hito abierto.",
    snooze: "Si respondes no, esta pregunta se pospone 28 días.",
    create_milestone: "¿Crear el próximo hito «{title}»?",
    milestone_created: "gitoodo: hito {title} creado.",
};

const AR: Texts = Texts {
    thanks_review: "شكرًا على فتح هذا! يقرّر أحد المشرفين قبل أن يعمل عليه وكيل ذكاء اصطناعي، \
                    وسيُنشر الرد هنا.",
    reason_unknown: "لم يتمكن Gitoodo من التأكد من أن الكاتب (`{author}`) يملك صلاحية الكتابة في \
                     هذا المستودع، لذلك ينتظر موافقة أحد المشرفين. يمكن إضافة حسابات البوت الخاصة \
                     بك إلى المؤلفين الموثوقين في Gitoodo.",
    reason_no_access: "لا يملك الكاتب (`{author}`) صلاحية الكتابة في هذا المستودع، لذلك ينتظر \
                       Gitoodo موافقة أحد المشرفين. يمكن إضافة حسابات البوت الخاصة بك إلى \
                       المؤلفين الموثوقين في Gitoodo.",
    short_body: "الوصف قصير؛ والإجابة بنعم تعني أيضًا أنه واضح بما يكفي للبدء.",
    work_on: "هل يعمل Gitoodo على «{title}»؟",
    follow_up: "اقترح أحد workers في Gitoodo هذه المهمة اللاحقة.",
    follow_up_of: "اقترح أحد workers في Gitoodo هذه المهمة اللاحقة أثناء العمل على {parent}.",
    part_of: "قسّم أحد workers في Gitoodo المهمة #{parent} إلى أجزاء قبل تنفيذها؛ وهذا أحدها، \
              وتنتظر #{parent} حتى تُغلق كل الأجزاء.",
    worker_text: "{what} نصّه من الـ worker، لذلك يقرّر أحد المشرفين قبل أن يعمل عليه وكيل ذكاء \
                  اصطناعي، وسيُنشر الرد هنا.",
    no_closes: "لا تغلقه؛ ونعم تجعله جاهزًا لأحد workers.",
    thanks_short: "شكرًا على فتح هذا! الوصف ما زال أقصر من أن يبدأ به وكيل ذكاء اصطناعي.",
    reply_here: "ردّ هنا بكلماتك؛ يبدأ العمل حين يتضح المطلوب.",
    what_to_do: "ما المطلوب؟ صف الهدف ومتى يُعدّ منجزًا؟",
    refusal: "شكرًا على المساهمة. قرّر @{to} أن Gitoodo لن يعمل على هذا، لذلك أُغلقت هذه المشكلة. \
              إذا تغيّر شيء، أعد فتحها وسيُطرح السؤال من جديد.",
    no_milestone: "في هذا المستودع مشكلات مفتوحة لكن لا يوجد معلم مفتوح.",
    snooze: "الإجابة بلا تؤجّل هذا السؤال 28 يومًا.",
    create_milestone: "هل يُنشأ المعلم التالي «{title}»؟",
    milestone_created: "gitoodo: أُنشئ المعلم {title}.",
};

const HI: Texts = Texts {
    thanks_review: "इसे खोलने के लिए धन्यवाद! किसी AI एजेंट के इस पर काम करने से पहले एक मेंटेनर \
                    फ़ैसला करेगा; जवाब यहीं पोस्ट होगा।",
    reason_unknown: "Gitoodo पुष्टि नहीं कर सका कि लेखक (`{author}`) इस रिपॉज़िटरी में लिख सकता है, \
                     इसलिए वह किसी मेंटेनर की मंज़ूरी का इंतज़ार करता है। अपने बॉट खाते Gitoodo में \
                     भरोसेमंद लेखकों में जोड़े जा सकते हैं।",
    reason_no_access: "लेखक (`{author}`) के पास इस रिपॉज़िटरी में लिखने की अनुमति नहीं है, इसलिए \
                       Gitoodo किसी मेंटेनर की मंज़ूरी का इंतज़ार करता है। अपने बॉट खाते Gitoodo में \
                       भरोसेमंद लेखकों में जोड़े जा सकते हैं।",
    short_body: "विवरण छोटा है; हाँ का मतलब यह भी है कि यह शुरू करने के लिए काफ़ी साफ़ है।",
    work_on: "क्या Gitoodo को \"{title}\" पर काम करना चाहिए?",
    follow_up: "एक Gitoodo worker ने यह फ़ॉलो-अप सुझाया।",
    follow_up_of: "एक Gitoodo worker ने {parent} पर काम करते हुए यह फ़ॉलो-अप सुझाया।",
    part_of: "एक Gitoodo worker ने #{parent} को लागू करने से पहले हिस्सों में बाँटा; यह उनमें से एक \
              है, और #{parent} सभी हिस्से बंद होने तक इंतज़ार करता है।",
    worker_text: "{what} इसका पाठ worker से आया है, इसलिए किसी AI एजेंट के इस पर काम करने से पहले \
                  एक मेंटेनर फ़ैसला करेगा; जवाब यहीं पोस्ट होगा।",
    no_closes: "नहीं इसे बंद करता है; हाँ इसे worker के लिए तैयार करता है।",
    thanks_short: "इसे खोलने के लिए धन्यवाद! विवरण अभी इतना छोटा है कि AI एजेंट शुरू नहीं कर सकता।",
    reply_here: "यहीं अपने शब्दों में जवाब दें; बात साफ़ होते ही काम शुरू हो सकता है।",
    what_to_do: "क्या करना है? लक्ष्य बताइए और यह भी कि काम कब पूरा माना जाए?",
    refusal: "योगदान के लिए धन्यवाद। @{to} ने तय किया कि Gitoodo इस पर काम नहीं करेगा, इसलिए यह \
              issue बंद कर दिया गया है। अगर कुछ बदला है, तो इसे फिर से खोलें और सवाल दोबारा पूछा \
              जाएगा।",
    no_milestone: "इस रिपॉज़िटरी में खुले issues हैं, पर कोई खुला माइलस्टोन नहीं है।",
    snooze: "नहीं कहने पर यह सवाल 28 दिनों के लिए टल जाता है।",
    create_milestone: "अगला माइलस्टोन \"{title}\" बनाएँ?",
    milestone_created: "gitoodo: माइलस्टोन {title} बनाया गया।",
};

const ZH: Texts = Texts {
    thanks_review: "感谢提交！在 AI 智能体处理之前，需要由维护者决定；答复会发布在这里。",
    reason_unknown: "Gitoodo 无法确认作者（`{author}`）是否有权写入此仓库，因此等待维护者批准。\
                     可以在 Gitoodo 中把自己的机器人账号加入受信任的作者。",
    reason_no_access: "作者（`{author}`）没有此仓库的写入权限，因此 Gitoodo 等待维护者批准。\
                       可以在 Gitoodo 中把自己的机器人账号加入受信任的作者。",
    short_body: "描述较短；回答“是”也表示它已足够清楚，可以开始。",
    work_on: "Gitoodo 是否应处理“{title}”？",
    follow_up: "一个 Gitoodo worker 提出了这个后续事项。",
    follow_up_of: "一个 Gitoodo worker 在处理 {parent} 时提出了这个后续事项。",
    part_of: "一个 Gitoodo worker 在实现 #{parent} 之前把它拆成了几个部分；这是其中之一，\
              #{parent} 会等到所有部分都关闭。",
    worker_text: "{what} 其内容来自 worker，因此在 AI 智能体处理之前需要由维护者决定；答复会发布在这里。",
    no_closes: "回答“否”会关闭它；回答“是”会让它可供 worker 处理。",
    thanks_short: "感谢提交！描述还太短，AI 智能体无法开始。",
    reply_here: "请在这里用自己的话回复；说明清楚后即可开始工作。",
    what_to_do: "需要做什么？请描述目标以及何时算完成。",
    refusal: "感谢你的贡献。@{to} 决定 Gitoodo 不处理此事，因此该 issue 已关闭。\
              如果情况有变，请重新打开它，问题会再次提出。",
    no_milestone: "此仓库有未关闭的 issue，但没有未关闭的里程碑。",
    snooze: "回答“否”会让这个问题暂停 28 天。",
    create_milestone: "创建下一个里程碑“{title}”？",
    milestone_created: "gitoodo: 已创建里程碑 {title}。",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_every_text_with_its_variables() {
        for locale in Locale::ALL {
            let t = texts(locale);
            for (text, vars) in [
                (t.reason_unknown, &["{author}"][..]),
                (t.reason_no_access, &["{author}"]),
                (t.work_on, &["{title}"]),
                (t.follow_up_of, &["{parent}"]),
                (t.part_of, &["{parent}"]),
                (t.worker_text, &["{what}"]),
                (t.refusal, &["@{to}"]),
                (t.create_milestone, &["{title}"]),
                (t.milestone_created, &["{title}"]),
            ] {
                for var in vars {
                    assert!(text.contains(var), "{locale:?}: {text} lacks {var}");
                }
            }
            for text in [
                t.thanks_review,
                t.short_body,
                t.follow_up,
                t.no_closes,
                t.thanks_short,
                t.reply_here,
                t.no_milestone,
                t.snooze,
            ] {
                assert!(
                    !text.trim().is_empty() && !text.contains('{'),
                    "{locale:?}: {text}"
                );
            }
            // The status note keeps the prefix older readers know as Gitoodo's.
            assert!(t.milestone_created.starts_with("gitoodo"), "{locale:?}");
        }
    }
}
