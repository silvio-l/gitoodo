import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Settings of one repository (#926), opened from its view, the sidebar or the settings search,
 * and the instant save of every settings page (#935).
 */
export const repoSettings = defineMessages({
  de: {
    title: "Repository-Einstellungen",
    open: "Einstellungen",
    openFor: "Einstellungen von {repo}",
    menu: "Einstellungen",
    hint: "Was Gitoodo in diesem Repository tut. Jede Änderung wird sofort gespeichert.",
    gone: "Dieses Repository ist nicht mehr verbunden.",
    loading: "Einstellungen werden geladen …",
    saved: "Gespeichert",

    sectionAutopilot: "Autopilot",
    sectionAutopilotHint:
      "Ob Gitoodo hier arbeitet, nach welchen Regeln und womit es anfängt. Vor dem ersten Schreiben zeigt eine Vorschau, was sich ändert.",
    sectionMerging: "Mergen",
    sectionMergingHint:
      "Wie fertige Pull-Requests gemergt werden und welche Prüfungen vorher grün sein müssen.",
    sectionReview: "Prüfung",
    sectionReviewHint:
      "Ob Gitoodo jeden Worker-PR vor dem Merge selbst prüft, wie gründlich und mit welchem Agenten.",
    sectionQuestions: "Fragen",
    sectionQuestionsHint: "Wer die Fragen aus diesem Repository beantwortet.",
    sectionWorkers: "Worker",
    sectionWorkersHint: "Wie die Coding-Agenten in diesem Repository arbeiten.",
    sectionReleases: "Releases",
    sectionReleasesHint: "Wie die Releases dieses Repositorys geplant werden.",
    sectionLocal: "Lokale Kopie",
    sectionLocalHint: "Die Arbeitskopie, die der Autopilot für dieses Repository nutzt.",
    sectionForge: "Auf der Forge",
    sectionForgeHint:
      "Die empfohlenen Forge-Einstellungen als Checkliste. Übernehmen zeigt zuerst den Plan und ändert nichts ohne Bestätigung.",
    sectionOrder: "Reihenfolge",
    sectionOrderHint: "Welche Issues der Autopilot in diesem Repository zuerst nimmt.",
    sectionOverview: "Übersicht",
    sectionOverviewHint: "Ab wann ein Issue dieses Repositorys als liegen geblieben gilt.",

    mergeLabel: "Merge-Stil",
    mergeDefaultOption: "Standard ({style})",
    mergeFollows:
      "Folgt dem Standard aller Repositorys: {style}. Welche Stile ein Repository annimmt, legt die Forge fest.",
    mergeOwn: "Eigener Stil für dieses Repository; der Standard ist {style}.",
    mergeFailed: "Der Merge-Stil ließ sich nicht speichern.",
    targetLabel: "Ziel-Branch",
    releaseLabel: "Release-Branch",
    targetAuto: "Automatisch: {branch}",
    targetAutoUnknown: "Automatisch",
    releaseAuto: "Automatisch: keiner",
    targetHint:
      "Dorthin gehen die Pull-Requests der Worker, und davon zweigen sie ab. Automatisch ist der Standard-Branch der Forge.",
    releaseHint:
      "Von diesem Branch werden Releases geschnitten. Automatisch hat das Repository keinen eigenen Release-Branch.",
    branchInvalid: "Das ist kein gültiger Branch-Name.",
    branchesFailed: "Die Branches ließen sich nicht speichern.",
    targetMissing:
      "Der eingestellte Ziel-Branch „{branch}“ fehlt auf der Forge; verwendet wird „{used}“. Lege den Branch an oder stelle einen anderen ein.",
    releaseMissing:
      "Der eingestellte Release-Branch „{branch}“ fehlt auf der Forge. Lege ihn an oder stelle einen anderen ein.",
    releaseMissingUsed:
      "Der eingestellte Release-Branch „{branch}“ fehlt auf der Forge. Release-Sitzungen starten von „{used}“.",
    branchNoTarget:
      "Die Forge nennt keinen Standard-Branch (das Repository ist vermutlich leer). Lege einen ersten Commit an oder stelle den Ziel-Branch ein.",
    branchNoTargetSet:
      "Der eingestellte Branch „{configured}“ existiert auf der Forge nicht, und die Forge nennt keinen Standard-Branch. Lege den Branch an oder stelle einen anderen ein.",
    branchForge: "Die Forge antwortet nicht: {why}",
    useAutomaticFor: "Automatisch verwenden: {setting}",
    useAutomatic: "Automatisch",
    mergeDefaultLabel: "Standard-Merge-Stil",
    mergeDefaultHint:
      "Gilt für jedes Repository ohne eigenen Stil; in den Einstellungen eines Repositorys lässt sich ein anderer wählen. Welche Stile ein Repository annimmt, legt die Forge fest.",
    useDefault: "Standard verwenden",
    followUpApprovalLabel: "Jeden Folgevorschlag vor der Arbeit freigeben",
    followUpApprovalHint:
      "Aus (Standard): Folgevorschläge kommen direkt in die Warteschlange. An: Jeder wartet unter „Fragen an mich“ auf dein Ja. Beim Ausschalten werden wartende Folgevorschläge ebenfalls freigegeben.",
    followUpDefaultLabel: "Folgevorschläge der Worker vor der Arbeit freigeben",
    followUpDefaultHint:
      "Gilt für jedes Repository ohne eigene Wahl; in den Einstellungen eines Repositorys lässt sich unter Worker anders wählen. Aus: Folgevorschläge kommen direkt in die Warteschlange.",
    useDefaultFor: "Standard verwenden: {setting}",

    staleLabel: "Liegen geblieben nach",
    staleFollows: {
      one: "Folgt dem Standard: {count} Tag",
      other: "Folgt dem Standard: {count} Tage",
    },
    staleOwn: {
      one: "Eigener Wert; der Standard ist {count} Tag.",
      other: "Eigener Wert; der Standard ist {count} Tage.",
    },
    staleDefault: "Standard für alle Repositorys",
    staleOverrides: {
      one: "{count} Repository hat einen eigenen Wert, einstellbar in seinen Einstellungen.",
      other: "{count} Repositorys haben einen eigenen Wert, einstellbar in ihren Einstellungen.",
    },
    scoreOwnOn: "An: dieses Repository nutzt eigene Gewichte statt der Standard-Gewichte.",
    weightIntro:
      "Gitoodo zählt für jedes bereite Issue Punkte zusammen; das Issue mit den meisten Punkten startet zuerst.",
    weightHint_p0: "Punkte für ein Issue mit Priorität p0.",
    weightHint_p1: "Punkte für ein Issue mit Priorität p1 (ohne Priorität: ein Fehler).",
    weightHint_p2: "Punkte für ein Issue mit Priorität p2 (ohne Priorität: alles außer Fehlern).",
    weightHint_p3: "Punkte für ein Issue mit Priorität p3 oder niedriger.",
    weightHint_age_per_hour:
      "Punkte je volle Stunde seit dem Anlegen, damit kein Issue liegen bleibt.",
    weightHint_boost: "Zusätzliche Punkte für ein Issue mit dem Boost-Label.",
    weightHint_release_bonus:
      "Zusätzliche Punkte für ein Issue des nächsten Releases; voll ohne Fälligkeitsdatum und ab einem Tag vor dem Datum (auch überfällig).",
    weightHint_release_due_days:
      "Ab so vielen Tagen vor dem Fälligkeitsdatum wächst der Release-Bonus bis zum vollen Wert; so lange geht das Repository auch bei der Verteilung der Worker-Plätze vor.",
    weightHint_release_far_percent:
      "Prozent des Release-Bonus für ein Release, das noch weiter entfernt fällig ist.",
    weightRange: "Erlaubt: {min} bis {max}.",
    weightInvalid:
      "Bitte eine ganze Zahl von {min} bis {max} eingeben; der alte Wert bleibt gespeichert.",
    routeIncomplete:
      "Wähle Label und Login; die Regel wird gespeichert, sobald beides gesetzt ist.",
    searchGroup: "Repository · {repo}",
  },
  en: {
    title: "Repository settings",
    open: "Settings",
    openFor: "Settings of {repo}",
    menu: "Settings",
    hint: "What Gitoodo does in this repository. Every change saves at once.",
    gone: "This repository is no longer connected.",
    loading: "Loading settings …",
    saved: "Saved",

    sectionAutopilot: "Autopilot",
    sectionAutopilotHint:
      "Whether Gitoodo works here, by which rules and what it starts with. Before the first write a preview shows what changes.",
    sectionMerging: "Merging",
    sectionMergingHint:
      "How finished pull requests are merged and which checks must be green first.",
    sectionReview: "Review",
    sectionReviewHint:
      "Whether Gitoodo reviews every worker pull request itself before the merge, how thoroughly and with which agent.",
    sectionQuestions: "Questions",
    sectionQuestionsHint: "Who answers the questions from this repository.",
    sectionWorkers: "Workers",
    sectionWorkersHint: "How the coding agents work in this repository.",
    sectionReleases: "Releases",
    sectionReleasesHint: "How releases of this repository are planned.",
    sectionLocal: "Local copy",
    sectionLocalHint: "The working copy the autopilot uses for this repository.",
    sectionForge: "On the forge",
    sectionForgeHint:
      "The recommended forge settings as one checklist. Adopting shows the plan first and changes nothing without confirmation.",
    sectionOrder: "Order",
    sectionOrderHint: "Which issues the autopilot takes first in this repository.",
    sectionOverview: "Overview",
    sectionOverviewHint: "When an issue of this repository counts as stale.",

    mergeLabel: "Merge style",
    mergeDefaultOption: "Default ({style})",
    mergeFollows:
      "Follows the default of all repositories: {style}. Which styles a repository accepts is up to the forge.",
    mergeOwn: "Own style for this repository; the default is {style}.",
    mergeFailed: "The merge style could not be saved.",
    targetLabel: "Target branch",
    releaseLabel: "Release branch",
    targetAuto: "Automatic: {branch}",
    targetAutoUnknown: "Automatic",
    releaseAuto: "Automatic: none",
    targetHint:
      "Workers' pull requests go there, and they branch off from it. Automatic is the forge's default branch.",
    releaseHint:
      "Releases are cut from this branch. Automatic means the repository has no release branch of its own.",
    branchInvalid: "That is not a valid branch name.",
    branchesFailed: "The branches could not be saved.",
    targetMissing:
      "The set target branch “{branch}” is missing on the forge; “{used}” is used. Create the branch or set another one.",
    releaseMissing:
      "The set release branch “{branch}” is missing on the forge. Create it or set another one.",
    releaseMissingUsed:
      "The set release branch “{branch}” is missing on the forge. Release sessions use “{used}”.",
    branchNoTarget:
      "The forge names no default branch (the repository is probably empty). Make a first commit or set the target branch.",
    branchNoTargetSet:
      "The set branch “{configured}” does not exist on the forge, and the forge names no default branch. Create the branch or set another one.",
    branchForge: "The forge does not answer: {why}",
    useAutomaticFor: "Use automatic: {setting}",
    useAutomatic: "Automatic",
    mergeDefaultLabel: "Default merge style",
    mergeDefaultHint:
      "Applies to every repository without a style of its own; a repository's settings can choose another. Which styles a repository accepts is up to the forge.",
    useDefault: "Use the default",
    followUpApprovalLabel: "Approve each follow-up before it is worked on",
    followUpApprovalHint:
      "Off (default): follow-ups go straight into the queue. On: each one waits for your yes under “Asked of me”. Waiting follow-ups are released too when you switch this off.",
    followUpDefaultLabel: "Approve worker follow-ups before they are worked on",
    followUpDefaultHint:
      "Applies to every repository without a choice of its own; a repository's settings can choose otherwise under Workers. Off: follow-ups go straight into the queue.",
    useDefaultFor: "Use the default: {setting}",

    staleLabel: "Stale after",
    staleFollows: {
      one: "Follows the default: {count} day",
      other: "Follows the default: {count} days",
    },
    staleOwn: {
      one: "Own value; the default is {count} day.",
      other: "Own value; the default is {count} days.",
    },
    staleDefault: "Default for all repositories",
    staleOverrides: {
      one: "{count} repository has its own value, set in its settings.",
      other: "{count} repositories have their own value, set in their settings.",
    },
    scoreOwnOn: "On: this repository uses its own weights instead of the default ones.",
    weightIntro:
      "Gitoodo adds up points for every ready issue; the issue with the most points starts first.",
    weightHint_p0: "Points for an issue with priority p0.",
    weightHint_p1: "Points for an issue with priority p1 (without a priority: a bug).",
    weightHint_p2: "Points for an issue with priority p2 (without a priority: anything but bugs).",
    weightHint_p3: "Points for an issue with priority p3 or lower.",
    weightHint_age_per_hour:
      "Points per full hour since the issue was created, so no issue is left behind.",
    weightHint_boost: "Extra points for an issue with the boost label.",
    weightHint_release_bonus:
      "Extra points for an issue of the next release; in full without a due date and from one day before the date (also when overdue).",
    weightHint_release_due_days:
      "From this many days before the due date the release bonus grows to its full value; within them the repository also goes first when worker slots are shared.",
    weightHint_release_far_percent:
      "Percent of the release bonus for a release due further away than that.",
    weightRange: "Allowed: {min} to {max}.",
    weightInvalid: "Enter a whole number from {min} to {max}; the previous value stays saved.",
    routeIncomplete: "Choose a label and a login; the rule saves once both are set.",
    searchGroup: "Repository · {repo}",
  },
});

type Texts = Translation["repoSettings"];

export const repoSettingsZhHans: Texts = {
  title: "Repo 设置",
  open: "设置",
  openFor: "{repo} 的设置",
  menu: "设置",
  hint: "Gitoodo 在此 Repo 中做什么。每项更改都会立即保存。",
  gone: "此 Repo 已不再连接。",
  loading: "正在加载设置…",
  saved: "已保存",

  sectionAutopilot: "自动驾驶",
  sectionAutopilotHint:
    "Gitoodo 是否在此工作、遵循哪些规则以及从哪里开始。首次写入前会先预览将要更改的内容。",
  sectionMerging: "合并",
  sectionMergingHint: "已完成的拉取请求如何合并，以及合并前哪些检查必须通过。",
  sectionReview: "审查",
  sectionReviewHint:
    "Gitoodo 是否在合并前自行审查每个 Worker 拉取请求、审查有多深入以及使用哪个代理。",
  sectionQuestions: "问题",
  sectionQuestionsHint: "谁来回答此 Repo 中的问题。",
  sectionWorkers: "Worker",
  sectionWorkersHint: "编码代理在此 Repo 中如何工作。",
  sectionReleases: "发布",
  sectionReleasesHint: "此 Repo 的发布如何规划。",
  sectionLocal: "本地副本",
  sectionLocalHint: "自动驾驶为此 Repo 使用的工作副本。",
  sectionForge: "在代码托管平台上",
  sectionForgeHint: "推荐的平台设置汇总为一份清单。采用时会先显示计划，未经确认不做任何更改。",
  sectionOrder: "顺序",
  sectionOrderHint: "自动驾驶在此 Repo 中优先处理哪些 Issue。",
  sectionOverview: "概览",
  sectionOverviewHint: "此 Repo 的 Issue 在多久后算作停滞。",

  mergeLabel: "合并方式",
  mergeDefaultOption: "默认（{style}）",
  mergeFollows: "遵循所有 Repo 的默认设置：{style}。Repo 接受哪些方式由代码托管平台决定。",
  mergeOwn: "此 Repo 使用自己的方式；默认为 {style}。",
  mergeFailed: "无法保存合并方式。",
  targetLabel: "目标分支",
  releaseLabel: "发布分支",
  targetAuto: "自动：{branch}",
  targetAutoUnknown: "自动",
  releaseAuto: "自动：无",
  targetHint: "Worker 的拉取请求会合并到这里，Worker 也从这里创建分支。自动即 Forge 的默认分支。",
  releaseHint: "发布从此分支切出。自动表示该 Repo 没有自己的发布分支。",
  branchInvalid: "这不是有效的分支名称。",
  branchesFailed: "无法保存分支。",
  targetMissing:
    "所设目标分支“{branch}”在 Forge 上不存在，现使用“{used}”。请创建该分支或改设其他分支。",
  releaseMissing: "所设发布分支“{branch}”在 Forge 上不存在。请创建该分支或改设其他分支。",
  releaseMissingUsed: "所设发布分支“{branch}”在 Forge 上不存在。发布会话将使用“{used}”。",
  branchNoTarget: "Forge 未给出默认分支（该 Repo 可能是空的）。请先做一次提交，或设置目标分支。",
  branchNoTargetSet:
    "所设分支“{configured}”在 Forge 上不存在，且 Forge 未给出默认分支。请创建该分支或改设其他分支。",
  branchForge: "Forge 没有响应：{why}",
  useAutomaticFor: "使用自动：{setting}",
  useAutomatic: "自动",
  mergeDefaultLabel: "默认合并方式",
  mergeDefaultHint:
    "适用于所有没有自己方式的 Repo；可在 Repo 设置中另选。Repo 接受哪些方式由代码托管平台决定。",
  useDefault: "使用默认值",
  followUpApprovalLabel: "每个后续事项在处理前都需批准",
  followUpApprovalHint:
    "关闭（默认）：后续事项直接进入队列。开启：每个后续事项都在“问我的”中等待你的同意。关闭此项时，正在等待的后续事项也会被放行。",
  followUpDefaultLabel: "Worker 的后续事项在处理前需批准",
  followUpDefaultHint:
    "适用于所有没有自己选择的 Repo；Repo 的设置中可在“Worker”下另行选择。关闭：后续事项直接进入队列。",
  useDefaultFor: "使用默认值：{setting}",

  staleLabel: "停滞判定",
  staleFollows: { other: "遵循默认值：{count} 天" },
  staleOwn: { other: "自定义值；默认为 {count} 天。" },
  staleDefault: "所有 Repo 的默认值",
  staleOverrides: { other: "{count} 个 Repo 有自己的值，可在其设置中更改。" },
  scoreOwnOn: "开启：此 Repo 使用自己的权重，而不是默认权重。",
  weightIntro: "Gitoodo 为每个就绪的 Issue 累计分数；分数最高的 Issue 最先开始。",
  weightHint_p0: "优先级为 p0 的 Issue 所得分数。",
  weightHint_p1: "优先级为 p1 的 Issue 所得分数（无优先级时：缺陷）。",
  weightHint_p2: "优先级为 p2 的 Issue 所得分数（无优先级时：缺陷以外的一切）。",
  weightHint_p3: "优先级为 p3 或更低的 Issue 所得分数。",
  weightHint_age_per_hour: "Issue 创建后每满一小时所加的分数，以免 Issue 被搁置。",
  weightHint_boost: "带有加急标签的 Issue 额外获得的分数。",
  weightHint_release_bonus:
    "属于下一个发布版本的 Issue 额外获得的分数；没有截止日期时、以及截止日期前一天起（包括逾期）为全额。",
  weightHint_release_due_days:
    "从截止日期前这么多天起，发布加分逐渐增至全额；在此期间，该 Repo 在分配工作位时也优先。",
  weightHint_release_far_percent: "截止日期更远的发布所得发布加分的百分比。",
  weightRange: "允许：{min} 到 {max}。",
  weightInvalid: "请输入 {min} 到 {max} 之间的整数；之前的值仍会保留。",
  routeIncomplete: "请选择标签和登录名；两者都设置后规则才会保存。",
  searchGroup: "Repo · {repo}",
};

export const repoSettingsHi: Texts = {
  title: "रिपॉज़िटरी सेटिंग्स",
  open: "सेटिंग्स",
  openFor: "{repo} की सेटिंग्स",
  menu: "सेटिंग्स",
  hint: "Gitoodo इस रिपॉज़िटरी में क्या करता है। हर बदलाव तुरंत सहेजा जाता है।",
  gone: "यह रिपॉज़िटरी अब जुड़ी नहीं है।",
  loading: "सेटिंग्स लोड हो रही हैं …",
  saved: "सहेजा गया",

  sectionAutopilot: "ऑटोपायलट",
  sectionAutopilotHint:
    "क्या Gitoodo यहाँ काम करता है, किन नियमों से और किससे शुरू करता है। पहली बार लिखने से पहले एक पूर्वावलोकन दिखाता है कि क्या बदलेगा।",
  sectionMerging: "मर्ज करना",
  sectionMergingHint:
    "पूरे हुए पुल रिक्वेस्ट कैसे मर्ज होते हैं और पहले कौन-सी जाँचें हरी होनी चाहिए।",
  sectionReview: "समीक्षा",
  sectionReviewHint:
    "क्या Gitoodo मर्ज से पहले हर वर्कर पुल रिक्वेस्ट की खुद समीक्षा करता है, कितनी गहराई से और किस एजेंट के साथ।",
  sectionQuestions: "प्रश्न",
  sectionQuestionsHint: "इस रिपॉज़िटरी के प्रश्नों का उत्तर कौन देता है।",
  sectionWorkers: "वर्कर",
  sectionWorkersHint: "कोडिंग एजेंट इस रिपॉज़िटरी में कैसे काम करते हैं।",
  sectionReleases: "रिलीज़",
  sectionReleasesHint: "इस रिपॉज़िटरी की रिलीज़ की योजना कैसे बनती है।",
  sectionLocal: "स्थानीय कॉपी",
  sectionLocalHint: "वह वर्किंग कॉपी जिसे ऑटोपायलट इस रिपॉज़िटरी के लिए इस्तेमाल करता है।",
  sectionForge: "फ़ोर्ज पर",
  sectionForgeHint:
    "सुझाई गई फ़ोर्ज सेटिंग्स एक चेकलिस्ट के रूप में। अपनाने पर पहले योजना दिखती है और पुष्टि के बिना कुछ नहीं बदलता।",
  sectionOrder: "क्रम",
  sectionOrderHint: "ऑटोपायलट इस रिपॉज़िटरी में कौन-से इश्यू पहले लेता है।",
  sectionOverview: "अवलोकन",
  sectionOverviewHint: "इस रिपॉज़िटरी का इश्यू कब रुका हुआ माना जाता है।",

  mergeLabel: "मर्ज शैली",
  mergeDefaultOption: "डिफ़ॉल्ट ({style})",
  mergeFollows:
    "सभी रिपॉज़िटरी के डिफ़ॉल्ट का पालन करता है: {style}। रिपॉज़िटरी कौन-सी शैलियाँ स्वीकार करती है, यह फ़ोर्ज तय करता है।",
  mergeOwn: "इस रिपॉज़िटरी की अपनी शैली; डिफ़ॉल्ट {style} है।",
  mergeFailed: "मर्ज शैली सहेजी नहीं जा सकी।",
  targetLabel: "लक्ष्य ब्रांच",
  releaseLabel: "रिलीज़ ब्रांच",
  targetAuto: "स्वचालित: {branch}",
  targetAutoUnknown: "स्वचालित",
  releaseAuto: "स्वचालित: कोई नहीं",
  targetHint:
    "वर्कर के पुल रिक्वेस्ट यहीं जाते हैं और वर्कर इसी से शाखा बनाते हैं। स्वचालित का मतलब फ़ोर्ज की डिफ़ॉल्ट ब्रांच है।",
  releaseHint:
    "रिलीज़ इसी ब्रांच से काटे जाते हैं। स्वचालित का मतलब है कि रिपॉज़िटरी की अपनी कोई रिलीज़ ब्रांच नहीं है।",
  branchInvalid: "यह मान्य ब्रांच नाम नहीं है।",
  branchesFailed: "ब्रांच सहेजी नहीं जा सकीं।",
  targetMissing:
    "सेट की गई लक्ष्य ब्रांच “{branch}” फ़ोर्ज पर नहीं है; “{used}” इस्तेमाल हो रही है। ब्रांच बनाएँ या कोई और चुनें।",
  releaseMissing:
    "सेट की गई रिलीज़ ब्रांच “{branch}” फ़ोर्ज पर नहीं है। उसे बनाएँ या कोई और चुनें।",
  releaseMissingUsed:
    "सेट की गई रिलीज़ ब्रांच “{branch}” फ़ोर्ज पर नहीं है। रिलीज़ सेशन “{used}” से शुरू होंगे।",
  branchNoTarget:
    "फ़ोर्ज कोई डिफ़ॉल्ट ब्रांच नहीं बताता (रिपॉज़िटरी शायद खाली है)। पहला कमिट बनाएँ या लक्ष्य ब्रांच सेट करें।",
  branchNoTargetSet:
    "सेट की गई ब्रांच “{configured}” फ़ोर्ज पर मौजूद नहीं है और फ़ोर्ज कोई डिफ़ॉल्ट ब्रांच नहीं बताता। ब्रांच बनाएँ या कोई और चुनें।",
  branchForge: "फ़ोर्ज जवाब नहीं दे रहा: {why}",
  useAutomaticFor: "स्वचालित इस्तेमाल करें: {setting}",
  useAutomatic: "स्वचालित",
  mergeDefaultLabel: "डिफ़ॉल्ट मर्ज शैली",
  mergeDefaultHint:
    "हर उस रिपॉज़िटरी पर लागू होती है जिसकी अपनी शैली नहीं है; रिपॉज़िटरी की सेटिंग्स में दूसरी चुनी जा सकती है। रिपॉज़िटरी कौन-सी शैलियाँ स्वीकार करती है, यह फ़ोर्ज तय करता है।",
  useDefault: "डिफ़ॉल्ट इस्तेमाल करें",
  followUpApprovalLabel: "हर फ़ॉलो-अप पर काम से पहले मंज़ूरी दें",
  followUpApprovalHint:
    "बंद (डिफ़ॉल्ट): फ़ॉलो-अप सीधे कतार में जाते हैं। चालू: हर एक “मुझसे पूछे गए” में आपकी हाँ का इंतज़ार करता है। इसे बंद करने पर इंतज़ार कर रहे फ़ॉलो-अप भी आगे बढ़ जाते हैं।",
  followUpDefaultLabel: "वर्कर के फ़ॉलो-अप पर काम से पहले मंज़ूरी दें",
  followUpDefaultHint:
    "हर उस रिपॉज़िटरी पर लागू जिसकी अपनी पसंद नहीं है; किसी रिपॉज़िटरी की सेटिंग्स में वर्कर के तहत अलग चुना जा सकता है। बंद: फ़ॉलो-अप सीधे कतार में जाते हैं।",
  useDefaultFor: "डिफ़ॉल्ट इस्तेमाल करें: {setting}",

  staleLabel: "इसके बाद रुका हुआ",
  staleFollows: {
    one: "डिफ़ॉल्ट का पालन: {count} दिन",
    other: "डिफ़ॉल्ट का पालन: {count} दिन",
  },
  staleOwn: {
    one: "अपना मान; डिफ़ॉल्ट {count} दिन है।",
    other: "अपना मान; डिफ़ॉल्ट {count} दिन है।",
  },
  staleDefault: "सभी रिपॉज़िटरी के लिए डिफ़ॉल्ट",
  staleOverrides: {
    one: "{count} रिपॉज़िटरी का अपना मान है, जो उसकी सेटिंग्स में बदला जा सकता है।",
    other: "{count} रिपॉज़िटरी के अपने मान हैं, जो उनकी सेटिंग्स में बदले जा सकते हैं।",
  },
  scoreOwnOn: "चालू: यह रिपॉज़िटरी डिफ़ॉल्ट के बजाय अपने भार इस्तेमाल करती है।",
  weightIntro:
    "Gitoodo हर तैयार इश्यू के लिए अंक जोड़ता है; सबसे ज़्यादा अंकों वाला इश्यू पहले शुरू होता है।",
  weightHint_p0: "प्राथमिकता p0 वाले इश्यू के अंक।",
  weightHint_p1: "प्राथमिकता p1 वाले इश्यू के अंक (बिना प्राथमिकता के: बग)।",
  weightHint_p2: "प्राथमिकता p2 वाले इश्यू के अंक (बिना प्राथमिकता के: बग के अलावा सब)।",
  weightHint_p3: "प्राथमिकता p3 या उससे कम वाले इश्यू के अंक।",
  weightHint_age_per_hour: "इश्यू बनने के बाद हर पूरे घंटे के अंक, ताकि कोई इश्यू छूट न जाए।",
  weightHint_boost: "बूस्ट लेबल वाले इश्यू के अतिरिक्त अंक।",
  weightHint_release_bonus:
    "अगली रिलीज़ के इश्यू के अतिरिक्त अंक; नियत तिथि न हो तो, और तिथि से एक दिन पहले से (देरी होने पर भी) पूरे।",
  weightHint_release_due_days:
    "नियत तिथि से इतने दिन पहले से रिलीज़ बोनस पूरे मान तक बढ़ता है; इस दौरान वर्कर स्लॉट बाँटते समय भी यह रिपॉज़िटरी पहले आती है।",
  weightHint_release_far_percent: "इससे आगे नियत रिलीज़ के लिए रिलीज़ बोनस का प्रतिशत।",
  weightRange: "अनुमत: {min} से {max}।",
  weightInvalid: "कृपया {min} से {max} तक की पूर्ण संख्या दर्ज करें; पिछला मान सहेजा रहता है।",
  routeIncomplete: "लेबल और लॉगिन चुनें; दोनों सेट होते ही नियम सहेजा जाता है।",
  searchGroup: "रिपॉज़िटरी · {repo}",
};

export const repoSettingsEs: Texts = {
  title: "Ajustes del repositorio",
  open: "Ajustes",
  openFor: "Ajustes de {repo}",
  menu: "Ajustes",
  hint: "Lo que Gitoodo hace en este repositorio. Cada cambio se guarda al instante.",
  gone: "Este repositorio ya no está conectado.",
  loading: "Cargando ajustes …",
  saved: "Guardado",

  sectionAutopilot: "Piloto automático",
  sectionAutopilotHint:
    "Si Gitoodo trabaja aquí, con qué reglas y por dónde empieza. Antes de la primera escritura, una vista previa muestra lo que cambia.",
  sectionMerging: "Fusión",
  sectionMergingHint:
    "Cómo se fusionan las pull requests terminadas y qué comprobaciones deben estar en verde antes.",
  sectionReview: "Revisión",
  sectionReviewHint:
    "Si Gitoodo revisa por sí mismo cada pull request de un worker antes de fusionarla, con qué detalle y con qué agente.",
  sectionQuestions: "Preguntas",
  sectionQuestionsHint: "Quién responde las preguntas de este repositorio.",
  sectionWorkers: "Workers",
  sectionWorkersHint: "Cómo trabajan los agentes de programación en este repositorio.",
  sectionReleases: "Versiones",
  sectionReleasesHint: "Cómo se planifican las versiones de este repositorio.",
  sectionLocal: "Copia local",
  sectionLocalHint: "La copia de trabajo que usa el piloto automático para este repositorio.",
  sectionForge: "En la forja",
  sectionForgeHint:
    "Los ajustes recomendados de la forja como una lista. Adoptarlos muestra primero el plan y no cambia nada sin confirmación.",
  sectionOrder: "Orden",
  sectionOrderHint: "Qué issues toma primero el piloto automático en este repositorio.",
  sectionOverview: "Resumen",
  sectionOverviewHint: "Cuándo un issue de este repositorio cuenta como estancado.",

  mergeLabel: "Estilo de fusión",
  mergeDefaultOption: "Predeterminado ({style})",
  mergeFollows:
    "Sigue el predeterminado de todos los repositorios: {style}. Qué estilos acepta un repositorio lo decide la forja.",
  mergeOwn: "Estilo propio para este repositorio; el predeterminado es {style}.",
  mergeFailed: "No se pudo guardar el estilo de fusión.",
  targetLabel: "Rama de destino",
  releaseLabel: "Rama de release",
  targetAuto: "Automático: {branch}",
  targetAutoUnknown: "Automático",
  releaseAuto: "Automático: ninguna",
  targetHint:
    "Allí van los pull requests de los workers y de allí parten. Automático es la rama predeterminada de la forja.",
  releaseHint:
    "Los releases se cortan desde esta rama. Automático significa que el repositorio no tiene rama de release propia.",
  branchInvalid: "Ese no es un nombre de rama válido.",
  branchesFailed: "No se pudieron guardar las ramas.",
  targetMissing:
    "La rama de destino configurada «{branch}» no existe en la forja; se usa «{used}». Crea la rama o configura otra.",
  releaseMissing:
    "La rama de release configurada «{branch}» no existe en la forja. Créala o configura otra.",
  releaseMissingUsed:
    "La rama de versión configurada «{branch}» no existe en la forja. Las sesiones de versión usan «{used}».",
  branchNoTarget:
    "La forja no indica ninguna rama predeterminada (el repositorio probablemente está vacío). Haz un primer commit o configura la rama de destino.",
  branchNoTargetSet:
    "La rama configurada «{configured}» no existe en la forja y la forja no indica rama predeterminada. Crea la rama o configura otra.",
  branchForge: "La forja no responde: {why}",
  useAutomaticFor: "Usar automático: {setting}",
  useAutomatic: "Automático",
  mergeDefaultLabel: "Estilo de fusión predeterminado",
  mergeDefaultHint:
    "Se aplica a todo repositorio sin estilo propio; los ajustes de un repositorio pueden elegir otro. Qué estilos acepta un repositorio lo decide la forja.",
  useDefault: "Usar el predeterminado",
  followUpApprovalLabel: "Aprobar cada seguimiento antes de trabajar en él",
  followUpApprovalHint:
    "Desactivado (predeterminado): los seguimientos van directamente a la cola. Activado: cada uno espera tu sí en «Para mí». Al desactivarlo, los seguimientos en espera también se liberan.",
  followUpDefaultLabel: "Aprobar los seguimientos de los workers antes de trabajar en ellos",
  followUpDefaultHint:
    "Se aplica a cada repositorio sin elección propia; en los ajustes de un repositorio se puede elegir otra cosa en Workers. Desactivado: los seguimientos van directamente a la cola.",
  useDefaultFor: "Usar el predeterminado: {setting}",

  staleLabel: "Estancado tras",
  staleFollows: {
    one: "Sigue el predeterminado: {count} día",
    many: "Sigue el predeterminado: {count} de días",
    other: "Sigue el predeterminado: {count} días",
  },
  staleOwn: {
    one: "Valor propio; el predeterminado es {count} día.",
    many: "Valor propio; el predeterminado es {count} de días.",
    other: "Valor propio; el predeterminado es {count} días.",
  },
  staleDefault: "Predeterminado para todos los repositorios",
  staleOverrides: {
    one: "{count} repositorio tiene su propio valor, ajustable en sus ajustes.",
    many: "{count} de repositorios tienen su propio valor, ajustable en sus ajustes.",
    other: "{count} repositorios tienen su propio valor, ajustable en sus ajustes.",
  },
  scoreOwnOn: "Activado: este repositorio usa sus propios pesos en lugar de los predeterminados.",
  weightIntro:
    "Gitoodo suma puntos para cada issue listo; el issue con más puntos empieza primero.",
  weightHint_p0: "Puntos para un issue con prioridad p0.",
  weightHint_p1: "Puntos para un issue con prioridad p1 (sin prioridad: un error).",
  weightHint_p2: "Puntos para un issue con prioridad p2 (sin prioridad: todo salvo errores).",
  weightHint_p3: "Puntos para un issue con prioridad p3 o inferior.",
  weightHint_age_per_hour:
    "Puntos por cada hora completa desde su creación, para que ningún issue quede olvidado.",
  weightHint_boost: "Puntos extra para un issue con la etiqueta de impulso.",
  weightHint_release_bonus:
    "Puntos extra para un issue de la próxima versión; completos sin fecha de vencimiento y desde un día antes de la fecha (también si está vencida).",
  weightHint_release_due_days:
    "Desde tantos días antes del vencimiento el bono de versión crece hasta su valor completo; mientras tanto el repositorio también va primero al repartir los huecos de workers.",
  weightHint_release_far_percent:
    "Porcentaje del bono de versión para una versión que vence más adelante.",
  weightRange: "Permitido: de {min} a {max}.",
  weightInvalid: "Introduce un número entero de {min} a {max}; el valor anterior sigue guardado.",
  routeIncomplete:
    "Elige una etiqueta y un usuario; la regla se guarda cuando ambos estén puestos.",
  searchGroup: "Repositorio · {repo}",
};

export const repoSettingsAr: Texts = {
  title: "إعدادات المستودع",
  open: "الإعدادات",
  openFor: "الإعدادات: {repo}",
  menu: "الإعدادات",
  hint: "ما يفعله Gitoodo في هذا المستودع. يُحفظ كل تغيير فورًا.",
  gone: "لم يعد هذا المستودع متصلًا.",
  loading: "جارٍ تحميل الإعدادات …",
  saved: "تم الحفظ",

  sectionAutopilot: "الطيار الآلي",
  sectionAutopilotHint:
    "هل يعمل Gitoodo هنا، وبأي قواعد، وبماذا يبدأ. قبل أول كتابة تعرض معاينة ما سيتغير.",
  sectionMerging: "الدمج",
  sectionMergingHint: "كيف تُدمج طلبات السحب المكتملة وأي فحوصات يجب أن تنجح أولًا.",
  sectionReview: "المراجعة",
  sectionReviewHint: "هل يراجع Gitoodo بنفسه كل طلب سحب من عامل قبل الدمج، وبأي عمق، وبأي وكيل.",
  sectionQuestions: "الأسئلة",
  sectionQuestionsHint: "من يجيب عن أسئلة هذا المستودع.",
  sectionWorkers: "العاملون",
  sectionWorkersHint: "كيف يعمل وكلاء البرمجة في هذا المستودع.",
  sectionReleases: "الإصدارات",
  sectionReleasesHint: "كيف تُخطط إصدارات هذا المستودع.",
  sectionLocal: "النسخة المحلية",
  sectionLocalHint: "نسخة العمل التي يستخدمها الطيار الآلي لهذا المستودع.",
  sectionForge: "على منصة الاستضافة",
  sectionForgeHint:
    "إعدادات المنصة الموصى بها في قائمة تحقق واحدة. يعرض الاعتماد الخطة أولًا ولا يغيّر شيئًا دون تأكيد.",
  sectionOrder: "الترتيب",
  sectionOrderHint: "أي المشكلات يأخذها الطيار الآلي أولًا في هذا المستودع.",
  sectionOverview: "النظرة العامة",
  sectionOverviewHint: "متى تُعد مشكلة في هذا المستودع متوقفة.",

  mergeLabel: "أسلوب الدمج",
  mergeDefaultOption: "الافتراضي ({style})",
  mergeFollows:
    "يتبع الافتراضي لكل المستودعات: {style}. المنصة هي التي تحدد الأساليب التي يقبلها المستودع.",
  mergeOwn: "أسلوب خاص بهذا المستودع؛ الافتراضي هو {style}.",
  mergeFailed: "تعذّر حفظ أسلوب الدمج.",
  targetLabel: "الفرع الهدف",
  releaseLabel: "فرع الإصدار",
  targetAuto: "تلقائي: {branch}",
  targetAutoUnknown: "تلقائي",
  releaseAuto: "تلقائي: لا يوجد",
  targetHint:
    "إليه تذهب طلبات السحب الخاصة بالعمّال ومنه يتفرّعون. التلقائي هو الفرع الافتراضي في المنصّة.",
  releaseHint: "تُقتطع الإصدارات من هذا الفرع. التلقائي يعني أنّ المستودع ليس له فرع إصدار خاص.",
  branchInvalid: "هذا ليس اسم فرع صالحًا.",
  branchesFailed: "تعذّر حفظ الفروع.",
  targetMissing:
    "الفرع الهدف المحدّد «{branch}» غير موجود في المنصّة؛ يُستخدم «{used}». أنشئ الفرع أو حدّد فرعًا آخر.",
  releaseMissing: "فرع الإصدار المحدّد «{branch}» غير موجود في المنصّة. أنشئه أو حدّد فرعًا آخر.",
  releaseMissingUsed:
    "فرع الإصدار المحدّد «{branch}» غير موجود في المنصّة. تبدأ جلسات الإصدار من «{used}».",
  branchNoTarget:
    "لا تذكر المنصّة فرعًا افتراضيًا (المستودع فارغ على الأرجح). أنشئ أول إيداع أو حدّد الفرع الهدف.",
  branchNoTargetSet:
    "الفرع المحدّد «{configured}» غير موجود في المنصّة ولا تذكر المنصّة فرعًا افتراضيًا. أنشئ الفرع أو حدّد فرعًا آخر.",
  branchForge: "المنصّة لا تستجيب: {why}",
  useAutomaticFor: "استخدام التلقائي: {setting}",
  useAutomatic: "تلقائي",
  mergeDefaultLabel: "أسلوب الدمج الافتراضي",
  mergeDefaultHint:
    "ينطبق على كل مستودع ليس له أسلوب خاص؛ ويمكن اختيار غيره في إعدادات المستودع. المنصة هي التي تحدد الأساليب التي يقبلها المستودع.",
  useDefault: "استخدام الافتراضي",
  followUpApprovalLabel: "الموافقة على كل متابعة قبل العمل عليها",
  followUpApprovalHint:
    "متوقف (افتراضيًا): تدخل المتابعات قائمة الانتظار مباشرة. مفعّل: تنتظر كل متابعة موافقتك في «أسئلة لي». وعند الإيقاف تُطلق المتابعات المنتظرة أيضًا.",
  followUpDefaultLabel: "الموافقة على متابعات العمّال قبل العمل عليها",
  followUpDefaultHint:
    "ينطبق على كل مستودع ليس له اختيار خاص؛ ويمكن اختيار غير ذلك في إعدادات المستودع ضمن العمّال. متوقف: تدخل المتابعات قائمة الانتظار مباشرة.",
  useDefaultFor: "استخدام الافتراضي: {setting}",

  staleLabel: "متوقفة بعد",
  staleFollows: {
    zero: "يتبع الافتراضي: {count} يوم",
    one: "يتبع الافتراضي: يوم واحد",
    two: "يتبع الافتراضي: يومان",
    few: "يتبع الافتراضي: {count} أيام",
    many: "يتبع الافتراضي: {count} يومًا",
    other: "يتبع الافتراضي: {count} يوم",
  },
  staleOwn: {
    zero: "قيمة خاصة؛ الافتراضي {count} يوم.",
    one: "قيمة خاصة؛ الافتراضي يوم واحد.",
    two: "قيمة خاصة؛ الافتراضي يومان.",
    few: "قيمة خاصة؛ الافتراضي {count} أيام.",
    many: "قيمة خاصة؛ الافتراضي {count} يومًا.",
    other: "قيمة خاصة؛ الافتراضي {count} يوم.",
  },
  staleDefault: "الافتراضي لكل المستودعات",
  staleOverrides: {
    zero: "لا مستودع له قيمة خاصة.",
    one: "مستودع واحد له قيمة خاصة، تُضبط في إعداداته.",
    two: "مستودعان لهما قيمة خاصة، تُضبط في إعداداتهما.",
    few: "{count} مستودعات لها قيمة خاصة، تُضبط في إعداداتها.",
    many: "{count} مستودعًا لها قيمة خاصة، تُضبط في إعداداتها.",
    other: "{count} مستودع لها قيمة خاصة، تُضبط في إعداداتها.",
  },
  scoreOwnOn: "مفعّل: يستخدم هذا المستودع أوزانه الخاصة بدل الأوزان الافتراضية.",
  weightIntro: "يجمع Gitoodo نقاطًا لكل مشكلة جاهزة؛ تبدأ المشكلة ذات النقاط الأكثر أولًا.",
  weightHint_p0: "نقاط مشكلة بالأولوية p0.",
  weightHint_p1: "نقاط مشكلة بالأولوية p1 (بلا أولوية: خطأ).",
  weightHint_p2: "نقاط مشكلة بالأولوية p2 (بلا أولوية: كل ما عدا الأخطاء).",
  weightHint_p3: "نقاط مشكلة بالأولوية p3 أو أدنى.",
  weightHint_age_per_hour: "نقاط لكل ساعة كاملة منذ إنشاء المشكلة، كي لا تبقى مشكلة منسية.",
  weightHint_boost: "نقاط إضافية لمشكلة تحمل وسم التعزيز.",
  weightHint_release_bonus:
    "نقاط إضافية لمشكلة من الإصدار التالي؛ كاملة دون تاريخ استحقاق ومن يوم قبل التاريخ (وكذلك عند التأخر).",
  weightHint_release_due_days:
    "من هذا العدد من الأيام قبل تاريخ الاستحقاق تنمو مكافأة الإصدار حتى قيمتها الكاملة؛ وخلالها يتقدّم المستودع أيضًا عند توزيع أماكن العمّال.",
  weightHint_release_far_percent: "نسبة مكافأة الإصدار لإصدار يحين موعده بعد ذلك.",
  weightRange: "المسموح: من {min} إلى {max}.",
  weightInvalid: "أدخل عددًا صحيحًا من {min} إلى {max}؛ تبقى القيمة السابقة محفوظة.",
  routeIncomplete: "اختر وسمًا واسم مستخدم؛ تُحفظ القاعدة بمجرد تعيين الاثنين.",
  searchGroup: "المستودع · {repo}",
};
