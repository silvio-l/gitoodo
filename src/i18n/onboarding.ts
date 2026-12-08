import { defineMessages } from "./define";

/** First-run onboarding: language, orchestrator or direct, first account, repos, notifications, autostart and shortcut, done. */
export const onboarding = defineMessages({
  de: {
    title: "Willkommen bei Gitoodo",
    progress: "Schritt {step} von {total}",
    back: "Zurück",
    next: "Weiter",
    skip: "Überspringen",
    leave: "Einführung schließen",

    languageTitle: "Sprache",
    languageText:
      "Gitoodo folgt der Systemsprache. Du kannst sie jederzeit in den Einstellungen ändern.",

    accountTitle: "Mit deiner Forge verbinden",
    accountText:
      "Auf deiner Forge liegt alles, womit Gitoodo arbeitet: Issues, Branches und Pull Requests. Gitoodo verbindet sich mit Forgejo, Gitea, GitHub und GitLab, auch selbst gehostet. Du brauchst nur die Adresse und einen Token, und der Assistent führt dich zum passenden Token.",
    accountAdd: "Konto verbinden",
    accountConnected: "Konto verbunden. Weitere Konten fügst du in den Einstellungen hinzu.",
    accountReplace: "Anderes Konto verbinden",
    accountReplaceLabel: "{account} trennen und ein anderes Konto verbinden",
    accountReplaceFailed: "Das Konto ließ sich nicht trennen.",
    accountOrchestratorHint:
      "Verbinde hier dein eigenes Konto. Es braucht Admin- oder Owner-Rechte, damit Gitoodo die Repos einrichten kann. Ein separates Worker-Konto, unter dem der Orchestrator arbeitet, folgt im Schritt „Worker-Konto“.",

    notifyTitle: "Mitteilungen",
    notifyText:
      "Braucht ein Worker oder ein anderer Agent eine Entscheidung von dir, meldet sich Gitoodo, auch bei geschlossenem Fenster. Dafür fragt das System einmal um Erlaubnis.",
    notifyTextDirect:
      "Braucht einer deiner Agenten eine Entscheidung von dir, meldet sich Gitoodo, auch bei geschlossenem Fenster. Dafür fragt das System einmal um Erlaubnis.",
    notifyAllow: "Mitteilungen erlauben",
    notifyGranted: "Mitteilungen sind erlaubt.",
    notifyUnknown:
      "Gitoodo zeigt Mitteilungen über das System. Du kannst sie dort jederzeit ändern.",

    autostartTitle: "Start und globales Tastenkürzel",
    autostartText:
      "Startet Gitoodo mit der Anmeldung, ist der Stand schon aktuell, wenn du das erste Mal hinsiehst.",
    autostartLabel: "Bei der Anmeldung starten (empfohlen)",
    autostartFailed: "Der Start bei der Anmeldung ließ sich nicht einstellen.",
    shortcutLabel: "Gitoodo mit {shortcut} öffnen",
    shortcutText:
      "Mit diesem globalen Tastenkürzel öffnest du Gitoodo aus jeder App. Ändern kannst du es in den Einstellungen.",
    shortcutFailed:
      "Das globale Tastenkürzel ist schon belegt. Du kannst in den Einstellungen ein anderes wählen.",

    doneTitle: "Alles bereit",
    doneOverview: "Als Nächstes öffnet sich dein Überblick in einem eigenen Fenster.",
    doneTrayMac:
      "Gitoodo sitzt als Haken oben rechts in der Menüleiste. Schließt du das Fenster, läuft es dort weiter; ein Klick auf den Haken öffnet es wieder.",
    doneTrayOther:
      "Gitoodo sitzt als Haken im Infobereich der Taskleiste. Schließt du das Fenster, läuft es dort weiter; ein Klick auf den Haken öffnet es wieder.",
    doneCheck:
      "Wird der Haken rot, wartet etwas Neues auf dich. Hast du es angesehen, wird er wieder normal.",
    finish: "Zum Überblick",
    finishSetup: "Orchestrator einrichten",
    doneSetup:
      "Als Nächstes richtet der Assistent den Orchestrator ein: Dienst, Labels, Repo, Arbeitskopie, Agenten-Anleitung und den ersten Worker.",
    modeTitle: "Wie soll Gitoodo arbeiten?",
    modeText:
      "Als Orchestrator setzt Gitoodo deine Issues mit Coding-Agenten um; jedes Repository mit Autopilot arbeitet seine Issues selbst ab. Ohne Orchestrator zeigt es nur „Fragen an mich“, also was auf dich wartet.",

    restart: "Einführung ansehen",
    restartHint:
      "Sprache, Arbeitsweise, Konto, Repos, Mitteilungen und Start noch einmal durchgehen",
    phases: "Fortschritt der Einführung",
    phaseStart: "Willkommen",
    phaseAccount: "Konto",
    phaseMode: "Arbeitsweise",
    phaseSystem: "Mitteilungen & Start",
    phaseDone: "Fertig",
    welcomeText:
      "Gitoodo ist ein Orchestrator für deine Repos. Du schreibst Issues selbst oder beschreibst ein Vorhaben und lässt Gitoodo es in Issues zerlegen; Coding-Agenten arbeiten sie als Worker ab, bis alles gemergt ist. Die Einrichtung dauert ein paar Minuten, und jeden Schritt kannst du überspringen.",
    panelLanguageTitle: "Du entscheidest, die Worker bauen",
    panelLanguageText:
      "Jeder Worker setzt ein Issue in einem eigenen Branch um. Fehlt ihm eine Entscheidung, fragt er dich, und seine Empfehlung ist schon ausgewählt.",
    panelAccountTitle: "Dein Token bleibt im Schlüsselbund",
    panelAccountText:
      "Gitoodo schreibt ihn in keine Datei und kein Log. Netzwerkzugriffe laufen nur im Kern der App, nicht in der Oberfläche.",
    panelModeTitle: "Mit dem Abo, das du schon hast",
    panelModeText:
      "Der Orchestrator nutzt Claude Code, Codex, Antigravity oder Gemini CLI auf deinem Rechner, einen API-Key brauchst du nicht. Umschalten kannst du jederzeit in den Einstellungen.",
    panelNotifyTitle: "Nur bei Fragen an dich",
    panelNotifyText:
      "Was die Worker sonst erledigen, siehst du im Überblick, ohne eigene Mitteilung.",
    panelNotifyTextDirect:
      "Neue Issues und Pull Requests siehst du im Überblick, ohne eigene Mitteilung.",
    panelAutostartTitle: "Alle Tastaturkürzel auf einen Blick",
    panelAutostartText:
      "F1 öffnet „Hilfe & Feedback“, dort stehen alle Tastaturkürzel. Jeder Schritt in Gitoodo geht auch ohne Maus.",
    panelDoneTitle: "Jederzeit wiederholbar",
    panelDoneText:
      "Diese Einführung findest du jederzeit im Menü „Hilfe & Feedback“ unter „Erste Schritte“.",
    workersTitle: "Worker auf diesem Rechner",
    workersText:
      "Wo der Dispatcher läuft, laufen auch Worker: Dieser Rechner ist immer ein Worker-Rechner. Weitere Rechner fügst du später unter Einstellungen → Worker- und Testrechner hinzu.",
    workersCount: "Worker gleichzeitig",
    workersCountHint:
      "So viele Worker laufen höchstens gleichzeitig, mindestens einer. Dieser Rechner startet nur so viele, wie seine Prozessorkerne tragen.",
    workersCountInvalid: "Gib eine ganze Zahl ab 1 ein.",
    workersName: "Name dieses Rechners",
    workersNameHint:
      "Ein Issue mit dem Label host:{name} läuft nur auf dem Rechner „{name}“. Issues ohne host:-Label laufen auf jedem Worker-Rechner, also auch hier.",
    workersLabelsTitle: "Labels für Rechner, die es hier nicht gibt",
    workersLabelsText:
      "Deine Issues nennen Rechner, die es hier nicht gibt. Ist einer davon dieser Rechner, übernimm den Namen; die übrigen richtest du später unter Einstellungen → Worker- und Testrechner ein.",
    workersLabelIssues: {
      one: "{count} Issue",
      other: "{count} Issues",
    },
    workersAliased: "„{host}“ ist jetzt ein Name dieses Rechners.",
    workersSaveFailed:
      "Die Einstellungen ließen sich nicht speichern. Du kannst sie später unter Einstellungen ändern.",
    panelWorkersTitle: "Dieser Rechner arbeitet mit",
    panelWorkersText:
      "Worker sind die Coding-Agenten, die deine Issues bearbeiten. Sie laufen hier und auf jedem weiteren Rechner, den du verbindest. Sie folgen nur dem Issue und den Kommentaren vertrauenswürdiger Personen; Kommentare anderer sind für sie nie eine Anweisung.",
    modeOrchestratorHint:
      "Gitoodo zerlegt Vorhaben in Issues, startet für jedes bereite Issue einen Coding-Agenten und merged das Ergebnis. Danach richtet ein Assistent die Dienste ein.",
    modeDirectHint:
      "Nur der Überblick: Gitoodo zeigt dir Fragen deiner Agenten, Issues und Pull Requests. Die Arbeit startest du selbst.",
    modeRecommended: "Empfohlen",
    modeStoreHint:
      "Nicht in dieser Store-Version: Die Sandbox erlaubt keine Hintergrunddienste und Worker. Den Orchestrator gibt es in der Version zum direkten Download.",
    setupUnsupported: "Nicht in dieser Version",
    setupUnsupportedHint:
      "Diese Version kann keine Hintergrunddienste einrichten. Den Orchestrator gibt es in der Version zum direkten Download.",
    setupAgentChecking: "Prüfe {agent} …",
    setupAgentReady: "{agent} ist installiert und angemeldet; die Worker können starten.",
    setupAgentUnready: "Ohne {agent} startet kein Worker.",
    setupAgentUnknown:
      "Ob {agent} installiert und angemeldet ist, ließ sich nicht prüfen. Prüfe es im Terminal und dann hier erneut.",
    setupAgentRecheck: "Erneut prüfen",
    setupDoneAgent:
      "Eingerichtet. Die Worker starten, sobald {agent} installiert und angemeldet ist.",
    panelReposText:
      "Unter Einstellungen → Repos findest du dieselben Schalter, auch für Konten, die du später verbindest.",
    setupTitle: "Orchestrator einrichten",
    setupText:
      "Gitoodo richtet alles auf einmal ein: Labels aller gelesenen Repos, die Repos, die du eben angekreuzt hast, dazu Hintergrunddienst, Skill und den Dispatcher (der Dienst, der Worker startet). Du entscheidest nur, was mit bereits offenen Issues passiert.",
    setupLoading: "Lese die gewählten Repos …",
    setupLoadFailed: "Die gewählten Repos ließen sich nicht lesen.",
    setupNone:
      "Du hast keine Repos gewählt. Geh einen Schritt zurück und wähle die Repos, in denen Gitoodo arbeiten soll.",
    setupBacklog: "Bereits offene Issues",
    setupBacklogNew: "Gitoodo fasst bestehende Issues nicht an und bearbeitet nur neue.",
    setupBacklogReady:
      "Bestehende Issues ohne Status kommen in die Warteschlange und werden bearbeitet.",
    setupBacklogAsk: "Gitoodo prüft bestehende Issues und fragt bei unklaren nach.",
    setupRun: "Jetzt einrichten",
    setupService: "Klassifizierer (ordnet neue Issues ein)",
    setupKeychain: "Zugriff der Dienste auf den Schlüsselbund",
    setupKeychainHint:
      "Gitoodo erlaubt den Hintergrunddiensten, deinen Token zu lesen. Nur falls macOS nachfragt: Wähle „Immer erlauben“, dann fragt es nicht wieder.",
    setupSkill: "Skill für den Worker",
    setupDispatcher: "Dispatcher (startet die Worker)",
    setupProgress: "Repos eingerichtet: {done} von {total}",
    setupReposTitle: "Repos",
    setupPartial:
      "Nicht alles ließ sich einrichten. Versuche es erneut oder hole es später unter Einstellungen › Orchestrierung nach.",
    setupRetry: "Erneut versuchen",
    setupFailed: "Fehlgeschlagen",
    setupFailedPart: "Fehlgeschlagen: {part}",
    setupCauseNotLoaded:
      "Das System hat den Dienst nicht geladen. „Erneut versuchen“ lädt ihn noch einmal.",
    setupCauseNotAnswering: "Der Dienst ist eingerichtet, antwortet aber nicht.",
    setupCauseNotInstalled: "Der Dienst ist nicht eingerichtet.",
    setupCauseNotRunning: "Der Dienst läuft nicht.",
    setupDetails: "Details",
    setupPartLabels: "Labels",
    setupPartActivate: "Aktivieren",
    setupPartClone: "Lokale Kopie",
    setupWorking: "Läuft …",
    setupWaiting: "Wartet",
    setupSkipped: "Schon vorhanden",
    setupOk: "Erledigt",
    panelSetupTitle: "Eine Einrichtung für alle Repos",
    panelSetupText:
      "Eigene Label-Namen, einzelne Repos und Agenten-Anweisungen stellst du später unter Einstellungen › Orchestrierung ein.",
    panelReposTitle: "Ein Repo, ein Schalter",
    reposRetry: "Erneut laden",
    reposShownOff: "Gefundene aus",
    reposShownOn: "Gefundene an",
    reposAllOff: "Alle aus",
    reposAllOn: "Alle an",
    reposSearch: "Repos suchen",
    reposCount: "{on} von {total} an",
    reposNone:
      "Ohne verbundenes Konto gibt es hier noch nichts zu wählen. Repos schaltest du jederzeit unter Einstellungen → Repos ein oder aus.",
    reposText:
      "Eingeschaltete Repos liest Gitoodo. In welchen davon es arbeitet, wählst du gleich danach. Ausgeschaltete fragt es gar nicht erst ab.",
    reposTextDirect:
      "Eingeschaltete Repos liest Gitoodo und zeigt ihre Issues und Pull Requests im Überblick. Ausgeschaltete fragt es gar nicht erst ab.",
    reposTitle: "Welche Repos soll Gitoodo lesen?",
    panelWorkTitle: "Erst wenige, dann mehr",
    panelWorkText:
      "Fang mit einem Repo und wenigen Workern an. Weitere Repos schaltest du jederzeit unter Einstellungen → Repos mit einem Schalter ein.",
    panelFirstTitle: "Gitoodo arbeitet im Hintergrund",
    panelFirstText:
      "Du musst die App nicht offen lassen. Fragen der Worker kommen als Mitteilung und im Issue.",
    workTitle: "Welche Repos soll Gitoodo bearbeiten?",
    workText:
      "In angekreuzten Repos setzt Gitoodo Labels, stellt Fragen und lässt Worker freigegebene Issues bearbeiten. Alle übrigen bleiben sichtbar, Gitoodo arbeitet dort aber nicht. Bereits aktive Repos sind angekreuzt.",
    workReposTitle: "Repos zum Bearbeiten",
    workNoneChosen: "Noch kein Repo angekreuzt. Gitoodo startet dann keine Arbeit.",
    workChosen: "Angekreuzt: {count} von {total}",
    workSearch: "Repos suchen",
    workTip: "Weitere Repos schaltest du später unter Einstellungen → Repos ein.",
    setupLabelsIntro:
      "Gitoodo überträgt die Labels aller gelesenen Repos ({count}) in sein eigenes System, mit einer Bestätigung für alle. Alte Labels wie status:bereit oder prio:1 liest es weiter, schreibt aber nur die neuen. Nichts wird gelöscht.",
    setupPicked: "Gitoodo arbeitet in {count} von {total} Repos; die übrigen bleiben nur sichtbar.",
    setupPickedNone:
      "Du hast kein Repo zum Bearbeiten angekreuzt. Die Einrichtung überträgt nur die Labels; Arbeit startet keine.",
    setupLabelsDone:
      "Labels: {renamed} umbenannt, {created} neu angelegt, {kept} alte neben ihrem neuen Namen behalten (Gitoodo liest beide).",
    setupMergeGlobal:
      "Deine Repos erlauben „{from}“ nicht; Gitoodo merged dort mit „{to}“. Ändern kannst du das unter Einstellungen › Orchestrierung.",
    setupMergeRepos:
      "Repos mit eigenem Merge-Stil, weil sie den gewählten nicht erlauben: {count}. Einstellungen › Orchestrierung zeigt sie.",
    setupDoneNone:
      "Eingerichtet. Noch arbeitet Gitoodo in keinem Repo; im nächsten Schritt schaltest du eines ein.",
    setupDoneSome: "Fertig. Gitoodo arbeitet jetzt in diesen Repos: {count}.",
    firstTitle: "So geht's weiter",
    firstText:
      "Gitoodo nimmt sich freigegebene Issues vor: mit dem Label „{label}“ oder von einer vertrauenswürdigen Person mit vollständiger Beschreibung. Ein Worker arbeitet in einem eigenen Branch, öffnet einen Pull Request und merged ihn, sobald die Prüfungen grün sind. Fragen stellt er im Issue.",
    firstOffline:
      "Der Dispatcher antwortet noch nicht. Ohne ihn startet kein Worker; Einstellungen › Dienste zeigt, warum.",
    firstWorkers: {
      one: "{count} Worker bereit auf {host}",
      other: "{count} Worker bereit auf {host}",
    },
    firstWorking: "{running} von {max} Workern arbeiten auf {host}",
    firstWaiting: "Wartet auf freigegebene Issues ({count})",
    firstRepos: "in aktiven Repos: {count}",
    firstQueued: "Freigegeben und in der Warteschlange: {count}",
    firstNoRepo: "Gitoodo arbeitet noch in keinem Repo, deshalb startet kein Worker.",
    firstSwitchLabel: "Repo einschalten",
    firstSwitchOn: "Einschalten",
    firstSwitched:
      "{repo} ist eingeschaltet. Offene Issues fremder Autoren brauchen deine Freigabe unter „Fragen an mich“.",
    firstHostWait: {
      one: "{count} Issue wartet auf den Rechner „{host}“, den es hier nicht gibt.",
      other: "{count} Issues warten auf den Rechner „{host}“, den es hier nicht gibt.",
    },
    firstReleaseTitle: "Ein Issue freigeben",
    firstReleaseNone:
      "Kein Issue wartet auf eine Freigabe. Setz das Label „{label}“ an ein Issue, oder leg unten einen Testauftrag an.",
    firstRelease: "Issue freigeben",
    firstReleased: "#{number} ist freigegeben. Ein Worker startet, sobald einer frei ist.",
    firstTestTitle: "Oder: einen Testauftrag anlegen",
    firstTestRepo: "In diesem Repo",
    firstTestName: "Titel",
    firstTestDefault: "Gitoodo-Test: README um einen Satz ergänzen",
    firstTestBody:
      "Testauftrag aus der Einrichtung von Gitoodo.\n\nErgänze in der README einen kurzen Satz, dass dieses Repo mit Gitoodo bearbeitet wird. Ändere sonst nichts.",
    firstTestHint: "Legt ein Issue mit dem Label „{label}“ an; ein Worker nimmt es sofort.",
    firstTestCreate: "Testauftrag anlegen",
    firstTestCreated: "Issue #{number} ist angelegt und freigegeben.",
    firstOpen: "Auf der Forge öffnen",
    firstFailed: "Das ging nicht. Prüfe deine Verbindung und versuch es erneut.",
    firstWatch:
      "Den Fortschritt siehst du in der Seitenleiste unter dem Repository und in seiner Ansicht als Sitzungskachel; jeder Worker meldet sich auch im Issue.",
    phaseRepos: "Repos",
    phaseOrchestrator: "Orchestrator",
  },
  en: {
    title: "Welcome to Gitoodo",
    progress: "Step {step} of {total}",
    back: "Back",
    next: "Next",
    skip: "Skip",
    leave: "Close introduction",

    languageTitle: "Language",
    languageText:
      "Gitoodo follows the system language. You can change it in the settings at any time.",

    accountTitle: "Connect your forge",
    accountText:
      "Your forge holds everything Gitoodo works with: issues, branches and pull requests. Gitoodo connects to Forgejo, Gitea, GitHub and GitLab, self-hosted too. All you need is the address and a token, and the assistant leads you to the right token.",
    accountAdd: "Connect account",
    accountConnected: "Account connected. You can add more accounts in the settings.",
    accountReplace: "Connect another account",
    accountReplaceLabel: "Disconnect {account} and connect another account",
    accountReplaceFailed: "The account could not be disconnected.",
    accountOrchestratorHint:
      "Connect your own account here. It needs admin or owner rights so Gitoodo can set up the repos. A separate worker account for the orchestrator to act as follows in the step “Worker account”.",

    notifyTitle: "Notifications",
    notifyText:
      "When a worker or another agent needs a decision from you, Gitoodo lets you know, even with the window closed. The system asks for permission once.",
    notifyTextDirect:
      "When one of your agents needs a decision from you, Gitoodo lets you know, even with the window closed. The system asks for permission once.",
    notifyAllow: "Allow notifications",
    notifyGranted: "Notifications are allowed.",
    notifyUnknown:
      "Gitoodo shows notifications through the system. You can change them there at any time.",

    autostartTitle: "Start and shortcut",
    autostartText:
      "If Gitoodo starts when you log in, it is already up to date the first time you look.",
    autostartLabel: "Start at login (recommended)",
    autostartFailed: "Starting at login could not be set.",
    shortcutLabel: "Open Gitoodo with {shortcut}",
    shortcutText: "This shortcut opens Gitoodo from any app. You can change it in the settings.",
    shortcutFailed: "The shortcut is already taken. You can choose another one in the settings.",

    doneTitle: "All set",
    doneOverview: "Next, your overview opens in its own window.",
    doneTrayMac:
      "Gitoodo sits as a check mark at the top right of the menu bar. When you close the window, it keeps running there; click the check mark to open it again.",
    doneTrayOther:
      "Gitoodo sits as a check mark in the notification area of the taskbar. When you close the window, it keeps running there; click the check mark to open it again.",
    doneCheck:
      "When the check mark turns red, something new is waiting for you. Once you have looked at it, it turns normal again.",
    finish: "Go to overview",
    finishSetup: "Set up orchestrator",
    doneSetup:
      "Next, the assistant sets up the orchestrator: service, labels, repo, working copy, agent instructions and the first worker.",
    modeTitle: "How should Gitoodo work?",
    modeText:
      "As an orchestrator, Gitoodo implements your issues with coding agents; every repository with the autopilot on works through its issues by itself. Without the orchestrator it only shows “Asked of me”, what is waiting for you.",

    restart: "Show introduction",
    restartHint:
      "Go through language, way of working, account, repos, notifications and startup again",
    phases: "Introduction progress",
    phaseStart: "Start",
    phaseAccount: "Account",
    phaseMode: "Way of working",
    phaseSystem: "Notifications & startup",
    phaseDone: "Done",
    welcomeText:
      "Gitoodo is an orchestrator for your repos. You write issues yourself or describe a plan and let Gitoodo break it down into issues; coding agents work on them as workers until everything is merged. Setup takes a few minutes, and you can skip any step.",
    panelLanguageTitle: "You decide, the workers build",
    panelLanguageText:
      "Each worker implements one issue in its own branch. When it lacks a decision, it asks you, with its recommendation already selected.",
    panelAccountTitle: "Your token stays in the keychain",
    panelAccountText:
      "Gitoodo never writes it to a file or a log. Network access runs only in the app's core, not in the interface.",
    panelModeTitle: "With the subscription you already have",
    panelModeText:
      "The orchestrator uses Claude Code, Codex, Antigravity or Gemini CLI on your computer; you need no API key. You can switch at any time in the settings.",
    panelNotifyTitle: "Only for questions to you",
    panelNotifyText:
      "Everything else the workers get done shows in the overview, without a notification of its own.",
    panelNotifyTextDirect:
      "New issues and pull requests show in the overview, without notifications of their own.",
    panelAutostartTitle: "Every shortcut at a glance",
    panelAutostartText:
      "F1 opens “Help & Feedback”, which lists every keyboard shortcut. Every step in Gitoodo also works without a mouse.",
    panelDoneTitle: "Repeat any time",
    panelDoneText:
      "You find this introduction any time in the “Help & Feedback” menu under “Getting started”.",
    workersTitle: "Workers on this machine",
    workersText:
      "Where the dispatcher runs, workers run too: this machine is always a worker machine. You can add more machines later under Settings → Worker and test machines.",
    workersCount: "Workers at once",
    workersCountHint:
      "At most this many workers run at the same time, at least one. This machine only starts as many as its processor cores carry.",
    workersCountInvalid: "Enter a whole number from 1.",
    workersName: "Name of this machine",
    workersNameHint:
      "An issue with the label host:{name} runs only on the machine “{name}”. Issues without a host: label run on any worker machine, this one included.",
    workersLabelsTitle: "Labels for machines that do not exist here",
    workersLabelsText:
      "Your issues name machines that do not exist here. If one of them is this machine, take over the name; set up the others later under Settings → Worker and test machines.",
    workersLabelIssues: {
      one: "{count} issue",
      other: "{count} issues",
    },
    workersAliased: "“{host}” is now a name of this machine.",
    workersSaveFailed: "The settings could not be saved. You can change them later under Settings.",
    panelWorkersTitle: "This machine pitches in",
    panelWorkersText:
      "Workers are the coding agents that work on your issues. They run here and on every other machine you connect. They follow only the issue and the comments of trusted people; anyone else's comment is never an instruction to them.",
    modeOrchestratorHint:
      "Gitoodo breaks plans into issues, starts a coding agent for every ready issue and merges the result. An assistant then sets up the services.",
    modeDirectHint:
      "Just the overview: Gitoodo shows you your agents' questions, issues and pull requests. You start the work yourself.",
    modeRecommended: "Recommended",
    modeStoreHint:
      "Not in this store version: the sandbox allows no background services and no workers. The orchestrator comes with the direct download version.",
    setupUnsupported: "Not in this version",
    setupUnsupportedHint:
      "This version cannot set up background services. The orchestrator comes with the direct download version.",
    setupAgentChecking: "Checking {agent} …",
    setupAgentReady: "{agent} is installed and signed in; the workers can start.",
    setupAgentUnready: "No worker starts without {agent}.",
    setupAgentUnknown:
      "Whether {agent} is installed and signed in could not be checked. Check it in a terminal, then check again here.",
    setupAgentRecheck: "Check again",
    setupDoneAgent: "Set up. The workers start as soon as {agent} is installed and signed in.",
    panelReposText: "Settings → Repos has the same switches, also for accounts you connect later.",
    setupTitle: "Set up the orchestrator",
    setupText:
      "Gitoodo sets everything up at once: the labels of all repos it reads, the repos you just ticked, plus the background service, skill and the dispatcher (the service that starts workers). You only decide what happens to issues that are already open.",
    setupLoading: "Reading the picked repos …",
    setupLoadFailed: "The picked repos could not be read.",
    setupNone: "You picked no repos. Go back one step and pick the repos Gitoodo should work in.",
    setupBacklog: "Issues already open",
    setupBacklogNew: "Gitoodo leaves existing issues alone and only works on new ones.",
    setupBacklogReady: "Existing issues without a status join the queue and get worked on.",
    setupBacklogAsk: "Gitoodo checks existing issues and asks about unclear ones.",
    setupRun: "Set up now",
    setupService: "Classifier (sorts new issues)",
    setupKeychain: "Keychain access for the services",
    setupKeychainHint:
      "Gitoodo lets the background services read your token. Only if macOS asks: choose “Always Allow” and it will not ask again.",
    setupSkill: "Skill for the worker",
    setupDispatcher: "Dispatcher (starts the workers)",
    setupProgress: "Repos set up: {done} of {total}",
    setupReposTitle: "Repos",
    setupPartial:
      "Not everything could be set up. Try again, or finish it later in Settings › Orchestration.",
    setupRetry: "Try again",
    setupFailed: "Failed",
    setupFailedPart: "Failed: {part}",
    setupCauseNotLoaded: "The system did not load the service. “Try again” loads it once more.",
    setupCauseNotAnswering: "The service is set up but does not answer.",
    setupCauseNotInstalled: "The service is not set up.",
    setupCauseNotRunning: "The service is not running.",
    setupDetails: "Details",
    setupPartLabels: "Labels",
    setupPartActivate: "Switching on",
    setupPartClone: "Local copy",
    setupWorking: "Working …",
    setupWaiting: "Waiting",
    setupSkipped: "Already there",
    setupOk: "Done",
    panelSetupTitle: "One setup for every repo",
    panelSetupText:
      "Own label names, single repos and agent instructions are in Settings › Orchestration later.",
    panelReposTitle: "One repo, one switch",
    reposRetry: "Load again",
    reposShownOff: "Matches off",
    reposShownOn: "Matches on",
    reposAllOff: "All off",
    reposAllOn: "All on",
    reposSearch: "Search repos",
    reposCount: "{on} of {total} on",
    reposNone:
      "Without a connected account there is nothing to choose yet. You can switch repos on or off at any time in Settings → Repos.",
    reposText:
      "Gitoodo reads the repos that are on. Which of them it works in, you pick right after. Repos that are off are not queried at all.",
    reposTextDirect:
      "Gitoodo reads the repos that are on and shows their issues and pull requests in the overview. Repos that are off are not queried at all.",
    reposTitle: "Which repos should Gitoodo read?",
    panelWorkTitle: "Start small, grow later",
    panelWorkText:
      "Start with one repo and few workers. Switch on more repos any time under Settings → Repos with one switch.",
    panelFirstTitle: "Gitoodo works in the background",
    panelFirstText:
      "You need not keep the app open. Workers' questions arrive as notifications and in the issue.",
    workTitle: "Which repos should Gitoodo work on?",
    workText:
      "In ticked repos Gitoodo sets labels, asks questions and lets workers take released issues. All others stay visible, but Gitoodo does no work there. Repos that are already active are ticked.",
    workReposTitle: "Repos to work on",
    workNoneChosen: "No repo ticked yet. Gitoodo then starts no work.",
    workChosen: "Ticked: {count} of {total}",
    workSearch: "Search repos",
    workTip: "Switch on more repos later under Settings → Repos.",
    setupLabelsIntro:
      "Gitoodo moves the labels of all repos it reads ({count}) to its own system, with one confirmation for all. It keeps reading old labels such as status:ready or prio:1, but writes only the new ones. Nothing is deleted.",
    setupPicked: "Gitoodo works in {count} of {total} repos; the others stay visible only.",
    setupPickedNone:
      "You ticked no repo to work on. The setup only moves the labels; no work starts.",
    setupLabelsDone:
      "Labels: {renamed} renamed, {created} created, {kept} old ones kept beside their new name (Gitoodo reads both).",
    setupMergeGlobal:
      "Your repos do not allow “{from}”; Gitoodo merges there with “{to}”. Change it under Settings › Orchestration.",
    setupMergeRepos:
      "Repos with their own merge style because they refuse the chosen one: {count}. Settings › Orchestration lists them.",
    setupDoneNone: "Set up. Gitoodo works in no repo yet; the next step lets you switch one on.",
    setupDoneSome: "Done. Repos Gitoodo now works in: {count}.",
    firstTitle: "What happens next",
    firstText:
      "Gitoodo takes released issues: those with the “{label}” label, or from a trusted person with a complete description. A worker works on its own branch, opens a pull request and merges it once the checks are green. It asks questions in the issue.",
    firstOffline:
      "The dispatcher does not answer yet. Without it no worker starts; Settings › Services shows why.",
    firstWorkers: {
      one: "{count} worker ready on {host}",
      other: "{count} workers ready on {host}",
    },
    firstWorking: "{running} of {max} workers busy on {host}",
    firstWaiting: "Waiting for released issues ({count})",
    firstRepos: "in active repos: {count}",
    firstQueued: "Released and queued: {count}",
    firstNoRepo: "Gitoodo works in no repo yet, so no worker starts.",
    firstSwitchLabel: "Switch on a repo",
    firstSwitchOn: "Switch on",
    firstSwitched:
      "{repo} is on. Open issues by other authors need your approval under “Asked of me”.",
    firstHostWait: {
      one: "{count} issue waits for the machine “{host}”, which does not exist here.",
      other: "{count} issues wait for the machine “{host}”, which does not exist here.",
    },
    firstReleaseTitle: "Release an issue",
    firstReleaseNone:
      "No issue waits for a release. Put the label “{label}” on an issue, or create a test job below.",
    firstRelease: "Release issue",
    firstReleased: "#{number} is released. A worker starts as soon as one is free.",
    firstTestTitle: "Or: create a test job",
    firstTestRepo: "In this repo",
    firstTestName: "Title",
    firstTestDefault: "Gitoodo test: add one sentence to the README",
    firstTestBody:
      "Test job from the Gitoodo setup.\n\nAdd one short sentence to the README saying that this repo is worked on with Gitoodo. Change nothing else.",
    firstTestHint: "Creates an issue with the label “{label}”; a worker takes it right away.",
    firstTestCreate: "Create test job",
    firstTestCreated: "Issue #{number} is created and released.",
    firstOpen: "Open on the forge",
    firstFailed: "That did not work. Check your connection and try again.",
    firstWatch:
      "Follow the progress in the sidebar under the repository and as a session tile in its view; every worker also reports in the issue.",
    phaseRepos: "Repos",
    phaseOrchestrator: "Orchestrator",
  },
});
