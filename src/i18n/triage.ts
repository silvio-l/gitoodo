import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Triage (docs/orchestrator/triage.md): its models and daily limit on the AI page, the smaller
 * worker model for small tasks, the switches of a repository and its system row (#1471).
 */
export const triage = defineMessages({
  de: {
    title: "Triage neuer Issues",
    hint: "Ein kurzer Aufruf mit dem kleinsten Modell ordnet jedes neue Issue ein: Art, Priorität, Größe, Abhängigkeiten. Er setzt nur Labels, die noch niemand gesetzt hat, und fragt nach, wenn etwas fehlt.",
    modelOn: "Triage-Modell mit {agent}",
    smallLabel: "Kleine Aufgaben mit kleinerem Modell",
    smallHint:
      "Ein als klein eingeordnetes Issue (size:s) bearbeitet der Worker mit dem Modell eine Stufe unter deiner Wahl, etwa Sonnet statt Opus. Spart Nutzung.",
    repoLabel: "Neue Issues einordnen (Triage)",
    repoHint:
      "Setzt Art, Priorität und Größe, wo noch kein Label steht, erkennt Abhängigkeiten und fragt nach fehlenden Angaben oder möglichen Duplikaten. Ein von dir gesetztes Label bleibt immer.",
    resumesTomorrow: "weiter morgen ab {time}",
    resumesAt: "weiter {time}",
    changeLimit: "Limit ändern",
    limitLabel: "Triage-Aufrufe pro Repository und Tag",
    backlogHint:
      "Ordnet nach und nach auch die Issues ein, die schon vor der Triage offen waren: die neuesten zuerst, nach den neuen Issues und nur mit freier Nutzung.",
    systemHint:
      "Ordnet Issues ein, bevor ein Worker sie nimmt. Läuft im Hintergrund und belegt keinen Worker-Platz.",
    olderIssues: "ordnet ältere Issues ein",
    progress: "{done} von {total}",
    timeLeft: "noch ~{time}",
    newIssues: "ordnet neue Issues ein",
    newIssue: "ordnet neue Issues ein: {issue}",
    waitUsage: "wartet, bis deine Nutzung wieder unter deiner Schwelle liegt",
    waitBudget: "pausiert, dein Tageslimit ist erreicht: {resume}",
    todayCalls: "Heute {used} Aufrufe",
    footerOlder: "Triage: ältere Issues {done} von {total}",
    footerNew: "Triage: {issue}",
    footerBudget: "Triage: Tageslimit erreicht",
    limitUnlimited: "Unbegrenzt",
    limitHint:
      "Ohne Limit hält die Triage wie die Worker an deiner Nutzungsschwelle an. Jeder Aufruf ist kurz und nutzt das kleinste Modell, ein unverändertes Issue wird nie zweimal eingeordnet. Ein Limit zählt ab 00:00 UTC neu; ältere Issues nutzen davon höchstens drei Viertel.",
    backlogLabel: "Ältere Issues einordnen",
    rulesTitle: "Eingebaute Regeln",
    rulesIntro:
      "Nach diesen Regeln ordnet die Triage jedes Issue ein. Wo deine eigenen Regeln unten etwas anderes sagen, gelten sie.",
    rulesPriority: "Priorität",
    rulesSize: "Größe",
    rulesType: "Art und Bereich",
    rulesReadiness: "Startklar",
    ruleP0: "Für alle kaputt, Datenverlust oder Sicherheit",
    ruleP1: "Wichtig und bald",
    ruleP2: "Übliche Arbeit ohne Eile",
    ruleP3: "Schön zu haben",
    ruleS: "Ein paar Zeilen an einer Stelle",
    ruleM: "Eine kleine, prüfbare Änderung in einem Durchgang",
    ruleL:
      "Mehrere unabhängige Teile, getrennte Teilsysteme oder ein Entwurf; Kandidat zum Aufteilen",
    ruleType: "Die Art der Arbeit, um die das Issue bittet",
    ruleReport:
      "Bittet um ein Ergebnis statt einer Codeänderung: Benchmark, Audit, Messung oder manueller Test",
    ruleUi:
      "Vor allem das, was Nutzer sehen und bedienen: Ansichten, Dialoge, Layout, Gestaltung, Texte in einer App oder Seite",
    ruleReady:
      "Jemand mit Entwicklungserfahrung kann anfangen; technische Details wie Tool-Versionen, Formate oder Testschritte entscheidet der Worker",
    ruleDecision:
      "Nur was allein ein Mensch entscheiden kann: Produkt, Priorität oder Umfang, Zugänge nur in seiner Hand oder ein Kompromiss, den Nutzer merken; gefragt als konkrete Frage mit Optionen",
    ruleLinks:
      "Nur wenn klar: ein offenes Issue, das vorher fertig sein muss, oder eines, das dasselbe will",
    ownLabel: "Eigene Regeln für alle Repositories",
    ownHint:
      "Freier Text in beliebiger Sprache, etwa „Sicherheitsbefunde mindestens p1“ oder „UI-Kosmetik p3“. Geht in jeden Triage-Aufruf und gilt vor den eingebauten Regeln, wo sie sich widersprechen. Schon eingeordnete Issues behalten ihre Labels, und ein von einem Menschen gesetztes Label bleibt immer.",
    ownPlaceholder: "Sicherheitsbefunde sind mindestens p1.\nUI-Kosmetik ist p3.",
    ownCount: "{count} von {max} Zeichen",
    ownTooLong: "Zu lang zum Speichern: höchstens {max} Zeichen.",
    ownModelHint:
      "Ein größeres Triage-Modell befolgt eigene Regeln zuverlässiger; du wählst es oben.",
    repoRulesLabel: "Eigene Triage-Regeln für dieses Repository",
    repoRulesHint:
      "Ergänzen die Regeln für alle Repositories und gelten vor ihnen, wo sie sich widersprechen. Schon eingeordnete Issues behalten ihre Labels.",
    repoRulesOpen: "Eingebaute Regeln, Regeln für alle Repositories und Modell",
  },
  en: {
    title: "Triage of new issues",
    hint: "One short call with the smallest model assesses each new issue: type, priority, size, dependencies. It only sets labels nobody has set yet and asks when something is missing.",
    modelOn: "Triage model on {agent}",
    smallLabel: "Small tasks on a smaller model",
    smallHint:
      "An issue triaged as small (size:s) runs on the worker model one tier below your choice, such as Sonnet instead of Opus. Saves usage.",
    repoLabel: "Triage new issues",
    repoHint:
      "Sets type, priority and size where no label is set yet, finds dependencies and asks about missing details or likely duplicates. A label you set always stays.",
    resumesTomorrow: "continues tomorrow from {time}",
    resumesAt: "continues {time}",
    changeLimit: "Change limit",
    limitLabel: "Triage calls per repository and day",
    backlogHint:
      "Gradually also assesses the issues that were open before triage started: newest first, after the new issues and only with spare usage.",
    systemHint:
      "Assesses issues before a worker takes them. Runs in the background and takes no worker slot.",
    olderIssues: "assessing older issues",
    progress: "{done} of {total}",
    timeLeft: "~{time} left",
    newIssues: "assessing new issues",
    newIssue: "assessing new issues: {issue}",
    waitUsage: "waits until your usage is below your threshold again",
    waitBudget: "paused, your daily limit is reached: {resume}",
    todayCalls: "{used} calls today",
    footerOlder: "Triage: older issues {done} of {total}",
    footerNew: "Triage: {issue}",
    footerBudget: "Triage: daily limit reached",
    limitUnlimited: "Unlimited",
    limitHint:
      "Without a limit, triage stops at your usage threshold, like the workers. Each call is short and uses the smallest model, and an unchanged issue is never assessed twice. A limit starts again at 00:00 UTC; older issues use at most three quarters of it.",
    backlogLabel: "Assess older issues",
    rulesTitle: "Built-in rules",
    rulesIntro:
      "Triage assesses each issue by these rules. Where your own rules below say otherwise, they apply.",
    rulesPriority: "Priority",
    rulesSize: "Size",
    rulesType: "Type and area",
    rulesReadiness: "Readiness",
    ruleP0: "Broken for everyone, data loss or security",
    ruleP1: "Important and soon",
    ruleP2: "Regular work, no hurry",
    ruleP3: "Nice to have",
    ruleS: "A few lines in one place",
    ruleM: "One small, verifiable change in one run",
    ruleL: "Several independent parts, unrelated subsystems or a design; a candidate for splitting",
    ruleType: "The kind of work the issue asks for",
    ruleReport:
      "Asks for a result rather than a code change: a benchmark, audit, measurement or manual test",
    ruleUi:
      "Mainly about what users see and operate: screens, dialogs, layout, styling, texts in an app or page",
    ruleReady:
      "A competent developer can start; technical details such as tool versions, formats or test steps are the worker's decision",
    ruleDecision:
      "Only what a person alone can decide: product, priority or scope, access only they control, or a trade-off users notice; asked as a concrete question with options",
    ruleLinks:
      "Only when clear: an open issue that must be done first, or one that asks for the same thing",
    ownLabel: "Own rules for all repositories",
    ownHint:
      "Free text in any language, for example “Security findings are at least p1” or “UI cosmetics p3”. Goes into every triage call and wins over the built-in rules where they conflict. Issues already triaged keep their labels, and a label a person set always stays.",
    ownPlaceholder: "Security findings are at least p1.\nUI cosmetics are p3.",
    ownCount: "{count} of {max} characters",
    ownTooLong: "Too long to save: at most {max} characters.",
    ownModelHint: "A larger triage model follows own rules more reliably; choose it above.",
    repoRulesLabel: "Own triage rules for this repository",
    repoRulesHint:
      "Add to the rules for all repositories and win over them where they conflict. Issues already triaged keep their labels.",
    repoRulesOpen: "Built-in rules, rules for all repositories and model",
  },
});

type Texts = Translation["triage"];

export const triageZhHans: Texts = {
  title: "新 Issue 分诊",
  hint: "用最小的模型进行一次简短调用来评估每个新 Issue：类型、优先级、规模、依赖关系。它只设置尚无人设置的标签，缺少信息时会提问。",
  modelOn: "{agent} 的分诊模型",
  smallLabel: "小任务使用较小的模型",
  smallHint:
    "被评估为小（size:s）的 Issue 由 Worker 使用比你所选低一级的模型处理，例如用 Sonnet 代替 Opus。可节省用量。",
  repoLabel: "对新 Issue 进行分诊",
  repoHint:
    "在尚无标签的地方设置类型、优先级和规模，识别依赖关系，并就缺失的信息或可能的重复 Issue 提问。你设置的标签始终保留。",
  resumesTomorrow: "明天 {time} 起继续",
  resumesAt: "{time} 继续",
  changeLimit: "更改上限",
  limitLabel: "每个 Repo 每天的分诊调用次数",
  backlogHint:
    "逐步评估分诊启用前就已打开的 Issue：最新的优先，排在新 Issue 之后，并且只使用空闲用量。",
  systemHint: "在 Worker 接手之前评估 Issue。在后台运行，不占用 Worker 名额。",
  olderIssues: "正在评估旧 Issue",
  progress: "{done}/{total}",
  timeLeft: "还需约 {time}",
  newIssues: "正在评估新 Issue",
  newIssue: "正在评估新 Issue：{issue}",
  waitUsage: "等待你的用量回落到阈值以下",
  waitBudget: "已暂停，已达到你的每日上限：{resume}",
  todayCalls: "今天调用 {used} 次",
  footerOlder: "分诊：旧 Issue {done}/{total}",
  footerNew: "分诊：{issue}",
  footerBudget: "分诊：已达到每日上限",
  limitUnlimited: "不限",
  limitHint:
    "不设上限时，分诊和 Worker 一样在你的用量阈值处停止。每次调用都很简短并使用最小的模型，未改变的 Issue 绝不会被评估两次。上限每天 00:00 UTC 重新计数，旧 Issue 最多使用其中四分之三。",
  backlogLabel: "评估旧 Issue",
  rulesTitle: "内置规则",
  rulesIntro: "分诊按这些规则评估每个 Issue。下方你自己的规则说法不同时，以它们为准。",
  rulesPriority: "优先级",
  rulesSize: "规模",
  rulesType: "类型和领域",
  rulesReadiness: "就绪",
  ruleP0: "对所有人都不可用、数据丢失或安全问题",
  ruleP1: "重要且需尽快",
  ruleP2: "常规工作，不着急",
  ruleP3: "锦上添花",
  ruleS: "一处的几行代码",
  ruleM: "一次完成的一个小而可验证的改动",
  ruleL: "多个独立部分、互不相关的子系统或一项设计；可考虑拆分",
  ruleType: "Issue 要求的工作类型",
  ruleReport: "要求的是结果而不是代码修改：基准测试、审计、测量或手动测试",
  ruleUi: "主要涉及用户看到和操作的内容：界面、对话框、布局、样式、应用或页面中的文字",
  ruleReady: "有能力的开发者可以开始；工具版本、格式或测试步骤等技术细节由 Worker 决定",
  ruleDecision:
    "只有人才能决定的事：产品、优先级或范围、只有其掌控的访问权限，或用户能察觉的取舍；以带选项的具体问题提出",
  ruleLinks: "仅在明确时：必须先完成的未关闭 Issue，或要求相同内容的 Issue",
  ownLabel: "适用于所有 Repo 的自定义规则",
  ownHint:
    "任意语言的自由文本，例如“安全发现至少为 p1”或“UI 美化为 p3”。会进入每次分诊调用，与内置规则冲突时优先。已分诊的 Issue 保留其标签，人设置的标签始终保留。",
  ownPlaceholder: "安全发现至少为 p1。\nUI 美化为 p3。",
  ownCount: "{count}/{max} 个字符",
  ownTooLong: "太长无法保存：最多 {max} 个字符。",
  ownModelHint: "更大的分诊模型能更可靠地遵循自定义规则；请在上方选择。",
  repoRulesLabel: "此 Repo 的自定义分诊规则",
  repoRulesHint: "补充适用于所有 Repo 的规则，冲突时优先。已分诊的 Issue 保留其标签。",
  repoRulesOpen: "内置规则、所有 Repo 的规则和模型",
};

export const triageHi: Texts = {
  title: "नए इश्यू की ट्राइएज",
  hint: "सबसे छोटे मॉडल से एक छोटी कॉल हर नए इश्यू का आकलन करती है: प्रकार, प्राथमिकता, आकार, निर्भरताएँ। यह केवल वे लेबल लगाती है जो अभी तक किसी ने नहीं लगाए, और कुछ कमी होने पर पूछती है।",
  modelOn: "{agent} पर ट्राइएज मॉडल",
  smallLabel: "छोटे काम छोटे मॉडल पर",
  smallHint:
    "छोटा (size:s) आँका गया इश्यू वर्कर आपकी पसंद से एक स्तर नीचे वाले मॉडल पर चलाता है, जैसे Opus की जगह Sonnet। इससे उपयोग बचता है।",
  repoLabel: "नए इश्यू की ट्राइएज करें",
  repoHint:
    "जहाँ अभी कोई लेबल नहीं है वहाँ प्रकार, प्राथमिकता और आकार लगाता है, निर्भरताएँ पहचानता है और छूटी जानकारी या संभावित डुप्लिकेट के बारे में पूछता है। आपका लगाया लेबल हमेशा बना रहता है।",
  resumesTomorrow: "कल {time} से जारी",
  resumesAt: "{time} पर जारी",
  changeLimit: "सीमा बदलें",
  limitLabel: "प्रति रिपॉज़िटरी प्रति दिन ट्राइएज कॉल",
  backlogHint:
    "धीरे-धीरे उन इश्यू का भी आकलन करता है जो ट्राइएज शुरू होने से पहले खुले थे: सबसे नए पहले, नए इश्यू के बाद और केवल खाली उपयोग से।",
  systemHint:
    "वर्कर के लेने से पहले इश्यू का आकलन करता है। पृष्ठभूमि में चलता है और कोई वर्कर स्लॉट नहीं लेता।",
  olderIssues: "पुराने इश्यू का आकलन कर रहा है",
  progress: "{total} में से {done}",
  timeLeft: "लगभग {time} बाकी",
  newIssues: "नए इश्यू का आकलन कर रहा है",
  newIssue: "नए इश्यू का आकलन कर रहा है: {issue}",
  waitUsage: "तब तक प्रतीक्षा करता है जब तक आपका उपयोग फिर से आपकी सीमा से नीचे न हो",
  waitBudget: "रुका हुआ, आपकी दैनिक सीमा पूरी हुई: {resume}",
  todayCalls: "आज {used} कॉल",
  footerOlder: "ट्राइएज: पुराने इश्यू {total} में से {done}",
  footerNew: "ट्राइएज: {issue}",
  footerBudget: "ट्राइएज: दैनिक सीमा पूरी हुई",
  limitUnlimited: "असीमित",
  limitHint:
    "बिना सीमा के ट्राइएज वर्करों की तरह आपकी उपयोग सीमा पर रुकता है। हर कॉल छोटी होती है और सबसे छोटा मॉडल लेती है, और बिना बदला इश्यू कभी दो बार आँका नहीं जाता। सीमा 00:00 UTC पर फिर से गिनी जाती है; पुराने इश्यू इसका अधिकतम तीन-चौथाई उपयोग करते हैं।",
  backlogLabel: "पुराने इश्यू का आकलन करें",
  rulesTitle: "अंतर्निहित नियम",
  rulesIntro:
    "ट्राइएज हर इश्यू का आकलन इन नियमों से करता है। जहाँ नीचे दिए आपके अपने नियम कुछ और कहें, वहाँ वे लागू होते हैं।",
  rulesPriority: "प्राथमिकता",
  rulesSize: "आकार",
  rulesType: "प्रकार और क्षेत्र",
  rulesReadiness: "तैयारी",
  ruleP0: "सबके लिए टूटा हुआ, डेटा हानि या सुरक्षा",
  ruleP1: "महत्वपूर्ण और जल्द",
  ruleP2: "सामान्य काम, कोई जल्दी नहीं",
  ruleP3: "हो तो अच्छा",
  ruleS: "एक जगह कुछ पंक्तियाँ",
  ruleM: "एक बार में एक छोटा, जाँचने योग्य बदलाव",
  ruleL: "कई स्वतंत्र हिस्से, असंबंधित सबसिस्टम या कोई डिज़ाइन; बाँटने का उम्मीदवार",
  ruleType: "इश्यू किस तरह का काम माँगता है",
  ruleReport: "कोड बदलाव के बजाय नतीजा माँगता है: बेंचमार्क, ऑडिट, माप या मैनुअल टेस्ट",
  ruleUi:
    "मुख्य रूप से वह जो उपयोगकर्ता देखते और चलाते हैं: स्क्रीन, डायलॉग, लेआउट, स्टाइल, ऐप या पेज के टेक्स्ट",
  ruleReady:
    "एक सक्षम डेवलपर शुरू कर सकता है; टूल संस्करण, फ़ॉर्मैट या परीक्षण चरण जैसे तकनीकी विवरण वर्कर तय करता है",
  ruleDecision:
    "केवल वह जो अकेले कोई व्यक्ति तय कर सकता है: उत्पाद, प्राथमिकता या दायरा, केवल उसके नियंत्रण वाली पहुँच, या ऐसा समझौता जो उपयोगकर्ता महसूस करें; विकल्पों के साथ ठोस प्रश्न के रूप में पूछा जाता है",
  ruleLinks:
    "केवल स्पष्ट होने पर: कोई खुला इश्यू जो पहले पूरा होना चाहिए, या कोई जो वही चीज़ माँगता है",
  ownLabel: "सभी रिपॉज़िटरी के लिए अपने नियम",
  ownHint:
    "किसी भी भाषा में मुक्त टेक्स्ट, जैसे “सुरक्षा निष्कर्ष कम से कम p1” या “UI सजावट p3”। यह हर ट्राइएज कॉल में जाता है और जहाँ टकराव हो वहाँ अंतर्निहित नियमों पर भारी पड़ता है। पहले से आँके गए इश्यू अपने लेबल रखते हैं, और किसी व्यक्ति का लगाया लेबल हमेशा बना रहता है।",
  ownPlaceholder: "सुरक्षा निष्कर्ष कम से कम p1 हैं।\nUI सजावट p3 है।",
  ownCount: "{max} में से {count} अक्षर",
  ownTooLong: "सहेजने के लिए बहुत लंबा: अधिकतम {max} अक्षर।",
  ownModelHint: "बड़ा ट्राइएज मॉडल अपने नियमों का अधिक भरोसे से पालन करता है; उसे ऊपर चुनें।",
  repoRulesLabel: "इस रिपॉज़िटरी के अपने ट्राइएज नियम",
  repoRulesHint:
    "सभी रिपॉज़िटरी के नियमों में जुड़ते हैं और जहाँ टकराव हो वहाँ उन पर भारी पड़ते हैं। पहले से आँके गए इश्यू अपने लेबल रखते हैं।",
  repoRulesOpen: "अंतर्निहित नियम, सभी रिपॉज़िटरी के नियम और मॉडल",
};

export const triageEs: Texts = {
  title: "Triaje de issues nuevos",
  hint: "Una llamada breve con el modelo más pequeño evalúa cada issue nuevo: tipo, prioridad, tamaño, dependencias. Solo pone etiquetas que nadie ha puesto aún y pregunta cuando falta algo.",
  modelOn: "Modelo de triaje con {agent}",
  smallLabel: "Tareas pequeñas con un modelo más pequeño",
  smallHint:
    "Un issue evaluado como pequeño (size:s) lo trabaja el worker con el modelo un nivel por debajo del que elegiste, por ejemplo Sonnet en lugar de Opus. Ahorra uso.",
  repoLabel: "Hacer triaje de los issues nuevos",
  repoHint:
    "Pone tipo, prioridad y tamaño donde aún no hay etiqueta, detecta dependencias y pregunta por datos que faltan o posibles duplicados. Una etiqueta que pongas tú siempre se queda.",
  resumesTomorrow: "sigue mañana desde las {time}",
  resumesAt: "sigue {time}",
  changeLimit: "Cambiar límite",
  limitLabel: "Llamadas de triaje por repositorio y día",
  backlogHint:
    "Evalúa poco a poco también los issues que ya estaban abiertos antes del triaje: los más nuevos primero, después de los nuevos y solo con uso libre.",
  systemHint:
    "Evalúa los issues antes de que un worker los tome. Funciona en segundo plano y no ocupa ningún puesto de worker.",
  olderIssues: "evaluando issues anteriores",
  progress: "{done} de {total}",
  timeLeft: "faltan ~{time}",
  newIssues: "evaluando issues nuevos",
  newIssue: "evaluando issues nuevos: {issue}",
  waitUsage: "espera hasta que tu uso vuelva a estar por debajo de tu umbral",
  waitBudget: "en pausa, alcanzaste tu límite diario: {resume}",
  todayCalls: "{used} llamadas hoy",
  footerOlder: "Triaje: issues anteriores {done} de {total}",
  footerNew: "Triaje: {issue}",
  footerBudget: "Triaje: límite diario alcanzado",
  limitUnlimited: "Sin límite",
  limitHint:
    "Sin límite, el triaje se detiene en tu umbral de uso, igual que los workers. Cada llamada es corta y usa el modelo más pequeño, y un issue sin cambios nunca se evalúa dos veces. Un límite vuelve a contar a las 00:00 UTC; los issues anteriores usan como mucho tres cuartos.",
  backlogLabel: "Evaluar issues anteriores",
  rulesTitle: "Reglas integradas",
  rulesIntro:
    "El triaje evalúa cada issue con estas reglas. Donde tus propias reglas de abajo digan otra cosa, valen ellas.",
  rulesPriority: "Prioridad",
  rulesSize: "Tamaño",
  rulesType: "Tipo y área",
  rulesReadiness: "Listo para empezar",
  ruleP0: "Roto para todos, pérdida de datos o seguridad",
  ruleP1: "Importante y pronto",
  ruleP2: "Trabajo habitual, sin prisa",
  ruleP3: "Estaría bien tenerlo",
  ruleS: "Unas pocas líneas en un solo lugar",
  ruleM: "Un cambio pequeño y verificable en una sola pasada",
  ruleL:
    "Varias partes independientes, subsistemas sin relación o un diseño; candidato a dividirse",
  ruleType: "El tipo de trabajo que pide el issue",
  ruleReport:
    "Pide un resultado en lugar de un cambio de código: benchmark, auditoría, medición o prueba manual",
  ruleUi:
    "Sobre todo lo que los usuarios ven y manejan: pantallas, diálogos, diseño, estilos, textos de una app o página",
  ruleReady:
    "Alguien con experiencia en desarrollo puede empezar; los detalles técnicos como versiones de herramientas, formatos o pasos de prueba los decide el worker",
  ruleDecision:
    "Solo lo que únicamente una persona puede decidir: producto, prioridad o alcance, accesos que solo ella controla o un compromiso que los usuarios notan; se pregunta de forma concreta con opciones",
  ruleLinks:
    "Solo cuando está claro: un issue abierto que debe terminarse antes, o uno que pide lo mismo",
  ownLabel: "Reglas propias para todos los repositorios",
  ownHint:
    "Texto libre en cualquier idioma, por ejemplo «Los hallazgos de seguridad son al menos p1» o «Cosmética de la UI p3». Entra en cada llamada de triaje y prevalece sobre las reglas integradas donde se contradicen. Los issues ya evaluados conservan sus etiquetas, y una etiqueta puesta por una persona siempre se queda.",
  ownPlaceholder: "Los hallazgos de seguridad son al menos p1.\nLa cosmética de la UI es p3.",
  ownCount: "{count} de {max} caracteres",
  ownTooLong: "Demasiado largo para guardar: como máximo {max} caracteres.",
  ownModelHint:
    "Un modelo de triaje más grande sigue las reglas propias con más fiabilidad; elígelo arriba.",
  repoRulesLabel: "Reglas de triaje propias de este repositorio",
  repoRulesHint:
    "Se suman a las reglas para todos los repositorios y prevalecen sobre ellas donde se contradicen. Los issues ya evaluados conservan sus etiquetas.",
  repoRulesOpen: "Reglas integradas, reglas para todos los repositorios y modelo",
};

export const triageAr: Texts = {
  title: "فرز المشكلات الجديدة",
  hint: "استدعاء قصير بأصغر نموذج يقيّم كل مشكلة جديدة: النوع والأولوية والحجم والاعتماديات. لا يضع إلا التسميات التي لم يضعها أحد بعد، ويسأل عندما ينقص شيء.",
  modelOn: "نموذج الفرز في {agent}",
  smallLabel: "المهام الصغيرة بنموذج أصغر",
  smallHint:
    "المشكلة المصنّفة صغيرة (size:s) يعالجها العامل بالنموذج الأدنى بدرجة واحدة من اختيارك، مثل Sonnet بدلًا من Opus. يوفّر الاستخدام.",
  repoLabel: "فرز المشكلات الجديدة",
  repoHint:
    "يضع النوع والأولوية والحجم حيث لا توجد تسمية بعد، ويكتشف الاعتماديات، ويسأل عن المعلومات الناقصة أو التكرارات المحتملة. التسمية التي تضعها أنت تبقى دائمًا.",
  resumesTomorrow: "يستمر غدًا من {time}",
  resumesAt: "يستمر {time}",
  changeLimit: "تغيير الحد",
  limitLabel: "استدعاءات الفرز لكل مستودع في اليوم",
  backlogHint:
    "يقيّم تدريجيًا أيضًا المشكلات التي كانت مفتوحة قبل بدء الفرز: الأحدث أولًا، بعد المشكلات الجديدة، وباستخدام الفائض فقط.",
  systemHint: "يقيّم المشكلات قبل أن يأخذها عامل. يعمل في الخلفية ولا يشغل مكان عامل.",
  olderIssues: "يقيّم المشكلات القديمة",
  progress: "{done} من {total}",
  timeLeft: "بقي نحو {time}",
  newIssues: "يقيّم المشكلات الجديدة",
  newIssue: "يقيّم المشكلات الجديدة: {issue}",
  waitUsage: "ينتظر حتى يعود استخدامك تحت حدّك",
  waitBudget: "متوقف، بلغتَ حدّك اليومي: {resume}",
  todayCalls: "{used} استدعاءات اليوم",
  footerOlder: "الفرز: المشكلات القديمة {done} من {total}",
  footerNew: "الفرز: {issue}",
  footerBudget: "الفرز: تم بلوغ الحد اليومي",
  limitUnlimited: "بلا حد",
  limitHint:
    "بلا حد يتوقف الفرز عند حدّ استخدامك مثل العمّال. كل استدعاء قصير ويستخدم أصغر نموذج، ولا تُقيَّم مشكلة لم تتغير مرتين أبدًا. يبدأ عدّ الحد من جديد عند 00:00 UTC، ولا تستخدم المشكلات القديمة منه إلا ثلاثة أرباع على الأكثر.",
  backlogLabel: "تقييم المشكلات القديمة",
  rulesTitle: "القواعد المدمجة",
  rulesIntro:
    "يقيّم الفرز كل مشكلة وفق هذه القواعد. وحيث تقول قواعدك الخاصة أدناه غير ذلك، فهي التي تسري.",
  rulesPriority: "الأولوية",
  rulesSize: "الحجم",
  rulesType: "النوع والمجال",
  rulesReadiness: "الجاهزية",
  ruleP0: "معطّل للجميع أو فقدان بيانات أو أمان",
  ruleP1: "مهم وقريبًا",
  ruleP2: "عمل معتاد بلا عجلة",
  ruleP3: "من الجيد توفره",
  ruleS: "بضعة أسطر في مكان واحد",
  ruleM: "تغيير صغير واحد يمكن التحقق منه في جولة واحدة",
  ruleL: "عدة أجزاء مستقلة أو أنظمة فرعية غير مترابطة أو تصميم؛ مرشّح للتقسيم",
  ruleType: "نوع العمل الذي تطلبه المشكلة",
  ruleReport: "يطلب نتيجة بدلًا من تغيير في الشيفرة: اختبار أداء أو تدقيق أو قياس أو اختبار يدوي",
  ruleUi:
    "يخص أساسًا ما يراه المستخدمون ويستعملونه: الشاشات والحوارات والتخطيط والتنسيق والنصوص في تطبيق أو صفحة",
  ruleReady:
    "يستطيع مطوّر كفء البدء؛ والتفاصيل التقنية مثل إصدارات الأدوات والصيغ وخطوات الاختبار يقررها العامل",
  ruleDecision:
    "فقط ما لا يقرره إلا إنسان: المنتج أو الأولوية أو النطاق، أو وصول لا يملكه سواه، أو مفاضلة يلاحظها المستخدمون؛ ويُطرح سؤالًا محددًا مع خيارات",
  ruleLinks: "فقط عندما يكون واضحًا: مشكلة مفتوحة يجب إنجازها أولًا، أو مشكلة تطلب الشيء نفسه",
  ownLabel: "قواعد خاصة لكل المستودعات",
  ownHint:
    "نص حر بأي لغة، مثل «نتائج الأمان p1 على الأقل» أو «تجميل الواجهة p3». يدخل في كل استدعاء فرز ويسري قبل القواعد المدمجة حيث تتعارض. المشكلات المفروزة من قبل تحتفظ بتسمياتها، والتسمية التي وضعها إنسان تبقى دائمًا.",
  ownPlaceholder: "نتائج الأمان p1 على الأقل.\nتجميل الواجهة p3.",
  ownCount: "{count} من {max} حرف",
  ownTooLong: "أطول من أن يُحفظ: {max} حرف على الأكثر.",
  ownModelHint: "يتبع نموذج فرز أكبر القواعد الخاصة بموثوقية أعلى؛ اختره أعلاه.",
  repoRulesLabel: "قواعد فرز خاصة بهذا المستودع",
  repoRulesHint:
    "تُضاف إلى قواعد كل المستودعات وتسري قبلها حيث تتعارض. المشكلات المفروزة من قبل تحتفظ بتسمياتها.",
  repoRulesOpen: "القواعد المدمجة وقواعد كل المستودعات والنموذج",
};
