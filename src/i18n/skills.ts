import { defineMessages, type Shape } from "./define";

export const skills = defineMessages({
  de: {
    writeFailedHint:
      "Prüfe den Schreibzugriff auf die Skills-Ordner deiner Assistenten. Versuche es danach erneut.",
    title: "Skills",
    intro:
      "Gitoodo legt seine Skills in die Skills-Ordner aller Assistenten und hält sie selbst aktuell. Einen gleichnamigen eigenen Ordner lässt es unverändert.",
    questions: "Fragenformat",
    folderClaude: "Claude Code",
    folderShared: "Codex und weitere Assistenten",
    folderGemini: "Gemini CLI",
    stateCurrent: "Aktuell bei allen Assistenten",
    statePending: "Wird eingerichtet: {folders}",
    stateOwn: "Eigene Version, bleibt unverändert: {folders}",
    access: "Zugriff auf den Skills-Ordner von {folder} erforderlich",
    choose: "Ordner freigeben",
    refresh: "Erneut einrichten",
    requirements: "Voraussetzungen",
    requirementsText:
      "Agent Desktop ist ein Open-Source-Werkzeug (Apache-2.0) und läuft auf macOS und Windows. Gitoodo installiert es mit einer eigenen Node-Laufzeit in ~/.local/share/gitoodo/assistants, aktualisiert es täglich hier und auf den Worker-Rechnern und braucht dafür die direkte Version. macOS verlangt einmal Bedienungshilfen und Bildschirmaufnahme; unter Windows muss jemand angemeldet und der Bildschirm entsperrt sein.",
    snippet: "AGENTS.md-Abschnitt",
    folderMessage: "Zugriff auf den angezeigten Skills-Ordner erlauben.",
    folderWrong: "Bitte den angezeigten Skills-Ordner auswählen.",
    desktopTitle: "Agent Desktop",
    desktopIntro:
      "Damit bedienen Worker Desktop-Apps, um ihre Änderungen zu prüfen: klicken, tippen, den Bildschirm lesen. Gitoodo hält es hier und auf deinen Worker-Rechnern aktuell.",
    desktopOffer:
      "Optional: Mit Agent Desktop prüfen Worker Desktop-Apps selbst. Gitoodo hält es danach von allein aktuell.",
    desktopChecking: "Agent Desktop wird geprüft …",
    desktopCheckFailed: "Der Stand von Agent Desktop ließ sich nicht lesen.",
    desktopStore:
      "Agent Desktop braucht die direkte Version von Gitoodo; die App-Store-Version darf es nicht installieren.",
    desktopMissing: "Auf diesem Computer nicht installiert.",
    desktopReady: "Version {version} · aktuell und bereit",
    desktopOutdated: "Version {version} · {latest} ist verfügbar und kommt automatisch",
    desktopNeedsPermission: "Version {version} · es fehlt noch eine Berechtigung",
    desktopUpdating: "Wird installiert oder aktualisiert …",
    desktopInstall: "Installieren",
    desktopUpdate: "Jetzt aktualisieren",
    desktopGrantHint:
      "Die Berechtigungen gelten für „Gitoodo Service“, das Programm, unter dem die Worker laufen. Nach dem Anfordern fragt macOS nach und die Systemeinstellungen öffnen sich: Schalte dort „Gitoodo Service“ ein. Diese Seite sieht es von selbst.",
    desktopFailed: "Letzte Aktualisierung fehlgeschlagen: {message}",
    desktopHosts: "Worker-Rechner",
    desktopHostsHint:
      "macOS: Die Person dort bestätigt die Berechtigungen in den Systemeinstellungen. Windows braucht keine, aber dort muss jemand angemeldet und der Bildschirm entsperrt sein.",
    hostPending: "Kommt mit der nächsten Einrichtung",
    hostReady: "Version {version} · bereit",
    hostPermission: "Wartet auf eine Berechtigung",
    hostFailed: "Aktualisierung fehlgeschlagen",
    request: "Berechtigungen anfragen",
    requestLabel: "Berechtigungen anfragen: Agent Desktop auf {name}",
    requesting: "Wird angefragt …",
    requestAsked:
      "Auf {name} hat macOS nach den Berechtigungen gefragt und die Systemeinstellungen geöffnet. Sobald die Person dort Gitoodo einschaltet, frag erneut an.",
    requestSession:
      "Auf {name} ist niemand angemeldet oder der Bildschirm ist gesperrt. Melde dich dort an und entsperre ihn.",
    requestApproved: "Agent Desktop ist auf {name} bereit.",
    requestFailed: "Anfrage fehlgeschlagen: {message}",
    permAccessibility: "Bedienungshilfen",
    permScreen: "Bildschirmaufnahme",
    permAutomation: "Automation",
    permSession: "Angemeldete, entsperrte Sitzung",
    permStuck: "Sitzung, die Programme startet",
    permGranted: "Erteilt",
    permMissing: "Fehlt",
    permPerApp: "Wird je App beim ersten Mal gefragt",
    desktopStaleHint:
      "Nach einem Update erkennt macOS die frühere Freigabe von „Gitoodo Service“ nicht mehr. „Erneut anfordern“ ersetzt sie.",
    desktopRefused: "Version {version} · ein Worker wurde abgewiesen, weil eine Berechtigung fehlt",
    permRequest: "Berechtigung anfordern",
    permRequestAgain: "Erneut anfordern",
    permRequesting: "Wird angefordert …",
    permStale: "Nach Update erneut nötig",
    desktopWhere:
      "Wann Worker den Desktop eines Rechners für Tests nutzen dürfen, stellst du je Rechner unter „Worker-Rechner“ ein.",
    checklistTitle: "Berechtigungen auf {name}",
    checklistLinux:
      "Melde dich auf {name} am grafischen Desktop an. Gitoodo nutzt dessen AT-SPI-Zugang. Für Bildschirmaufnahmen unter Wayland kann eine Freigabe nötig sein.",
    checklistMac:
      "Damit Worker auf {name} Desktop-Apps prüfen, braucht „Gitoodo Service“ dort diese macOS-Berechtigungen. Die Person am Mac schaltet sie einmal ein:",
    checklistWindows:
      "Damit Worker auf {name} Desktop-Apps prüfen, braucht Windows keine Berechtigung, aber dies:",
    purposeAccessibility: "damit Agenten Fenster, Menüs und Tasten bedienen",
    purposeScreen: "damit Agenten sehen, was auf dem Bildschirm steht",
    purposeSession: "Agent Desktop bedient nur einen sichtbaren Bildschirm",
    checklistHow:
      "Bevor macOS fragt, erklärt Gitoodo auf {name} in einem eigenen Fenster, wofür die Berechtigungen sind. „Systemeinstellungen öffnen“ führt dort zu Datenschutz & Sicherheit, wo „Gitoodo Service“ eingeschaltet wird. Ohne sie läuft jede andere Arbeit weiter.",
  },
  en: {
    writeFailedHint: "Check write access to your assistants' skills folders, then try again.",
    title: "Skills",
    intro:
      "Gitoodo puts its skills into every assistant's skills folder and keeps them current itself. Your own folder of the same name stays untouched.",
    questions: "Question format",
    folderClaude: "Claude Code",
    folderShared: "Codex and other assistants",
    folderGemini: "Gemini CLI",
    stateCurrent: "Current for all assistants",
    statePending: "Being set up: {folders}",
    stateOwn: "Your own version, kept: {folders}",
    access: "Access to the skills folder of {folder} required",
    choose: "Allow folder access",
    refresh: "Set up again",
    requirements: "Requirements",
    requirementsText:
      "Agent Desktop is an open-source tool (Apache-2.0) for macOS and Windows. Gitoodo installs it with its own Node runtime in ~/.local/share/gitoodo/assistants, updates it daily here and on the worker computers, and needs the direct version for that. macOS asks once for Accessibility and Screen Recording; on Windows someone must be signed in with the screen unlocked.",
    snippet: "AGENTS.md section",
    folderMessage: "Allow access to the displayed skills folder.",
    folderWrong: "Please select the displayed skills folder.",
    desktopTitle: "Agent Desktop",
    desktopIntro:
      "Workers use it to operate desktop apps and check their changes: click, type, read the screen. Gitoodo keeps it current here and on your worker computers.",
    desktopOffer:
      "Optional: with Agent Desktop, workers check desktop apps themselves. Gitoodo keeps it current from then on.",
    desktopChecking: "Checking Agent Desktop …",
    desktopCheckFailed: "The state of Agent Desktop could not be read.",
    desktopStore:
      "Agent Desktop needs the direct version of Gitoodo; the App Store version may not install it.",
    desktopMissing: "Not installed on this computer.",
    desktopReady: "Version {version} · current and ready",
    desktopOutdated: "Version {version} · {latest} is available and arrives automatically",
    desktopNeedsPermission: "Version {version} · a permission is still missing",
    desktopUpdating: "Installing or updating …",
    desktopInstall: "Install",
    desktopUpdate: "Update now",
    desktopGrantHint:
      "The permissions belong to “Gitoodo Service”, the program the workers run under. After a request macOS asks and System Settings opens: switch on “Gitoodo Service” there. This page notices by itself.",
    desktopFailed: "Last update failed: {message}",
    desktopHosts: "Worker computers",
    desktopHostsHint:
      "macOS: the person there confirms the permissions in System Settings. Windows needs none, but someone must be signed in there with the screen unlocked.",
    hostPending: "Arrives with the next setup",
    hostReady: "Version {version} · ready",
    hostPermission: "Waiting for a permission",
    hostFailed: "Update failed",
    request: "Request permissions",
    requestLabel: "Request permissions for Agent Desktop on {name}",
    requesting: "Requesting …",
    requestAsked:
      "macOS asked for the permissions on {name} and opened System Settings there. Once the person there switches on Gitoodo, request again.",
    requestSession:
      "Nobody is signed in on {name}, or its screen is locked. Sign in there and unlock it.",
    requestApproved: "Agent Desktop is ready on {name}.",
    requestFailed: "Request failed: {message}",
    permAccessibility: "Accessibility",
    permScreen: "Screen Recording",
    permAutomation: "Automation",
    permSession: "Signed-in, unlocked session",
    permStuck: "A session that starts programs",
    permGranted: "Granted",
    permMissing: "Missing",
    permPerApp: "Asked per app on first use",
    desktopStaleHint:
      "After an update macOS no longer recognizes the earlier grant of “Gitoodo Service”. “Request again” replaces it.",
    desktopRefused: "Version {version} · a worker was refused because a permission is missing",
    permRequest: "Request permission",
    permRequestAgain: "Request again",
    permRequesting: "Requesting …",
    permStale: "Needed again after the update",
    desktopWhere:
      "Whether and when workers may use a machine’s desktop for tests is set per machine under “Worker machines”.",
    checklistTitle: "Permissions on {name}",
    checklistLinux:
      "Sign in to the graphical desktop on {name}. Gitoodo uses its AT-SPI accessibility bus. Wayland may ask for permission to capture the screen.",
    checklistMac:
      "For workers to check desktop apps on {name}, “Gitoodo Service” needs these macOS permissions there. The person at that Mac switches them on once:",
    checklistWindows:
      "For workers to check desktop apps on {name}, Windows needs no permission, but this:",
    purposeAccessibility: "so agents can operate windows, menus and keys",
    purposeScreen: "so agents can see what is on the screen",
    purposeSession: "Agent Desktop only works on a visible screen",
    checklistHow:
      "Before macOS asks, Gitoodo explains on {name} in a window of its own what the permissions are for. “Open System Settings” leads there to Privacy & Security, where “Gitoodo Service” is switched on. Without them all other work goes on.",
  },
});

export const skillsEs: Shape<typeof skills.de> = {
  writeFailedHint:
    "Comprueba el permiso de escritura en las carpetas de skills de tus asistentes. Después, inténtalo de nuevo.",
  title: "Skills",
  intro:
    "Gitoodo coloca sus skills en la carpeta de skills de cada asistente y las mantiene al día por sí mismo. Si tienes una carpeta propia con el mismo nombre, no la toca.",
  questions: "Formato de preguntas",
  folderClaude: "Claude Code",
  folderShared: "Codex y otros asistentes",
  folderGemini: "Gemini CLI",
  stateCurrent: "Al día en todos los asistentes",
  statePending: "Configurándose: {folders}",
  stateOwn: "Versión propia, se conserva: {folders}",
  access: "Se requiere acceso a la carpeta de skills de {folder}",
  choose: "Permitir acceso a la carpeta",
  refresh: "Volver a configurar",
  requirements: "Requisitos",
  requirementsText:
    "Agent Desktop es una herramienta de código abierto (Apache-2.0) para macOS y Windows. Gitoodo la instala con su propio entorno de Node en ~/.local/share/gitoodo/assistants, la actualiza a diario aquí y en los ordenadores de workers, y para ello necesita la versión directa. macOS pide una vez Accesibilidad y Grabación de pantalla; en Windows alguien tiene que haber iniciado sesión con la pantalla desbloqueada.",
  snippet: "Sección AGENTS.md",
  folderMessage: "Permite el acceso a la carpeta de skills indicada.",
  folderWrong: "Selecciona la carpeta de skills indicada.",
  desktopTitle: "Agent Desktop",
  desktopIntro:
    "Con él, los workers manejan apps de escritorio para comprobar sus cambios: hacer clic, escribir, leer la pantalla. Gitoodo lo mantiene al día aquí y en tus ordenadores de workers.",
  desktopOffer:
    "Opcional: con Agent Desktop, los workers comprueban por sí mismos las apps de escritorio. Después, Gitoodo lo mantiene al día solo.",
  desktopChecking: "Comprobando Agent Desktop …",
  desktopCheckFailed: "No se pudo leer el estado de Agent Desktop.",
  desktopStore:
    "Agent Desktop necesita la versión directa de Gitoodo; la versión de la App Store no puede instalarlo.",
  desktopMissing: "No está instalado en este ordenador.",
  desktopReady: "Versión {version} · al día y lista",
  desktopOutdated: "Versión {version} · la {latest} está disponible y llega automáticamente",
  desktopNeedsPermission: "Versión {version} · aún falta un permiso",
  desktopUpdating: "Instalando o actualizando …",
  desktopInstall: "Instalar",
  desktopUpdate: "Actualizar ahora",
  desktopGrantHint:
    "Los permisos son de «Gitoodo Service», el programa con el que se ejecutan los workers. Tras solicitarlos, macOS pregunta y se abren los Ajustes del Sistema: activa allí «Gitoodo Service». Esta página lo detecta sola.",
  desktopFailed: "La última actualización falló: {message}",
  desktopHosts: "Ordenadores de workers",
  desktopHostsHint:
    "macOS: la persona que está allí confirma los permisos en los Ajustes del Sistema. Windows no necesita ninguno, pero alguien tiene que haber iniciado sesión allí con la pantalla desbloqueada.",
  hostPending: "Llega con la próxima configuración",
  hostReady: "Versión {version} · lista",
  hostPermission: "Esperando un permiso",
  hostFailed: "La actualización falló",
  request: "Solicitar permisos",
  requestLabel: "Solicitar permisos para Agent Desktop en {name}",
  requesting: "Solicitando …",
  requestAsked:
    "macOS ha pedido los permisos en {name} y ha abierto allí los Ajustes del Sistema. Cuando la persona de allí active Gitoodo, vuelve a solicitarlo.",
  requestSession:
    "En {name} nadie ha iniciado sesión o la pantalla está bloqueada. Inicia sesión allí y desbloquéala.",
  requestApproved: "Agent Desktop está listo en {name}.",
  requestFailed: "La solicitud falló: {message}",
  permAccessibility: "Accesibilidad",
  permScreen: "Grabación de pantalla",
  permAutomation: "Automatización",
  permSession: "Sesión iniciada y desbloqueada",
  permStuck: "Una sesión que inicia programas",
  permGranted: "Concedido",
  permMissing: "Falta",
  permPerApp: "Se pregunta por app la primera vez",
  desktopStaleHint:
    "Tras una actualización, macOS ya no reconoce el permiso anterior de «Gitoodo Service». «Solicitar de nuevo» lo sustituye.",
  desktopRefused: "Versión {version} · se rechazó a un worker porque falta un permiso",
  permRequest: "Solicitar permiso",
  permRequestAgain: "Solicitar de nuevo",
  permRequesting: "Solicitando …",
  permStale: "Necesario de nuevo tras la actualización",
  desktopWhere:
    "Si los workers pueden usar el escritorio de un equipo para pruebas, y cuándo, se ajusta por equipo en «Equipos de workers».",
  checklistTitle: "Permisos en {name}",
  checklistLinux:
    "Inicia sesión en el escritorio gráfico de {name}. Gitoodo usa su bus de accesibilidad AT-SPI. Wayland puede pedir permiso para capturar la pantalla.",
  checklistMac:
    "Para que los workers comprueben apps de escritorio en {name}, «Gitoodo Service» necesita allí estos permisos de macOS. La persona que está en ese Mac los activa una vez:",
  checklistWindows:
    "Para que los workers comprueben apps de escritorio en {name}, Windows no necesita ningún permiso, pero sí esto:",
  purposeAccessibility: "para que los agentes manejen ventanas, menús y teclas",
  purposeScreen: "para que los agentes vean lo que hay en la pantalla",
  purposeSession: "Agent Desktop solo funciona con una pantalla visible",
  checklistHow:
    "Antes de que macOS pregunte, Gitoodo explica en {name}, en una ventana propia, para qué sirven los permisos. «Abrir Ajustes del Sistema» lleva allí a Privacidad y seguridad, donde se activa «Gitoodo Service». Sin ellos, todo lo demás sigue funcionando.",
};

export const skillsHi: Shape<typeof skills.de> = {
  writeFailedHint:
    "अपने असिस्टेंट के स्किल फ़ोल्डरों में लिखने की अनुमति जाँचें, फिर दोबारा कोशिश करें।",
  title: "स्किल",
  intro:
    "Gitoodo अपनी स्किल हर असिस्टेंट के स्किल फ़ोल्डर में रखता है और उन्हें खुद अपडेट रखता है। उसी नाम का आपका अपना फ़ोल्डर जैसा है वैसा रहता है।",
  questions: "प्रश्न प्रारूप",
  folderClaude: "Claude Code",
  folderShared: "Codex और अन्य असिस्टेंट",
  folderGemini: "Gemini CLI",
  stateCurrent: "सभी असिस्टेंट के लिए अपडेट",
  statePending: "सेट हो रही है: {folders}",
  stateOwn: "आपका अपना संस्करण, बना रहेगा: {folders}",
  access: "{folder} के स्किल फ़ोल्डर का ऐक्सेस आवश्यक",
  choose: "फ़ोल्डर ऐक्सेस दें",
  refresh: "फिर से सेट करें",
  requirements: "आवश्यकताएँ",
  requirementsText:
    "Agent Desktop macOS और Windows के लिए एक ओपन-सोर्स टूल (Apache-2.0) है। Gitoodo इसे अपने Node रनटाइम के साथ ~/.local/share/gitoodo/assistants में इंस्टॉल करता है, इसे यहाँ और वर्कर कंप्यूटरों पर रोज़ अपडेट करता है, और इसके लिए सीधा संस्करण चाहिए। macOS एक बार ऐक्सेसिबिलिटी और स्क्रीन रिकॉर्डिंग माँगता है; Windows पर किसी का साइन इन होना और स्क्रीन अनलॉक होना ज़रूरी है।",
  snippet: "AGENTS.md अनुभाग",
  folderMessage: "दिखाए गए स्किल फ़ोल्डर का ऐक्सेस दें।",
  folderWrong: "दिखाया गया स्किल फ़ोल्डर चुनें।",
  desktopTitle: "Agent Desktop",
  desktopIntro:
    "इससे वर्कर अपने बदलाव जाँचने के लिए डेस्कटॉप ऐप चलाते हैं: क्लिक, टाइप, स्क्रीन पढ़ना। Gitoodo इसे यहाँ और आपके वर्कर कंप्यूटरों पर अपडेट रखता है।",
  desktopOffer:
    "वैकल्पिक: Agent Desktop के साथ वर्कर डेस्कटॉप ऐप खुद जाँचते हैं। उसके बाद Gitoodo इसे अपने-आप अपडेट रखता है।",
  desktopChecking: "Agent Desktop जाँचा जा रहा है …",
  desktopCheckFailed: "Agent Desktop की स्थिति पढ़ी नहीं जा सकी।",
  desktopStore:
    "Agent Desktop के लिए Gitoodo का सीधा संस्करण चाहिए; App Store संस्करण इसे इंस्टॉल नहीं कर सकता।",
  desktopMissing: "इस कंप्यूटर पर इंस्टॉल नहीं है।",
  desktopReady: "संस्करण {version} · अपडेट और तैयार",
  desktopOutdated: "संस्करण {version} · {latest} उपलब्ध है और अपने-आप आएगा",
  desktopNeedsPermission: "संस्करण {version} · एक अनुमति अभी बाकी है",
  desktopUpdating: "इंस्टॉल या अपडेट हो रहा है …",
  desktopInstall: "इंस्टॉल करें",
  desktopUpdate: "अभी अपडेट करें",
  desktopGrantHint:
    "ये अनुमतियाँ „Gitoodo Service“ की हैं, यानी वह प्रोग्राम जिसके तहत वर्कर चलते हैं। माँगने के बाद macOS पूछता है और सिस्टम सेटिंग्स खुलती हैं: वहाँ „Gitoodo Service“ चालू करें। यह पेज इसे अपने आप देख लेता है।",
  desktopFailed: "पिछला अपडेट विफल: {message}",
  desktopHosts: "वर्कर कंप्यूटर",
  desktopHostsHint:
    "macOS: वहाँ मौजूद व्यक्ति सिस्टम सेटिंग्स में अनुमतियों की पुष्टि करता है। Windows को कोई अनुमति नहीं चाहिए, लेकिन वहाँ किसी का साइन इन होना और स्क्रीन अनलॉक होना ज़रूरी है।",
  hostPending: "अगले सेटअप के साथ आएगा",
  hostReady: "संस्करण {version} · तैयार",
  hostPermission: "एक अनुमति का इंतज़ार",
  hostFailed: "अपडेट विफल",
  request: "अनुमतियाँ माँगें",
  requestLabel: "{name} पर Agent Desktop के लिए अनुमतियाँ माँगें",
  requesting: "माँगी जा रही हैं …",
  requestAsked:
    "{name} पर macOS ने अनुमतियाँ माँगी हैं और वहाँ सिस्टम सेटिंग्स खोली हैं। वहाँ मौजूद व्यक्ति के Gitoodo चालू करते ही फिर से माँगें।",
  requestSession:
    "{name} पर कोई साइन इन नहीं है या स्क्रीन लॉक है। वहाँ साइन इन करें और उसे अनलॉक करें।",
  requestApproved: "{name} पर Agent Desktop तैयार है।",
  requestFailed: "अनुरोध विफल: {message}",
  permAccessibility: "ऐक्सेसिबिलिटी",
  permScreen: "स्क्रीन रिकॉर्डिंग",
  permAutomation: "ऑटोमेशन",
  permSession: "साइन इन, अनलॉक सत्र",
  permStuck: "प्रोग्राम शुरू करने वाला सत्र",
  permGranted: "दी गई",
  permMissing: "नहीं दी गई",
  permPerApp: "हर ऐप के लिए पहली बार पूछा जाता है",
  desktopStaleHint:
    "अपडेट के बाद macOS „Gitoodo Service“ की पिछली अनुमति को नहीं पहचानता। „फिर से माँगें“ उसे बदल देता है।",
  desktopRefused: "संस्करण {version} · एक वर्कर को रोका गया, क्योंकि एक अनुमति नहीं है",
  permRequest: "अनुमति माँगें",
  permRequestAgain: "फिर से माँगें",
  permRequesting: "माँगी जा रही है …",
  permStale: "अपडेट के बाद फिर से ज़रूरी",
  desktopWhere:
    "वर्कर किसी मशीन का डेस्कटॉप टेस्ट के लिए कब इस्तेमाल कर सकते हैं, यह हर मशीन के लिए “वर्कर मशीनें” में सेट होता है।",
  checklistTitle: "{name} पर अनुमतियाँ",
  checklistLinux:
    "{name} के ग्राफ़िकल डेस्कटॉप में साइन इन करें। Gitoodo उसके AT-SPI एक्सेसिबिलिटी बस का उपयोग करता है। Wayland स्क्रीन कैप्चर के लिए अनुमति माँग सकता है।",
  checklistMac:
    "वर्कर {name} पर डेस्कटॉप ऐप्स जाँच सकें, इसके लिए वहाँ „Gitoodo Service“ को ये macOS अनुमतियाँ चाहिए। उस Mac पर मौजूद व्यक्ति इन्हें एक बार चालू करता है:",
  checklistWindows:
    "वर्कर {name} पर डेस्कटॉप ऐप्स जाँच सकें, इसके लिए Windows को कोई अनुमति नहीं चाहिए, बस यह:",
  purposeAccessibility: "ताकि एजेंट विंडो, मेनू और कुंजियाँ चला सकें",
  purposeScreen: "ताकि एजेंट देख सकें कि स्क्रीन पर क्या है",
  purposeSession: "Agent Desktop केवल दिखाई देने वाली स्क्रीन पर काम करता है",
  checklistHow:
    "macOS के पूछने से पहले Gitoodo {name} पर अपनी एक विंडो में बताता है कि अनुमतियाँ किसलिए हैं। „सिस्टम सेटिंग्स खोलें“ वहाँ गोपनीयता और सुरक्षा पर ले जाता है, जहाँ „Gitoodo Service“ चालू किया जाता है। इनके बिना बाकी सारा काम चलता रहता है।",
};

export const skillsZhHans: Shape<typeof skills.de> = {
  writeFailedHint: "请检查各助手技能文件夹的写入权限，然后重试。",
  title: "技能",
  intro:
    "Gitoodo 会把它的技能放进每个助手的技能文件夹，并自行保持最新。你自己的同名文件夹保持不变。",
  questions: "问题格式",
  folderClaude: "Claude Code",
  folderShared: "Codex 及其他助手",
  folderGemini: "Gemini CLI",
  stateCurrent: "所有助手均为最新",
  statePending: "正在设置：{folders}",
  stateOwn: "你自己的版本，保持不变：{folders}",
  access: "需要访问 {folder} 的技能文件夹",
  choose: "允许访问文件夹",
  refresh: "重新设置",
  requirements: "运行要求",
  requirementsText:
    "Agent Desktop 是适用于 macOS 和 Windows 的开源工具（Apache-2.0）。Gitoodo 使用自带的 Node 运行时将其安装到 ~/.local/share/gitoodo/assistants，每天在本机和工作电脑上更新它，为此需要直接下载版。macOS 需要一次性授予辅助功能和录屏权限；在 Windows 上必须有人登录且屏幕已解锁。",
  snippet: "AGENTS.md 片段",
  folderMessage: "允许访问显示的技能文件夹。",
  folderWrong: "请选择显示的技能文件夹。",
  desktopTitle: "Agent Desktop",
  desktopIntro:
    "Worker 用它操作桌面应用来检查自己的更改：点击、输入、读取屏幕。Gitoodo 会在本机和你的工作电脑上保持它最新。",
  desktopOffer:
    "可选：有了 Agent Desktop，Worker 可以自行检查桌面应用。之后 Gitoodo 会自动保持它最新。",
  desktopChecking: "正在检查 Agent Desktop …",
  desktopCheckFailed: "无法读取 Agent Desktop 的状态。",
  desktopStore: "Agent Desktop 需要 Gitoodo 的直接下载版；App Store 版不能安装它。",
  desktopMissing: "本机未安装。",
  desktopReady: "版本 {version} · 最新且就绪",
  desktopOutdated: "版本 {version} · {latest} 已发布，将自动更新",
  desktopNeedsPermission: "版本 {version} · 仍缺少一项权限",
  desktopUpdating: "正在安装或更新 …",
  desktopInstall: "安装",
  desktopUpdate: "立即更新",
  desktopGrantHint:
    "这些权限属于“Gitoodo Service”，即 Worker 运行所用的程序。请求后 macOS 会询问并打开系统设置：请在那里开启“Gitoodo Service”。此页面会自动发现。",
  desktopFailed: "上次更新失败：{message}",
  desktopHosts: "工作电脑",
  desktopHostsHint:
    "macOS：由那里的人在系统设置中确认权限。Windows 不需要权限，但那里必须有人登录且屏幕已解锁。",
  hostPending: "将随下次设置一起安装",
  hostReady: "版本 {version} · 就绪",
  hostPermission: "正在等待一项权限",
  hostFailed: "更新失败",
  request: "请求权限",
  requestLabel: "为 {name} 上的 Agent Desktop 请求权限",
  requesting: "正在请求 …",
  requestAsked: "macOS 已在 {name} 上请求权限并打开系统设置。那里的人开启 Gitoodo 后，请再次请求。",
  requestSession: "{name} 上无人登录或屏幕已锁定。请在那里登录并解锁。",
  requestApproved: "Agent Desktop 已在 {name} 上就绪。",
  requestFailed: "请求失败：{message}",
  permAccessibility: "辅助功能",
  permScreen: "录屏",
  permAutomation: "自动化",
  permSession: "已登录且未锁定的会话",
  permStuck: "能启动程序的会话",
  permGranted: "已授予",
  permMissing: "缺失",
  permPerApp: "每个应用首次使用时询问",
  desktopStaleHint: "更新后 macOS 不再识别“Gitoodo Service”之前的授权。“再次请求”会替换它。",
  desktopRefused: "版本 {version} · 有 Worker 因缺少权限被拒绝",
  permRequest: "请求权限",
  permRequestAgain: "再次请求",
  permRequesting: "正在请求 …",
  permStale: "更新后需重新授权",
  desktopWhere: "Worker 是否以及何时可以使用某台机器的桌面进行测试，在“工作机”中按机器设置。",
  checklistTitle: "{name} 上的权限",
  checklistLinux:
    "请登录 {name} 的图形桌面。Gitoodo 使用该桌面的 AT-SPI 无障碍总线。Wayland 可能会在截屏时请求授权。",
  checklistMac:
    "要让 Worker 在 {name} 上检查桌面应用，“Gitoodo Service”在那里需要以下 macOS 权限。由那台 Mac 前的人打开一次：",
  checklistWindows: "要让 Worker 在 {name} 上检查桌面应用，Windows 不需要任何权限，但需要：",
  purposeAccessibility: "让代理操作窗口、菜单和按键",
  purposeScreen: "让代理看到屏幕上的内容",
  purposeSession: "Agent Desktop 只能操作可见的屏幕",
  checklistHow:
    "在 macOS 询问之前，Gitoodo 会在 {name} 上用自己的窗口说明这些权限的用途。“打开系统设置”会转到那里的“隐私与安全性”，在其中打开“Gitoodo Service”。没有这些权限，其他工作照常进行。",
};

export const skillsAr: Shape<typeof skills.de> = {
  writeFailedHint: "تحقق من إذن الكتابة في مجلدات المهارات لدى مساعديك، ثم حاول مجددًا.",
  title: "المهارات",
  intro:
    "يضع Gitoodo مهاراته في مجلد المهارات لدى كل مساعد ويحدّثها بنفسه. يبقى مجلدك الخاص الذي يحمل الاسم نفسه دون تغيير.",
  questions: "تنسيق الأسئلة",
  folderClaude: "Claude Code",
  folderShared: "Codex ومساعدون آخرون",
  folderGemini: "Gemini CLI",
  stateCurrent: "محدّثة لدى جميع المساعدين",
  statePending: "قيد الإعداد: {folders}",
  stateOwn: "نسختك الخاصة، تبقى كما هي: {folders}",
  access: "يلزم الوصول إلى مجلد المهارات لدى {folder}",
  choose: "السماح بالوصول إلى المجلد",
  refresh: "إعادة الإعداد",
  requirements: "المتطلبات",
  requirementsText:
    "Agent Desktop أداة مفتوحة المصدر (Apache-2.0) لنظامي macOS وWindows. يثبّتها Gitoodo مع بيئة Node خاصة به في \u2066~/.local/share/gitoodo/assistants\u2069، ويحدّثها يوميًا هنا وعلى حواسيب العمّال، ويحتاج لذلك إلى النسخة المباشرة. يطلب macOS مرة واحدة إذني إمكانية الوصول وتسجيل الشاشة؛ وعلى Windows يجب أن يكون أحد مسجّل الدخول والشاشة غير مقفلة.",
  snippet: "قسم AGENTS.md",
  folderMessage: "اسمح بالوصول إلى مجلد المهارات المعروض.",
  folderWrong: "اختر مجلد المهارات المعروض.",
  desktopTitle: "Agent Desktop",
  desktopIntro:
    "يستخدمه العمّال لتشغيل تطبيقات سطح المكتب وفحص تغييراتهم: النقر والكتابة وقراءة الشاشة. يحدّثه Gitoodo هنا وعلى حواسيب العمّال لديك.",
  desktopOffer:
    "اختياري: مع Agent Desktop يفحص العمّال تطبيقات سطح المكتب بأنفسهم. بعد ذلك يحدّثه Gitoodo تلقائيًا.",
  desktopChecking: "جارٍ فحص Agent Desktop …",
  desktopCheckFailed: "تعذّرت قراءة حالة Agent Desktop.",
  desktopStore:
    "يحتاج Agent Desktop إلى النسخة المباشرة من Gitoodo؛ لا يمكن لنسخة App Store تثبيته.",
  desktopMissing: "غير مثبّت على هذا الحاسوب.",
  desktopReady: "الإصدار {version} · محدّث وجاهز",
  desktopOutdated: "الإصدار {version} · الإصدار {latest} متاح وسيصل تلقائيًا",
  desktopNeedsPermission: "الإصدار {version} · ما زال إذن واحد ناقصًا",
  desktopUpdating: "جارٍ التثبيت أو التحديث …",
  desktopInstall: "تثبيت",
  desktopUpdate: "التحديث الآن",
  desktopGrantHint:
    "هذه الأذونات تخص „Gitoodo Service“، البرنامج الذي يعمل العمّال تحته. بعد الطلب يسأل macOS وتُفتح إعدادات النظام: فعّل „Gitoodo Service“ هناك. تلاحظ هذه الصفحة ذلك تلقائيًا.",
  desktopFailed: "فشل آخر تحديث: {message}",
  desktopHosts: "حواسيب العمّال",
  desktopHostsHint:
    "macOS: يؤكد الشخص الموجود هناك الأذونات في إعدادات النظام. لا يحتاج Windows إلى أذونات، لكن يجب أن يكون أحد مسجّل الدخول هناك والشاشة غير مقفلة.",
  hostPending: "يصل مع الإعداد التالي",
  hostReady: "الإصدار {version} · جاهز",
  hostPermission: "بانتظار إذن",
  hostFailed: "فشل التحديث",
  request: "طلب الأذونات",
  requestLabel: "طلب الأذونات: Agent Desktop على {name}",
  requesting: "جارٍ الطلب …",
  requestAsked:
    "طلب macOS الأذونات على {name} وفتح إعدادات النظام هناك. حين يفعّل الشخص هناك Gitoodo، اطلب مجددًا.",
  requestSession: "لا أحد مسجّل الدخول على {name} أو أن شاشته مقفلة. سجّل الدخول هناك وافتح القفل.",
  requestApproved: "Agent Desktop جاهز على {name}.",
  requestFailed: "فشل الطلب: {message}",
  permAccessibility: "إمكانية الوصول",
  permScreen: "تسجيل الشاشة",
  permAutomation: "الأتمتة",
  permSession: "جلسة مسجّلة الدخول وغير مقفلة",
  permStuck: "جلسة تشغّل البرامج",
  permGranted: "ممنوح",
  permMissing: "غير ممنوح",
  permPerApp: "يُطلب لكل تطبيق عند أول استخدام",
  desktopStaleHint:
    "بعد التحديث لم يعد macOS يتعرّف على الإذن السابق لـ „Gitoodo Service“. „اطلب مجددًا“ يستبدله.",
  desktopRefused: "الإصدار {version} · رُفض أحد العمّال لأن إذنًا ما ينقص",
  permRequest: "طلب الإذن",
  permRequestAgain: "اطلب مجددًا",
  permRequesting: "جارٍ الطلب …",
  permStale: "مطلوب مجددًا بعد التحديث",
  desktopWhere:
    "يُضبط لكل جهاز في «أجهزة العمل» ما إذا كان العمّال يستخدمون سطح مكتبه للاختبارات ومتى.",
  checklistTitle: "الأذونات على {name}",
  checklistLinux:
    "سجّل الدخول إلى سطح المكتب الرسومي على {name}. يستخدم Gitoodo ناقل تسهيلات الاستخدام AT-SPI. قد يطلب Wayland إذنًا لالتقاط الشاشة.",
  checklistMac:
    "لكي يختبر العمّال تطبيقات سطح المكتب على {name}، يحتاج „Gitoodo Service“ هناك إلى أذونات macOS هذه. يفعّلها الشخص الموجود عند جهاز Mac مرة واحدة:",
  checklistWindows:
    "لكي يختبر العمّال تطبيقات سطح المكتب على {name}، لا يحتاج Windows إلى أي إذن، بل إلى هذا:",
  purposeAccessibility: "ليتحكم الوكلاء في النوافذ والقوائم والمفاتيح",
  purposeScreen: "ليرى الوكلاء ما يظهر على الشاشة",
  purposeSession: "يعمل Agent Desktop على شاشة مرئية فقط",
  checklistHow:
    "قبل أن يسأل macOS، يشرح Gitoodo على {name} في نافذة خاصة به الغرض من الأذونات. يقود „فتح إعدادات النظام“ هناك إلى الخصوصية والأمن، حيث يُفعَّل „Gitoodo Service“. وبدونها يستمر كل عمل آخر.",
};
