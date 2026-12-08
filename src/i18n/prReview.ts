import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Gitoodo's own review of every worker pull request before the merge (#2134,
 * docs/orchestrator/pr-review.md): the section "Review" of a repository's settings.
 */
export const prReview = defineMessages({
  de: {
    modeLabel: "Prüfung vor dem Merge",
    modeOff: "Aus",
    modeReport: "Meldet nur",
    modeRequire: "Muss bestehen",
    modeHintOff:
      "Gitoodo prüft die Pull Requests dieses Repositorys nicht selbst; grüne Checks reichen fürs Mergen.",
    modeHintReport:
      "Standard. Eine eigene Prüf-Sitzung liest jeden Worker-PR mit dem umgebenden Code und meldet nur Befunde, die einer Gegenprüfung standhalten. Wichtige gehen an den Worker zurück, Hinweise stehen nur im Pull Request. Kann die Prüfung nicht laufen, wartet der Merge nicht auf sie.",
    modeHintRequire:
      "Wie „Meldet nur“, aber der Autopilot merged erst, wenn die Prüfung genau diesen Stand ohne wichtigen Befund bestanden hat. Kann sie nicht laufen oder bleibt ein wichtiger Befund, fragt Gitoodo dich.",
    levelLabel: "Prüfstufe",
    levelQuick: "Schnell",
    levelStandard: "Standard",
    levelThorough: "Gründlich",
    levelHintQuick:
      "Ein Durchgang über alle Blickwinkel und eine gemeinsame Gegenprüfung: 2 Aufrufe, meist wenige Minuten. Findet das Offensichtliche, verbraucht am wenigsten.",
    levelHintStandard:
      "Empfohlen. Passt die Prüfdurchgänge an Größe und Risiko des Diffs an (1 bei Doku oder kleinen Änderungen, 2 gebündelt bei mittleren, 5 bei großen oder sicherheitskritischen) und prüft Befunde gebündelt gegen: 1 bis 8 Aufrufe.",
    levelHintThorough:
      "Fünf getrennte Suchläufe. Jeder Befund wird zweimal unabhängig gegengeprüft und bleibt nur, wenn beide ihn bestätigen: 5 bis 45 Aufrufe, bis etwa 30 Minuten. Für Repositorys, in denen ein Fehlalarm teurer ist als die Nutzung.",
    usageNote:
      "Die Prüfung läuft auf deinen eigenen Agenten-Logins und zählt in deine Nutzungsgrenzen. Über der Schwelle für neue Worker wartet sie. Nach einem Push prüft sie nur neu, wenn sich der Diff inhaltlich geändert hat.",
    agentLabel: "Agent der Prüfung",
    agentFollows: "Wie der Worker",
    agentHint:
      "Ein anderer Agent als der des Workers ist ausdrücklich möglich; ein zweiter Blick findet oft anderes.",
    modelLabel: "Modell der Prüfung",
    modelFollows: "Worker-Modell von {agent}",
    instructions:
      "Prüfanweisungen kommen aus REVIEW.md, AGENTS.md und CLAUDE.md des Basis-Branches, nie aus dem Pull Request selbst.",
    failed: "Die Prüf-Einstellungen ließen sich nicht speichern.",
    usageHeading: "Verbrauch der letzten 30 Tage",
    usageNone: "In den letzten 30 Tagen lief in diesem Repository keine Prüfung.",
    usageTotals:
      "Prüfungen: {reviews} · {tokens} Tokens ({input} Eingabe, {output} Ausgabe) · {cost}",
    usageFailed: "Davon ohne Ergebnis: {count}. Ihre Aufrufe zählen mit.",
    cost: "Kosten {cost}",
    costUnknown: "Kosten unbekannt",
    costPartial:
      "Kosten unvollständig: {cost} gemeldet, {count} Prüfung(en) ohne Kostenangabe des Agenten",
    costNote: "Kosten stehen nur da, wo der Agent sie selbst meldet; Gitoodo schätzt keine.",
    recentHeading: "Letzte Prüfungen",
    recentRow: "PR #{pull} · {when} · {duration} · {tokens} Tokens · {cost}",
    recentForced: "auf Wunsch",
    recentFailed: "ohne Ergebnis",
    openHeading: "Offene Pull Requests",
    openHint:
      "Ohne Push erneut prüfen, etwa nach geänderten Prüfanweisungen: einmal je Stand, solange Gitoodo auf den Merge wartet. Auf dem Pull Request geht das mit dem Kommentar {command}.",
    openRow: "PR #{pull} · Stand {head}",
    openLast: "Letzte Prüfung: {duration} · {tokens} Tokens · {cost}",
    rerun: "Erneut prüfen",
    rerunWanted: "Angefordert: startet beim nächsten Blick des Dispatchers.",
    rerunUsed:
      "Dieser Stand wurde schon auf Wunsch erneut geprüft. Nach dem nächsten Push geht es wieder.",
    rerunFailed: "Die erneute Prüfung ließ sich nicht anfordern.",
    usageFailedLoad: "Der Verbrauch der Prüfung ließ sich nicht lesen.",
    synReview: "Code-Review KI-Prüfung Befunde Kosten Tokens Verbrauch erneut prüfen",
  },
  en: {
    modeLabel: "Review before merging",
    modeOff: "Off",
    modeReport: "Report only",
    modeRequire: "Must pass",
    modeHintOff:
      "Gitoodo does not review this repository's pull requests itself; green checks are enough to merge.",
    modeHintReport:
      "Default. A review session of its own reads every worker pull request with the code around it and reports only findings that hold up against a counter-check. Important ones go back to the worker, notes only show in the pull request. If the review cannot run, the merge does not wait for it.",
    modeHintRequire:
      "Like “Report only”, but the autopilot merges only once the review passed exactly this state without an important finding. If it cannot run, or an important finding stays, Gitoodo asks you.",
    levelLabel: "Review level",
    levelQuick: "Quick",
    levelStandard: "Standard",
    levelThorough: "Thorough",
    levelHintQuick:
      "One pass over all angles and one shared counter-check: 2 calls, usually a few minutes. Finds the obvious, uses the least.",
    levelHintStandard:
      "Recommended. Adapts passes to diff size and risk (1 for docs or small changes, 2 grouped for medium, 5 for large or security-sensitive changes) with batched counter-checks: 1 to 8 calls.",
    levelHintThorough:
      "Five separate finder passes. Every finding is counter-checked twice independently and stays only if both confirm it: 5 to 45 calls, up to about 30 minutes. For repositories where a false alarm costs more than the usage.",
    usageNote:
      "The review runs on your own agent logins and counts against your usage limits. Above the threshold for new workers it waits. After a push it reviews again only if the diff changed in content.",
    agentLabel: "Review agent",
    agentFollows: "Same as the worker",
    agentHint:
      "Another agent than the worker's is explicitly possible; a second pair of eyes often finds other things.",
    modelLabel: "Review model",
    modelFollows: "Worker model of {agent}",
    instructions:
      "Review instructions come from REVIEW.md, AGENTS.md and CLAUDE.md of the base branch, never from the pull request itself.",
    failed: "The review settings could not be saved.",
    usageHeading: "Usage in the last 30 days",
    usageNone: "No review ran in this repository in the last 30 days.",
    usageTotals: "Reviews: {reviews} · {tokens} tokens ({input} input, {output} output) · {cost}",
    usageFailed: "Of these without a result: {count}. Their calls count too.",
    cost: "cost {cost}",
    costUnknown: "cost unknown",
    costPartial:
      "cost incomplete: {cost} reported, {count} review(s) without a cost from the agent",
    costNote: "Costs show only where the agent reports them itself; Gitoodo estimates none.",
    recentHeading: "Recent reviews",
    recentRow: "PR #{pull} · {when} · {duration} · {tokens} tokens · {cost}",
    recentForced: "on request",
    recentFailed: "no result",
    openHeading: "Open pull requests",
    openHint:
      "Review again without a push, say after the review instructions changed: once per state, while Gitoodo waits for the merge. On the pull request the comment {command} does the same.",
    openRow: "PR #{pull} · state {head}",
    openLast: "Last review: {duration} · {tokens} tokens · {cost}",
    rerun: "Review again",
    rerunWanted: "Requested: starts at the dispatcher's next look.",
    rerunUsed:
      "This state was already reviewed again on request. After the next push it works again.",
    rerunFailed: "The new review could not be requested.",
    usageFailedLoad: "The review's usage could not be read.",
    synReview: "code review AI review findings cost tokens usage review again",
  },
});

type Texts = Translation["prReview"];

export const prReviewEs: Texts = {
  modeLabel: "Revisión antes de fusionar",
  modeOff: "Desactivada",
  modeReport: "Solo informa",
  modeRequire: "Debe aprobarse",
  modeHintOff:
    "Gitoodo no revisa por sí mismo los pull requests de este repositorio; con los checks en verde basta para fusionar.",
  modeHintReport:
    "Predeterminado. Una sesión de revisión propia lee cada pull request de un worker con el código de alrededor e informa solo de hallazgos que resisten una contraprueba. Los importantes vuelven al worker, las notas solo aparecen en el pull request. Si la revisión no puede ejecutarse, la fusión no la espera.",
  modeHintRequire:
    "Como «Solo informa», pero el piloto automático solo fusiona cuando la revisión aprobó exactamente este estado sin hallazgos importantes. Si no puede ejecutarse o queda un hallazgo importante, Gitoodo te pregunta.",
  levelLabel: "Nivel de revisión",
  levelQuick: "Rápida",
  levelStandard: "Estándar",
  levelThorough: "Exhaustiva",
  levelHintQuick:
    "Una pasada por todos los ángulos y una contraprueba conjunta: 2 llamadas, normalmente pocos minutos. Encuentra lo evidente y gasta lo mínimo.",
  levelHintStandard:
    "Recomendado. Adapta las pasadas al tamaño y riesgo del diff (1 para documentación o cambios pequeños, 2 combinadas para medianos, 5 para grandes o sensibles a seguridad) con contrapruebas agrupadas: de 1 a 8 llamadas.",
  levelHintThorough:
    "Cinco pasadas de búsqueda independientes. Cada hallazgo se contrasta dos veces de forma independiente y solo queda si ambas lo confirman: de 5 a 45 llamadas, hasta unos 30 minutos. Para repositorios donde una falsa alarma cuesta más que el uso.",
  usageNote:
    "La revisión usa tus propios inicios de sesión de agente y cuenta para tus límites de uso. Por encima del umbral para nuevos workers, espera. Tras un push solo vuelve a revisar si el diff cambió en contenido.",
  agentLabel: "Agente de la revisión",
  agentFollows: "Igual que el worker",
  agentHint:
    "Se puede elegir otro agente distinto del del worker; una segunda mirada suele encontrar otras cosas.",
  modelLabel: "Modelo de la revisión",
  modelFollows: "Modelo de worker de {agent}",
  instructions:
    "Las instrucciones de revisión vienen de REVIEW.md, AGENTS.md y CLAUDE.md de la rama base, nunca del propio pull request.",
  failed: "No se pudieron guardar los ajustes de revisión.",
  usageHeading: "Uso de los últimos 30 días",
  usageNone: "En los últimos 30 días no se ejecutó ninguna revisión en este repositorio.",
  usageTotals:
    "Revisiones: {reviews} · {tokens} tokens ({input} de entrada, {output} de salida) · {cost}",
  usageFailed: "De ellas sin resultado: {count}. Sus llamadas también cuentan.",
  cost: "coste {cost}",
  costUnknown: "coste desconocido",
  costPartial: "coste incompleto: {cost} informado, {count} revisión(es) sin coste del agente",
  costNote:
    "Los costes solo aparecen donde el propio agente los informa; Gitoodo no estima ninguno.",
  recentHeading: "Revisiones recientes",
  recentRow: "PR #{pull} · {when} · {duration} · {tokens} tokens · {cost}",
  recentForced: "a petición",
  recentFailed: "sin resultado",
  openHeading: "Pull requests abiertos",
  openHint:
    "Revisar de nuevo sin push, por ejemplo tras cambiar las instrucciones de revisión: una vez por estado, mientras Gitoodo espera la fusión. En el pull request lo hace el comentario {command}.",
  openRow: "PR #{pull} · estado {head}",
  openLast: "Última revisión: {duration} · {tokens} tokens · {cost}",
  rerun: "Revisar de nuevo",
  rerunWanted: "Solicitado: empieza en la próxima ronda del dispatcher.",
  rerunUsed:
    "Este estado ya se revisó de nuevo a petición. Tras el próximo push vuelve a ser posible.",
  rerunFailed: "No se pudo solicitar la nueva revisión.",
  usageFailedLoad: "No se pudo leer el uso de la revisión.",
  synReview: "revisión de código revisión con IA hallazgos",
};

export const prReviewAr: Texts = {
  modeLabel: "المراجعة قبل الدمج",
  modeOff: "متوقفة",
  modeReport: "تُبلغ فقط",
  modeRequire: "يجب أن تنجح",
  modeHintOff: "لا يراجع Gitoodo طلبات السحب في هذا المستودع بنفسه؛ تكفي الفحوص الخضراء للدمج.",
  modeHintReport:
    "الإعداد الافتراضي. تقرأ جلسة مراجعة مستقلة كل طلب سحب من عامل مع الشيفرة المحيطة به، ولا تبلغ إلا عن النتائج التي تصمد أمام التحقق المضاد. تعود النتائج المهمة إلى العامل، وتظهر الملاحظات في طلب السحب فقط. إذا تعذّر تشغيل المراجعة فلا ينتظرها الدمج.",
  modeHintRequire:
    "مثل «تُبلغ فقط»، لكن الطيار الآلي لا يدمج إلا بعد أن تنجح المراجعة على هذه الحالة بالضبط دون نتيجة مهمة. إذا تعذّر تشغيلها أو بقيت نتيجة مهمة، يسألك Gitoodo.",
  levelLabel: "مستوى المراجعة",
  levelQuick: "سريعة",
  levelStandard: "قياسية",
  levelThorough: "شاملة",
  levelHintQuick:
    "مرور واحد على كل الزوايا وتحقق مضاد مشترك: استدعاءان، وغالبًا بضع دقائق. تجد الواضح وتستهلك الأقل.",
  levelHintStandard:
    "موصى بها. تكيّف الجولات حسب حجم الفرق ومخاطره (1 للتوثيق أو التغييرات الصغيرة، 2 مجمّعتين للمتوسطة، 5 للكبيرة أو الحساسة أمنيًا) مع تحقق مضاد مجمّع: من 1 إلى 8 استدعاءات.",
  levelHintThorough:
    "خمس جولات بحث منفصلة. كل نتيجة تُتحقق مرتين بشكل مستقل ولا تبقى إلا إذا أكدها التحققان: من 5 إلى 45 استدعاءً، حتى نحو 30 دقيقة. للمستودعات التي يكلّف فيها الإنذار الكاذب أكثر من الاستخدام.",
  usageNote:
    "تعمل المراجعة على تسجيلات دخول وكلائك أنت وتُحتسب ضمن حدود استخدامك. فوق حد العمال الجدد تنتظر. بعد الدفع لا تراجع من جديد إلا إذا تغيّر محتوى الفرق.",
  agentLabel: "وكيل المراجعة",
  agentFollows: "مثل العامل",
  agentHint: "يمكن صراحةً اختيار وكيل غير وكيل العامل؛ فالنظرة الثانية تجد غالبًا أشياء أخرى.",
  modelLabel: "نموذج المراجعة",
  modelFollows: "نموذج العامل لدى {agent}",
  instructions:
    "تأتي تعليمات المراجعة من REVIEW.md وAGENTS.md وCLAUDE.md في الفرع الأساسي، وليس من طلب السحب نفسه أبدًا.",
  failed: "تعذّر حفظ إعدادات المراجعة.",
  usageHeading: "الاستخدام في آخر 30 يومًا",
  usageNone: "لم تُشغَّل أي مراجعة في هذا المستودع خلال آخر 30 يومًا.",
  usageTotals: "المراجعات: {reviews} · {tokens} رمز ({input} إدخال، {output} إخراج) · {cost}",
  usageFailed: "منها دون نتيجة: {count}. تُحتسب استدعاءاتها أيضًا.",
  cost: "التكلفة {cost}",
  costUnknown: "التكلفة غير معروفة",
  costPartial: "التكلفة غير مكتملة: {cost} مُبلغ عنها، و{count} مراجعة دون تكلفة من الوكيل",
  costNote: "لا تظهر التكاليف إلا حيث يبلغ عنها الوكيل بنفسه؛ لا يقدّر Gitoodo أي تكلفة.",
  recentHeading: "المراجعات الأخيرة",
  recentRow: "طلب السحب #{pull} · {when} · {duration} · {tokens} رمز · {cost}",
  recentForced: "بناءً على طلب",
  recentFailed: "دون نتيجة",
  openHeading: "طلبات السحب المفتوحة",
  openHint:
    "أعد المراجعة دون دفع، مثلًا بعد تغيير تعليمات المراجعة: مرة لكل حالة، ما دام Gitoodo ينتظر الدمج. في طلب السحب يفعل التعليق {command} الشيء نفسه.",
  openRow: "طلب السحب #{pull} · الحالة {head}",
  openLast: "آخر مراجعة: {duration} · {tokens} رمز · {cost}",
  rerun: "أعد المراجعة",
  rerunWanted: "تم الطلب: تبدأ في الجولة التالية للموزّع.",
  rerunUsed: "أُعيدت مراجعة هذه الحالة بالفعل بناءً على طلب. يصبح ذلك ممكنًا بعد الدفع التالي.",
  rerunFailed: "تعذّر طلب المراجعة الجديدة.",
  usageFailedLoad: "تعذّرت قراءة استخدام المراجعة.",
  synReview: "مراجعة الشيفرة مراجعة بالذكاء الاصطناعي نتائج",
};

export const prReviewHi: Texts = {
  modeLabel: "मर्ज से पहले समीक्षा",
  modeOff: "बंद",
  modeReport: "केवल बताती है",
  modeRequire: "पास होना ज़रूरी",
  modeHintOff:
    "Gitoodo इस रिपॉज़िटरी के पुल रिक्वेस्ट की खुद समीक्षा नहीं करता; मर्ज के लिए हरे चेक काफ़ी हैं।",
  modeHintReport:
    "डिफ़ॉल्ट। एक अलग समीक्षा सत्र हर वर्कर पुल रिक्वेस्ट को आसपास के कोड के साथ पढ़ता है और केवल वे निष्कर्ष बताता है जो प्रति-जाँच में टिकते हैं। महत्वपूर्ण निष्कर्ष वर्कर को वापस जाते हैं, सूचनाएँ केवल पुल रिक्वेस्ट में दिखती हैं। समीक्षा न चल पाए तो मर्ज उसका इंतज़ार नहीं करता।",
  modeHintRequire:
    "“केवल बताती है” जैसा, लेकिन ऑटोपायलट तभी मर्ज करता है जब समीक्षा ठीक इसी स्थिति को बिना महत्वपूर्ण निष्कर्ष के पास कर दे। वह न चल पाए या कोई महत्वपूर्ण निष्कर्ष बचा रहे, तो Gitoodo आपसे पूछता है।",
  levelLabel: "समीक्षा स्तर",
  levelQuick: "तेज़",
  levelStandard: "मानक",
  levelThorough: "गहन",
  levelHintQuick:
    "सभी नज़रियों पर एक दौर और एक साझा प्रति-जाँच: 2 कॉल, आमतौर पर कुछ मिनट। साफ़ दिखने वाली बातें पकड़ता है, सबसे कम उपयोग।",
  levelHintStandard:
    "अनुशंसित। डिफ़ के आकार और जोखिम के अनुसार दौर तय करती है (दस्तावेज़ या छोटे बदलावों के लिए 1, मध्यम के लिए 2 संयुक्त, बड़े या सुरक्षा-संवेदनशील बदलावों के लिए 5) और निष्कर्षों की समूहबद्ध प्रति-जाँच करती है: 1 से 8 कॉल।",
  levelHintThorough:
    "खोज के पाँच अलग दौर चलते हैं। हर निष्कर्ष की दो स्वतंत्र प्रति-जाँच होती है और वह तभी रहता है जब दोनों पुष्टि करें: 5 से 45 कॉल, लगभग 30 मिनट तक। उन रिपॉज़िटरी के लिए जहाँ झूठा अलार्म उपयोग से महँगा है।",
  usageNote:
    "समीक्षा आपके अपने एजेंट लॉगिन पर चलती है और आपकी उपयोग सीमाओं में गिनी जाती है। नए वर्कर की सीमा से ऊपर यह इंतज़ार करती है। पुश के बाद यह तभी दोबारा जाँचती है जब डिफ़ की सामग्री बदली हो।",
  agentLabel: "समीक्षा एजेंट",
  agentFollows: "वर्कर जैसा",
  agentHint: "वर्कर से अलग एजेंट चुनना साफ़ तौर पर संभव है; दूसरी नज़र अक्सर कुछ और ढूँढती है।",
  modelLabel: "समीक्षा मॉडल",
  modelFollows: "{agent} का वर्कर मॉडल",
  instructions:
    "समीक्षा निर्देश बेस ब्रांच की REVIEW.md, AGENTS.md और CLAUDE.md से आते हैं, कभी पुल रिक्वेस्ट से नहीं।",
  failed: "समीक्षा सेटिंग सहेजी नहीं जा सकीं।",
  usageHeading: "पिछले 30 दिनों का उपयोग",
  usageNone: "पिछले 30 दिनों में इस रिपॉज़िटरी में कोई समीक्षा नहीं चली।",
  usageTotals: "समीक्षाएँ: {reviews} · {tokens} टोकन ({input} इनपुट, {output} आउटपुट) · {cost}",
  usageFailed: "इनमें से बिना परिणाम: {count}। उनकी कॉल भी गिनी जाती हैं।",
  cost: "लागत {cost}",
  costUnknown: "लागत अज्ञात",
  costPartial: "लागत अधूरी: {cost} बताई गई, {count} समीक्षा(एँ) एजेंट की लागत के बिना",
  costNote: "लागत वहीं दिखती है जहाँ एजेंट खुद बताता है; Gitoodo कोई अनुमान नहीं लगाता।",
  recentHeading: "हाल की समीक्षाएँ",
  recentRow: "PR #{pull} · {when} · {duration} · {tokens} टोकन · {cost}",
  recentForced: "अनुरोध पर",
  recentFailed: "बिना परिणाम",
  openHeading: "खुले पुल रिक्वेस्ट",
  openHint:
    "बिना पुश के फिर से जाँचें, जैसे समीक्षा निर्देश बदलने के बाद: हर स्थिति पर एक बार, जब तक Gitoodo मर्ज का इंतज़ार करता है। पुल रिक्वेस्ट पर टिप्पणी {command} यही करती है।",
  openRow: "PR #{pull} · स्थिति {head}",
  openLast: "पिछली समीक्षा: {duration} · {tokens} टोकन · {cost}",
  rerun: "फिर से जाँचें",
  rerunWanted: "अनुरोध किया गया: डिस्पैचर की अगली जाँच में शुरू होगी।",
  rerunUsed: "इस स्थिति की अनुरोध पर दोबारा समीक्षा हो चुकी है। अगले पुश के बाद यह फिर संभव है।",
  rerunFailed: "नई समीक्षा का अनुरोध नहीं हो सका।",
  usageFailedLoad: "समीक्षा का उपयोग पढ़ा नहीं जा सका।",
  synReview: "कोड समीक्षा AI समीक्षा निष्कर्ष",
};

export const prReviewZhHans: Texts = {
  modeLabel: "合并前审查",
  modeOff: "关闭",
  modeReport: "仅报告",
  modeRequire: "必须通过",
  modeHintOff: "Gitoodo 不自行审查此 Repo 的拉取请求；检查全部通过即可合并。",
  modeHintReport:
    "默认。一个独立的审查会话结合周围代码阅读每个 Worker 拉取请求，只报告经得起反证的发现。重要发现退回给 Worker，提示只出现在拉取请求中。审查无法运行时，合并不会等待它。",
  modeHintRequire:
    "与“仅报告”相同，但只有当审查在正是这个状态上通过且没有重要发现时，自动驾驶才会合并。审查无法运行或仍有重要发现时，Gitoodo 会询问你。",
  levelLabel: "审查级别",
  levelQuick: "快速",
  levelStandard: "标准",
  levelThorough: "深入",
  levelHintQuick: "一遍覆盖所有角度，一次共同反证：2 次调用，通常几分钟。找出明显问题，用量最少。",
  levelHintStandard:
    "推荐。按差异大小和风险调整遍数（文档或小改动 1 遍，中等改动 2 遍合并，大改动或安全敏感改动 5 遍），并分批反证：1 到 8 次调用。",
  levelHintThorough:
    "独立运行五轮查找。每条发现由两次独立反证核实，只有两次都确认才保留：5 到 45 次调用，最长约 30 分钟。适合误报代价高于用量的 Repo。",
  usageNote:
    "审查使用你自己的代理登录，计入你的使用上限。超过新 Worker 的阈值时会等待。推送后，只有差异内容变化时才会重新审查。",
  agentLabel: "审查代理",
  agentFollows: "与 Worker 相同",
  agentHint: "可以明确选择与 Worker 不同的代理；换一双眼睛往往能发现别的问题。",
  modelLabel: "审查模型",
  modelFollows: "{agent} 的 Worker 模型",
  instructions: "审查说明来自基础分支的 REVIEW.md、AGENTS.md 和 CLAUDE.md，绝不来自拉取请求本身。",
  failed: "无法保存审查设置。",
  usageHeading: "最近 30 天的用量",
  usageNone: "最近 30 天此 Repo 中没有运行过审查。",
  usageTotals: "审查：{reviews} · {tokens} 个 token（输入 {input}，输出 {output}）· {cost}",
  usageFailed: "其中没有结果：{count}。它们的调用也计入。",
  cost: "费用 {cost}",
  costUnknown: "费用未知",
  costPartial: "费用不完整：已报告 {cost}，{count} 次审查没有代理报告的费用",
  costNote: "只有代理自己报告费用时才显示费用；Gitoodo 不做估算。",
  recentHeading: "最近的审查",
  recentRow: "PR #{pull} · {when} · {duration} · {tokens} 个 token · {cost}",
  recentForced: "应要求",
  recentFailed: "没有结果",
  openHeading: "未合并的拉取请求",
  openHint:
    "无需推送即可重新审查，例如在审查说明变更之后：每个状态一次，只要 Gitoodo 仍在等待合并。在拉取请求上评论 {command} 效果相同。",
  openRow: "PR #{pull} · 状态 {head}",
  openLast: "上次审查：{duration} · {tokens} 个 token · {cost}",
  rerun: "重新审查",
  rerunWanted: "已请求：在调度器下一次查看时开始。",
  rerunUsed: "此状态已应要求重新审查过。下一次推送后可再次使用。",
  rerunFailed: "无法请求新的审查。",
  usageFailedLoad: "无法读取审查的用量。",
  synReview: "代码审查 AI 审查 发现",
};
