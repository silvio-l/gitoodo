//! The other human-read notes of the dispatcher and the classifier in the six forge languages
//! (#1890): an older pull request closed as superseded (#1702), a branch that conflicts with its
//! base, a merge the forge took while the issue waits for its dependencies, the note of an issue
//! that waits for others, the notes of a split and of a follow-up on the parent issue, the
//! classifier's notes (dependencies closed, closed milestone) and the recovery of a stalled issue.
//! Apart so the English spell check can skip them (`_typos.toml`). Markers, label names (`stalled
//! -> ready`), issue references and the worker's own text stay as they are. `{name}` marks a
//! variable.

use crate::forge_language::Locale;

pub(super) struct Texts {
    /// On an older pull request closed for its finished issue; `{issue}`, `{merged}`.
    pub superseded: &'static str,
    /// On Gitoodo's pull request whose issues were closed without it (#2594); `{issue}`.
    pub orphaned: &'static str,
    /// On a pull request whose branch conflicts with its base; `{base}`, `{files}`.
    pub conflict: &'static str,
    /// After a merge while the forge keeps the issue open; `{waits}`, `{pull}`.
    pub merged_waiting: &'static str,
    /// `{waits}` of [`Self::merged_waiting`] when the forge does not name the dependencies.
    pub waits_on_forge: &'static str,
    /// Joins the last two issues of a list (`#1 and #2`), spaces included.
    pub and: &'static str,
    /// The head of the note of an issue that waits; `{list}`, `{why}`.
    pub waits: &'static str,
    /// Why, from `gitoodo worker blocked`; `{worker}`.
    pub why_worker: &'static str,
    /// Why, from the worker's last words; `{worker}`.
    pub why_worker_text: &'static str,
    /// Why, from a person's answer; `{login}`.
    pub why_answer: &'static str,
    pub why_diagnosis: &'static str,
    pub why_triage: &'static str,
    /// Ends the head when no reason follows.
    pub period: &'static str,
    /// Ends the head before the quoted reason.
    pub colon: &'static str,
    /// The last line of the note of an issue that waits.
    pub recorded: &'static str,
    /// The head of the note on a split issue; `{worker}`, `{count}`, `{reason}`.
    pub split: &'static str,
    /// After a part that needs others first; `{list}`.
    pub split_after: &'static str,
    /// The end of the note on a split issue.
    pub split_waits: &'static str,
    /// On the parent of a follow-up; `{issue}` (`#n`, or a link to an issue of another
    /// repository), `{worker}`, `{title}`, `{next}`.
    pub follow_up: &'static str,
    /// `{next}` when the repo asks before a worker picks it up.
    pub follow_up_approval: &'static str,
    /// `{next}` otherwise.
    pub follow_up_queue: &'static str,
    /// After a child issue that is still open, space included.
    pub open: &'static str,
    /// The classifier closes a merged issue whose dependencies are closed.
    pub merged_closed: &'static str,
    /// The classifier puts a blocked issue back; `{ready}` (label name).
    pub unblocked: &'static str,
    /// The classifier takes an issue out of a closed milestone; `{title}`.
    pub milestone_closed: &'static str,
    /// A stalled issue back in the queue after machine faults (#982).
    pub stall_machine: &'static str,
    /// A stalled issue back in the queue whose cause no longer holds.
    pub stall_resolved: &'static str,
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

/// `items` as one list in `locale`: `#1`, `#1 and #2`, `#1, #2 and #3`.
pub(super) fn list(locale: Locale, items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{}{}{last}", rest.join(", "), texts(locale).and),
    }
}

const EN: Texts = Texts {
    orphaned: "**Issue closed.** #{issue} was closed without this pull request. Gitoodo closes \
               it; its branch stays, so nothing of it is lost.",
    superseded: "**Superseded.** #{issue} is done: pull request #{merged} is merged. Gitoodo closes \
                 this older pull request for the same issue; its branch stays, so nothing of it is \
                 lost.",
    conflict: "Gitoodo could not bring this branch up to date with `{base}`: conflicts in {files}. \
               Resolve them and push.",
    merged_waiting: "**Merged, waits for {waits}.** Pull request #{pull} is merged, but the forge \
                     keeps this issue open while issues it depends on are open. Gitoodo closes it \
                     once they are; no worker starts on it in the meantime.",
    waits_on_forge: "its dependencies on the forge",
    and: " and ",
    waits: "**Waits for {list}.** {why}",
    why_worker: "The worker `{worker}` stopped without a pull request because this issue cannot go \
                 on before then",
    why_worker_text: "The worker `{worker}` stopped without a pull request and named this \
                      dependency in its last words",
    why_answer: "@{login}'s answer defers this issue until then",
    why_diagnosis: "Gitoodo's diagnosis found that this issue cannot go on before then",
    why_triage: "Gitoodo's triage found that this issue cannot start before then",
    period: ".",
    colon: ":",
    recorded: "The dependency is recorded in the description; a worker picks the issue up again \
               once it is closed.",
    split: "Worker {worker} split this issue into {count} parts before implementing it. Reason: \
            {reason}",
    split_after: " (after {list})",
    split_waits: "This issue waits until all parts are closed; then a worker checks it against \
                  what the parts delivered and closes it, or finishes what is missing.",
    follow_up: "Follow-up issue {issue} proposed by worker {worker}: `{title}`. {next}",
    follow_up_approval: "It waits for a maintainer's approval before a worker picks it up.",
    follow_up_queue: "It joins the queue like any other issue.",
    open: " (open)",
    merged_closed: "gitoodo: dependencies closed; the merged work closes this issue.",
    unblocked: "gitoodo: dependencies closed or no blocking reason; blocked -> {ready}.",
    milestone_closed: "Milestone {title} is closed; removed from it (backlog).",
    stall_machine: "gitoodo: this issue was marked stalled because the worker machine could not \
                    start a worker (no run reached the coding agent); stalled -> ready.",
    stall_resolved: "gitoodo: what stalled this issue no longer holds (the worker stopped at a \
                     start dialog that no longer stops it, or another lease held the issue and is \
                     released now); stalled -> ready.",
};

const DE: Texts = Texts {
    orphaned: "**Issue geschlossen.** #{issue} wurde ohne diesen Pull-Request geschlossen. \
               Gitoodo schließt ihn; sein Branch bleibt erhalten, es geht also nichts verloren.",
    superseded: "**Überholt.** #{issue} ist erledigt: Pull-Request #{merged} ist gemergt. Gitoodo \
                 schließt diesen älteren Pull-Request für dasselbe Issue; sein Branch bleibt \
                 erhalten, es geht also nichts verloren.",
    conflict: "Gitoodo konnte diesen Branch nicht auf den Stand von `{base}` bringen: Konflikte in \
               {files}. Bitte die Konflikte lösen und pushen.",
    merged_waiting: "**Gemergt, wartet auf {waits}.** Pull-Request #{pull} ist gemergt, aber die \
                     Forge hält dieses Issue offen, solange Issues offen sind, von denen es \
                     abhängt. Gitoodo schließt es, sobald sie geschlossen sind; bis dahin beginnt \
                     kein Worker daran.",
    waits_on_forge: "seine Abhängigkeiten auf der Forge",
    and: " und ",
    waits: "**Wartet auf {list}.** {why}",
    why_worker: "Der Worker `{worker}` hat ohne Pull-Request aufgehört, weil es mit diesem Issue \
                 vorher nicht weitergeht",
    why_worker_text: "Der Worker `{worker}` hat ohne Pull-Request aufgehört und diese Abhängigkeit \
                      in seinen letzten Worten genannt",
    why_answer: "Die Antwort von @{login} stellt dieses Issue bis dahin zurück",
    why_diagnosis: "Die Diagnose von Gitoodo hat ergeben, dass es mit diesem Issue vorher nicht \
                    weitergeht",
    why_triage: "Die Triage von Gitoodo hat ergeben, dass dieses Issue nicht vorher beginnen kann",
    period: ".",
    colon: ":",
    recorded: "Die Abhängigkeit steht in der Beschreibung; ein Worker nimmt das Issue wieder auf, \
               sobald sie geschlossen ist.",
    split: "Worker {worker} hat dieses Issue vor der Umsetzung in {count} Teile aufgeteilt. Grund: \
            {reason}",
    split_after: " (nach {list})",
    split_waits: "Dieses Issue wartet, bis alle Teile geschlossen sind; dann gleicht ein Worker es \
                  mit dem ab, was die Teile geliefert haben, und schließt es oder ergänzt, was \
                  fehlt.",
    follow_up: "Folge-Issue {issue}, vorgeschlagen von Worker {worker}: `{title}`. {next}",
    follow_up_approval: "Es wartet auf eine Freigabe aus dem Maintainer-Team, bevor ein Worker es \
                         übernimmt.",
    follow_up_queue: "Es reiht sich in die Warteschlange ein wie jedes andere Issue.",
    open: " (offen)",
    merged_closed: "gitoodo: Abhängigkeiten geschlossen; die gemergte Arbeit schließt dieses Issue.",
    unblocked: "gitoodo: Abhängigkeiten geschlossen oder kein Grund mehr zum Blockieren; blocked \
                -> {ready}.",
    milestone_closed: "Meilenstein {title} ist geschlossen; das Issue ist daraus entfernt \
                       (Backlog).",
    stall_machine: "gitoodo: Dieses Issue wurde als stalled markiert, weil der Worker-Rechner \
                    keinen Worker starten konnte (kein Lauf erreichte den Coding-Agenten); stalled \
                    -> ready.",
    stall_resolved: "gitoodo: Was dieses Issue aufgehalten hat, gilt nicht mehr (der Worker hing \
                     an einem Startdialog, der ihn nicht mehr aufhält, oder ein anderer Lauf \
                     belegte das Issue und hat es jetzt freigegeben); stalled -> ready.",
};

const ES: Texts = Texts {
    orphaned: "**Incidencia cerrada.** #{issue} se cerró sin esta pull request. Gitoodo la \
               cierra; su rama se conserva, así que no se pierde nada.",
    superseded: "**Reemplazada.** #{issue} está hecha: la pull request #{merged} está fusionada. \
                 Gitoodo cierra esta pull request más antigua para la misma incidencia; su rama se \
                 conserva, así que no se pierde nada.",
    conflict: "Gitoodo no pudo poner esta rama al día con `{base}`: conflictos en {files}. \
               Resuélvelos y haz push.",
    merged_waiting: "**Fusionada, espera a {waits}.** La pull request #{pull} está fusionada, pero \
                     la forja mantiene abierta esta incidencia mientras sigan abiertas las \
                     incidencias de las que depende. Gitoodo la cierra en cuanto se cierren; \
                     mientras tanto ningún worker empieza con ella.",
    waits_on_forge: "sus dependencias en la forja",
    and: " y ",
    waits: "**Espera a {list}.** {why}",
    why_worker: "El worker `{worker}` se detuvo sin pull request porque esta incidencia no puede \
                 avanzar antes",
    why_worker_text: "El worker `{worker}` se detuvo sin pull request y nombró esta dependencia en \
                      sus últimas palabras",
    why_answer: "La respuesta de @{login} aplaza esta incidencia hasta entonces",
    why_diagnosis: "El diagnóstico de Gitoodo determinó que esta incidencia no puede avanzar antes",
    why_triage: "La clasificación de Gitoodo determinó que esta incidencia no puede empezar antes",
    period: ".",
    colon: ":",
    recorded: "La dependencia consta en la descripción; un worker retoma la incidencia en cuanto \
               se cierre.",
    split: "El worker {worker} dividió esta incidencia en {count} partes antes de implementarla. \
            Motivo: {reason}",
    split_after: " (después de {list})",
    split_waits: "Esta incidencia espera hasta que todas las partes estén cerradas; después un \
                  worker la contrasta con lo que entregaron las partes y la cierra, o completa lo \
                  que falta.",
    follow_up: "Incidencia de seguimiento {issue} propuesta por el worker {worker}: `{title}`. \
                {next}",
    follow_up_approval: "Espera la aprobación de un mantenedor antes de que un worker la tome.",
    follow_up_queue: "Entra en la cola como cualquier otra incidencia.",
    open: " (abierta)",
    merged_closed: "gitoodo: dependencias cerradas; el trabajo fusionado cierra esta incidencia.",
    unblocked: "gitoodo: dependencias cerradas o sin motivo de bloqueo; blocked -> {ready}.",
    milestone_closed: "El hito {title} está cerrado; la incidencia se quitó de él (backlog).",
    stall_machine: "gitoodo: esta incidencia se marcó como stalled porque la máquina del worker no \
                    pudo iniciar un worker (ninguna ejecución llegó al agente de código); stalled \
                    -> ready.",
    stall_resolved: "gitoodo: lo que detuvo esta incidencia ya no se cumple (el worker se paró en \
                     un diálogo de inicio que ya no lo detiene, u otra ejecución ocupaba la \
                     incidencia y ya la liberó); stalled -> ready.",
};

const AR: Texts = Texts {
    orphaned: "**أُغلقت المسألة.** أُغلقت #{issue} دون طلب السحب هذا. يغلقه Gitoodo؛ يبقى فرعه، \
               فلا يضيع منه شيء.",
    superseded: "**مُستبدَل.** اكتملت #{issue}: دُمج طلب السحب #{merged}. يغلق Gitoodo طلب السحب \
                 الأقدم هذا للمسألة نفسها؛ يبقى فرعه، فلا يضيع منه شيء.",
    conflict: "تعذّر على Gitoodo تحديث هذا الفرع إلى حالة `{base}`: تعارضات في {files}. حلّها ثم \
               ادفع التغييرات.",
    merged_waiting: "**دُمج، وينتظر {waits}.** دُمج طلب السحب #{pull}، لكن المنصة تُبقي هذه \
                     المسألة مفتوحة ما دامت المسائل التي تعتمد عليها مفتوحة. يغلقها Gitoodo حين \
                     تُغلق تلك المسائل؛ ولا يبدأ أي عامل العمل عليها في الأثناء.",
    waits_on_forge: "اعتمادياتها على المنصة",
    and: " و",
    waits: "**تنتظر {list}.** {why}",
    why_worker: "توقف العامل `{worker}` دون طلب سحب لأن هذه المسألة لا يمكن أن تتقدم قبل ذلك",
    why_worker_text: "توقف العامل `{worker}` دون طلب سحب وذكر هذه الاعتمادية في كلماته الأخيرة",
    why_answer: "إجابة @{login} تؤجل هذه المسألة إلى ذلك الحين",
    why_diagnosis: "وجد تشخيص Gitoodo أن هذه المسألة لا يمكن أن تتقدم قبل ذلك",
    why_triage: "وجد فرز Gitoodo أن هذه المسألة لا يمكن أن تبدأ قبل ذلك",
    period: ".",
    colon: ":",
    recorded: "الاعتمادية مسجلة في الوصف؛ يعود عامل إلى المسألة حين تُغلق.",
    split: "قسّم العامل {worker} هذه المسألة إلى {count} أجزاء قبل تنفيذها. السبب: {reason}",
    split_after: " (بعد {list})",
    split_waits: "تنتظر هذه المسألة حتى تُغلق كل الأجزاء؛ ثم يراجعها عامل مقابل ما قدمته الأجزاء \
                  ويغلقها، أو يكمل ما ينقص.",
    follow_up: "مسألة متابعة {issue} اقترحها العامل {worker}: `{title}`. {next}",
    follow_up_approval: "تنتظر موافقة أحد المشرفين قبل أن يتولاها عامل.",
    follow_up_queue: "تنضم إلى قائمة الانتظار مثل أي مسألة أخرى.",
    open: " (مفتوحة)",
    merged_closed: "gitoodo: أُغلقت الاعتماديات؛ العمل المدموج يغلق هذه المسألة.",
    unblocked: "gitoodo: أُغلقت الاعتماديات أو لا سبب للحجب؛ blocked -> {ready}.",
    milestone_closed: "المعلم {title} مغلق؛ أُزيلت المسألة منه (backlog).",
    stall_machine: "gitoodo: وُسمت هذه المسألة بـ stalled لأن جهاز العامل لم يستطع تشغيل عامل (لم \
                    يصل أي تشغيل إلى وكيل البرمجة)؛ stalled -> ready.",
    stall_resolved: "gitoodo: ما أوقف هذه المسألة لم يعد قائمًا (توقف العامل عند نافذة بدء لم تعد \
                     توقفه، أو كان تشغيل آخر يحجز المسألة وقد حرّرها الآن)؛ stalled -> ready.",
};

const HI: Texts = Texts {
    orphaned: "**इश्यू बंद।** #{issue} इस पुल रिक्वेस्ट के बिना बंद हुआ। Gitoodo इसे बंद करता है; \
               इसकी ब्रांच बनी रहती है, इसलिए कुछ नहीं खोता।",
    superseded: "**पुराना पड़ गया।** #{issue} पूरा है: पुल रिक्वेस्ट #{merged} मर्ज हो चुका है। \
                 Gitoodo इसी इश्यू का यह पुराना पुल रिक्वेस्ट बंद करता है; इसकी ब्रांच बनी रहती है, \
                 इसलिए कुछ नहीं खोता।",
    conflict: "Gitoodo इस ब्रांच को `{base}` के स्तर पर नहीं ला सका: {files} में टकराव। उन्हें \
               सुलझाकर पुश करें।",
    merged_waiting: "**मर्ज हो गया, {waits} का इंतज़ार।** पुल रिक्वेस्ट #{pull} मर्ज हो चुका है, \
                     पर फ़ोर्ज इस इश्यू को तब तक खुला रखता है जब तक वे इश्यू खुले हैं जिन पर यह \
                     निर्भर है। उनके बंद होते ही Gitoodo इसे बंद करता है; तब तक कोई वर्कर इस पर \
                     काम शुरू नहीं करता।",
    waits_on_forge: "फ़ोर्ज पर इसकी निर्भरताओं",
    and: " और ",
    waits: "**{list} का इंतज़ार।** {why}",
    why_worker: "वर्कर `{worker}` बिना पुल रिक्वेस्ट के रुक गया, क्योंकि यह इश्यू उससे पहले आगे \
                 नहीं बढ़ सकता",
    why_worker_text: "वर्कर `{worker}` बिना पुल रिक्वेस्ट के रुक गया और अपने आख़िरी शब्दों में इस \
                      निर्भरता का नाम लिया",
    why_answer: "@{login} का जवाब इस इश्यू को तब तक टालता है",
    why_diagnosis: "Gitoodo के निदान ने पाया कि यह इश्यू उससे पहले आगे नहीं बढ़ सकता",
    why_triage: "Gitoodo की ट्राइएज ने पाया कि यह इश्यू उससे पहले शुरू नहीं हो सकता",
    period: "।",
    colon: ":",
    recorded: "निर्भरता विवरण में दर्ज है; उसके बंद होते ही कोई वर्कर इश्यू फिर उठाता है।",
    split: "वर्कर {worker} ने इस इश्यू को लागू करने से पहले {count} हिस्सों में बाँटा। कारण: \
            {reason}",
    split_after: " ({list} के बाद)",
    split_waits: "यह इश्यू तब तक रुकता है जब तक सभी हिस्से बंद न हों; फिर कोई वर्कर इसे हिस्सों \
                  के काम से मिलाकर जाँचता है और बंद करता है, या जो कमी है उसे पूरा करता है।",
    follow_up: "फ़ॉलो-अप इश्यू {issue}, वर्कर {worker} का सुझाव: `{title}`। {next}",
    follow_up_approval: "किसी वर्कर के उठाने से पहले यह किसी मेंटेनर की मंज़ूरी का इंतज़ार करता है।",
    follow_up_queue: "यह किसी भी दूसरे इश्यू की तरह कतार में जुड़ता है।",
    open: " (खुला)",
    merged_closed: "gitoodo: निर्भरताएँ बंद; मर्ज हुआ काम इस इश्यू को बंद करता है।",
    unblocked: "gitoodo: निर्भरताएँ बंद या रोकने का कोई कारण नहीं; blocked -> {ready}.",
    milestone_closed: "माइलस्टोन {title} बंद है; इश्यू उससे हटा दिया गया (backlog)।",
    stall_machine: "gitoodo: इस इश्यू को stalled चिह्नित किया गया था, क्योंकि वर्कर मशीन कोई वर्कर \
                    शुरू नहीं कर सकी (कोई रन कोडिंग एजेंट तक नहीं पहुँचा); stalled -> ready.",
    stall_resolved: "gitoodo: जिस कारण यह इश्यू रुका था, वह अब लागू नहीं है (वर्कर किसी स्टार्ट \
                     डायलॉग पर रुका था जो अब उसे नहीं रोकता, या कोई दूसरा रन इश्यू को थामे था \
                     और अब उसे छोड़ चुका है); stalled -> ready.",
};

const ZH: Texts = Texts {
    orphaned: "**议题已关闭。** #{issue} 已在没有此拉取请求的情况下关闭。Gitoodo 关闭它；它的\
               分支会保留，因此不会丢失任何内容。",
    superseded: "**已被取代。** #{issue} 已完成：拉取请求 #{merged} 已合并。Gitoodo 关闭同一议题的\
                 这个较早的拉取请求；它的分支会保留，因此不会丢失任何内容。",
    conflict: "Gitoodo 无法将此分支更新到 `{base}` 的最新状态：{files} 中有冲突。请解决冲突后推送。",
    merged_waiting: "**已合并，等待 {waits}。** 拉取请求 #{pull} 已合并，但只要它所依赖的议题仍未\
                     关闭，平台就会让此议题保持打开。Gitoodo 会在它们关闭后关闭此议题；在此期间\
                     不会有工作进程开始处理它。",
    waits_on_forge: "它在平台上的依赖",
    and: " 和 ",
    waits: "**等待 {list}。** {why}",
    why_worker: "工作进程 `{worker}` 未创建拉取请求就停止了，因为此议题在此之前无法继续",
    why_worker_text: "工作进程 `{worker}` 未创建拉取请求就停止了，并在最后的输出中提到了这个依赖",
    why_answer: "@{login} 的回答将此议题推迟到那时",
    why_diagnosis: "Gitoodo 的诊断发现此议题在此之前无法继续",
    why_triage: "Gitoodo 的分诊发现此议题在此之前无法开始",
    period: "。",
    colon: "：",
    recorded: "依赖已记录在描述中；它关闭后，会有工作进程重新处理此议题。",
    split: "工作进程 {worker} 在实现之前将此议题拆分为 {count} 个部分。原因：{reason}",
    split_after: "（在 {list} 之后）",
    split_waits: "此议题会等到所有部分都关闭；之后由一个工作进程根据各部分交付的内容核对它，然后\
                  关闭它，或补完缺少的部分。",
    follow_up: "工作进程 {worker} 提出了后续议题 {issue}：`{title}`。{next}",
    follow_up_approval: "它需等待维护者批准后才会由工作进程处理。",
    follow_up_queue: "它会像其他议题一样进入队列。",
    open: "（未关闭）",
    merged_closed: "gitoodo: 依赖已关闭；已合并的工作关闭此议题。",
    unblocked: "gitoodo: 依赖已关闭或没有阻塞原因；blocked -> {ready}.",
    milestone_closed: "里程碑 {title} 已关闭；此议题已从中移除（backlog）。",
    stall_machine: "gitoodo: 此议题曾被标记为 stalled，因为工作机器无法启动工作进程（没有任何运行到达\
                    编码代理）；stalled -> ready.",
    stall_resolved: "gitoodo: 导致此议题停滞的原因已不存在（工作进程曾停在一个现在不再阻止它的启动\
                     对话框上，或另一次运行曾占用此议题而现在已释放）；stalled -> ready.",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_keeps_its_variables() {
        for locale in Locale::ALL {
            let t = texts(locale);
            let has = |text: &str, vars: &[&str]| {
                for var in vars {
                    assert!(text.contains(&format!("{{{var}}}")), "{locale:?}: {text}");
                }
            };
            has(t.superseded, &["issue", "merged"]);
            has(t.orphaned, &["issue"]);
            has(t.conflict, &["base", "files"]);
            has(t.merged_waiting, &["waits", "pull"]);
            has(t.waits, &["list", "why"]);
            has(t.why_worker, &["worker"]);
            has(t.why_worker_text, &["worker"]);
            has(t.why_answer, &["login"]);
            has(t.split, &["worker", "count", "reason"]);
            has(t.split_after, &["list"]);
            has(t.follow_up, &["issue", "worker", "title", "next"]);
            has(t.unblocked, &["ready"]);
            has(t.milestone_closed, &["title"]);
            for fixed in [
                t.waits_on_forge,
                t.why_diagnosis,
                t.why_triage,
                t.recorded,
                t.split_waits,
                t.follow_up_approval,
                t.follow_up_queue,
                t.open,
                t.merged_closed,
                t.stall_machine,
                t.stall_resolved,
            ] {
                assert!(!fixed.contains('{'), "{locale:?}: {fixed}");
            }
            // The classifier's and the recovery's notes keep their machine parts.
            for status in [
                t.merged_closed,
                t.unblocked,
                t.stall_machine,
                t.stall_resolved,
            ] {
                assert!(status.starts_with("gitoodo: "), "{locale:?}: {status}");
            }
            assert!(t.stall_machine.ends_with("stalled -> ready."), "{locale:?}");
            assert!(
                t.stall_resolved.ends_with("stalled -> ready."),
                "{locale:?}"
            );
        }
    }

    /// #1890: the dispatcher's notes on a pull request (superseded, conflict) in en, de and ar;
    /// the base, the files and the marker stay as they are.
    #[test]
    fn the_pull_request_notes_follow_the_forge_language() {
        use super::super::dispatch::merge::{conflict_note, superseded_note};
        let files = ["src/a.rs".to_owned(), "README.md".to_owned()];
        let cases = [
            (
                Locale::En,
                "**Superseded.** #5 is done: pull request #6 is merged. Gitoodo closes this older \
                 pull request for the same issue; its branch stays, so nothing of it is lost.",
                "Gitoodo could not bring this branch up to date with `dev`: conflicts in \
                 src/a.rs, README.md. Resolve them and push.",
            ),
            (
                Locale::De,
                "**Überholt.** #5 ist erledigt: Pull-Request #6 ist gemergt. Gitoodo schließt \
                 diesen älteren Pull-Request für dasselbe Issue; sein Branch bleibt erhalten, es \
                 geht also nichts verloren.",
                "Gitoodo konnte diesen Branch nicht auf den Stand von `dev` bringen: Konflikte in \
                 src/a.rs, README.md. Bitte die Konflikte lösen und pushen.",
            ),
            (
                Locale::Ar,
                "**مُستبدَل.** اكتملت #5: دُمج طلب السحب #6. يغلق Gitoodo طلب السحب الأقدم هذا \
                 للمسألة نفسها؛ يبقى فرعه، فلا يضيع منه شيء.",
                "تعذّر على Gitoodo تحديث هذا الفرع إلى حالة `dev`: تعارضات في src/a.rs, README.md. \
                 حلّها ثم ادفع التغييرات.",
            ),
        ];
        let marked = |text: &str| format!("{text}\n\n{}", crate::authorship::AUTO_MARKER);
        for (locale, superseded, conflict) in cases {
            assert_eq!(
                superseded_note(locale, 5, 6),
                marked(superseded),
                "{locale:?}"
            );
            assert_eq!(
                conflict_note(locale, "dev", &files),
                marked(conflict),
                "{locale:?}"
            );
        }
        for locale in Locale::ALL {
            let note = conflict_note(locale, "dev", &files);
            assert!(
                note.contains("`dev`") && note.contains("src/a.rs, README.md"),
                "{locale:?}"
            );
            assert!(crate::authorship::is_automated(&note), "{locale:?}");
            let note = superseded_note(locale, 5, 6);
            assert!(note.contains("#5") && note.contains("#6"), "{locale:?}");
        }
    }

    /// #1890: an open child in the umbrella note is marked in the language on the forge; the
    /// brief stays English.
    #[test]
    fn an_open_child_is_marked_in_the_forge_language() {
        use super::super::umbrella::{Child, child_list};
        let children = [
            Child {
                reference: "#3".into(),
                title: "Export".into(),
                open: true,
            },
            Child {
                reference: "o/x#9".into(),
                title: String::new(),
                open: false,
            },
        ];
        assert_eq!(
            child_list(Locale::En, &children),
            "#3 `Export` (open), o/x#9"
        );
        assert_eq!(
            child_list(Locale::De, &children),
            "#3 `Export` (offen), o/x#9"
        );
        assert_eq!(
            child_list(Locale::Ar, &children),
            "#3 `Export` (مفتوحة), o/x#9"
        );
    }

    /// #1890: the classifier's and the recovery's notes in en, de and ar; `gitoodo:` and the
    /// label change stay.
    #[test]
    fn the_classifier_notes_follow_the_forge_language() {
        use super::super::recovery::Note;
        let unblocked = |locale| fill(texts(locale).unblocked, &[("ready", "ready")]);
        let milestone = |locale| fill(texts(locale).milestone_closed, &[("title", "v1.2")]);
        assert_eq!(
            unblocked(Locale::En),
            "gitoodo: dependencies closed or no blocking reason; blocked -> ready."
        );
        assert_eq!(
            unblocked(Locale::De),
            "gitoodo: Abhängigkeiten geschlossen oder kein Grund mehr zum Blockieren; blocked -> \
             ready."
        );
        assert_eq!(
            unblocked(Locale::Ar),
            "gitoodo: أُغلقت الاعتماديات أو لا سبب للحجب؛ blocked -> ready."
        );
        assert_eq!(
            milestone(Locale::En),
            "Milestone v1.2 is closed; removed from it (backlog)."
        );
        assert_eq!(
            milestone(Locale::De),
            "Meilenstein v1.2 ist geschlossen; das Issue ist daraus entfernt (Backlog)."
        );
        assert_eq!(
            milestone(Locale::Ar),
            "المعلم v1.2 مغلق؛ أُزيلت المسألة منه (backlog)."
        );
        assert_eq!(
            texts(Locale::De).merged_closed,
            "gitoodo: Abhängigkeiten geschlossen; die gemergte Arbeit schließt dieses Issue."
        );
        assert!(
            texts(Locale::Ar)
                .merged_closed
                .starts_with("gitoodo: أُغلقت الاعتماديات")
        );
        assert!(
            Note::Machine
                .text(Locale::En)
                .starts_with("gitoodo: this issue was marked stalled because the worker machine")
        );
        assert!(
            Note::Resolved
                .text(Locale::De)
                .starts_with("gitoodo: Was dieses Issue aufgehalten hat, gilt nicht mehr")
        );
        assert!(
            Note::Machine
                .text(Locale::Ar)
                .starts_with("gitoodo: وُسمت هذه المسألة بـ stalled")
        );
    }

    /// #1890: the note of an issue that waits and the note after a merge that waits are written
    /// in the language on the forge; the reason is quoted as it is, the marker stays.
    #[test]
    fn the_waiting_notes_follow_the_forge_language() {
        use super::super::blocked::{Source, merged_note, note_for, parse};
        use crate::model::Repo;
        let r = Repo {
            full_name: "owner/repo".into(),
            owner: "owner".into(),
            size_kb: None,
            forge_id: 1,
            html_url: String::new(),
        };
        let words = |list: &[&str]| list.iter().map(|w| (*w).to_owned()).collect::<Vec<_>>();
        let refs = parse(&words(&["#361", "other/x#3"]), &r, 366).unwrap();
        let de = note_for(
            Locale::De,
            &refs,
            &r,
            "Die Schlüssel kommen mit #361.",
            Source::Worker("w-1"),
        );
        assert!(
            de.starts_with(
                "**Wartet auf other/x#3 und #361.** Der Worker `w-1` hat ohne Pull-Request \
                 aufgehört, weil es mit diesem Issue vorher nicht weitergeht:\n\n> Die Schlüssel \
                 kommen mit #361.\n\nDie Abhängigkeit steht in der Beschreibung"
            ),
            "{de}"
        );
        assert!(de.contains("<!-- gitoodo:blocked -->"), "{de}");
        let answer = note_for(Locale::De, &refs, &r, "", Source::Answer("silvio"));
        assert!(
            answer.contains("Die Antwort von @silvio stellt dieses Issue bis dahin zurück.\n"),
            "{answer}"
        );
        let ar = note_for(Locale::Ar, &refs, &r, "", Source::Triage);
        assert!(
            ar.starts_with(
                "**تنتظر other/x#3 و#361.** وجد فرز Gitoodo أن هذه المسألة لا يمكن أن تبدأ قبل ذلك.\n"
            ),
            "{ar}"
        );
        assert!(ar.contains("<!-- gitoodo:blocked -->"), "{ar}");

        let one = parse(&words(&["#361"]), &r, 366).unwrap();
        assert_eq!(
            merged_note(Locale::En, &one, &r, 12),
            crate::authorship::mark(
                "**Merged, waits for #361.** Pull request #12 is merged, but the forge keeps this \
                 issue open while issues it depends on are open. Gitoodo closes it once they are; \
                 no worker starts on it in the meantime."
            )
        );
        let de = merged_note(Locale::De, &std::collections::BTreeSet::new(), &r, 12);
        assert!(
            de.starts_with(
                "**Gemergt, wartet auf seine Abhängigkeiten auf der Forge.** Pull-Request #12 ist \
                 gemergt, aber die Forge hält dieses Issue offen"
            ),
            "{de}"
        );
        let ar = merged_note(Locale::Ar, &one, &r, 12);
        assert!(
            ar.starts_with("**دُمج، وينتظر #361.** دُمج طلب السحب #12"),
            "{ar}"
        );
        for locale in Locale::ALL {
            let note = note_for(locale, &refs, &r, "", Source::Worker("w-1"));
            assert!(note.contains("#361") && !note.contains('{'), "{locale:?}");
            assert!(crate::authorship::is_automated(&note), "{locale:?}");
            let merged = merged_note(locale, &one, &r, 12);
            assert!(
                merged.contains("#12") && !merged.contains('{'),
                "{locale:?}"
            );
        }
    }

    #[test]
    fn lists_join_in_the_language() {
        let items = |n: &[&str]| n.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(list(Locale::En, &items(&["#1"])), "#1");
        assert_eq!(
            list(Locale::En, &items(&["#1", "#2", "#3"])),
            "#1, #2 and #3"
        );
        assert_eq!(list(Locale::De, &items(&["#1", "#2"])), "#1 und #2");
        assert_eq!(list(Locale::Ar, &items(&["#1", "#2"])), "#1 و#2");
        assert_eq!(list(Locale::De, &[]), "");
    }
}
