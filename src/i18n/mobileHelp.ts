import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Help and feedback in the phone app (#2116, src/mobile/HelpView.tsx, FeedbackView.tsx), loaded only when
 * one of them opens. `{name}` marks a label of the phone app (`mobile` namespace) that the view
 * fills in, so the help never quotes a stale label. What the desktop's guide says the same way
 * (`guide.introLead`, `guide.introLedger`) the help shows from there.
 */
export const mobileHelp = defineMessages({
  de: {
    title: "Hilfe",
    whatTitle: "Was die App kann",
    can: "Hier liest du, was auf dich wartet: Fragen, Aufgaben und Freigaben. Du beantwortest Fragen, kommentierst, hakst Aufgaben ab, schließt Issues, stellst etwas auf später und schaltest den Autopiloten eines Repositorys an oder auf Pause.",
    cannot:
      "Nur am Rechner: Einstellungen, Konten und Tokens, Transkripte der Sitzungen, Fragen weiterleiten und zurückgestellte Fragen zurückholen.",
    network:
      "Das Smartphone spricht nur mit deinem Rechner im selben WLAN oder lokalen Netz, und nur, solange Gitoodo dort läuft. Antworten gehen über Gitoodo auf dem Rechner an die Forge: Das Smartphone selbst hat keinen Zugang zur Forge und keine Tokens.",
    termsTitle: "Begriffe",
    termQuestion: "Frage",
    termQuestionText:
      "Ein Agent oder eine Person braucht deine Entscheidung. Eine Fragenkarte hat Optionen, die empfohlene ist markiert; ohne Karte antwortest du mit einem Kommentar.",
    termTask: "Aufgabe",
    termTaskText:
      "Etwas, das du selbst erledigst, oft mit Checkliste. {done} meldet sie fertig, {handBack} gibt sie mit einer Notiz an den Orchestrator zurück.",
    termApproval: "Freigabe",
    termApprovalText:
      "Ein Issue oder Pull Request von jemandem ohne Schreibrecht wartet auf dein Ja, bevor Gitoodo damit arbeitet.",
    termLaterText:
      "Blendet eine Frage für eine Stunde, bis morgen früh oder eine Woche aus, auf dem Smartphone und am Rechner. Vorher zurückholen kannst du sie nur am Rechner.",
    termAutopilot: "Autopilot",
    termAutopilotText:
      "Der Schalter jedes Repositorys unter {repositories}: an, dann arbeitet Gitoodo seine Issues ab; pausiert, dann startet keine neue Sitzung, laufende enden normal. Fragen aus pausierten Repositorys stehen eingeklappt am Ende der Liste.",
    gesturesTitle: "Gesten",
    gestureTap: "Tippe auf einen Eintrag, um ihn zu öffnen und zu beantworten.",
    gesturePull:
      "Zieh die Liste oben nach unten, um sie sofort zu aktualisieren. Sonst fragt die App alle paar Sekunden selbst nach, solange sie offen ist.",
    gestureBack:
      "Die Zurück-Geste oder die Zurück-Taste schließt einen offenen Eintrag oder dieses Blatt, ohne die App zu verlassen.",
    gestureMenu:
      "Die drei Punkte oben rechts öffnen die Einstellungen mit Mitteilungen, Hilfe, Feedback und Entkoppeln.",
    pairTitle: "Koppeln und entkoppeln",
    pairOnce:
      "Gekoppelt wird einmal. Danach ist jede Anfrage Ende-zu-Ende verschlüsselt, und der Schlüssel bleibt auf diesem Smartphone.",
    unpairText:
      "{unpair} steht in den Einstellungen ganz unten. Am Rechner entkoppelst du ein Smartphone unter Einstellungen → Benachrichtigungen & Feedback → Smartphone mit {remove}; danach kann es nichts mehr lesen oder beantworten.",
    notifyTitle: "Mitteilungen einrichten",
    notifyApp:
      "Tippe in den Einstellungen bei {row} auf {on} und erlaube Mitteilungen, wenn das Smartphone fragt.",
    notifyDeniedText:
      "Hast du sie abgelehnt, schaltest du sie mit {open} in den Systemeinstellungen wieder ein.",
    notifyWeb:
      "Im Browser gibt es keine Mitteilungen: Die Seite aktualisiert sich nur, solange sie offen ist. Mit Ton meldet sich die Gitoodo-App aus dem App Store oder von Google Play.",
    feedbackTitle: "Feedback",
    feedbackText:
      "Etwas klappt nicht oder fehlt dir? {feedback} in den Einstellungen schickt uns eine Nachricht über Gitoodo auf deinem Rechner.",

    reportLead:
      "Schreib uns, was nicht klappt oder was dir fehlt. Gitoodo auf deinem Rechner schickt es privat an das Gitoodo-Team; veröffentlicht wird nichts.",
    reportCategory: "Worum geht es? (optional)",
    reportProblem: "Problem melden",
    reportIdea: "Idee vorschlagen",
    reportOther: "Sonstiges",
    reportText: "Deine Nachricht",
    reportShort: "Bitte keine Tokens, Adressen oder Inhalte von Fragen eintragen.",
    reportEmail: "E-Mail-Adresse für eine Antwort (optional)",
    reportEmailInvalid: "Bitte eine gültige E-Mail-Adresse eingeben.",
    reportFacts:
      "Mitgeschickt werden nur {facts} und die Version von Gitoodo auf dem Rechner. Keine Fragen, Repos, Konten oder Tokens.",
    reportFactsApp: "App-Version {version}, {system}",
    reportFactsBrowser: "Browser auf {system}",
    reportSystemOther: "anderem System",
    reportSend: "Senden",
    reportThanks: "Danke! Deine Nachricht ist angekommen. Referenz: {reference}",
    reportQueued: "Gitoodo auf dem Rechner sendet sie, sobald er wieder online ist.",
    reportCooldown: "Bitte warte noch {seconds} Sekunden bis zur nächsten Nachricht.",
    reportFailed: "Das Senden hat nicht geklappt. Dein Text bleibt erhalten.",
    reportTooLong: "Die Nachricht ist zu lang (höchstens {max} Zeichen).",
    reportAnother: "Weitere Nachricht",
  },
  en: {
    title: "Help",
    whatTitle: "What the app does",
    can: "Here you read what waits for you: questions, tasks and approvals. You answer questions, comment, tick off tasks, close issues, put things off until later and switch a repository's autopilot on or to paused.",
    cannot:
      "Only on the computer: settings, accounts and tokens, session transcripts, forwarding a question and bringing back a snoozed one.",
    network:
      "The phone talks only to your computer in the same Wi-Fi or local network, and only while Gitoodo runs there. Answers go to the forge through Gitoodo on the computer: the phone itself has no access to the forge and no tokens.",
    termsTitle: "Terms",
    termQuestion: "Question",
    termQuestionText:
      "An agent or a person needs your decision. A question card has options, the recommended one marked; without a card you answer with a comment.",
    termTask: "Task",
    termTaskText:
      "Something you do yourself, often with a checklist. {done} reports it finished, {handBack} gives it back to the orchestrator with a note.",
    termApproval: "Approval",
    termApprovalText:
      "An issue or pull request by someone without write access waits for your yes before Gitoodo works on it.",
    termLaterText:
      "Hides a question for an hour, until tomorrow morning or for a week, on the phone and on the computer. Only the computer brings it back earlier.",
    termAutopilot: "Autopilot",
    termAutopilotText:
      "Each repository's switch under {repositories}: on, and Gitoodo works through its issues; paused, and no new session starts while running ones finish normally. Questions from paused repositories sit folded at the end of the list.",
    gesturesTitle: "Gestures",
    gestureTap: "Tap an entry to open and answer it.",
    gesturePull:
      "Pull the list down from the top to refresh it at once. Otherwise the app checks by itself every few seconds while it is open.",
    gestureBack:
      "The back gesture or the back button closes an open entry or this sheet without leaving the app.",
    gestureMenu:
      "The three dots at the top right open the settings with notifications, help, feedback and unpairing.",
    pairTitle: "Pairing and unpairing",
    pairOnce:
      "You pair once. After that every request is end-to-end encrypted, and the key stays on this phone.",
    unpairText:
      "{unpair} is at the bottom of the settings. On the computer you unpair a phone under Settings → Notifications & feedback → Phone with {remove}; after that it can no longer read or answer anything.",
    notifyTitle: "Setting up notifications",
    notifyApp:
      "In the settings, tap {on} next to {row} and allow notifications when the phone asks.",
    notifyDeniedText:
      "If you declined them, {open} lets you switch them on in the system settings.",
    notifyWeb:
      "There are no notifications in the browser: the page refreshes only while it is open. The Gitoodo app from the App Store or Google Play alerts you with a sound.",
    feedbackTitle: "Feedback",
    feedbackText:
      "Something does not work or is missing? {feedback} in the settings sends us a message through Gitoodo on your computer.",

    reportLead:
      "Tell us what does not work or what you miss. Gitoodo on your computer sends it privately to the Gitoodo team; nothing is published.",
    reportCategory: "What is it about? (optional)",
    reportProblem: "Report a problem",
    reportIdea: "Suggest an idea",
    reportOther: "Other",
    reportText: "Your message",
    reportShort: "Please leave out tokens, addresses and the content of questions.",
    reportEmail: "Email address for a reply (optional)",
    reportEmailInvalid: "Please enter a valid email address.",
    reportFacts:
      "Only {facts} and the version of Gitoodo on the computer are sent along. No questions, repos, accounts or tokens.",
    reportFactsApp: "app version {version}, {system}",
    reportFactsBrowser: "browser on {system}",
    reportSystemOther: "another system",
    reportSend: "Send",
    reportThanks: "Thank you! Your message arrived. Reference: {reference}",
    reportQueued: "Gitoodo on the computer sends it as soon as it is online again.",
    reportCooldown: "Please wait {seconds} more seconds before the next message.",
    reportFailed: "Sending did not work. Your text is kept.",
    reportTooLong: "The message is too long (at most {max} characters).",
    reportAnother: "Another message",
  },
});

type Texts = Translation["mobileHelp"];

export const mobileHelpZhHans: Texts = {
  title: "帮助",
  whatTitle: "这个应用能做什么",
  can: "在这里查看等待你处理的内容：问题、任务和审批。你可以回答问题、发表评论、勾选任务、关闭 Issue、稍后再处理，以及打开或暂停某个 Repo 的自动驾驶。",
  cannot: "只能在电脑上进行：设置、账户和令牌、会话记录、转发问题以及恢复已推迟的问题。",
  network:
    "手机只与同一 Wi-Fi 或局域网中的电脑通信，而且只在 Gitoodo 在那里运行时。回答经由电脑上的 Gitoodo 发送到代码托管平台：手机本身无法访问代码托管平台，也没有令牌。",
  termsTitle: "术语",
  termQuestion: "问题",
  termQuestionText:
    "某个代理或某个人需要你做决定。问题卡片提供选项，推荐的选项已标出；没有卡片时，你用评论回答。",
  termTask: "任务",
  termTaskText:
    "需要你亲自完成的事情，通常带有清单。{done}表示完成，{handBack}会附上备注把它交回给编排器。",
  termApproval: "审批",
  termApprovalText: "没有写入权限的人提交的 Issue 或 pull request 需要你同意后，Gitoodo 才会处理。",
  termLaterText:
    "将问题隐藏一小时、到明天早上或一周，在手机和电脑上都生效。只有在电脑上才能提前恢复。",
  termAutopilot: "自动驾驶",
  termAutopilotText:
    "{repositories}中每个 Repo 的开关：打开时 Gitoodo 会处理它的 Issue；暂停时不会启动新会话，正在运行的会正常结束。已暂停 Repo 的问题折叠在列表末尾。",
  gesturesTitle: "手势",
  gestureTap: "点按条目即可打开并回答。",
  gesturePull: "在列表顶部向下拉可立即刷新。否则应用打开时会每隔几秒自动检查。",
  gestureBack: "返回手势或返回键会关闭打开的条目或此面板，而不会退出应用。",
  gestureMenu: "右上角的三个点会打开设置，其中有通知、帮助、反馈和取消配对。",
  pairTitle: "配对与取消配对",
  pairOnce: "只需配对一次。之后每个请求都经过端到端加密，密钥保留在这部手机上。",
  unpairText:
    "{unpair}位于设置的最下方。在电脑上，可在 设置 → 通知与反馈 → 手机 中用{remove}取消配对；之后该手机将无法再读取或回答任何内容。",
  notifyTitle: "设置通知",
  notifyApp: "在设置中，点按{row}旁的{on}，并在手机询问时允许通知。",
  notifyDeniedText: "如果你拒绝了通知，可以用{open}在系统设置中重新打开。",
  notifyWeb:
    "浏览器中没有通知：页面只在打开时刷新。来自 App Store 或 Google Play 的 Gitoodo 应用会用声音提醒你。",
  feedbackTitle: "反馈",
  feedbackText:
    "有什么不好用或缺少的功能？设置中的{feedback}会通过你电脑上的 Gitoodo 给我们发送消息。",

  reportLead:
    "告诉我们哪里不好用或你还缺少什么。你电脑上的 Gitoodo 会把它私下发送给 Gitoodo 团队，不会公开。",
  reportCategory: "关于什么？（可选）",
  reportProblem: "报告问题",
  reportIdea: "提出建议",
  reportOther: "其他",
  reportText: "你的消息",
  reportShort: "请不要填写令牌、地址或问题的内容。",
  reportEmail: "用于回复的邮箱地址（可选）",
  reportEmailInvalid: "请输入有效的邮箱地址。",
  reportFacts: "随附发送的只有 {facts} 以及电脑上 Gitoodo 的版本。不含问题、Repo、账户或令牌。",
  reportFactsApp: "应用版本 {version}、{system}",
  reportFactsBrowser: "{system} 上的浏览器",
  reportSystemOther: "其他系统",
  reportSend: "发送",
  reportThanks: "谢谢！你的消息已送达。编号：{reference}",
  reportQueued: "电脑上的 Gitoodo 会在重新联网后发送。",
  reportCooldown: "请再等 {seconds} 秒后发送下一条消息。",
  reportFailed: "发送失败。你的文字已保留。",
  reportTooLong: "消息太长（最多 {max} 个字符）。",
  reportAnother: "再写一条",
};

export const mobileHelpHi: Texts = {
  title: "मदद",
  whatTitle: "यह ऐप क्या कर सकता है",
  can: "यहाँ आप देखते हैं कि आपका क्या इंतज़ार कर रहा है: सवाल, काम और मंज़ूरियाँ। आप सवालों के जवाब देते हैं, टिप्पणी करते हैं, काम पूरे करते हैं, इश्यू बंद करते हैं, किसी चीज़ को बाद के लिए टालते हैं और किसी रिपॉज़िटरी का ऑटोपायलट चालू या रोकते हैं।",
  cannot:
    "सिर्फ़ कंप्यूटर पर: सेटिंग्स, खाते और टोकन, सेशन के ट्रांसक्रिप्ट, सवाल आगे भेजना और टाले गए सवाल वापस लाना।",
  network:
    "फ़ोन सिर्फ़ उसी Wi-Fi या लोकल नेटवर्क में आपके कंप्यूटर से बात करता है, और तभी जब वहाँ Gitoodo चल रहा हो। जवाब कंप्यूटर पर Gitoodo के ज़रिए फ़ोर्ज तक जाते हैं: फ़ोन के पास खुद फ़ोर्ज की पहुँच या टोकन नहीं होते।",
  termsTitle: "शब्द",
  termQuestion: "सवाल",
  termQuestionText:
    "किसी एजेंट या व्यक्ति को आपका फ़ैसला चाहिए। सवाल कार्ड में विकल्प होते हैं, सुझाया गया विकल्प चिह्नित होता है; कार्ड न हो तो आप टिप्पणी से जवाब देते हैं।",
  termTask: "काम",
  termTaskText:
    "कुछ ऐसा जो आप खुद करते हैं, अक्सर चेकलिस्ट के साथ। {done} उसे पूरा बताता है, {handBack} उसे एक नोट के साथ ऑर्केस्ट्रेटर को लौटाता है।",
  termApproval: "मंज़ूरी",
  termApprovalText:
    "बिना लिखने की अनुमति वाले किसी व्यक्ति का इश्यू या pull request, Gitoodo के उस पर काम करने से पहले आपकी हाँ का इंतज़ार करता है।",
  termLaterText:
    "किसी सवाल को एक घंटे, कल सुबह तक या एक हफ़्ते के लिए छिपाता है, फ़ोन और कंप्यूटर दोनों पर। पहले वापस सिर्फ़ कंप्यूटर पर लाया जा सकता है।",
  termAutopilot: "ऑटोपायलट",
  termAutopilotText:
    "{repositories} में हर रिपॉज़िटरी का स्विच: चालू होने पर Gitoodo उसके इश्यू पूरे करता है; रुका होने पर कोई नया सेशन शुरू नहीं होता और चल रहे सेशन सामान्य रूप से खत्म होते हैं। रुकी हुई रिपॉज़िटरी के सवाल सूची के अंत में सिमटे रहते हैं।",
  gesturesTitle: "जेस्चर",
  gestureTap: "किसी प्रविष्टि को खोलने और जवाब देने के लिए उस पर टैप करें।",
  gesturePull:
    "सूची को ऊपर से नीचे खींचें, ताकि वह तुरंत ताज़ा हो जाए। वरना ऐप खुला रहने पर हर कुछ सेकंड में खुद जाँच करता है।",
  gestureBack:
    "वापस जाने का जेस्चर या बैक बटन खुली प्रविष्टि या इस शीट को बंद करता है, ऐप छोड़े बिना।",
  gestureMenu:
    "ऊपर दाईं ओर के तीन बिंदु सेटिंग्स खोलते हैं, जिनमें सूचनाएँ, मदद, फ़ीडबैक और अनपेयर करना है।",
  pairTitle: "पेयर और अनपेयर करना",
  pairOnce:
    "पेयर एक बार किया जाता है। उसके बाद हर अनुरोध एंड-टू-एंड एन्क्रिप्टेड होता है, और कुंजी इसी फ़ोन पर रहती है।",
  unpairText:
    "{unpair} सेटिंग्स में सबसे नीचे है। कंप्यूटर पर आप सेटिंग्स → सूचनाएँ और फ़ीडबैक → फ़ोन में {remove} से किसी फ़ोन को अनपेयर करते हैं; उसके बाद वह कुछ भी पढ़ या जवाब नहीं दे सकता।",
  notifyTitle: "सूचनाएँ सेट करना",
  notifyApp: "सेटिंग्स में {row} के पास {on} पर टैप करें और फ़ोन पूछे तो सूचनाओं की अनुमति दें।",
  notifyDeniedText:
    "अगर आपने उन्हें मना कर दिया था, तो {open} से सिस्टम सेटिंग्स में उन्हें फिर चालू करें।",
  notifyWeb:
    "ब्राउज़र में सूचनाएँ नहीं होतीं: पेज सिर्फ़ खुला रहने पर ताज़ा होता है। App Store या Google Play का Gitoodo ऐप आपको आवाज़ के साथ सूचित करता है।",
  feedbackTitle: "फ़ीडबैक",
  feedbackText:
    "कुछ काम नहीं कर रहा या कुछ कमी है? सेटिंग्स में {feedback} आपके कंप्यूटर पर Gitoodo के ज़रिए हमें संदेश भेजता है।",

  reportLead:
    "हमें बताएँ कि क्या काम नहीं कर रहा या आपको क्या चाहिए। आपके कंप्यूटर पर Gitoodo इसे निजी तौर पर Gitoodo टीम को भेजता है; कुछ भी सार्वजनिक नहीं होता।",
  reportCategory: "किस बारे में है? (वैकल्पिक)",
  reportProblem: "समस्या बताएँ",
  reportIdea: "सुझाव दें",
  reportOther: "अन्य",
  reportText: "आपका संदेश",
  reportShort: "कृपया टोकन, पते या सवालों की सामग्री न लिखें।",
  reportEmail: "जवाब के लिए ईमेल पता (वैकल्पिक)",
  reportEmailInvalid: "कृपया एक मान्य ईमेल पता लिखें।",
  reportFacts:
    "साथ में सिर्फ़ {facts} और कंप्यूटर पर Gitoodo का संस्करण भेजा जाता है। कोई सवाल, रिपॉज़िटरी, खाते या टोकन नहीं।",
  reportFactsApp: "ऐप संस्करण {version}, {system}",
  reportFactsBrowser: "{system} पर ब्राउज़र",
  reportSystemOther: "दूसरा सिस्टम",
  reportSend: "भेजें",
  reportThanks: "धन्यवाद! आपका संदेश पहुँच गया। संदर्भ: {reference}",
  reportQueued: "कंप्यूटर पर Gitoodo इसे फिर से ऑनलाइन होते ही भेज देगा।",
  reportCooldown: "अगले संदेश से पहले कृपया {seconds} सेकंड और रुकें।",
  reportFailed: "भेजना नहीं हो पाया। आपका लिखा हुआ सुरक्षित है।",
  reportTooLong: "संदेश बहुत लंबा है (अधिकतम {max} अक्षर)।",
  reportAnother: "एक और संदेश",
};

export const mobileHelpEs: Texts = {
  title: "Ayuda",
  whatTitle: "Qué hace la app",
  can: "Aquí ves lo que te espera: preguntas, tareas y aprobaciones. Respondes preguntas, comentas, marcas tareas, cierras issues, dejas algo para más tarde y activas o pausas el piloto automático de un repositorio.",
  cannot:
    "Solo en el ordenador: ajustes, cuentas y tokens, transcripciones de sesiones, reenviar una pregunta y recuperar una pospuesta.",
  network:
    "El móvil solo habla con tu ordenador en la misma Wi-Fi o red local, y solo mientras Gitoodo se ejecuta allí. Las respuestas llegan a la forja a través de Gitoodo en el ordenador: el móvil no tiene acceso a la forja ni tokens.",
  termsTitle: "Términos",
  termQuestion: "Pregunta",
  termQuestionText:
    "Un agente o una persona necesita tu decisión. Una tarjeta de pregunta tiene opciones, con la recomendada marcada; sin tarjeta respondes con un comentario.",
  termTask: "Tarea",
  termTaskText:
    "Algo que haces tú, a menudo con una lista de comprobación. {done} la da por terminada, {handBack} la devuelve al orquestador con una nota.",
  termApproval: "Aprobación",
  termApprovalText:
    "Un issue o pull request de alguien sin permiso de escritura espera tu sí antes de que Gitoodo trabaje en él.",
  termLaterText:
    "Oculta una pregunta durante una hora, hasta mañana por la mañana o una semana, en el móvil y en el ordenador. Solo el ordenador la recupera antes.",
  termAutopilot: "Piloto automático",
  termAutopilotText:
    "El interruptor de cada repositorio en {repositories}: activado, Gitoodo resuelve sus issues; en pausa, no empieza ninguna sesión nueva y las que están en curso terminan con normalidad. Las preguntas de repositorios en pausa quedan plegadas al final de la lista.",
  gesturesTitle: "Gestos",
  gestureTap: "Toca una entrada para abrirla y responderla.",
  gesturePull:
    "Desliza la lista hacia abajo desde arriba para actualizarla al momento. Si no, la app consulta sola cada pocos segundos mientras está abierta.",
  gestureBack:
    "El gesto o el botón de volver cierra una entrada abierta o esta hoja sin salir de la app.",
  gestureMenu:
    "Los tres puntos de arriba a la derecha abren los ajustes con notificaciones, ayuda, comentarios y desvincular.",
  pairTitle: "Vincular y desvincular",
  pairOnce:
    "Se vincula una sola vez. Después, cada solicitud va cifrada de extremo a extremo y la clave se queda en este móvil.",
  unpairText:
    "{unpair} está al final de los ajustes. En el ordenador desvinculas un móvil en Ajustes → Notificaciones y comentarios → Móvil con {remove}; después ya no puede leer ni responder nada.",
  notifyTitle: "Configurar notificaciones",
  notifyApp:
    "En los ajustes, toca {on} junto a {row} y permite las notificaciones cuando el móvil lo pregunte.",
  notifyDeniedText:
    "Si las rechazaste, con {open} las vuelves a activar en los ajustes del sistema.",
  notifyWeb:
    "En el navegador no hay notificaciones: la página solo se actualiza mientras está abierta. La app Gitoodo de App Store o Google Play te avisa con sonido.",
  feedbackTitle: "Comentarios",
  feedbackText:
    "¿Algo no funciona o te falta algo? {feedback} en los ajustes nos envía un mensaje a través de Gitoodo en tu ordenador.",

  reportLead:
    "Cuéntanos qué no funciona o qué echas de menos. Gitoodo en tu ordenador lo envía en privado al equipo de Gitoodo; no se publica nada.",
  reportCategory: "¿De qué se trata? (opcional)",
  reportProblem: "Informar de un problema",
  reportIdea: "Proponer una idea",
  reportOther: "Otro",
  reportText: "Tu mensaje",
  reportShort: "No incluyas tokens, direcciones ni el contenido de preguntas.",
  reportEmail: "Correo para una respuesta (opcional)",
  reportEmailInvalid: "Introduce una dirección de correo válida.",
  reportFacts:
    "Solo se envían {facts} y la versión de Gitoodo en el ordenador. Ni preguntas, ni repos, ni cuentas, ni tokens.",
  reportFactsApp: "la versión de la app {version}, {system}",
  reportFactsBrowser: "el navegador en {system}",
  reportSystemOther: "otro sistema",
  reportSend: "Enviar",
  reportThanks: "¡Gracias! Tu mensaje ha llegado. Referencia: {reference}",
  reportQueued: "Gitoodo en el ordenador lo enviará en cuanto vuelva a tener conexión.",
  reportCooldown: "Espera {seconds} segundos más antes del siguiente mensaje.",
  reportFailed: "No se pudo enviar. Tu texto se conserva.",
  reportTooLong: "El mensaje es demasiado largo (como máximo {max} caracteres).",
  reportAnother: "Otro mensaje",
};

export const mobileHelpAr: Texts = {
  title: "المساعدة",
  whatTitle: "ما يفعله التطبيق",
  can: "هنا ترى ما ينتظرك: الأسئلة والمهام والموافقات. تجيب عن الأسئلة وتعلّق وتؤشّر على المهام وتغلق المشكلات وتؤجّل أمرًا إلى وقت لاحق وتشغّل الطيار الآلي لمستودع أو توقفه مؤقتًا.",
  cannot:
    "على الكمبيوتر فقط: الإعدادات والحسابات والرموز المميزة ونصوص الجلسات وإعادة توجيه سؤال واستعادة سؤال مؤجَّل.",
  network:
    "يتواصل الهاتف فقط مع الكمبيوتر في شبكة Wi-Fi أو الشبكة المحلية نفسها، وفقط ما دام Gitoodo يعمل هناك. تصل الإجابات إلى منصة الشيفرة عبر Gitoodo على الكمبيوتر: لا يملك الهاتف نفسه وصولًا إلى منصة الشيفرة ولا رموزًا مميزة.",
  termsTitle: "المصطلحات",
  termQuestion: "سؤال",
  termQuestionText:
    "يحتاج وكيل أو شخص إلى قرارك. لبطاقة السؤال خيارات، والخيار الموصى به مميَّز؛ ومن دون بطاقة تجيب بتعليق.",
  termTask: "مهمة",
  termTaskText:
    "شيء تنجزه بنفسك، غالبًا مع قائمة تحقق. {done} يعلن انتهاءها، و{handBack} يعيدها إلى المنسّق مع ملاحظة.",
  termApproval: "موافقة",
  termApprovalText:
    "تنتظر مشكلة أو طلب سحب من شخص بلا صلاحية كتابة موافقتك قبل أن يعمل عليه Gitoodo.",
  termLaterText:
    "يُخفي سؤالًا لساعة أو حتى صباح الغد أو لأسبوع، على الهاتف وعلى الكمبيوتر. لا يستعيده قبل ذلك إلا الكمبيوتر.",
  termAutopilot: "الطيار الآلي",
  termAutopilotText:
    "مفتاح كل مستودع في {repositories}: عند التشغيل يعالج Gitoodo المشكلات الخاصة به؛ وعند الإيقاف المؤقت لا تبدأ جلسة جديدة وتنتهي الجارية بشكل طبيعي. تظهر أسئلة المستودعات الموقوفة مطويّة في آخر القائمة.",
  gesturesTitle: "الإيماءات",
  gestureTap: "انقر على إدخال لفتحه والإجابة عنه.",
  gesturePull:
    "اسحب القائمة من الأعلى إلى الأسفل لتحديثها فورًا. وإلا يتحقق التطبيق بنفسه كل بضع ثوانٍ ما دام مفتوحًا.",
  gestureBack: "تغلق إيماءة الرجوع أو زر الرجوع الإدخال المفتوح أو هذه الورقة دون مغادرة التطبيق.",
  gestureMenu:
    "تفتح النقاط الثلاث أعلى اليمين الإعدادات، وفيها الإشعارات والمساعدة والملاحظات وإلغاء الربط.",
  pairTitle: "الربط وإلغاء الربط",
  pairOnce:
    "يتم الربط مرة واحدة. بعدها يكون كل طلب مشفّرًا من طرف إلى طرف، ويبقى المفتاح على هذا الهاتف.",
  unpairText:
    "يوجد {unpair} في أسفل الإعدادات. على الكمبيوتر تلغي ربط هاتف من الإعدادات ← الإشعارات والملاحظات ← الهاتف بـ {remove}؛ بعدها لا يستطيع قراءة أي شيء أو الإجابة عنه.",
  notifyTitle: "إعداد الإشعارات",
  notifyApp: "في الإعدادات، انقر على {on} بجانب {row} واسمح بالإشعارات عندما يسأل الهاتف.",
  notifyDeniedText: "إذا رفضتها، تعيد تشغيلها عبر {open} في إعدادات النظام.",
  notifyWeb:
    "لا توجد إشعارات في المتصفح: تتحدّث الصفحة فقط ما دامت مفتوحة. ينبّهك تطبيق Gitoodo من App Store أو Google Play بصوت.",
  feedbackTitle: "الملاحظات",
  feedbackText:
    "هل هناك ما لا يعمل أو ينقصك؟ يرسل لنا {feedback} في الإعدادات رسالة عبر Gitoodo على الكمبيوتر.",

  reportLead:
    "أخبرنا بما لا يعمل أو بما ينقصك. يرسله Gitoodo على الكمبيوتر بشكل خاص إلى فريق Gitoodo؛ ولا يُنشر شيء.",
  reportCategory: "عمَّ يدور الأمر؟ (اختياري)",
  reportProblem: "الإبلاغ عن مشكلة",
  reportIdea: "اقتراح فكرة",
  reportOther: "أخرى",
  reportText: "رسالتك",
  reportShort: "يُرجى عدم كتابة رموز مميزة أو عناوين أو محتوى الأسئلة.",
  reportEmail: "عنوان البريد للرد (اختياري)",
  reportEmailInvalid: "يُرجى إدخال عنوان بريد صالح.",
  reportFacts:
    "لا يُرسل معها إلا {facts} وإصدار Gitoodo على الكمبيوتر. لا أسئلة ولا مستودعات ولا حسابات ولا رموز مميزة.",
  reportFactsApp: "إصدار التطبيق {version}، {system}",
  reportFactsBrowser: "المتصفح على {system}",
  reportSystemOther: "نظام آخر",
  reportSend: "إرسال",
  reportThanks: "شكرًا! وصلت رسالتك. المرجع: {reference}",
  reportQueued: "سيرسلها Gitoodo على الكمبيوتر فور عودته إلى الاتصال.",
  reportCooldown: "يُرجى الانتظار {seconds} ثانية أخرى قبل الرسالة التالية.",
  reportFailed: "تعذّر الإرسال. نصّك محفوظ.",
  reportTooLong: "الرسالة طويلة جدًا (بحد أقصى {max} حرف).",
  reportAnother: "رسالة أخرى",
};
