//! What Gitoodo writes about a dependency cycle (#2109) in the six forge languages: the note on a
//! parent whose wait for a part does not count, the question that asks which edge goes, and the
//! notes after the answer. Apart so the English spell check can skip them (`_typos.toml`).
//! Markers and issue references stay as they are. `{name}` marks a variable.

use crate::forge_language::Locale;

pub(super) struct Texts {
    /// On a parent whose open part waits for it; `{part}`.
    pub part_ignored: &'static str,
    /// The first context line of the question; `{issues}`.
    pub circle: &'static str,
    /// The second context line's head, before the edges.
    pub edges: &'static str,
    /// One edge; `{from}`, `{to}`, `{origins}`.
    pub edge: &'static str,
    /// Between two edges of the list.
    pub edge_sep: &'static str,
    /// Where an edge comes from.
    pub origin_body: &'static str,
    pub origin_comment: &'static str,
    pub origin_forge: &'static str,
    pub origin_part: &'static str,
    /// The third context line: what happens after the answer.
    pub after: &'static str,
    /// The third context line of a later step; `{step}`.
    pub after_step: &'static str,
    /// The question.
    pub question: &'static str,
    /// One option; `{from}`, `{to}`.
    pub option: &'static str,
    /// What choosing an edge does, per origin; `{from}`.
    pub does_body: &'static str,
    pub does_comment: &'static str,
    pub does_forge: &'static str,
    pub does_part: &'static str,
    /// Between two consequences.
    pub does_sep: &'static str,
    /// The option that shows the other edges.
    pub more: &'static str,
    pub more_does: &'static str,
    /// On the asked issue after the answer; `{login}`, `{from}`, `{to}`.
    pub done: &'static str,
    /// On the waiting issue whose comment line counts no more; `{to}`, `{login}`, `{anchor}`.
    pub skipped: &'static str,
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

pub(super) use super::close_texts::fill;

const EN: Texts = Texts {
    part_ignored: "**Wait for the part passed over.** #{part} is an open part of this issue and \
                   waits for this issue itself. Gitoodo wrote the wait for the part, not a person, \
                   so it does not count: this issue can start, #{part} waits for it.",
    circle: "The open issues {issues} wait for each other in a circle; none of them can start.",
    edges: "Edges:",
    edge: "#{from} waits for #{to} ({origins})",
    edge_sep: "; ",
    origin_body: "line in the description",
    origin_comment: "comment",
    origin_forge: "forge",
    origin_part: "part",
    after: "Gitoodo removes the chosen edge itself; nobody has to change anything by hand.",
    after_step: "Step {step}: the remaining edges. Gitoodo removes the chosen edge itself.",
    question: "Which dependency should go?",
    option: "#{from} no longer waits for #{to}",
    does_body: "Gitoodo removes the line from the description of #{from}",
    does_comment: "Gitoodo passes over the comment line on #{from}",
    does_forge: "Gitoodo removes the dependency on the forge",
    does_part: "the wait for the part then no longer counts",
    does_sep: "; ",
    more: "Another edge",
    more_does: "Gitoodo asks again with the remaining edges",
    done: "**Dependency removed.** After @{login}'s answer #{from} no longer waits for #{to}.",
    skipped: "Gitoodo passes over the dependency on #{to} from a comment on this issue from now \
              on (@{login}'s answer to the cycle question on #{anchor}). Whoever wants it back \
              writes the line again.",
};

const DE: Texts = Texts {
    part_ignored: "**Warten auf den Teil übergangen.** #{part} ist ein offener Teil dieses Issues \
                   und wartet selbst auf dieses Issue. Das Warten auf den Teil hat Gitoodo \
                   geschrieben, keine Person, deshalb zählt es nicht: Dieses Issue kann starten, \
                   #{part} wartet darauf.",
    circle: "Die offenen Issues {issues} warten im Kreis aufeinander; keines davon kann starten.",
    edges: "Kanten:",
    edge: "#{from} wartet auf #{to} ({origins})",
    edge_sep: "; ",
    origin_body: "Zeile im Body",
    origin_comment: "Kommentar",
    origin_forge: "Forge",
    origin_part: "Teil",
    after: "Gitoodo entfernt die gewählte Kante selbst; niemand muss etwas von Hand ändern.",
    after_step: "Schritt {step}: die übrigen Kanten. Gitoodo entfernt die gewählte Kante selbst.",
    question: "Welche Abhängigkeit soll wegfallen?",
    option: "#{from} wartet nicht mehr auf #{to}",
    does_body: "Gitoodo entfernt die Zeile aus der Beschreibung von #{from}",
    does_comment: "Gitoodo übergeht die Kommentarzeile an #{from}",
    does_forge: "Gitoodo entfernt die Abhängigkeit auf der Forge",
    does_part: "das Warten auf den Teil zählt dann nicht mehr",
    does_sep: "; ",
    more: "Eine andere Kante",
    more_does: "Gitoodo fragt mit den übrigen Kanten weiter",
    done: "**Abhängigkeit entfernt.** Nach der Antwort von @{login} wartet #{from} nicht mehr auf \
           #{to}.",
    skipped: "Gitoodo übergeht ab jetzt die Abhängigkeit von #{to} aus einem Kommentar an diesem \
              Issue (Antwort von @{login} auf die Zyklusfrage an #{anchor}). Wer sie wieder will, \
              schreibt die Zeile neu.",
};

const ES: Texts = Texts {
    part_ignored: "**Espera por la parte omitida.** #{part} es una parte abierta de esta \
                   incidencia y espera a su vez a esta incidencia. La espera por la parte la \
                   escribió Gitoodo, no una persona, así que no cuenta: esta incidencia puede \
                   empezar, #{part} espera a ella.",
    circle: "Las incidencias abiertas {issues} se esperan en círculo; ninguna puede empezar.",
    edges: "Aristas:",
    edge: "#{from} espera a #{to} ({origins})",
    edge_sep: "; ",
    origin_body: "línea en la descripción",
    origin_comment: "comentario",
    origin_forge: "forja",
    origin_part: "parte",
    after: "Gitoodo elimina la arista elegida por sí mismo; nadie tiene que cambiar nada a mano.",
    after_step: "Paso {step}: las aristas restantes. Gitoodo elimina la arista elegida por sí \
                 mismo.",
    question: "¿Qué dependencia debe desaparecer?",
    option: "#{from} ya no espera a #{to}",
    does_body: "Gitoodo quita la línea de la descripción de #{from}",
    does_comment: "Gitoodo omite la línea del comentario en #{from}",
    does_forge: "Gitoodo elimina la dependencia en la forja",
    does_part: "la espera por la parte deja de contar",
    does_sep: "; ",
    more: "Otra arista",
    more_does: "Gitoodo vuelve a preguntar con las aristas restantes",
    done: "**Dependencia eliminada.** Tras la respuesta de @{login}, #{from} ya no espera a #{to}.",
    skipped: "Desde ahora Gitoodo omite la dependencia de #{to} de un comentario en esta \
              incidencia (respuesta de @{login} a la pregunta del ciclo en #{anchor}). Quien la \
              quiera de vuelta, escribe la línea de nuevo.",
};

const AR: Texts = Texts {
    part_ignored: "**تم تجاوز انتظار الجزء.** #{part} جزء مفتوح من هذه المشكلة وهو نفسه ينتظر هذه \
                   المشكلة. انتظار الجزء كتبه Gitoodo وليس شخصًا، لذلك لا يُحتسب: يمكن أن تبدأ هذه \
                   المشكلة، و#{part} ينتظرها.",
    circle: "المشكلات المفتوحة {issues} تنتظر بعضها في حلقة؛ لا يمكن لأي منها أن تبدأ.",
    edges: "الحواف:",
    edge: "#{from} ينتظر #{to} ({origins})",
    edge_sep: "؛ ",
    origin_body: "سطر في الوصف",
    origin_comment: "تعليق",
    origin_forge: "المنصة",
    origin_part: "جزء",
    after: "يزيل Gitoodo الحافة المختارة بنفسه؛ لا يحتاج أحد إلى تغيير شيء يدويًا.",
    after_step: "الخطوة {step}: الحواف المتبقية. يزيل Gitoodo الحافة المختارة بنفسه.",
    question: "أي اعتمادية يجب أن تُزال؟",
    option: "#{from} لم يعد ينتظر #{to}",
    does_body: "يحذف Gitoodo السطر من وصف #{from}",
    does_comment: "يتجاوز Gitoodo سطر التعليق في #{from}",
    does_forge: "يزيل Gitoodo الاعتمادية على المنصة",
    does_part: "لن يُحتسب انتظار الجزء بعد ذلك",
    does_sep: "؛ ",
    more: "حافة أخرى",
    more_does: "يسأل Gitoodo مرة أخرى بالحواف المتبقية",
    done: "**أُزيلت الاعتمادية.** بعد إجابة @{login} لم يعد #{from} ينتظر #{to}.",
    skipped: "من الآن يتجاوز Gitoodo الاعتمادية على #{to} الواردة في تعليق على هذه المشكلة (إجابة \
              @{login} على سؤال الحلقة في #{anchor}). من يريدها مجددًا يكتب السطر من جديد.",
};

const HI: Texts = Texts {
    part_ignored: "**भाग की प्रतीक्षा छोड़ी गई।** #{part} इस इश्यू का एक खुला भाग है और खुद इस \
                   इश्यू की प्रतीक्षा करता है। भाग की प्रतीक्षा Gitoodo ने लिखी, किसी व्यक्ति ने \
                   नहीं, इसलिए वह नहीं गिनी जाती: यह इश्यू शुरू हो सकता है, #{part} इसकी \
                   प्रतीक्षा करता है।",
    circle: "खुले इश्यू {issues} एक घेरे में एक-दूसरे की प्रतीक्षा करते हैं; इनमें से कोई शुरू नहीं हो \
             सकता।",
    edges: "किनारे:",
    edge: "#{from} #{to} की प्रतीक्षा करता है ({origins})",
    edge_sep: "; ",
    origin_body: "विवरण में पंक्ति",
    origin_comment: "टिप्पणी",
    origin_forge: "फ़ोर्ज",
    origin_part: "भाग",
    after: "Gitoodo चुना गया किनारा खुद हटाता है; किसी को हाथ से कुछ बदलना नहीं पड़ता।",
    after_step: "चरण {step}: बाकी किनारे। Gitoodo चुना गया किनारा खुद हटाता है।",
    question: "कौन सी निर्भरता हटनी चाहिए?",
    option: "#{from} अब #{to} की प्रतीक्षा नहीं करता",
    does_body: "Gitoodo #{from} के विवरण से पंक्ति हटाता है",
    does_comment: "Gitoodo #{from} पर टिप्पणी की पंक्ति को छोड़ देता है",
    does_forge: "Gitoodo फ़ोर्ज पर निर्भरता हटाता है",
    does_part: "तब भाग की प्रतीक्षा नहीं गिनी जाती",
    does_sep: "; ",
    more: "कोई दूसरा किनारा",
    more_does: "Gitoodo बाकी किनारों के साथ फिर पूछता है",
    done: "**निर्भरता हटाई गई।** @{login} के उत्तर के बाद #{from} अब #{to} की प्रतीक्षा नहीं करता।",
    skipped: "अब से Gitoodo इस इश्यू की एक टिप्पणी से #{to} पर निर्भरता को छोड़ देता है (#{anchor} \
              पर चक्र वाले प्रश्न का @{login} का उत्तर)। जिसे यह फिर चाहिए, वह पंक्ति दोबारा लिखे।",
};

const ZH: Texts = Texts {
    part_ignored: "**已忽略对子任务的等待。** #{part} 是此议题的一个未关闭子任务，并且它自己也在等待此\
                   议题。对子任务的等待是 Gitoodo 写的，而不是某个人，所以不计入：此议题可以开始，\
                   #{part} 等待它。",
    circle: "未关闭的议题 {issues} 互相循环等待；其中任何一个都无法开始。",
    edges: "依赖边：",
    edge: "#{from} 等待 #{to}（{origins}）",
    edge_sep: "；",
    origin_body: "描述中的行",
    origin_comment: "评论",
    origin_forge: "代码平台",
    origin_part: "子任务",
    after: "Gitoodo 会自行移除所选的依赖边；无需任何人手动修改。",
    after_step: "第 {step} 步：其余的依赖边。Gitoodo 会自行移除所选的依赖边。",
    question: "应移除哪个依赖？",
    option: "#{from} 不再等待 #{to}",
    does_body: "Gitoodo 从 #{from} 的描述中删除该行",
    does_comment: "Gitoodo 忽略 #{from} 上评论中的该行",
    does_forge: "Gitoodo 在代码平台上移除该依赖",
    does_part: "之后对子任务的等待不再计入",
    does_sep: "；",
    more: "另一条依赖边",
    more_does: "Gitoodo 用其余的依赖边再次询问",
    done: "**依赖已移除。** 根据 @{login} 的回答，#{from} 不再等待 #{to}。",
    skipped: "从现在起，Gitoodo 忽略此议题某条评论中对 #{to} 的依赖（@{login} 对 #{anchor} 上循环\
              问题的回答）。如需恢复，请重新写下该行。",
};

#[cfg(test)]
mod tests {
    use super::*;

    /// Every language names the same variables as English, so no text loses an issue reference.
    #[test]
    fn every_language_keeps_the_variables() {
        let vars = |t: &Texts| {
            [
                t.part_ignored,
                t.circle,
                t.edge,
                t.after_step,
                t.option,
                t.does_body,
                t.does_comment,
                t.done,
                t.skipped,
            ]
            .map(|text| {
                let mut names: Vec<&str> = text
                    .split('{')
                    .skip(1)
                    .filter_map(|rest| rest.split_once('}').map(|(name, _)| name))
                    .collect();
                names.sort_unstable();
                names.dedup();
                names
            })
        };
        let english = vars(&EN);
        for locale in Locale::ALL {
            assert_eq!(vars(texts(locale)), english, "{locale:?}");
        }
    }
}
