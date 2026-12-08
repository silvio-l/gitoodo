import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * The user's own sessions per repository (#991): the start dialog in the app, the tiles beside
 * the workers and closing a session.
 */
export const ownSession = defineMessages({
  de: {
    title: "Neue Sitzung in {repo}",
    intro:
      "{agent} startet hier in der App mit einem kurzen Gitoodo-Kontext und wartet auf deine Nachricht. Du steuerst die Sitzung; der Autopilot lässt sie in Ruhe, und sie zählt nicht zu den Workern gleichzeitig. Sie nutzt deine eigene Anmeldung, nie einen API-Schlüssel.",
    notInstalled: "Nicht installiert",
    install: "Installieren: {command}",
    limit: "Die Sitzung startet trotzdem; der Agent antwortet womöglich erst danach.",
    copyBusy:
      "In der Arbeitskopie läuft schon eine deiner Sitzungen. Ein neuer Worktree hält die beiden auseinander.",
    start: "Sitzung starten",
    starting: "Wird gestartet …",
    errAgentMissing:
      "{agent} ist auf diesem Rechner nicht installiert. Installiere es mit „{command}“ und versuche es erneut.",
    errNoHost:
      "Die Sitzung ließ sich nicht starten: Die mitgelieferte Gitoodo-Kommandozeile fehlt. Installiere Gitoodo neu.",
    errHost: "Die Sitzung ließ sich nicht starten.",

    new: "Neue Sitzung",
    newFor: "Neue Sitzung in {repo}",
    label: "Deine Sitzung",
    stateYours: "Du steuerst",
    stateEnded: "Beendet",
    stateDetached: "Getrennt",
    inCopy: "Arbeitskopie",
    inWorktree: "Worktree {branch}",
    close: "Sitzung schließen",
    closing: "Wird geschlossen …",
    closeFailed: "Die Sitzung ließ sich nicht schließen.",
    networkLost: "Nach dem Update fehlt dieser Sitzung das lokale Netzwerk.",
    detached:
      "Die Verbindung zu dieser Sitzung ist verloren. Verbinde sie neu, um im selben Ordner weiterzuarbeiten.",
    holdsRename:
      "Das Repository heißt jetzt {name}. Sein Ordner bekommt den neuen Namen, sobald diese Sitzung endet.",
    buildCleared:
      "Gitoodo hat {size} Build-Ausgabe aus dem ruhenden Arbeitsbaum entfernt; der nächste Build erzeugt sie neu.",
    reconnect: "Sitzung neu verbinden",
    reconnecting: "Wird neu verbunden …",
    reconnectFailed: "Die Sitzung ließ sich nicht neu verbinden.",
    confirmTitle: "Sitzung mit offenen Änderungen schließen?",
    confirmText:
      "Im Ordner der Sitzung liegen Änderungen, die noch nicht committet sind. Beim Schließen endet der Agent; die Änderungen bleiben im Ordner.",
    confirm: "Trotzdem schließen",
    cancel: "Abbrechen",

    stateKept: "Aufbewahrt",
    leftover: "Übrig aus einer früheren Sitzung",
    terminal: "Terminal",
    release: "Release {title}",
    holdsUnknown: "Inhalt nicht lesbar",
    holdsLeftover: "Nur noch nicht versionierte Restdateien (der Branch ist erhalten)",
    cleanUp: "Aufräumen …",
    cleanupTitle: "{name} aufräumen",
    cleanupIntro:
      "Die Sitzung ist beendet. Ihr Worktree enthält Arbeit, die noch auf keinem Remote-Branch liegt, deshalb hat Gitoodo ihn aufbewahrt. Wähle, was damit geschieht.",
    openFolder: "Ordner öffnen",
    openFolderHint: "Der Worktree bleibt, wie er ist.",
    push: "Als Branch pushen und entfernen",
    pushHint:
      "Committet offene Änderungen, pusht {branch} zur Forge, etwa für einen Pull-Request, und entfernt dann den Worktree.",
    backupHint:
      "Committet offene Änderungen, pusht sie als Sicherungs-Branch und entfernt dann den Worktree.",
    discardHint: "Entfernt Ordner und lokalen Branch mit allem, was darin ist.",
    working: "Wird erledigt …",
    pushed: "Gepusht als {branch}.",
    switchedTo: "Der Agent hat den Worktree auf {branch} umgestellt; dieser Branch wird gepusht.",
    pushing: "Committet und pusht, danach wird der Worktree entfernt. Das kann eine Weile dauern …",
    removing: "Der Worktree wird entfernt …",
    cleanupFailed:
      "Aufräumen fehlgeschlagen. Der Worktree ist noch da; die Ursache steht im Protokoll.",

    terminalChoice: "Terminal (ohne Agent)",
    terminalWhere: "Wo startet die Shell?",
    terminalChoiceHint: "Deine eigene Shell im gewählten Ordner, ohne Coding-Agenten.",
    terminalIntro:
      "Deine Shell startet hier in der App im gewählten Ordner. Ihre Umgebung enthält keine Tokens, und Geheimnisse im Bild werden geschwärzt wie bei den Agentensitzungen. Der Autopilot lässt die Sitzung in Ruhe.",
    errNoShell: "Auf diesem Rechner wurde keine Shell gefunden.",
    openTerminal: "Terminal öffnen",
    openTerminalHint: "Öffnet deine Shell im Worktree des Issues, auf seinem Branch",
    issueTerminalTitle: "Terminal für {repo} #{number}",
    issueTerminalIntro:
      "Die Shell startet im Worktree des Issues auf seinem Branch. Ein gewählter Befehl steht in der Eingabe und wird erst abgeschickt, wenn du die Eingabetaste drückst. Solange das Terminal läuft, startet kein Worker auf dem Issue.",
    commandLegend: "Befehl aus den Optionen",
    noCommand: "Ohne Befehl",
    openTerminalStart: "Terminal öffnen",
    openingTerminal: "Wird geöffnet …",
    terminalFailed: "Das Terminal ließ sich nicht öffnen.",
  },
  en: {
    title: "New session in {repo}",
    intro:
      "{agent} starts here in the app with a short Gitoodo context and waits for your message. You drive the session; the autopilot leaves it alone, and it does not count towards workers at once. It uses your own sign-in, never an API key.",
    notInstalled: "Not installed",
    install: "Install: {command}",
    limit: "The session starts anyway; the agent may only answer after that.",
    copyBusy:
      "One of your sessions already runs in the working copy. A new worktree keeps the two apart.",
    start: "Start session",
    starting: "Starting …",
    errAgentMissing:
      "{agent} is not installed on this computer. Install it with “{command}” and try again.",
    errNoHost:
      "The session could not start: the Gitoodo command line that ships with the app is missing. Reinstall Gitoodo.",
    errHost: "The session could not start.",

    new: "New session",
    newFor: "New session in {repo}",
    label: "Your session",
    stateYours: "You drive",
    stateEnded: "Ended",
    stateDetached: "Disconnected",
    inCopy: "Working copy",
    inWorktree: "Worktree {branch}",
    close: "Close session",
    closing: "Closing …",
    closeFailed: "The session could not be closed.",
    networkLost: "Since the update, this session has no local network.",
    detached:
      "The connection to this session was lost. Reconnect it to continue in the same folder.",
    holdsRename:
      "The repository is now called {name}. Its folder gets the new name once this session ends.",
    buildCleared:
      "Gitoodo removed {size} of build output from the idle worktree; the next build creates it again.",
    reconnect: "Reconnect session",
    reconnecting: "Reconnecting …",
    reconnectFailed: "The session could not be reconnected.",
    confirmTitle: "Close the session with open changes?",
    confirmText:
      "The session's folder holds changes that are not committed yet. Closing ends the agent; the changes stay in the folder.",
    confirm: "Close anyway",
    cancel: "Cancel",

    stateKept: "Kept",
    leftover: "Left over from an earlier session",
    terminal: "Terminal",
    release: "Release {title}",
    holdsUnknown: "Contents could not be read",
    holdsLeftover: "Only untracked leftover files (the branch is kept)",
    cleanUp: "Clean up…",
    cleanupTitle: "Clean up {name}",
    cleanupIntro:
      "The session has ended. Its worktree holds work that is on no remote branch yet, so Gitoodo kept it. Choose what happens to it.",
    openFolder: "Open folder",
    openFolderHint: "The worktree stays as it is.",
    push: "Push as branch and remove",
    pushHint:
      "Commits open changes, pushes {branch} to the forge, for example for a pull request, then removes the worktree.",
    backupHint: "Commits open changes, pushes them as a backup branch, then removes the worktree.",
    discardHint: "Removes the folder and the local branch with everything in them.",
    working: "Working …",
    pushed: "Pushed as {branch}.",
    switchedTo: "The agent switched the worktree to {branch}; that branch gets pushed.",
    pushing: "Committing and pushing, then the worktree is removed. This can take a while …",
    removing: "Removing the worktree …",
    cleanupFailed: "Cleanup failed. The worktree is still there; the cause is in the log.",

    terminalChoice: "Terminal (no agent)",
    terminalWhere: "Where does the shell start?",
    terminalChoiceHint: "Your own shell in the chosen folder, without a coding agent.",
    terminalIntro:
      "Your shell starts here in the app in the chosen folder. Its environment holds no tokens, and secrets on screen are redacted as in the agent sessions. The autopilot leaves the session alone.",
    errNoShell: "No shell was found on this computer.",
    openTerminal: "Open terminal",
    openTerminalHint: "Opens your shell in the issue's worktree, on its branch",
    issueTerminalTitle: "Terminal for {repo} #{number}",
    issueTerminalIntro:
      "The shell starts in the issue's worktree on its branch. A chosen command stands in the prompt and is only sent when you press Enter. While the terminal runs, no worker starts on the issue.",
    commandLegend: "Command from the options",
    noCommand: "No command",
    openTerminalStart: "Open terminal",
    openingTerminal: "Opening …",
    terminalFailed: "The terminal could not be opened.",
  },
});

type Texts = Translation["ownSession"];

export const ownSessionAr: Texts = {
  title: "جلسة جديدة في {repo}",
  intro:
    "يبدأ {agent} هنا داخل التطبيق مع سياق قصير من Gitoodo وينتظر رسالتك. أنت توجّه الجلسة؛ لا يتدخل فيها الطيار الآلي، ولا تُحسب ضمن العمّال في آنٍ واحد. تستخدم تسجيل دخولك أنت، ولا تستخدم مفتاح API أبدًا.",
  notInstalled: "غير مثبّت",
  install: "التثبيت: {command}",
  limit: "تبدأ الجلسة رغم ذلك، لكن قد لا يجيب الوكيل إلا بعد ذلك الوقت.",
  copyBusy: "تعمل إحدى جلساتك بالفعل في نسخة العمل. شجرة عمل جديدة تُبقي الجلستين منفصلتين.",
  start: "بدء الجلسة",
  starting: "جارٍ البدء …",
  errAgentMissing: "{agent} غير مثبّت على هذا الجهاز. ثبّته باستخدام «{command}» ثم حاول مجددًا.",
  errNoHost: "تعذّر بدء الجلسة: سطر أوامر Gitoodo المرفق بالتطبيق مفقود. أعد تثبيت Gitoodo.",
  errHost: "تعذّر بدء الجلسة.",

  new: "جلسة جديدة",
  newFor: "جلسة جديدة في {repo}",
  label: "جلستك",
  stateYours: "أنت توجّهها",
  stateEnded: "انتهت",
  stateDetached: "منقطعة",
  inCopy: "نسخة العمل",
  inWorktree: "شجرة العمل {branch}",
  close: "إغلاق الجلسة",
  closing: "جارٍ الإغلاق …",
  closeFailed: "تعذّر إغلاق الجلسة.",
  networkLost: "منذ التحديث لم تعد لهذه الجلسة شبكة محلية.",
  detached: "انقطع الاتصال بهذه الجلسة. أعد توصيلها لمتابعة العمل في المجلد نفسه.",
  holdsRename: "أصبح اسم المستودع الآن {name}. سيحصل مجلده على الاسم الجديد عند انتهاء هذه الجلسة.",
  buildCleared:
    "أزال Gitoodo ‏{size} من مخرجات البناء من شجرة العمل الخاملة؛ سيُنشئها البناء التالي من جديد.",
  reconnect: "إعادة توصيل الجلسة",
  reconnecting: "جارٍ إعادة التوصيل …",
  reconnectFailed: "تعذّرت إعادة توصيل الجلسة.",
  confirmTitle: "إغلاق الجلسة مع تغييرات مفتوحة؟",
  confirmText:
    "في مجلد الجلسة تغييرات لم تُثبَّت بعد. عند الإغلاق يتوقف الوكيل، وتبقى التغييرات في المجلد.",
  confirm: "الإغلاق على أي حال",
  cancel: "إلغاء",

  stateKept: "محفوظة",
  leftover: "متبقية من جلسة سابقة",
  terminal: "الطرفية",
  release: "الإصدار {title}",
  holdsUnknown: "تعذّرت قراءة المحتوى",
  holdsLeftover: "ملفات متبقية غير مُتتبَّعة فقط (الفرع محفوظ)",
  cleanUp: "تنظيف…",
  cleanupTitle: "تنظيف {name}",
  cleanupIntro:
    "انتهت الجلسة. تحتوي شجرة العمل الخاصة بها على عمل غير موجود بعد في أي فرع بعيد، لذلك احتفظ بها Gitoodo. اختر ما يحدث لها.",
  openFolder: "فتح المجلد",
  openFolderHint: "تبقى شجرة العمل كما هي.",
  push: "الدفع كفرع ثم الإزالة",
  pushHint:
    "يثبّت التغييرات المفتوحة ويدفع {branch} إلى منصة الشيفرة، مثلًا لطلب سحب، ثم يزيل شجرة العمل.",
  backupHint: "يثبّت التغييرات المفتوحة ويدفعها كفرع نسخ احتياطي، ثم يزيل شجرة العمل.",
  discardHint: "يزيل المجلد والفرع المحلي بكل ما فيهما.",
  working: "جارٍ التنفيذ …",
  pushed: "تم الدفع باسم {branch}.",
  switchedTo: "نقل الوكيل شجرة العمل إلى {branch}؛ وهذا الفرع هو الذي يُدفع.",
  pushing: "جارٍ الإيداع والدفع، ثم تُزال شجرة العمل. قد يستغرق ذلك بعض الوقت …",
  removing: "جارٍ إزالة شجرة العمل …",
  cleanupFailed: "تعذّر التنظيف. ما زالت شجرة العمل موجودة، والسبب مذكور في السجل.",

  terminalChoice: "الطرفية (بلا وكيل)",
  terminalWhere: "أين تبدأ الصدفة؟",
  terminalChoiceHint: "الصدفة الخاصة بك في المجلد المختار، دون وكيل برمجة.",
  terminalIntro:
    "تبدأ الصدفة الخاصة بك هنا داخل التطبيق في المجلد المختار. لا تحتوي بيئتها على أي رموز وصول، وتُحجب الأسرار الظاهرة على الشاشة كما في جلسات الوكلاء. لا يتدخل الطيار الآلي في الجلسة.",
  errNoShell: "لم يُعثر على صدفة على هذا الجهاز.",
  openTerminal: "فتح الطرفية",
  openTerminalHint: "يفتح الصدفة الخاصة بك في شجرة عمل المسألة، على فرعها",
  issueTerminalTitle: "الطرفية لـ {repo} #{number}",
  issueTerminalIntro:
    "تبدأ الصدفة في شجرة عمل المسألة على فرعها. يظهر الأمر المختار في سطر الإدخال ولا يُرسل إلا عند ضغطك على مفتاح الإدخال. ما دامت الطرفية تعمل، لا يبدأ أي عامل على المسألة.",
  commandLegend: "أمر من الخيارات",
  noCommand: "بلا أمر",
  openTerminalStart: "فتح الطرفية",
  openingTerminal: "جارٍ الفتح …",
  terminalFailed: "تعذّر فتح الطرفية.",
};

export const ownSessionEs: Texts = {
  title: "Nueva sesión en {repo}",
  intro:
    "{agent} se inicia aquí en la app con un breve contexto de Gitoodo y espera tu mensaje. Tú diriges la sesión; el piloto automático no la toca y no cuenta entre los workers simultáneos. Usa tu propio inicio de sesión, nunca una clave de API.",
  notInstalled: "No instalado",
  install: "Instalar: {command}",
  limit: "La sesión se inicia igualmente; puede que el agente solo responda después.",
  copyBusy:
    "Ya hay una de tus sesiones en la copia de trabajo. Un worktree nuevo mantiene las dos separadas.",
  start: "Iniciar sesión",
  starting: "Iniciando …",
  errAgentMissing:
    "{agent} no está instalado en este equipo. Instálalo con «{command}» y vuelve a intentarlo.",
  errNoHost:
    "La sesión no pudo iniciarse: falta la línea de comandos de Gitoodo incluida en la app. Reinstala Gitoodo.",
  errHost: "La sesión no pudo iniciarse.",

  new: "Nueva sesión",
  newFor: "Nueva sesión en {repo}",
  label: "Tu sesión",
  stateYours: "La diriges tú",
  stateEnded: "Terminada",
  stateDetached: "Desconectada",
  inCopy: "Copia de trabajo",
  inWorktree: "Worktree {branch}",
  close: "Cerrar sesión",
  closing: "Cerrando …",
  closeFailed: "No se pudo cerrar la sesión.",
  networkLost: "Desde la actualización, esta sesión no tiene red local.",
  detached: "Se perdió la conexión con esta sesión. Reconéctala para seguir en la misma carpeta.",
  holdsRename:
    "El repositorio ahora se llama {name}. Su carpeta recibirá el nuevo nombre cuando termine esta sesión.",
  buildCleared:
    "Gitoodo eliminó {size} de resultados de compilación del árbol de trabajo inactivo; la próxima compilación los vuelve a crear.",
  reconnect: "Reconectar la sesión",
  reconnecting: "Reconectando …",
  reconnectFailed: "No se pudo reconectar la sesión.",
  confirmTitle: "¿Cerrar la sesión con cambios abiertos?",
  confirmText:
    "La carpeta de la sesión tiene cambios sin confirmar. Al cerrar, el agente termina; los cambios se quedan en la carpeta.",
  confirm: "Cerrar de todos modos",
  cancel: "Cancelar",

  stateKept: "Conservada",
  leftover: "Sobrante de una sesión anterior",
  terminal: "Terminal",
  release: "Versión {title}",
  holdsUnknown: "No se pudo leer el contenido",
  holdsLeftover: "Solo quedan archivos sin seguimiento (la rama se conserva)",
  cleanUp: "Limpiar…",
  cleanupTitle: "Limpiar {name}",
  cleanupIntro:
    "La sesión ha terminado. Su worktree contiene trabajo que aún no está en ninguna rama remota, por eso Gitoodo lo conservó. Elige qué pasa con él.",
  openFolder: "Abrir carpeta",
  openFolderHint: "El worktree se queda como está.",
  push: "Subir como rama y quitar",
  pushHint:
    "Confirma los cambios abiertos, sube {branch} a la forja, por ejemplo para un pull request, y después quita el worktree.",
  backupHint:
    "Confirma los cambios abiertos, los sube como rama de respaldo y después quita el worktree.",
  discardHint: "Quita la carpeta y la rama local con todo lo que contienen.",
  working: "En curso …",
  pushed: "Subida como {branch}.",
  switchedTo: "El agente cambió el worktree a {branch}; esa es la rama que se sube.",
  pushing: "Confirmando y subiendo; después se elimina el worktree. Puede tardar un poco …",
  removing: "Eliminando el worktree …",
  cleanupFailed: "No se pudo limpiar. El worktree sigue ahí; la causa está en el registro.",

  terminalChoice: "Terminal (sin agente)",
  terminalWhere: "¿Dónde se inicia la shell?",
  terminalChoiceHint: "Tu propia shell en la carpeta elegida, sin agente de programación.",
  terminalIntro:
    "Tu shell se inicia aquí en la app, en la carpeta elegida. Su entorno no contiene tokens y los secretos en pantalla se ocultan como en las sesiones de agentes. El piloto automático no toca la sesión.",
  errNoShell: "No se encontró ninguna shell en este equipo.",
  openTerminal: "Abrir terminal",
  openTerminalHint: "Abre tu shell en el worktree del issue, en su rama",
  issueTerminalTitle: "Terminal para {repo} #{number}",
  issueTerminalIntro:
    "La shell se inicia en el worktree del issue, en su rama. Un comando elegido queda escrito en la línea de entrada y solo se envía cuando pulsas Intro. Mientras el terminal esté abierto, ningún worker empieza con el issue.",
  commandLegend: "Comando de las opciones",
  noCommand: "Sin comando",
  openTerminalStart: "Abrir terminal",
  openingTerminal: "Abriendo …",
  terminalFailed: "No se pudo abrir el terminal.",
};

export const ownSessionHi: Texts = {
  title: "{repo} में नया सत्र",
  intro:
    "{agent} यहीं ऐप में Gitoodo के छोटे संदर्भ के साथ शुरू होता है और आपके संदेश की प्रतीक्षा करता है। सत्र आप चलाते हैं; ऑटोपायलट इसे नहीं छूता और यह एक साथ चलने वाले वर्करों में नहीं गिना जाता। यह आपके अपने साइन-इन का उपयोग करता है, कभी API कुंजी का नहीं।",
  notInstalled: "इंस्टॉल नहीं है",
  install: "इंस्टॉल करें: {command}",
  limit: "सत्र फिर भी शुरू होगा; एजेंट शायद उसके बाद ही जवाब दे।",
  copyBusy: "आपका एक सत्र पहले से वर्किंग कॉपी में चल रहा है। नया वर्कट्री दोनों को अलग रखता है।",
  start: "सत्र शुरू करें",
  starting: "शुरू हो रहा है …",
  errAgentMissing:
    "{agent} इस कंप्यूटर पर इंस्टॉल नहीं है। इसे “{command}” से इंस्टॉल करें और फिर से कोशिश करें।",
  errNoHost:
    "सत्र शुरू नहीं हो सका: ऐप के साथ आने वाली Gitoodo कमांड लाइन नहीं मिली। Gitoodo फिर से इंस्टॉल करें।",
  errHost: "सत्र शुरू नहीं हो सका।",

  new: "नया सत्र",
  newFor: "{repo} में नया सत्र",
  label: "आपका सत्र",
  stateYours: "आप चला रहे हैं",
  stateEnded: "समाप्त",
  stateDetached: "संपर्क टूटा",
  inCopy: "वर्किंग कॉपी",
  inWorktree: "वर्कट्री {branch}",
  close: "सत्र बंद करें",
  closing: "बंद हो रहा है …",
  closeFailed: "सत्र बंद नहीं हो सका।",
  networkLost: "अपडेट के बाद से इस सत्र के पास स्थानीय नेटवर्क नहीं है।",
  detached: "इस सत्र से संपर्क टूट गया है। उसी फ़ोल्डर में आगे काम करने के लिए इसे फिर से जोड़ें।",
  holdsRename:
    "रिपॉज़िटरी का नाम अब {name} है। यह सत्र समाप्त होते ही इसके फ़ोल्डर को नया नाम मिल जाएगा।",
  buildCleared:
    "Gitoodo ने निष्क्रिय वर्कट्री से {size} बिल्ड आउटपुट हटाया; अगला बिल्ड इसे फिर से बनाएगा।",
  reconnect: "सत्र फिर से जोड़ें",
  reconnecting: "फिर से जोड़ा जा रहा है …",
  reconnectFailed: "सत्र फिर से नहीं जुड़ सका।",
  confirmTitle: "खुले बदलावों के साथ सत्र बंद करें?",
  confirmText:
    "सत्र के फ़ोल्डर में ऐसे बदलाव हैं जो अभी कमिट नहीं हुए। बंद करने पर एजेंट रुक जाता है; बदलाव फ़ोल्डर में बने रहते हैं।",
  confirm: "फिर भी बंद करें",
  cancel: "रद्द करें",

  stateKept: "रखा गया",
  leftover: "किसी पिछले सत्र से बचा हुआ",
  terminal: "टर्मिनल",
  release: "रिलीज़ {title}",
  holdsUnknown: "सामग्री पढ़ी नहीं जा सकी",
  holdsLeftover: "केवल अनट्रैक की गई बची फ़ाइलें (ब्रांच सुरक्षित है)",
  cleanUp: "साफ़ करें…",
  cleanupTitle: "{name} साफ़ करें",
  cleanupIntro:
    "सत्र समाप्त हो गया है। इसके वर्कट्री में ऐसा काम है जो अभी किसी रिमोट ब्रांच पर नहीं है, इसलिए Gitoodo ने इसे रखा है। चुनें कि इसके साथ क्या हो।",
  openFolder: "फ़ोल्डर खोलें",
  openFolderHint: "वर्कट्री जैसा है वैसा ही रहता है।",
  push: "ब्रांच के रूप में पुश करें और हटाएँ",
  pushHint:
    "खुले बदलाव कमिट करता है, {branch} को फ़ोर्ज पर पुश करता है, जैसे किसी पुल रिक्वेस्ट के लिए, फिर वर्कट्री हटाता है।",
  backupHint:
    "खुले बदलाव कमिट करता है, उन्हें बैकअप ब्रांच के रूप में पुश करता है, फिर वर्कट्री हटाता है।",
  discardHint: "फ़ोल्डर और लोकल ब्रांच को उनकी हर चीज़ के साथ हटाता है।",
  working: "हो रहा है …",
  pushed: "{branch} के रूप में पुश किया गया।",
  switchedTo: "एजेंट ने वर्कट्री को {branch} पर बदल दिया; वही ब्रांच पुश होगी।",
  pushing: "कमिट और पुश हो रहा है, फिर वर्कट्री हटाई जाएगी। इसमें कुछ समय लग सकता है …",
  removing: "वर्कट्री हटाई जा रही है …",
  cleanupFailed: "सफ़ाई नहीं हो सकी। वर्कट्री अभी भी मौजूद है; कारण लॉग में है।",

  terminalChoice: "टर्मिनल (बिना एजेंट)",
  terminalWhere: "शेल कहाँ शुरू होता है?",
  terminalChoiceHint: "चुने गए फ़ोल्डर में आपका अपना शेल, बिना कोडिंग एजेंट के।",
  terminalIntro:
    "आपका शेल यहीं ऐप में चुने गए फ़ोल्डर में शुरू होता है। इसके एनवायरनमेंट में कोई टोकन नहीं होता, और स्क्रीन पर दिखने वाले रहस्य एजेंट सत्रों की तरह छिपाए जाते हैं। ऑटोपायलट इस सत्र को नहीं छूता।",
  errNoShell: "इस कंप्यूटर पर कोई शेल नहीं मिला।",
  openTerminal: "टर्मिनल खोलें",
  openTerminalHint: "इश्यू के वर्कट्री में, उसकी ब्रांच पर आपका शेल खोलता है",
  issueTerminalTitle: "{repo} #{number} के लिए टर्मिनल",
  issueTerminalIntro:
    "शेल इश्यू के वर्कट्री में उसकी ब्रांच पर शुरू होता है। चुना गया कमांड इनपुट में लिखा रहता है और तभी भेजा जाता है जब आप Enter दबाते हैं। जब तक टर्मिनल चलता है, इस इश्यू पर कोई वर्कर शुरू नहीं होता।",
  commandLegend: "विकल्पों से कमांड",
  noCommand: "बिना कमांड",
  openTerminalStart: "टर्मिनल खोलें",
  openingTerminal: "खुल रहा है …",
  terminalFailed: "टर्मिनल नहीं खुल सका।",
};

export const ownSessionZhHans: Texts = {
  title: "在 {repo} 中新建会话",
  intro:
    "{agent} 会在应用内启动，附带一段简短的 Gitoodo 上下文，并等待你的消息。会话由你掌控；自动驾驶不会干预，也不计入同时运行的 Worker。它使用你自己的登录，从不使用 API 密钥。",
  notInstalled: "未安装",
  install: "安装：{command}",
  limit: "会话仍会启动；智能体可能要到那之后才会回复。",
  copyBusy: "你的一个会话已在工作副本中运行。新的工作树可让两者互不干扰。",
  start: "启动会话",
  starting: "正在启动 …",
  errAgentMissing: "此计算机上未安装 {agent}。请用“{command}”安装后重试。",
  errNoHost: "会话无法启动：缺少应用自带的 Gitoodo 命令行。请重新安装 Gitoodo。",
  errHost: "会话无法启动。",

  new: "新建会话",
  newFor: "在 {repo} 中新建会话",
  label: "你的会话",
  stateYours: "由你掌控",
  stateEnded: "已结束",
  stateDetached: "已断开",
  inCopy: "工作副本",
  inWorktree: "工作树 {branch}",
  close: "关闭会话",
  closing: "正在关闭 …",
  closeFailed: "无法关闭会话。",
  networkLost: "更新后，此会话无法访问本地网络。",
  detached: "与此会话的连接已断开。重新连接即可在同一文件夹中继续。",
  holdsRename: "Repo 现已更名为 {name}。此会话结束后，其文件夹将使用新名称。",
  buildCleared: "Gitoodo 已从闲置的工作树中删除 {size} 构建输出；下次构建会重新生成。",
  reconnect: "重新连接会话",
  reconnecting: "正在重新连接 …",
  reconnectFailed: "无法重新连接会话。",
  confirmTitle: "关闭有未提交更改的会话？",
  confirmText: "会话的文件夹中有尚未提交的更改。关闭会结束智能体；这些更改会保留在文件夹中。",
  confirm: "仍然关闭",
  cancel: "取消",

  stateKept: "已保留",
  leftover: "来自之前会话的残留",
  terminal: "终端",
  release: "发布 {title}",
  holdsUnknown: "无法读取内容",
  holdsLeftover: "只剩未跟踪的残留文件（分支已保留）",
  cleanUp: "清理…",
  cleanupTitle: "清理 {name}",
  cleanupIntro:
    "会话已结束。它的工作树中有尚未推送到任何远程分支的工作，因此 Gitoodo 保留了它。请选择如何处理。",
  openFolder: "打开文件夹",
  openFolderHint: "工作树保持原样。",
  push: "作为分支推送并移除",
  pushHint:
    "提交未提交的更改，将 {branch} 推送到代码托管平台（例如用于拉取请求），然后移除工作树。",
  backupHint: "提交未提交的更改，将其作为备份分支推送，然后移除工作树。",
  discardHint: "移除文件夹和本地分支及其中的所有内容。",
  working: "正在处理 …",
  pushed: "已推送为 {branch}。",
  switchedTo: "代理已将工作树切换到 {branch}；推送的是这个分支。",
  pushing: "正在提交并推送，随后移除工作树。这可能需要一些时间 …",
  removing: "正在移除工作树 …",
  cleanupFailed: "清理失败。工作树仍在；原因见日志。",

  terminalChoice: "终端（无智能体）",
  terminalWhere: "shell 在哪里启动？",
  terminalChoiceHint: "在所选文件夹中打开你自己的 shell，不带编码智能体。",
  terminalIntro:
    "你的 shell 会在应用内、所选文件夹中启动。它的环境中没有任何令牌，屏幕上的机密信息会像智能体会话中一样被遮盖。自动驾驶不会干预此会话。",
  errNoShell: "在此计算机上找不到 shell。",
  openTerminal: "打开终端",
  openTerminalHint: "在 Issue 的工作树中、其分支上打开你的 shell",
  issueTerminalTitle: "{repo} #{number} 的终端",
  issueTerminalIntro:
    "shell 会在 Issue 的工作树中、其分支上启动。所选命令会写在输入行中，只有按下回车键才会发送。终端运行期间，不会有 Worker 开始处理该 Issue。",
  commandLegend: "选项中的命令",
  noCommand: "不带命令",
  openTerminalStart: "打开终端",
  openingTerminal: "正在打开 …",
  terminalFailed: "无法打开终端。",
};
