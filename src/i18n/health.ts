import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/** Status overview of the app's parts and its header hint (#519). */
export const health = defineMessages({
  de: {
    title: "Status",
    phoneTodo: "Am Rechner: Status öffnen und „{action}“ wählen.",
    open: "Status der Dienste",
    close: "Schließen",
    refresh: "Aktualisieren",
    refreshing: "Wird aktualisiert …",
    refreshed: "Aktualisiert, {time}",
    asOf: "Stand {time}",
    loading: "Status wird geladen …",
    loadFailed: "Der Status konnte nicht gelesen werden.",
    componentAppSync: "App-Synchronisierung",
    componentClassifier: "Klassifizierer",
    componentDispatcher: "Dispatcher",
    componentWorkers: "Worker",
    componentKeychain: "Schlüsselbund und Token",
    stateRunning: "Läuft",
    stateStopped: "Gestoppt",
    stateError: "Fehler",
    lastActivity: "Zuletzt aktiv {age}",
    componentTriage: "Triage",
    stateOff: "Aus",
    stepLast: "zuletzt {issue} {age}",
    stepWaiting: {
      one: "{count} wartet",
      other: "{count} warten",
    },
    problemStepNoModel:
      "Kein kleines Modell verfügbar: Auf diesem Rechner ist kein Coding-Agent installiert. Bis du einen installierst, bleiben neue Issues ohne Einschätzung; Worker laufen weiter.",
    problemStepFailing:
      "Die Aufrufe des kleinen Modells scheitern wiederholt. Gitoodo versucht es bei jedem Abruf erneut; hilft das nicht, prüfe die Anmeldung des Coding-Agenten.",
    problemStepTimeout:
      "Das kleine Modell antwortet wiederholt nicht rechtzeitig. Gitoodo versucht es bei jedem Abruf erneut; Worker laufen weiter.",
    problemStepInvalid:
      "Das kleine Modell gibt wiederholt keine brauchbare Antwort. Gitoodo versucht es beim nächsten Issue erneut; hilft das nicht, wähle in den Einstellungen ein anderes Modell.",
    problemStepLogin:
      "{agent} ist nicht angemeldet, deshalb bewertet die Triage neue Issues nicht. Melde dich in {agent} an oder installiere einen anderen Coding-Agenten; Gitoodo versucht es alle 15 Minuten erneut.",
    problemStepModel:
      "{agent} kann das gewählte Triage-Modell nicht nutzen, deshalb bewertet die Triage neue Issues nicht. Wähle in den Einstellungen ein anderes Triage-Modell; Gitoodo versucht es dann sofort erneut.",
    problemStepUnsupported:
      "Diese Version von {agent} unterstützt den Aufruf der Triage nicht, deshalb bewertet sie neue Issues nicht. Aktualisiere {agent}; Gitoodo versucht es stündlich erneut.",
    version: "Version {version}",
    attentionNotifyTitle: "Gitoodo braucht dich",
    attentionTitle: "Braucht dich",
    errorSubject: "Betrifft {subject}",
    problemKeychainApproval: "Der Schlüsselbund wartet auf deine Freigabe für den Token.",
    problemKeychainDenied: "Der Zugriff auf den Schlüsselbund wurde abgelehnt.",
    problemTokenMissing: "Für dieses Konto ist kein Token gespeichert.",
    problemTokenRejected: "Der Token wurde abgelehnt, er ist abgelaufen oder widerrufen.",
    problemMissingScope: "Dem Token fehlen Berechtigungen.",
    problemAgentLogin: "Der Coding-Agent ist nicht angemeldet.",
    problemAgentMissing: "Der Coding-Agent ist auf diesem Gerät nicht installiert.",
    problemStartFailed:
      "Worker starten auf diesem Rechner nicht. Neue Worker warten; Gitoodo versucht es selbst erneut, die Issues bleiben in der Warteschlange.",
    problemAgentMissingNamed:
      "{agent} ist auf diesem Rechner nicht installiert. Installiere es oder trage den Pfad in den Einstellungen ein.",
    problemAgentMissingOn:
      "{agent} ist auf {host} nicht installiert. Installiere es dort; Gitoodo versucht es selbst erneut.",
    problemAgentLoginOn:
      "{agent} ist auf {host} nicht angemeldet. Melde es dort an; Gitoodo versucht es selbst erneut.",
    problemStartFailedOn:
      "Worker starten auf {host} wiederholt nicht. Die anderen Rechner arbeiten weiter, und Gitoodo versucht es dort selbst erneut; den Grund zeigt Einstellungen → Worker- und Testrechner.",
    problemStartExits: "{agent} bricht auf {host} jedes Mal direkt nach dem Start ab: „{line}“",
    problemNoCheckout:
      "Die Kopie von {repo} lässt sich auf diesem Rechner wiederholt nicht vorbereiten. Prüfe in den Einstellungen den Zugang zur Forge; Gitoodo versucht es selbst erneut.",
    problemNoCheckoutOn:
      "{host} kann seine Kopie von {repo} wiederholt nicht anlegen. Prüfe dort den Zugang zur Forge; Gitoodo versucht es selbst erneut.",
    problemLocalGitNetworkOn:
      "Dieser Rechner erreicht die Forge mit git nicht, darum bekommt {host} keine Kopie von {repo}. Auf dem Mac: Erlaube Gitoodo unter Systemeinstellungen → Datenschutz & Sicherheit → Lokales Netzwerk, oder beende Gitoodo und öffne es neu, falls seine Dienste noch ein älteres Programm ausführen; Gitoodo versucht es selbst erneut.",
    problemOutdatedBuild:
      "Ein Worker-Rechner lässt sich nicht automatisch aktualisieren. Unter Einstellungen → Worker- und Testrechner steht, was fehlt.",
    problemOutdatedBuildOn:
      "{host} lässt sich nicht automatisch aktualisieren und bekommt bis dahin keine neuen Worker. Unter Einstellungen → Worker- und Testrechner steht, was fehlt.",
    problemStartConfirmation:
      "{agent} hält auf diesem Rechner beim Start an einer Bestätigung an (Ordner-Vertrauen, Berechtigungsmodus oder ein Ersteinrichtungs-Bildschirm wie die Farbwahl), die ein Worker nicht beantworten kann. Bestätige sie einmal in einem Terminal; danach startet Gitoodo die Worker selbst.",
    problemStartConfirmationOn:
      "{agent} hält auf {host} beim Start an einer Bestätigung an (Ordner-Vertrauen, Berechtigungsmodus oder ein Ersteinrichtungs-Bildschirm wie die Farbwahl), die ein Worker nicht beantworten kann. Bestätige sie einmal in einem Terminal auf {host}; danach startet Gitoodo die Worker dort selbst.",
    theAgent: "Der Coding-Agent",
    problemHostSignedOut: "Auf einem Worker-Rechner ist kein Coding-Agent mehr angemeldet.",
    problemHostSignedOutOn:
      "Auf {host} ist kein Coding-Agent mehr angemeldet; dort startet kein Worker. Übertrage die Anmeldung dieses Rechners oder melde dich dort an.",
    problemLoginItems:
      "macOS lässt die Hintergrunddienste erst laufen, wenn du Gitoodo unter Anmeldeobjekte erlaubst.",
    noteServicesWait: "Wartet auf die Hintergrunddienste.",
    problemNetwork:
      "Der Server ist seit mehreren Minuten nicht erreichbar. Gitoodo versucht es weiter; prüfe die Verbindung und die Server-Adresse in den Einstellungen.",
    problemDelivery:
      "Der Branch eines Worker-Rechners konnte wiederholt nicht übertragen werden. Gitoodo versucht es weiter.",
    problemDeliveryOn:
      "Der Branch von {host} konnte wiederholt nicht übertragen werden. Gitoodo versucht es weiter.",
    problemForgeServer:
      "Die Forge antwortet mit einem Serverfehler. Gitoodo versucht es bei jedem Abruf erneut; die übrigen Issues laufen weiter.",
    problemRateLimited: "Der Server bremst gerade die Anfragen.",
    problemOther: "Ein unerwarteter Fehler ist aufgetreten.",
    problemServiceStopped: "Der Dienst ist eingerichtet, antwortet aber nicht.",
    problemClassifierDown: "Klassifizierer läuft nicht",
    actionGrantKeychain: "Zugriff erlauben",
    actionSignIn: "Neu anmelden",
    actionRestart: "Dienst neu starten",
    actionStartClassifier: "Klassifizierer starten",
    actionSettings: "Einstellungen öffnen",
    actionDone: "Erledigt. Der Status wird neu gelesen.",
    actionFailed: "Das hat nicht geklappt. Versuch es in den Einstellungen.",
    stateNeedsYou: "Braucht dich",
    stateIdle: "Bereit, wartet auf Arbeit",
    problemHostWait:
      "Bereite Issues warten auf einen Worker-Rechner, den es hier nicht gibt oder der offline ist.",
    hostWaitCount: {
      one: "{count} bereites Issue wartet auf einen Worker-Rechner, den es hier nicht gibt oder der offline ist.",
      other:
        "{count} bereite Issues warten auf einen Worker-Rechner, den es hier nicht gibt oder der offline ist.",
    },
    hostWaitUnknownOne: {
      one: "{count} Issue ist für den Rechner „{host}“ markiert (Label host:{host}). Diesen Rechner gibt es hier nicht.",
      other:
        "{count} Issues sind für den Rechner „{host}“ markiert (Label host:{host}). Diesen Rechner gibt es hier nicht.",
    },
    hostWaitUnknownMany: {
      one: "{count} Issue ist für Rechner markiert, die es hier nicht gibt:",
      other: "{count} Issues sind für Rechner markiert, die es hier nicht gibt:",
    },
    hostWaitUnknownItem: "„{host}“ (host:{host}): {count}",
    hostWaitLocal: "Dieser Rechner heißt „{name}“.",
    hostWaitName: "Ja, dieser Rechner ist „{host}“",
    hostWaitAsk: "Ist dieser Rechner „{host}“?",
    hostWaitYes: "Ja",
    hostWaitShowLabels: "Labels anzeigen",
    hostWaitAliased:
      "Dieser Rechner heißt jetzt auch „{host}“. Die Issues starten in der nächsten Runde.",
    hostWaitAliasFailed: "„{host}“ ließ sich nicht übernehmen: {reason}",
    hostWaitNeedsMac: {
      one: "{count} Issue braucht einen Mac",
      other: "{count} Issues brauchen einen Mac",
    },
    hostWaitNeedsWindows: {
      one: "{count} Issue braucht einen Windows-Rechner",
      other: "{count} Issues brauchen einen Windows-Rechner",
    },
    hostWaitNeedsLinux: {
      one: "{count} Issue braucht einen Linux-Rechner",
      other: "{count} Issues brauchen einen Linux-Rechner",
    },
    hostWaitNeedsOther: {
      one: "{count} Issue braucht einen Rechner mit {platform}",
      other: "{count} Issues brauchen einen Rechner mit {platform}",
    },
    hostWaitPlatformJoin: ", ",
    hostWaitPlatformLine: "{list}. Sie starten, sobald einer verbunden ist.",
    hostWaitAddMachine: "Rechner hinzufügen",
    hostWaitSleeping: "Issues warten auf schlafende Worker-Rechner.",
    hostWaitOffline: {
      one: "{count} Issue wartet auf einen Worker-Rechner, der nicht antwortet. Starte ihn oder prüfe die Verbindung.",
      other:
        "{count} Issues warten auf einen Worker-Rechner, der nicht antwortet. Starte ihn oder prüfe die Verbindung.",
    },
    hostWaitOfflineCause: "{step} Betroffene Issues: {count}.",
    hostWaitOfflineOn: {
      one: "{count} Issue wartet auf den Worker-Rechner „{host}“, der nicht antwortet. Starte ihn oder prüfe die Verbindung.",
      other:
        "{count} Issues warten auf den Worker-Rechner „{host}“, der nicht antwortet. Starte ihn oder prüfe die Verbindung.",
    },
    hostWaitDisk: {
      one: "{count} Issue wartet auf den Worker-Rechner „{host}“: Er antwortet, aber sein Speicherplatz ist fast voll. Gib dort Platz frei, dann startet es.",
      other:
        "{count} Issues warten auf den Worker-Rechner „{host}“: Er antwortet, aber sein Speicherplatz ist fast voll. Gib dort Platz frei, dann starten sie.",
    },
    hostWaitDiskSome: {
      one: "{count} Issue wartet auf einen Worker-Rechner, dessen Speicherplatz fast voll ist. Gib dort Platz frei, dann startet es.",
      other:
        "{count} Issues warten auf einen Worker-Rechner, dessen Speicherplatz fast voll ist. Gib dort Platz frei, dann starten sie.",
    },
    hostWaitBuild: {
      one: "{count} Issue wartet auf „{host}“: Sein Build passt dort nicht, ohne dass weniger frei bleibt, als du für dich frei hältst. Es startet, sobald dort genug frei ist, oder du senkst den Wert unter Einstellungen → Speicherplatz.",
      other:
        "{count} Issues warten auf „{host}“: Ihr Build passt dort nicht, ohne dass weniger frei bleibt, als du für dich frei hältst. Sie starten, sobald dort genug frei ist, oder du senkst den Wert unter Einstellungen → Speicherplatz.",
    },
    hostWaitBuildSome: {
      one: "{count} Issue wartet, weil sein Build auf dem Worker-Rechner nicht passt, ohne dass weniger frei bleibt, als du für dich frei hältst. Es startet, sobald dort genug frei ist, oder du senkst den Wert unter Einstellungen → Speicherplatz.",
      other:
        "{count} Issues warten, weil ihr Build auf dem Worker-Rechner nicht passt, ohne dass weniger frei bleibt, als du für dich frei hältst. Sie starten, sobald dort genug frei ist, oder du senkst den Wert unter Einstellungen → Speicherplatz.",
    },
    hostWaitBuildHead: {
      one: "{count} Issue wartet auf „{host}“: Dort ist nicht genug Platz für seinen Build.",
      other: "{count} Issues warten auf „{host}“: Dort ist nicht genug Platz für ihren Build.",
    },
    hostWaitBuildFigures:
      "Der Build von {repo} braucht etwa {need} GB. Dort sind {free} GB frei; nach Abzug der {keep} GB, die du für dich frei hältst, bleiben {room} GB – es fehlen {short} GB.",
    hostWaitBuildNoKeep:
      "Der Build von {repo} braucht etwa {need} GB, dort sind nur {room} GB frei – es fehlen {short} GB.",
    hostWaitBuildCap:
      "Der Build von {repo} braucht etwa {need} GB, die Obergrenze für Gitoodos Builds aus der Konfigurationsdatei lässt dort noch {room} GB – es fehlen {short} GB.",
    hostWaitBuildMore: "Dazu warten Builds weiterer Repositorys: {count}.",
    hostWaitBuildStarts: "Die Arbeit startet von selbst, sobald so viel frei ist.",
    hostWaitBuildCleaned:
      "Gitoodo hat dafür schon selbst aufgeräumt und {size} freigegeben – das reicht noch nicht.",
    hostWaitBuildCleanedNothing:
      "Gitoodo hat dafür schon selbst aufgeräumt, aber nichts gefunden, was es ohne dich entfernen darf.",
    hostWaitBuildFreeRepos: "Build-Ausgabe deiner Repositorys prüfen ({size})",
    hostWaitBuildReserve: "„Für dich frei halten“ ändern",
    hostWaitBuildFreeing:
      "Beauftragt – Gitoodo entfernt seine Build-Ausgabe. Die Arbeit startet, sobald genug frei ist.",
    hostWaitOs: {
      one: "{count} Issue trägt host:- und os:-Labels, die sich widersprechen: Der Rechner hat ein anderes System. Entferne eines der Labels.",
      other:
        "{count} Issues tragen host:- und os:-Labels, die sich widersprechen: Der Rechner hat ein anderes System. Entferne eines der Labels.",
    },
    hostWaitAgent: {
      one: "{count} Issue wartet, weil auf seinem Worker-Rechner der Coding-Agent fehlt oder abgemeldet ist. Installiere ihn dort oder melde dich an.",
      other:
        "{count} Issues warten, weil auf ihrem Worker-Rechner der Coding-Agent fehlt oder abgemeldet ist. Installiere ihn dort oder melde dich an.",
    },
    actionHosts: "Worker-Rechner öffnen",
    problemDesktopPermission:
      "Desktop-Tests brauchen {permission} für Gitoodo Service. Bis dahin wartet Arbeit, die den Desktop braucht.",
    problemDesktopPermissionStale:
      "Nach dem Update erkennt macOS die Freigabe {permission} für Gitoodo Service nicht mehr. Bis zur neuen Freigabe wartet Arbeit, die den Desktop braucht.",
    problemDesktopPermissionOn:
      "Desktop-Tests auf {host} brauchen {permission}. Bis dahin nutzen Worker den Desktop dort nicht.",
    actionRequestPermission: "Anfordern",
    problemDesktopSession:
      "Desktop-Tests auf {host} warten: Dort ist niemand angemeldet, oder der Bildschirm ist gesperrt.",
    problemDesktopStuck:
      "Die Desktop-Prüfung auf {host} hat nicht rechtzeitig geantwortet. Gitoodo prüft den Zugriff erneut.",
    actionRecheck: "Erneut prüfen",
    recoveryIntro: "Nur jemand am Computer {host} kann das beheben:",
    recoveryGo: "Geh an den Computer {host}.",
    recoverySignIn:
      "Melde dich mit dem Konto an, unter dem Gitoodo dort eingerichtet ist, oder entsperre den Bildschirm.",
    recoveryKeep: "Lass die Sitzung angemeldet und entsperrt.",

    recoveryCheck:
      "Drück dann „Erneut prüfen“. Wartende Arbeit startet von selbst, sobald die Prüfung klappt.",
    recoveryStill: "Funktioniert noch nicht. Geh die Schritte durch und prüf erneut.",
    recoveryBack: "Funktioniert wieder.",
    noteMachineWait: {
      one: "{count} bereites Issue wartet auf einen Worker-Rechner mit dem passenden System und startet, sobald einer verbunden ist. Ist nach einer Stunde keiner verbunden, entfernt Gitoodo sein Label host: bzw. os:.",
      other:
        "{count} bereite Issues warten auf einen Worker-Rechner mit dem passenden System und starten, sobald einer verbunden ist. Ist nach einer Stunde keiner verbunden, entfernt Gitoodo ihre Labels host: bzw. os:.",
    },
    noteBuildCleaning: {
      one: "{count} bereites Issue wartet auf Platz für seinen Build – Gitoodo räumt dafür gerade selbst auf.",
      other:
        "{count} bereite Issues warten auf Platz für ihren Build – Gitoodo räumt dafür gerade selbst auf.",
    },
    noteUsageLimit: "Das Nutzungslimit hält neue Worker zurück.",
    noteUsageLimitUntil: "Das Nutzungslimit hält neue Worker bis {time} zurück.",
    notePaused: "Orchestrator pausiert – nichts Neues wird gestartet.",
    subjectAccount: "{name} ({host})",
    summaryStopped: "Läuft nicht: {parts}.",
    componentResolver: "Resolver",
    stepHeld: "Wartet auf Speicherplatz",
    stepSystemSlots: "System-Plätze: {used} von {total} belegt",
    stepWorking: "Arbeitet an {issue}",
    stepWorkingOn: "Arbeitet an {issue} auf {host}",
    stepSince: "seit {age}",
    problemStepBudget:
      "Dein Tageslimit für die Triage ist erreicht: Issues werden ab {time} wieder eingeordnet. Mit einem höheren Limit oder „Unbegrenzt“ geht es sofort weiter.",
    problemStepStuck:
      "Die Triage kommt nicht voran: Issues warten seit {age}, ohne dass eines eingeordnet wird. Ein Neustart des Hintergrunddienstes hilft meist.",
    stepWaitsSlot: "wartet auf einen freien Worker-Platz",
    actionTriageLimit: "Limit ändern",
    resolverOpen: "Hängende Issues zeigen",
    problemStepAttempts:
      "Die letzten Lösungsversuche sind nacheinander gescheitert. Gitoodo versucht neue hängende Issues weiter; hilft das nicht, prüfe die Anmeldung des Coding-Agenten oder schalte den Resolver in den Einstellungen aus.",
    problemStepRunaway:
      "Die Triage hat ungewöhnlich viele Aufrufe in kurzer Zeit gemacht und pausiert deshalb immer wieder für eine Stunde. Ein Neustart des Hintergrunddienstes hilft meist; die Worker laufen weiter.",
    servicesStopped:
      "Solange sie gestoppt sind, startet Gitoodo keine neue Arbeit. Beim nächsten Start von Gitoodo laufen sie wieder.",
    details: "Details",
    figures: "Kennzahlen",
    figureWorkers: "Worker",
    figureWorkersOf: "von {max}",
    figureQueue: {
      one: "{count} Issue in der Warteschlange",
      other: "{count} Issues in der Warteschlange",
    },
    figureQueueEmpty: "Warteschlange leer",
    figureStarts: "Gestartet, 24\u00a0Std.",
    figureRefused: { one: "{count} Start abgelehnt", other: "{count} Starts abgelehnt" },
    figureRefusedNone: "keiner abgelehnt",
    figureErrors: "Fehler, 24\u00a0Std.",
    figureErrorsHint: "aus den Protokollen der Dienste",
    figureClear: "Störungsfrei, 24\u00a0Std.",
    figureSeen: { one: "{count} Std. beobachtet", other: "{count} Std. beobachtet" },
    figureNotSeen: "noch kein Verlauf",
    history: "Letzte 24 Std.: {ok} von {seen} Std. ohne Störung",
    historyEmpty: "Letzte 24 Std.: noch nichts aufgezeichnet",
    historyShare: "{ok}/{seen} Std.",
    markOk: "ohne Störung",
    markNeeds: "wartete auf dich",
    markError: "Störung",
    markStopped: "gestoppt",
    markNone: "nicht aufgezeichnet",
    markHour: "{time}: {state}",
    factSlots: "{used} von {max} Plätzen belegt",
    factStarts: { one: "{count} Start in 24 Std.", other: "{count} Starts in 24 Std." },
    factPolls: { one: "{count} Abruf in 24 Std.", other: "{count} Abrufe in 24 Std." },
    factErrors: { one: "{count} Fehler in 24 Std.", other: "{count} Fehler in 24 Std." },
  },
  en: {
    title: "Status",
    phoneTodo: "On the computer: open Status and choose “{action}”.",
    open: "Service status",
    close: "Close",
    refresh: "Refresh",
    refreshing: "Refreshing …",
    refreshed: "Refreshed, {time}",
    asOf: "As of {time}",
    loading: "Loading status …",
    loadFailed: "The status could not be read.",
    componentAppSync: "App sync",
    componentClassifier: "Classifier",
    componentDispatcher: "Dispatcher",
    componentWorkers: "Workers",
    componentKeychain: "Keychain and tokens",
    stateRunning: "Running",
    stateStopped: "Stopped",
    stateError: "Error",
    lastActivity: "Last active {age}",
    componentTriage: "Triage",
    stateOff: "Off",
    stepLast: "last {issue} {age}",
    stepWaiting: {
      one: "{count} waiting",
      other: "{count} waiting",
    },
    problemStepNoModel:
      "No small model available: no coding agent is installed on this computer. Until you install one, new issues stay unassessed; workers keep running.",
    problemStepFailing:
      "Calls to the small model keep failing. Gitoodo retries on every poll; if that does not help, check the coding agent's sign-in.",
    problemStepTimeout:
      "The small model keeps answering too late. Gitoodo retries on every poll; workers keep running.",
    problemStepInvalid:
      "The small model keeps giving unusable answers. Gitoodo tries again with the next issue; if that does not help, choose another model in Settings.",
    problemStepLogin:
      "{agent} is not signed in, so triage does not assess new issues. Sign in to {agent} or install another coding agent; Gitoodo tries again every 15 minutes.",
    problemStepModel:
      "{agent} cannot use the chosen triage model, so triage does not assess new issues. Choose another triage model in Settings; Gitoodo then tries again at once.",
    problemStepUnsupported:
      "This version of {agent} does not support the triage call, so triage does not assess new issues. Update {agent}; Gitoodo tries again every hour.",
    version: "Version {version}",
    attentionNotifyTitle: "Gitoodo needs you",
    attentionTitle: "Needs you",
    errorSubject: "Concerns {subject}",
    problemKeychainApproval: "The keychain is waiting for you to allow access to the token.",
    problemKeychainDenied: "Access to the keychain was denied.",
    problemTokenMissing: "No token is stored for this account.",
    problemTokenRejected: "The token was rejected; it expired or was revoked.",
    problemMissingScope: "The token lacks permissions.",
    problemAgentLogin: "The coding agent is not signed in.",
    problemAgentMissing: "The coding agent is not installed on this device.",
    problemStartFailed:
      "Workers cannot start on this machine. New workers wait; Gitoodo retries by itself and the issues stay in the queue.",
    problemAgentMissingNamed:
      "{agent} is not installed on this computer. Install it or enter its path in the settings.",
    problemAgentMissingOn:
      "{agent} is not installed on {host}. Install it there; Gitoodo retries by itself.",
    problemAgentLoginOn:
      "{agent} is not signed in on {host}. Sign in there; Gitoodo retries by itself.",
    problemStartFailedOn:
      "Workers repeatedly fail to start on {host}. The other machines keep working and Gitoodo retries there by itself; Settings → Worker and test machines shows why.",
    problemStartExits: "{agent} exits right after every start on {host}: “{line}”",
    problemNoCheckout:
      "The copy of {repo} repeatedly cannot be prepared on this computer. Check the access to the forge in the settings; Gitoodo retries by itself.",
    problemNoCheckoutOn:
      "{host} repeatedly cannot create its copy of {repo}. Check the access to the forge there; Gitoodo retries by itself.",
    problemLocalGitNetworkOn:
      "This computer cannot reach the forge with git, so {host} gets no copy of {repo}. On a Mac, allow Gitoodo in System Settings → Privacy & Security → Local Network, or quit and reopen Gitoodo if its services still run an older program; Gitoodo retries by itself.",
    problemOutdatedBuild:
      "A worker machine cannot be updated automatically. Settings → Worker and test machines says what is missing.",
    problemOutdatedBuildOn:
      "{host} cannot be updated automatically and gets no new workers until then. Settings → Worker and test machines says what is missing.",
    problemStartConfirmation:
      "{agent} stops at a start confirmation on this computer (folder trust, permission mode or a first-run screen such as the theme choice) that a worker cannot answer. Confirm it once in a terminal; then Gitoodo starts the workers by itself.",
    problemStartConfirmationOn:
      "{agent} stops at a start confirmation on {host} (folder trust, permission mode or a first-run screen such as the theme choice) that a worker cannot answer. Confirm it once in a terminal on {host}; then Gitoodo starts the workers there by itself.",
    theAgent: "The coding agent",
    problemHostSignedOut: "No coding agent is signed in on a worker machine any more.",
    problemHostSignedOutOn:
      "No coding agent is signed in on {host} any more; no worker starts there. Transfer this computer's sign-in or sign in there.",
    problemLoginItems:
      "macOS runs the background services only once you allow Gitoodo under Login Items.",
    noteServicesWait: "Waits for the background services.",
    problemNetwork:
      "The server has not been reachable for several minutes. Gitoodo keeps trying; check the connection and the server address in the settings.",
    problemDelivery:
      "A worker machine's branch could not be delivered several times. Gitoodo keeps trying.",
    problemDeliveryOn:
      "The branch from {host} could not be delivered several times. Gitoodo keeps trying.",
    problemForgeServer:
      "The forge answers with a server error. Gitoodo tries again on every poll; the other issues carry on.",
    problemRateLimited: "The server is slowing down requests right now.",
    problemOther: "Something unexpected went wrong.",
    problemServiceStopped: "The service is set up but does not answer.",
    problemClassifierDown: "Classifier is not running",
    actionGrantKeychain: "Allow access",
    actionSignIn: "Sign in again",
    actionRestart: "Restart service",
    actionStartClassifier: "Start classifier",
    actionSettings: "Open settings",
    actionDone: "Done. The status is read again.",
    actionFailed: "That did not work. Try it in the settings.",
    stateNeedsYou: "Needs you",
    stateIdle: "Ready, waiting for work",
    problemHostWait:
      "Ready issues wait for a worker machine that does not exist here or is offline.",
    hostWaitCount: {
      one: "{count} ready issue waits for a worker machine that does not exist here or is offline.",
      other:
        "{count} ready issues wait for a worker machine that does not exist here or is offline.",
    },
    hostWaitUnknownOne: {
      one: "{count} issue is marked for the machine “{host}” (label host:{host}). No machine here has that name.",
      other:
        "{count} issues are marked for the machine “{host}” (label host:{host}). No machine here has that name.",
    },
    hostWaitUnknownMany: {
      one: "{count} issue is marked for machines that do not exist here:",
      other: "{count} issues are marked for machines that do not exist here:",
    },
    hostWaitUnknownItem: "“{host}” (host:{host}): {count}",
    hostWaitLocal: "This machine is called “{name}”.",
    hostWaitName: "Yes, this machine is “{host}”",
    hostWaitAsk: "Is this machine “{host}”?",
    hostWaitYes: "Yes",
    hostWaitShowLabels: "Show labels",
    hostWaitAliased:
      "This machine now also answers to “{host}”. The issues start in the next round.",
    hostWaitAliasFailed: "Could not apply “{host}”: {reason}",
    hostWaitNeedsMac: {
      one: "{count} issue needs a Mac",
      other: "{count} issues need a Mac",
    },
    hostWaitNeedsWindows: {
      one: "{count} issue needs a Windows machine",
      other: "{count} issues need a Windows machine",
    },
    hostWaitNeedsLinux: {
      one: "{count} issue needs a Linux machine",
      other: "{count} issues need a Linux machine",
    },
    hostWaitNeedsOther: {
      one: "{count} issue needs a machine with {platform}",
      other: "{count} issues need a machine with {platform}",
    },
    hostWaitPlatformJoin: ", ",
    hostWaitPlatformLine: "{list}. They start once one is connected.",
    hostWaitAddMachine: "Add machine",
    hostWaitSleeping: "Issues are waiting for sleeping worker machines.",
    hostWaitOffline: {
      one: "{count} issue waits for a worker machine that does not answer. Start it or check the connection.",
      other:
        "{count} issues wait for a worker machine that does not answer. Start it or check the connection.",
    },
    hostWaitOfflineCause: "{step} Issues affected: {count}.",
    hostWaitOfflineOn: {
      one: "{count} issue waits for the worker machine “{host}”, which does not answer. Start it or check the connection.",
      other:
        "{count} issues wait for the worker machine “{host}”, which does not answer. Start it or check the connection.",
    },
    hostWaitDisk: {
      one: "{count} issue waits for the worker machine “{host}”: it answers, but its disk is nearly full. Free up space there and it starts.",
      other:
        "{count} issues wait for the worker machine “{host}”: it answers, but its disk is nearly full. Free up space there and they start.",
    },
    hostWaitDiskSome: {
      one: "{count} issue waits for a worker machine whose disk is nearly full. Free up space there and it starts.",
      other:
        "{count} issues wait for a worker machine whose disk is nearly full. Free up space there and they start.",
    },
    hostWaitBuild: {
      one: "{count} issue waits for “{host}”: its build does not fit there without leaving less free than you keep free for you. It starts once enough is free there, or lower the value under Settings → Storage.",
      other:
        "{count} issues wait for “{host}”: their build does not fit there without leaving less free than you keep free for you. They start once enough is free there, or lower the value under Settings → Storage.",
    },
    hostWaitBuildSome: {
      one: "{count} issue waits because its build does not fit on the worker machine without leaving less free than you keep free for you. It starts once enough is free there, or lower the value under Settings → Storage.",
      other:
        "{count} issues wait because their build does not fit on the worker machine without leaving less free than you keep free for you. They start once enough is free there, or lower the value under Settings → Storage.",
    },
    hostWaitBuildHead: {
      one: "{count} issue waits for “{host}”: there is not enough space there for its build.",
      other: "{count} issues wait for “{host}”: there is not enough space there for their build.",
    },
    hostWaitBuildFigures:
      "The build of {repo} needs about {need} GB. {free} GB are free there; after the {keep} GB you keep free for you, {room} GB are left – {short} GB are missing.",
    hostWaitBuildNoKeep:
      "The build of {repo} needs about {need} GB, only {room} GB are free there – {short} GB are missing.",
    hostWaitBuildCap:
      "The build of {repo} needs about {need} GB, the cap on Gitoodo's builds from the configuration file leaves {room} GB there – {short} GB are missing.",
    hostWaitBuildMore: "Builds of more repositories wait too: {count}.",
    hostWaitBuildStarts: "The work starts by itself once that much is free.",
    hostWaitBuildCleaned:
      "Gitoodo already cleaned up for it and freed {size} – that is not enough yet.",
    hostWaitBuildCleanedNothing:
      "Gitoodo already cleaned up for it but found nothing it may remove without you.",
    hostWaitBuildFreeRepos: "Review your repositories' build output ({size})",
    hostWaitBuildReserve: "Change “Keep free for you”",
    hostWaitBuildFreeing:
      "Requested – Gitoodo removes its build output. The work starts once enough is free.",
    hostWaitOs: {
      one: "{count} issue has host: and os: labels that contradict each other: the machine runs another system. Remove one of the labels.",
      other:
        "{count} issues have host: and os: labels that contradict each other: the machine runs another system. Remove one of the labels.",
    },
    hostWaitAgent: {
      one: "{count} issue waits because the coding agent is missing or signed out on its worker machine. Install it there or sign in.",
      other:
        "{count} issues wait because the coding agent is missing or signed out on their worker machine. Install it there or sign in.",
    },
    actionHosts: "Open worker machines",
    problemDesktopPermission:
      "Desktop tests need {permission} for Gitoodo Service. Until then, work that needs the desktop waits.",
    problemDesktopPermissionStale:
      "After the update macOS no longer recognizes the {permission} grant for Gitoodo Service. Work that needs the desktop waits until it is granted again.",
    problemDesktopPermissionOn:
      "Desktop tests on {host} need {permission}. Until then, workers do not use the desktop there.",
    actionRequestPermission: "Request",
    problemDesktopSession:
      "Desktop tests on {host} are waiting: nobody is signed in there, or the screen is locked.",
    problemDesktopStuck:
      "The desktop check on {host} did not answer in time. Gitoodo will check access again.",
    actionRecheck: "Check again",
    recoveryIntro: "Only someone at the computer {host} can fix this:",
    recoveryGo: "Go to the computer {host}.",
    recoverySignIn: "Sign in with the account Gitoodo is set up under there, or unlock the screen.",
    recoveryKeep: "Keep the session signed in and unlocked.",

    recoveryCheck: "Then press “Check again”. Waiting work starts by itself once the check passes.",
    recoveryStill: "Still not working. Go through the steps and check again.",
    recoveryBack: "Works again.",
    noteMachineWait: {
      one: "{count} ready issue waits for a worker machine with the right system and starts once one is connected. If none is connected within an hour, Gitoodo removes its host: or os: label.",
      other:
        "{count} ready issues wait for a worker machine with the right system and start once one is connected. If none is connected within an hour, Gitoodo removes their host: or os: labels.",
    },
    noteBuildCleaning: {
      one: "{count} ready issue waits for room for its build – Gitoodo is cleaning up for it right now.",
      other:
        "{count} ready issues wait for room for their build – Gitoodo is cleaning up for them right now.",
    },
    noteUsageLimit: "The usage limit holds new workers back.",
    noteUsageLimitUntil: "The usage limit holds new workers back until {time}.",
    notePaused: "Orchestrator paused – nothing new starts.",
    subjectAccount: "{name} ({host})",
    summaryStopped: "Not running: {parts}.",
    componentResolver: "Resolver",
    stepHeld: "Waiting for disk space",
    stepSystemSlots: "System slots: {used} of {total} in use",
    stepWorking: "Working on {issue}",
    stepWorkingOn: "Working on {issue} on {host}",
    stepSince: "for {age}",
    problemStepBudget:
      "Your daily limit for triage is reached: issues are assessed again from {time}. A higher limit or “Unlimited” lets it go on at once.",
    problemStepStuck:
      "Triage makes no progress: issues have waited for {age} without one being assessed. Restarting the background service usually helps.",
    stepWaitsSlot: "waiting for a free worker slot",
    actionTriageLimit: "Change limit",
    resolverOpen: "Show stuck issues",
    problemStepAttempts:
      "The last attempts all failed in a row. Gitoodo keeps trying new stuck issues; if that does not help, check the coding agent's sign-in or switch the resolver off in the settings.",
    problemStepRunaway:
      "Triage made unusually many calls in a short time and keeps pausing for an hour. Restarting the background service usually helps; workers keep running.",
    servicesStopped:
      "While they are stopped, Gitoodo starts no new work. They run again the next time you start Gitoodo.",
    details: "Details",
    figures: "Key figures",
    figureWorkers: "Workers",
    figureWorkersOf: "of {max}",
    figureQueue: { one: "{count} issue in the queue", other: "{count} issues in the queue" },
    figureQueueEmpty: "Queue empty",
    figureStarts: "Started, 24\u00a0h",
    figureRefused: { one: "{count} start refused", other: "{count} starts refused" },
    figureRefusedNone: "none refused",
    figureErrors: "Errors, 24\u00a0h",
    figureErrorsHint: "from the services' records",
    figureClear: "Trouble-free, 24\u00a0h",
    figureSeen: { one: "{count} h observed", other: "{count} h observed" },
    figureNotSeen: "no history yet",
    history: "Last 24 h: {ok} of {seen} h without trouble",
    historyEmpty: "Last 24 h: nothing recorded yet",
    historyShare: "{ok}/{seen} h",
    markOk: "no trouble",
    markNeeds: "waited for you",
    markError: "trouble",
    markStopped: "stopped",
    markNone: "not recorded",
    markHour: "{time}: {state}",
    factSlots: "{used} of {max} slots in use",
    factStarts: { one: "{count} start in 24 h", other: "{count} starts in 24 h" },
    factPolls: { one: "{count} poll in 24 h", other: "{count} polls in 24 h" },
    factErrors: { one: "{count} error in 24 h", other: "{count} errors in 24 h" },
  },
});

type Texts = Translation["health"];

export const healthZhHans: Texts = {
  title: "状态",
  phoneTodo: "在电脑上：打开“状态”，然后选择“{action}”。",
  open: "服务状态",
  close: "关闭",
  refresh: "刷新",
  refreshing: "正在刷新 …",
  refreshed: "已刷新，{time}",
  asOf: "截至 {time}",
  loading: "正在加载状态 …",
  loadFailed: "无法读取状态。",
  componentAppSync: "应用同步",
  componentClassifier: "分类器",
  componentDispatcher: "调度器",
  componentWorkers: "Worker",
  componentKeychain: "钥匙串和令牌",
  stateRunning: "运行中",
  stateStopped: "已停止",
  stateError: "错误",
  lastActivity: "最近活动 {age}",
  componentTriage: "分诊",
  stateOff: "关闭",
  stepLast: "最近 {issue}，{age}",
  stepWaiting: {
    other: "{count} 个等待中",
  },
  problemStepNoModel:
    "没有可用的小模型：这台电脑上没有安装编码智能体。安装之前，新 Issue 不会被评估；Worker 照常运行。",
  problemStepFailing:
    "对小模型的调用反复失败。Gitoodo 会在每次拉取时重试；如果仍不行，请检查编码智能体的登录状态。",
  problemStepTimeout: "小模型反复未能及时回复。Gitoodo 会在每次拉取时重试；Worker 照常运行。",
  problemStepInvalid:
    "小模型反复给出无法使用的回答。Gitoodo 会在下一个 Issue 时重试；如果仍不行，请在设置中选择其他模型。",
  problemStepLogin:
    "{agent} 未登录，因此分诊不会评估新 Issue。请登录 {agent} 或安装其他编码智能体；Gitoodo 每 15 分钟重试一次。",
  problemStepModel:
    "{agent} 无法使用所选的分诊模型，因此分诊不会评估新 Issue。请在设置中选择其他分诊模型；Gitoodo 随后会立即重试。",
  problemStepUnsupported:
    "此版本的 {agent} 不支持分诊调用，因此分诊不会评估新 Issue。请更新 {agent}；Gitoodo 每小时重试一次。",
  version: "版本 {version}",
  attentionNotifyTitle: "Gitoodo 需要你",
  attentionTitle: "需要你",
  errorSubject: "涉及 {subject}",
  problemKeychainApproval: "钥匙串正在等待你允许访问令牌。",
  problemKeychainDenied: "钥匙串访问被拒绝。",
  problemTokenMissing: "此账户没有保存令牌。",
  problemTokenRejected: "令牌被拒绝，可能已过期或被撤销。",
  problemMissingScope: "令牌缺少权限。",
  problemAgentLogin: "编码代理尚未登录。",
  problemAgentMissing: "此设备上未安装编码代理。",
  problemStartFailed:
    "Worker 无法在这台机器上启动。新的 Worker 正在等待；Gitoodo 会自动重试，Issue 仍留在队列中。",
  problemAgentMissingNamed: "此电脑上未安装 {agent}。请安装它，或在设置中填写其路径。",
  problemAgentMissingOn: "{host} 上未安装 {agent}。请在那里安装；Gitoodo 会自动重试。",
  problemAgentLoginOn: "{host} 上的 {agent} 尚未登录。请在那里登录；Gitoodo 会自动重试。",
  problemStartFailedOn:
    "Worker 在 {host} 上多次无法启动。其他电脑继续工作，Gitoodo 会自动在那里重试；原因见 设置 → 工作机和测试机。",
  problemStartExits: "{agent} 在 {host} 上每次启动后都立即退出：“{line}”",
  problemNoCheckout:
    "多次无法在此电脑上准备 {repo} 的副本。请在设置中检查对代码托管平台的访问；Gitoodo 会自动重试。",
  problemNoCheckoutOn:
    "{host} 多次无法创建 {repo} 的副本。请在那里检查对代码托管平台的访问；Gitoodo 会自动重试。",
  problemLocalGitNetworkOn:
    "此电脑无法通过 git 连接到代码托管平台，因此 {host} 拿不到 {repo} 的副本。在 Mac 上，请在“系统设置 → 隐私与安全性 → 本地网络”中允许 Gitoodo；如果它的服务仍在运行旧程序，请退出并重新打开 Gitoodo。Gitoodo 会自动重试。",
  problemOutdatedBuild: "一台工作机无法自动更新。设置 → 工作机和测试机 中说明了缺少什么。",
  problemOutdatedBuildOn:
    "{host} 无法自动更新，在此之前不会分配新的 Worker。设置 → 工作机和测试机 中说明了缺少什么。",
  problemStartConfirmation:
    "{agent} 在此电脑上启动时停在一个 Worker 无法回答的确认界面（文件夹信任、权限模式或首次运行界面，例如主题选择）。请在终端中确认一次；之后 Gitoodo 会自动启动 Worker。",
  problemStartConfirmationOn:
    "{agent} 在 {host} 上启动时停在一个 Worker 无法回答的确认界面（文件夹信任、权限模式或首次运行界面，例如主题选择）。请在 {host} 的终端中确认一次；之后 Gitoodo 会自动在那里启动 Worker。",
  theAgent: "编码代理",
  problemHostSignedOut: "某台工作计算机上已没有已登录的编码代理。",
  problemHostSignedOutOn:
    "{host} 上已没有已登录的编码代理；那里不会启动 Worker。请传输这台计算机的登录，或在那里登录。",
  problemLoginItems: "只有在“登录项”中允许 Gitoodo 后，macOS 才会运行后台服务。",
  noteServicesWait: "正在等待后台服务。",
  problemNetwork:
    "服务器已有几分钟无法连接。Gitoodo 会继续重试；请在设置中检查网络连接和服务器地址。",
  problemDelivery: "一台工作机的分支多次未能传送。Gitoodo 会继续重试。",
  problemDeliveryOn: "{host} 的分支多次未能传送。Gitoodo 会继续重试。",
  problemForgeServer:
    "代码托管平台返回了服务器错误。Gitoodo 会在每次拉取时重试，其他 Issue 照常处理。",
  problemRateLimited: "服务器目前正在限制请求速度。",
  problemOther: "发生了意外错误。",
  problemServiceStopped: "服务已设置，但没有响应。",
  problemClassifierDown: "分类器未运行",
  actionGrantKeychain: "允许访问",
  actionSignIn: "重新登录",
  actionRestart: "重启服务",
  actionStartClassifier: "启动分类器",
  actionSettings: "打开设置",
  actionDone: "完成。正在重新读取状态。",
  actionFailed: "操作未成功。请在设置中重试。",
  stateNeedsYou: "需要你",
  stateIdle: "就绪，等待任务",
  problemHostWait: "就绪 Issue 正在等待一台此处不存在或已离线的工作机。",
  hostWaitCount: {
    other: "{count} 个就绪 Issue 正在等待一台此处不存在或已离线的工作机。",
  },
  hostWaitUnknownOne: {
    other: "{count} 个 Issue 标记为在机器“{host}”上运行（标签 host:{host}）。此处没有这台机器。",
  },
  hostWaitUnknownMany: {
    other: "{count} 个 Issue 标记为在此处不存在的机器上运行：",
  },
  hostWaitUnknownItem: "“{host}”（host:{host}）：{count}",
  hostWaitLocal: "这台机器名为“{name}”。",
  hostWaitName: "是，这台机器就是“{host}”",
  hostWaitAsk: "这台机器是“{host}”吗？",
  hostWaitYes: "是",
  hostWaitShowLabels: "显示标签",
  hostWaitAliased: "这台机器现在也响应“{host}”。这些 Issue 将在下一轮启动。",
  hostWaitAliasFailed: "无法应用“{host}”：{reason}",
  hostWaitNeedsMac: {
    other: "{count} 个 Issue 需要一台 Mac",
  },
  hostWaitNeedsWindows: {
    other: "{count} 个 Issue 需要一台 Windows 机器",
  },
  hostWaitNeedsLinux: {
    other: "{count} 个 Issue 需要一台 Linux 机器",
  },
  hostWaitNeedsOther: {
    other: "{count} 个 Issue 需要一台 {platform} 机器",
  },
  hostWaitPlatformJoin: "，",
  hostWaitPlatformLine: "{list}。连接一台后，它们会自动开始。",
  hostWaitAddMachine: "添加机器",
  hostWaitSleeping: "有 Issue 正在等待休眠的工作计算机。",
  hostWaitOffline: {
    other: "{count} 个 Issue 正在等待一台没有响应的工作机。请启动它或检查连接。",
  },
  hostWaitOfflineCause: "{step} 受影响的 Issue：{count}。",
  hostWaitOfflineOn: {
    other: "{count} 个 Issue 正在等待工作机“{host}”，它没有响应。请启动它或检查连接。",
  },
  hostWaitDisk: {
    other:
      "{count} 个 Issue 正在等待工作机“{host}”：它有响应，但磁盘几乎已满。请在那里释放空间，Issue 随后便会开始。",
  },
  hostWaitDiskSome: {
    other:
      "{count} 个 Issue 正在等待一台磁盘几乎已满的工作机。请在那里释放空间，Issue 随后便会开始。",
  },
  hostWaitBuild: {
    other:
      "{count} 个 Issue 正在等待“{host}”：其构建在那里放不下，否则剩余空间会少于你为自己保留的空间。那里空间足够后 Issue 便会开始，你也可以在“设置 → 存储空间”中调低该值。",
  },
  hostWaitBuildSome: {
    other:
      "{count} 个 Issue 正在等待，因为其构建在 Worker 机器上放不下，否则剩余空间会少于你为自己保留的空间。那里空间足够后 Issue 便会开始，你也可以在“设置 → 存储空间”中调低该值。",
  },
  hostWaitBuildHead: {
    other: "{count} 个 Issue 正在等待“{host}”：那里的空间不够其构建使用。",
  },
  hostWaitBuildFigures:
    "{repo} 的构建约需 {need} GB。那里有 {free} GB 可用；扣除你为自己保留的 {keep} GB 后，还剩 {room} GB，还差 {short} GB。",
  hostWaitBuildNoKeep: "{repo} 的构建约需 {need} GB，那里只有 {room} GB 可用，还差 {short} GB。",
  hostWaitBuildCap:
    "{repo} 的构建约需 {need} GB，配置文件中 Gitoodo 构建的上限在那里只剩 {room} GB，还差 {short} GB。",
  hostWaitBuildMore: "另有更多 Repo 的构建在等待：{count}。",
  hostWaitBuildStarts: "空间足够后，工作会自动开始。",
  hostWaitBuildCleaned: "Gitoodo 已为此自行清理并释放了 {size}——但还不够。",
  hostWaitBuildCleanedNothing: "Gitoodo 已为此自行清理，但没有找到无需你确认即可删除的内容。",
  hostWaitBuildFreeRepos: "检查你的 Repo 的构建输出（{size}）",
  hostWaitBuildReserve: "更改“为你保留的空间”",
  hostWaitBuildFreeing: "已提交：Gitoodo 正在删除它的构建输出。空间足够后，工作会开始。",
  hostWaitOs: {
    other:
      "{count} 个 Issue 的 host: 与 os: 标签相互矛盾：该机器运行的是其他系统。请删除其中一个标签。",
  },
  hostWaitAgent: {
    other: "{count} 个 Issue 正在等待，因为其工作机上缺少编码代理或未登录。请在那里安装或登录。",
  },
  actionHosts: "打开工作机",
  problemDesktopPermission:
    "桌面测试需要为 Gitoodo Service 开启{permission}。在此之前，需要桌面的工作会等待。",
  problemDesktopPermissionStale:
    "更新后 macOS 不再识别 Gitoodo Service 的{permission}授权。重新授权之前，需要桌面的工作会等待。",
  problemDesktopPermissionOn:
    "{host} 上的桌面测试需要{permission}。在此之前，Worker 不使用那里的桌面。",
  actionRequestPermission: "请求",
  problemDesktopSession: "{host} 上的桌面测试在等待：那里没有人登录，或屏幕已锁定。",
  problemDesktopStuck: "{host} 上的桌面检查未及时响应。Gitoodo 将再次检查访问情况。",
  actionRecheck: "重新检查",
  recoveryIntro: "只有在 {host} 这台电脑前的人才能解决：",
  recoveryGo: "前往电脑 {host}。",
  recoverySignIn: "用 Gitoodo 在那里设置时使用的账户登录，或解锁屏幕。",
  recoveryKeep: "保持会话登录且不锁定。",

  recoveryCheck: "然后点击“重新检查”。检查通过后，等待中的工作会自动开始。",
  recoveryStill: "仍然无法使用。请按步骤操作后重新检查。",
  recoveryBack: "已恢复正常。",
  noteMachineWait: {
    other:
      "{count} 个就绪 Issue 正在等待具备相应系统的工作机，连接后会自动启动。若一小时内仍未连接，Gitoodo 会移除其 host: 或 os: 标签。",
  },
  noteBuildCleaning: {
    other: "{count} 个就绪 Issue 正在等待构建所需的空间——Gitoodo 正在为此自行清理。",
  },
  noteUsageLimit: "使用限额暂时阻止启动新的 Worker。",
  noteUsageLimitUntil: "使用限额在 {time} 之前阻止启动新的 Worker。",
  notePaused: "编排器已暂停——不会启动新任务。",
  subjectAccount: "{name}（{host}）",
  summaryStopped: "未运行：{parts}。",
  componentResolver: "Resolver",
  stepHeld: "等待磁盘空间",
  stepSystemSlots: "系统位置：{total} 个中已用 {used} 个",
  stepWorking: "正在处理 {issue}",
  stepWorkingOn: "正在 {host} 上处理 {issue}",
  stepSince: "已持续 {age}",
  problemStepBudget:
    "已达到你为分诊设置的每日上限：Issue 将从 {time} 起再次被评估。提高上限或选择“不限”即可立即继续。",
  problemStepStuck:
    "分诊没有进展：Issue 已等待 {age}，却没有一个被评估。重启后台服务通常可以解决。",
  stepWaitsSlot: "正在等待空闲的 Worker 名额",
  actionTriageLimit: "更改上限",
  resolverOpen: "显示卡住的 Issue",
  problemStepAttempts:
    "最近几次解决尝试接连失败。Gitoodo 会继续处理新的卡住的 Issue；如果仍无效，请检查编程代理的登录状态，或在设置中关闭 Resolver。",
  problemStepRunaway:
    "分诊在短时间内调用次数异常多，因此一再暂停一小时。重启后台服务通常可以解决；Worker 照常运行。",
  servicesStopped: "停止期间，Gitoodo 不会开始新的工作。下次启动 Gitoodo 时它们会重新运行。",
  details: "详细信息",
  figures: "关键指标",
  figureWorkers: "Worker",
  figureWorkersOf: "共 {max}",
  figureQueue: { other: "队列中有 {count} 个 Issue" },
  figureQueueEmpty: "队列为空",
  figureStarts: "已启动，24\u00a0小时",
  figureRefused: { other: "{count} 次启动被拒绝" },
  figureRefusedNone: "无拒绝",
  figureErrors: "错误，24\u00a0小时",
  figureErrorsHint: "来自服务的记录",
  figureClear: "无故障，24\u00a0小时",
  figureSeen: { other: "已观察 {count} 小时" },
  figureNotSeen: "暂无历史",
  history: "最近 24 小时：{seen} 小时中有 {ok} 小时无故障",
  historyEmpty: "最近 24 小时：尚无记录",
  historyShare: "{ok}/{seen} 小时",
  markOk: "无故障",
  markNeeds: "曾等待你处理",
  markError: "故障",
  markStopped: "已停止",
  markNone: "未记录",
  markHour: "{time}：{state}",
  factSlots: "已占用 {used}/{max} 个位置",
  factStarts: { other: "24 小时内启动 {count} 次" },
  factPolls: { other: "24 小时内拉取 {count} 次" },
  factErrors: { other: "24 小时内 {count} 个错误" },
};

export const healthHi: Texts = {
  title: "स्थिति",
  phoneTodo: "कंप्यूटर पर: स्थिति खोलें और “{action}” चुनें।",
  open: "सेवाओं की स्थिति",
  close: "बंद करें",
  refresh: "ताज़ा करें",
  refreshing: "ताज़ा हो रहा है …",
  refreshed: "ताज़ा किया गया, {time}",
  asOf: "{time} तक की स्थिति",
  loading: "स्थिति लोड हो रही है …",
  loadFailed: "स्थिति पढ़ी नहीं जा सकी।",
  componentAppSync: "ऐप सिंक",
  componentClassifier: "क्लासिफ़ायर",
  componentDispatcher: "डिस्पैचर",
  componentWorkers: "वर्कर",
  componentKeychain: "कीचेन और टोकन",
  stateRunning: "चल रहा है",
  stateStopped: "रुका हुआ",
  stateError: "त्रुटि",
  lastActivity: "पिछली गतिविधि {age}",
  componentTriage: "ट्राइएज",
  stateOff: "बंद",
  stepLast: "पिछला {issue} {age}",
  stepWaiting: {
    one: "{count} प्रतीक्षा में",
    other: "{count} प्रतीक्षा में",
  },
  problemStepNoModel:
    "कोई छोटा मॉडल उपलब्ध नहीं: इस कंप्यूटर पर कोई कोडिंग एजेंट इंस्टॉल नहीं है। जब तक आप एक इंस्टॉल नहीं करते, नए इश्यू का आकलन नहीं होगा; वर्कर चलते रहेंगे।",
  problemStepFailing:
    "छोटे मॉडल को किए गए कॉल बार-बार विफल हो रहे हैं। Gitoodo हर पोल पर फिर से कोशिश करता है; अगर इससे मदद न मिले, तो कोडिंग एजेंट का साइन-इन जांचें।",
  problemStepTimeout:
    "छोटा मॉडल बार-बार समय पर जवाब नहीं देता। Gitoodo हर पोल पर फिर से कोशिश करता है; वर्कर चलते रहेंगे।",
  problemStepInvalid:
    "छोटा मॉडल बार-बार अनुपयोगी जवाब देता है। Gitoodo अगले इश्यू पर फिर कोशिश करता है; अगर इससे मदद न मिले, तो सेटिंग्स में कोई दूसरा मॉडल चुनें।",
  problemStepLogin:
    "{agent} में साइन इन नहीं है, इसलिए ट्राइएज नए इश्यू का आकलन नहीं करता। {agent} में साइन इन करें या कोई दूसरा कोडिंग एजेंट इंस्टॉल करें; Gitoodo हर 15 मिनट में फिर कोशिश करता है।",
  problemStepModel:
    "{agent} चुने गए ट्राइएज मॉडल का उपयोग नहीं कर सकता, इसलिए ट्राइएज नए इश्यू का आकलन नहीं करता। सेटिंग्स में कोई दूसरा ट्राइएज मॉडल चुनें; Gitoodo तब तुरंत फिर कोशिश करता है।",
  problemStepUnsupported:
    "{agent} का यह संस्करण ट्राइएज कॉल का समर्थन नहीं करता, इसलिए ट्राइएज नए इश्यू का आकलन नहीं करता। {agent} को अपडेट करें; Gitoodo हर घंटे फिर कोशिश करता है।",
  version: "संस्करण {version}",
  attentionNotifyTitle: "Gitoodo को आपकी ज़रूरत है",
  attentionTitle: "आपकी ज़रूरत है",
  errorSubject: "{subject} से संबंधित",
  problemKeychainApproval: "कीचेन टोकन तक पहुँच के लिए आपकी अनुमति का इंतज़ार कर रहा है।",
  problemKeychainDenied: "कीचेन तक पहुँच अस्वीकार कर दी गई।",
  problemTokenMissing: "इस खाते के लिए कोई टोकन सहेजा नहीं गया है।",
  problemTokenRejected: "टोकन अस्वीकार हो गया; वह समाप्त हो गया या रद्द कर दिया गया।",
  problemMissingScope: "टोकन में अनुमतियाँ कम हैं।",
  problemAgentLogin: "कोडिंग एजेंट साइन इन नहीं है।",
  problemAgentMissing: "इस डिवाइस पर कोडिंग एजेंट इंस्टॉल नहीं है।",
  problemStartFailed:
    "इस मशीन पर वर्कर शुरू नहीं हो पा रहे। नए वर्कर रुके हैं; Gitoodo खुद फिर कोशिश करता है और इश्यू कतार में रहते हैं।",
  problemAgentMissingNamed:
    "{agent} इस कंप्यूटर पर इंस्टॉल नहीं है। इसे इंस्टॉल करें या सेटिंग्स में इसका पाथ दर्ज करें।",
  problemAgentMissingOn:
    "{agent} {host} पर इंस्टॉल नहीं है। इसे वहाँ इंस्टॉल करें; Gitoodo खुद फिर कोशिश करता है।",
  problemAgentLoginOn:
    "{agent} {host} पर साइन इन नहीं है। वहाँ साइन इन करें; Gitoodo खुद फिर कोशिश करता है।",
  problemStartFailedOn:
    "{host} पर वर्कर बार-बार शुरू नहीं हो पाते। बाकी मशीनें काम करती रहती हैं और Gitoodo वहाँ खुद फिर कोशिश करता है; कारण सेटिंग्स → वर्कर और टेस्ट मशीनें में दिखता है।",
  problemStartExits: "{host} पर {agent} हर बार शुरू होते ही बंद हो जाता है: “{line}”",
  problemNoCheckout:
    "इस कंप्यूटर पर {repo} की कॉपी बार-बार तैयार नहीं हो पाती। सेटिंग्स में फ़ोर्ज तक पहुँच जाँचें; Gitoodo खुद फिर कोशिश करता है।",
  problemNoCheckoutOn:
    "{host} {repo} की अपनी कॉपी बार-बार नहीं बना पाता। वहाँ फ़ोर्ज तक पहुँच जाँचें; Gitoodo खुद फिर कोशिश करता है।",
  problemLocalGitNetworkOn:
    "यह कंप्यूटर git से फ़ोर्ज तक नहीं पहुँच पाता, इसलिए {host} को {repo} की कॉपी नहीं मिलती। Mac पर: सिस्टम सेटिंग्स → गोपनीयता और सुरक्षा → लोकल नेटवर्क में Gitoodo को अनुमति दें, या अगर इसकी सेवाएँ अब भी पुराना प्रोग्राम चला रही हैं तो Gitoodo को बंद करके फिर से खोलें; Gitoodo खुद फिर कोशिश करता है।",
  problemOutdatedBuild:
    "एक वर्कर मशीन अपने आप अपडेट नहीं हो पाती। सेटिंग्स → वर्कर और टेस्ट मशीनें में लिखा है कि क्या कमी है।",
  problemOutdatedBuildOn:
    "{host} अपने आप अपडेट नहीं हो पाता और तब तक उसे नए वर्कर नहीं मिलते। सेटिंग्स → वर्कर और टेस्ट मशीनें में लिखा है कि क्या कमी है।",
  problemStartConfirmation:
    "{agent} इस कंप्यूटर पर शुरू होते समय एक पुष्टि पर रुक जाता है (फ़ोल्डर ट्रस्ट, अनुमति मोड या पहली बार चलने वाली स्क्रीन, जैसे थीम चुनना), जिसका जवाब वर्कर नहीं दे सकता। उसे एक बार टर्मिनल में पुष्टि करें; उसके बाद Gitoodo वर्कर खुद शुरू करता है।",
  problemStartConfirmationOn:
    "{agent} {host} पर शुरू होते समय एक पुष्टि पर रुक जाता है (फ़ोल्डर ट्रस्ट, अनुमति मोड या पहली बार चलने वाली स्क्रीन, जैसे थीम चुनना), जिसका जवाब वर्कर नहीं दे सकता। {host} पर एक बार टर्मिनल में पुष्टि करें; उसके बाद Gitoodo वहाँ वर्कर खुद शुरू करता है।",
  theAgent: "कोडिंग एजेंट",
  problemHostSignedOut: "किसी वर्कर मशीन पर अब कोई कोडिंग एजेंट साइन इन नहीं है।",
  problemHostSignedOutOn:
    "{host} पर अब कोई कोडिंग एजेंट साइन इन नहीं है; वहाँ कोई वर्कर शुरू नहीं होता। इस कंप्यूटर का साइन-इन स्थानांतरित करें या वहाँ साइन इन करें।",
  problemLoginItems:
    "macOS पृष्ठभूमि सेवाएँ तभी चलाता है जब आप Login Items में Gitoodo को अनुमति देते हैं।",
  noteServicesWait: "पृष्ठभूमि सेवाओं का इंतज़ार कर रहा है।",
  problemNetwork:
    "सर्वर कई मिनटों से उपलब्ध नहीं है। Gitoodo कोशिश जारी रखता है; सेटिंग्स में कनेक्शन और सर्वर का पता जाँचें।",
  problemDelivery: "एक वर्कर मशीन की ब्रांच कई बार नहीं भेजी जा सकी। Gitoodo कोशिश जारी रखता है।",
  problemDeliveryOn: "{host} की ब्रांच कई बार नहीं भेजी जा सकी। Gitoodo कोशिश जारी रखता है।",
  problemForgeServer:
    "फ़ोर्ज सर्वर त्रुटि लौटा रहा है। Gitoodo हर पोल पर फिर कोशिश करता है; बाकी इश्यू चलते रहते हैं।",
  problemRateLimited: "सर्वर अभी अनुरोधों को धीमा कर रहा है।",
  problemOther: "कुछ अनपेक्षित गड़बड़ हुई।",
  problemServiceStopped: "सेवा सेट है, लेकिन जवाब नहीं दे रही।",
  problemClassifierDown: "क्लासिफ़ायर नहीं चल रहा",
  actionGrantKeychain: "पहुँच की अनुमति दें",
  actionSignIn: "फिर से साइन इन करें",
  actionRestart: "सेवा फिर से शुरू करें",
  actionStartClassifier: "क्लासिफ़ायर शुरू करें",
  actionSettings: "सेटिंग्स खोलें",
  actionDone: "हो गया। स्थिति फिर से पढ़ी जा रही है।",
  actionFailed: "यह काम नहीं किया। सेटिंग्स में आज़माएँ।",
  stateNeedsYou: "आपकी ज़रूरत है",
  stateIdle: "तैयार, काम का इंतज़ार",
  problemHostWait:
    "तैयार इश्यू ऐसी वर्कर मशीन का इंतज़ार कर रहे हैं जो यहाँ नहीं है या ऑफ़लाइन है।",
  hostWaitCount: {
    one: "{count} तैयार इश्यू ऐसी वर्कर मशीन का इंतज़ार कर रहा है जो यहाँ नहीं है या ऑफ़लाइन है।",
    other:
      "{count} तैयार इश्यू ऐसी वर्कर मशीन का इंतज़ार कर रहे हैं जो यहाँ नहीं है या ऑफ़लाइन है।",
  },
  hostWaitUnknownOne: {
    one: "{count} इश्यू मशीन “{host}” के लिए चिह्नित है (लेबल host:{host})। यह मशीन यहाँ नहीं है।",
    other:
      "{count} इश्यू मशीन “{host}” के लिए चिह्नित हैं (लेबल host:{host})। यह मशीन यहाँ नहीं है।",
  },
  hostWaitUnknownMany: {
    one: "{count} इश्यू ऐसी मशीनों के लिए चिह्नित है जो यहाँ नहीं हैं:",
    other: "{count} इश्यू ऐसी मशीनों के लिए चिह्नित हैं जो यहाँ नहीं हैं:",
  },
  hostWaitUnknownItem: "“{host}” (लेबल host:{host}): {count}",
  hostWaitLocal: "इस मशीन का नाम “{name}” है।",
  hostWaitName: "हाँ, यह मशीन “{host}” है",
  hostWaitAsk: "क्या यह मशीन “{host}” है?",
  hostWaitYes: "हाँ",
  hostWaitShowLabels: "लेबल दिखाएँ",
  hostWaitAliased: "यह मशीन अब “{host}” नाम से भी जानी जाती है। इश्यू अगले दौर में शुरू होंगे।",
  hostWaitAliasFailed: "“{host}” लागू नहीं हो सका: {reason}",
  hostWaitNeedsMac: {
    one: "{count} इश्यू को एक Mac चाहिए",
    other: "{count} इश्यू को एक Mac चाहिए",
  },
  hostWaitNeedsWindows: {
    one: "{count} इश्यू को एक Windows मशीन चाहिए",
    other: "{count} इश्यू को एक Windows मशीन चाहिए",
  },
  hostWaitNeedsLinux: {
    one: "{count} इश्यू को एक Linux मशीन चाहिए",
    other: "{count} इश्यू को एक Linux मशीन चाहिए",
  },
  hostWaitNeedsOther: {
    one: "{count} इश्यू को {platform} वाली मशीन चाहिए",
    other: "{count} इश्यू को {platform} वाली मशीन चाहिए",
  },
  hostWaitPlatformJoin: ", ",
  hostWaitPlatformLine: "{list}। कोई मशीन जुड़ते ही ये शुरू हो जाएँगे।",
  hostWaitAddMachine: "मशीन जोड़ें",
  hostWaitSleeping: "इश्यू सो रहे वर्कर कंप्यूटरों की प्रतीक्षा कर रहे हैं।",
  hostWaitOffline: {
    one: "{count} इश्यू ऐसी वर्कर मशीन का इंतज़ार कर रहा है जो जवाब नहीं दे रही। उसे चालू करें या कनेक्शन जाँचें।",
    other:
      "{count} इश्यू ऐसी वर्कर मशीन का इंतज़ार कर रहे हैं जो जवाब नहीं दे रही। उसे चालू करें या कनेक्शन जाँचें।",
  },
  hostWaitOfflineCause: "{step} प्रभावित इश्यू: {count}।",
  hostWaitOfflineOn: {
    one: "{count} इश्यू वर्कर मशीन “{host}” का इंतज़ार कर रहा है, जो जवाब नहीं दे रही। उसे चालू करें या कनेक्शन जाँचें।",
    other:
      "{count} इश्यू वर्कर मशीन “{host}” का इंतज़ार कर रहे हैं, जो जवाब नहीं दे रही। उसे चालू करें या कनेक्शन जाँचें।",
  },
  hostWaitDisk: {
    one: "{count} इश्यू वर्कर मशीन “{host}” का इंतज़ार कर रहा है: वह जवाब दे रही है, लेकिन उसकी डिस्क लगभग भर गई है। वहाँ जगह खाली करें, फिर यह शुरू होगा।",
    other:
      "{count} इश्यू वर्कर मशीन “{host}” का इंतज़ार कर रहे हैं: वह जवाब दे रही है, लेकिन उसकी डिस्क लगभग भर गई है। वहाँ जगह खाली करें, फिर ये शुरू होंगे।",
  },
  hostWaitDiskSome: {
    one: "{count} इश्यू ऐसी वर्कर मशीन का इंतज़ार कर रहा है जिसकी डिस्क लगभग भर गई है। वहाँ जगह खाली करें, फिर यह शुरू होगा।",
    other:
      "{count} इश्यू ऐसी वर्कर मशीन का इंतज़ार कर रहे हैं जिसकी डिस्क लगभग भर गई है। वहाँ जगह खाली करें, फिर ये शुरू होंगे।",
  },
  hostWaitBuild: {
    one: "{count} इश्यू “{host}” का इंतज़ार कर रहा है: उसका बिल्ड वहाँ आपके लिए खाली रखी जगह घटाए बिना नहीं आता। वहाँ पर्याप्त जगह खाली होते ही यह शुरू होगा, या सेटिंग्स → स्टोरेज में मान घटाएँ।",
    other:
      "{count} इश्यू “{host}” का इंतज़ार कर रहे हैं: उनका बिल्ड वहाँ आपके लिए खाली रखी जगह घटाए बिना नहीं आता। वहाँ पर्याप्त जगह खाली होते ही ये शुरू होंगे, या सेटिंग्स → स्टोरेज में मान घटाएँ।",
  },
  hostWaitBuildSome: {
    one: "{count} इश्यू इंतज़ार कर रहा है, क्योंकि उसका बिल्ड वर्कर मशीन पर आपके लिए खाली रखी जगह घटाए बिना नहीं आता। वहाँ पर्याप्त जगह खाली होते ही यह शुरू होगा, या सेटिंग्स → स्टोरेज में मान घटाएँ।",
    other:
      "{count} इश्यू इंतज़ार कर रहे हैं, क्योंकि उनका बिल्ड वर्कर मशीन पर आपके लिए खाली रखी जगह घटाए बिना नहीं आता। वहाँ पर्याप्त जगह खाली होते ही ये शुरू होंगे, या सेटिंग्स → स्टोरेज में मान घटाएँ।",
  },
  hostWaitBuildHead: {
    one: "{count} इश्यू “{host}” का इंतज़ार कर रहा है: वहाँ उसके बिल्ड के लिए पर्याप्त जगह नहीं है।",
    other:
      "{count} इश्यू “{host}” का इंतज़ार कर रहे हैं: वहाँ उनके बिल्ड के लिए पर्याप्त जगह नहीं है।",
  },
  hostWaitBuildFigures:
    "{repo} के बिल्ड को लगभग {need} GB चाहिए। वहाँ {free} GB खाली है; आपके लिए खाली रखे {keep} GB घटाने के बाद {room} GB बचते हैं – {short} GB कम हैं।",
  hostWaitBuildNoKeep:
    "{repo} के बिल्ड को लगभग {need} GB चाहिए, वहाँ सिर्फ़ {room} GB खाली हैं – {short} GB कम हैं।",
  hostWaitBuildCap:
    "{repo} के बिल्ड को लगभग {need} GB चाहिए, कॉन्फ़िगरेशन फ़ाइल में Gitoodo के बिल्ड की सीमा वहाँ {room} GB छोड़ती है – {short} GB कम हैं।",
  hostWaitBuildMore: "और रिपॉज़िटरी के बिल्ड भी इंतज़ार कर रहे हैं: {count}।",
  hostWaitBuildStarts: "इतनी जगह खाली होते ही काम अपने आप शुरू होगा।",
  hostWaitBuildCleaned:
    "Gitoodo इसके लिए पहले ही खुद सफ़ाई कर चुका है और {size} खाली किया – यह अभी काफ़ी नहीं है।",
  hostWaitBuildCleanedNothing:
    "Gitoodo इसके लिए पहले ही खुद सफ़ाई कर चुका है, लेकिन उसे ऐसा कुछ नहीं मिला जिसे वह आपके बिना हटा सके।",
  hostWaitBuildFreeRepos: "अपनी रिपॉज़िटरी का बिल्ड आउटपुट जाँचें ({size})",
  hostWaitBuildReserve: "“आपके लिए खाली रखें” बदलें",
  hostWaitBuildFreeing:
    "अनुरोध भेजा गया – Gitoodo अपना बिल्ड आउटपुट हटा रहा है। पर्याप्त जगह होते ही काम शुरू होगा।",
  hostWaitOs: {
    one: "{count} इश्यू के host: और os: लेबल आपस में टकराते हैं: मशीन पर दूसरा सिस्टम है। इनमें से एक लेबल हटाएँ।",
    other:
      "{count} इश्यू के host: और os: लेबल आपस में टकराते हैं: मशीन पर दूसरा सिस्टम है। इनमें से एक लेबल हटाएँ।",
  },
  hostWaitAgent: {
    one: "{count} इश्यू इंतज़ार कर रहा है क्योंकि उसकी वर्कर मशीन पर कोडिंग एजेंट नहीं है या साइन आउट है। उसे वहाँ इंस्टॉल करें या साइन इन करें।",
    other:
      "{count} इश्यू इंतज़ार कर रहे हैं क्योंकि उनकी वर्कर मशीन पर कोडिंग एजेंट नहीं है या साइन आउट है। उसे वहाँ इंस्टॉल करें या साइन इन करें।",
  },
  actionHosts: "वर्कर मशीनें खोलें",
  problemDesktopPermission:
    "डेस्कटॉप टेस्ट के लिए Gitoodo Service को {permission} चाहिए। तब तक डेस्कटॉप वाला काम रुका रहता है।",
  problemDesktopPermissionStale:
    "अपडेट के बाद macOS, Gitoodo Service की {permission} अनुमति को नहीं पहचानता। फिर से अनुमति मिलने तक डेस्कटॉप वाला काम रुका रहता है।",
  problemDesktopPermissionOn:
    "{host} पर डेस्कटॉप टेस्ट के लिए {permission} चाहिए। तब तक वर्कर वहाँ का डेस्कटॉप इस्तेमाल नहीं करते।",
  actionRequestPermission: "माँगें",
  problemDesktopSession:
    "{host} पर डेस्कटॉप टेस्ट रुके हैं: वहाँ कोई साइन इन नहीं है, या स्क्रीन लॉक है।",
  problemDesktopStuck:
    "{host} पर डेस्कटॉप जाँच का जवाब समय पर नहीं मिला। Gitoodo फिर से पहुँच की जाँच करेगा।",
  actionRecheck: "फिर से जाँचें",
  recoveryIntro: "इसे सिर्फ़ कंप्यूटर {host} के पास मौजूद व्यक्ति ठीक कर सकता है:",
  recoveryGo: "कंप्यूटर {host} के पास जाएँ।",
  recoverySignIn: "उस खाते से साइन इन करें जिसके तहत वहाँ Gitoodo सेट है, या स्क्रीन अनलॉक करें।",
  recoveryKeep: "सत्र को साइन इन और अनलॉक रहने दें।",

  recoveryCheck:
    "फिर “फिर से जाँचें” दबाएँ। जाँच सफल होते ही रुका हुआ काम अपने-आप शुरू हो जाता है।",
  recoveryStill: "अभी भी काम नहीं कर रहा। चरण पूरे करें और फिर से जाँचें।",
  recoveryBack: "फिर से काम कर रहा है।",
  noteMachineWait: {
    one: "{count} तैयार इश्यू सही सिस्टम वाली वर्कर मशीन का इंतज़ार कर रहा है और उसके जुड़ते ही शुरू होगा। एक घंटे में कोई न जुड़े, तो Gitoodo उसका host: या os: लेबल हटा देता है।",
    other:
      "{count} तैयार इश्यू सही सिस्टम वाली वर्कर मशीन का इंतज़ार कर रहे हैं और उसके जुड़ते ही शुरू होंगे। एक घंटे में कोई न जुड़े, तो Gitoodo उनके host: या os: लेबल हटा देता है।",
  },
  noteBuildCleaning: {
    one: "{count} तैयार इश्यू अपने बिल्ड के लिए जगह का इंतज़ार कर रहा है – Gitoodo इसके लिए अभी खुद सफ़ाई कर रहा है।",
    other:
      "{count} तैयार इश्यू अपने बिल्ड के लिए जगह का इंतज़ार कर रहे हैं – Gitoodo इसके लिए अभी खुद सफ़ाई कर रहा है।",
  },
  noteUsageLimit: "उपयोग सीमा नए वर्कर रोक रही है।",
  noteUsageLimitUntil: "उपयोग सीमा {time} तक नए वर्कर रोक रही है।",
  notePaused: "ऑर्केस्ट्रेटर रुका है – कुछ नया शुरू नहीं होगा।",
  subjectAccount: "{name} ({host})",
  summaryStopped: "नहीं चल रहे: {parts}।",
  componentResolver: "Resolver",
  stepHeld: "डिस्क में जगह का इंतज़ार",
  stepSystemSlots: "सिस्टम स्लॉट: {total} में से {used} उपयोग में",
  stepWorking: "{issue} पर काम कर रहा है",
  stepWorkingOn: "{host} पर {issue} पर काम कर रहा है",
  stepSince: "{age} से",
  problemStepBudget:
    "ट्राइएज की आपकी दैनिक सीमा पूरी हो गई: इश्यू का आकलन {time} से फिर होगा। ऊँची सीमा या “असीमित” से यह तुरंत आगे चलता है।",
  problemStepStuck:
    "ट्राइएज आगे नहीं बढ़ रहा: इश्यू {age} से प्रतीक्षा में हैं और किसी का आकलन नहीं हुआ। पृष्ठभूमि सेवा को फिर से शुरू करना आमतौर पर मदद करता है।",
  stepWaitsSlot: "खाली वर्कर स्लॉट की प्रतीक्षा में",
  actionTriageLimit: "सीमा बदलें",
  resolverOpen: "अटके इश्यू दिखाएँ",
  problemStepAttempts:
    "पिछले कई प्रयास लगातार विफल रहे। Gitoodo नए अटके इश्यू पर कोशिश करता रहता है; इससे मदद न मिले तो कोडिंग एजेंट का साइन-इन जाँचें या सेटिंग्स में Resolver बंद करें।",
  problemStepRunaway:
    "ट्राइएज ने कम समय में असामान्य रूप से बहुत कॉल कीं और इसलिए बार-बार एक घंटे के लिए रुकता है। पृष्ठभूमि सेवा को फिर से शुरू करना आमतौर पर मदद करता है; वर्कर चलते रहते हैं।",
  servicesStopped:
    "जब तक ये रुकी हैं, Gitoodo कोई नया काम शुरू नहीं करता। अगली बार Gitoodo शुरू करने पर ये फिर चलेंगी।",
  details: "विवरण",
  figures: "मुख्य आँकड़े",
  figureWorkers: "वर्कर",
  figureWorkersOf: "{max} में से",
  figureQueue: { one: "कतार में {count} इश्यू", other: "कतार में {count} इश्यू" },
  figureQueueEmpty: "कतार खाली",
  figureStarts: "शुरू किए गए, 24\u00a0घं.",
  figureRefused: { one: "{count} शुरुआत अस्वीकृत", other: "{count} शुरुआतें अस्वीकृत" },
  figureRefusedNone: "कोई अस्वीकृत नहीं",
  figureErrors: "त्रुटियाँ, 24\u00a0घं.",
  figureErrorsHint: "सेवाओं के रिकॉर्ड से",
  figureClear: "बिना गड़बड़ी, 24\u00a0घं.",
  figureSeen: { one: "{count} घं. देखा गया", other: "{count} घं. देखे गए" },
  figureNotSeen: "अभी कोई इतिहास नहीं",
  history: "पिछले 24 घं.: {seen} में से {ok} घं. बिना गड़बड़ी",
  historyEmpty: "पिछले 24 घं.: अभी कुछ दर्ज नहीं",
  historyShare: "{ok}/{seen} घं.",
  markOk: "कोई गड़बड़ी नहीं",
  markNeeds: "आपका इंतज़ार किया",
  markError: "गड़बड़ी",
  markStopped: "रुका हुआ",
  markNone: "दर्ज नहीं",
  markHour: "{time}: {state}",
  factSlots: "{max} में से {used} स्लॉट उपयोग में",
  factStarts: { one: "24 घं. में {count} शुरुआत", other: "24 घं. में {count} शुरुआतें" },
  factPolls: { one: "24 घं. में {count} पोल", other: "24 घं. में {count} पोल" },
  factErrors: { one: "24 घं. में {count} त्रुटि", other: "24 घं. में {count} त्रुटियाँ" },
};

export const healthEs: Texts = {
  title: "Estado",
  phoneTodo: "En el ordenador: abre Estado y elige «{action}».",
  open: "Estado de los servicios",
  close: "Cerrar",
  refresh: "Actualizar",
  refreshing: "Actualizando …",
  refreshed: "Actualizado, {time}",
  asOf: "Estado a las {time}",
  loading: "Cargando el estado …",
  loadFailed: "No se pudo leer el estado.",
  componentAppSync: "Sincronización de la app",
  componentClassifier: "Clasificador",
  componentDispatcher: "Despachador",
  componentWorkers: "Workers",
  componentKeychain: "Llavero y tokens",
  stateRunning: "En marcha",
  stateStopped: "Detenido",
  stateError: "Error",
  lastActivity: "Última actividad {age}",
  componentTriage: "Triaje",
  stateOff: "Desactivado",
  stepLast: "último {issue} {age}",
  stepWaiting: {
    one: "{count} en espera",
    many: "{count} en espera",
    other: "{count} en espera",
  },
  problemStepNoModel:
    "No hay ningún modelo pequeño disponible: en este ordenador no hay ningún agente de programación instalado. Hasta que instales uno, los issues nuevos quedan sin evaluar; los workers siguen funcionando.",
  problemStepFailing:
    "Las llamadas al modelo pequeño fallan una y otra vez. Gitoodo lo reintenta en cada consulta; si no sirve, comprueba el inicio de sesión del agente de programación.",
  problemStepTimeout:
    "El modelo pequeño responde tarde una y otra vez. Gitoodo lo reintenta en cada consulta; los workers siguen funcionando.",
  problemStepInvalid:
    "El modelo pequeño da respuestas inservibles una y otra vez. Gitoodo lo reintenta con el siguiente issue; si no sirve, elige otro modelo en Ajustes.",
  problemStepLogin:
    "{agent} no tiene la sesión iniciada, así que el triaje no evalúa los issues nuevos. Inicia sesión en {agent} o instala otro agente de programación; Gitoodo lo reintenta cada 15 minutos.",
  problemStepModel:
    "{agent} no puede usar el modelo de triaje elegido, así que el triaje no evalúa los issues nuevos. Elige otro modelo de triaje en Ajustes; Gitoodo lo reintenta en el acto.",
  problemStepUnsupported:
    "Esta versión de {agent} no admite la llamada del triaje, así que el triaje no evalúa los issues nuevos. Actualiza {agent}; Gitoodo lo reintenta cada hora.",
  version: "Versión {version}",
  attentionNotifyTitle: "Gitoodo te necesita",
  attentionTitle: "Te necesita",
  errorSubject: "Afecta a {subject}",
  problemKeychainApproval: "El llavero espera que permitas el acceso al token.",
  problemKeychainDenied: "Se denegó el acceso al llavero.",
  problemTokenMissing: "No hay ningún token guardado para esta cuenta.",
  problemTokenRejected: "Se rechazó el token; caducó o fue revocado.",
  problemMissingScope: "Al token le faltan permisos.",
  problemAgentLogin: "El agente de programación no ha iniciado sesión.",
  problemAgentMissing: "El agente de programación no está instalado en este dispositivo.",
  problemStartFailed:
    "Los workers no pueden iniciarse en esta máquina. Los nuevos esperan; Gitoodo lo reintenta solo y los issues siguen en la cola.",
  problemAgentMissingNamed:
    "{agent} no está instalado en este ordenador. Instálalo o indica su ruta en los ajustes.",
  problemAgentMissingOn:
    "{agent} no está instalado en {host}. Instálalo allí; Gitoodo lo reintenta solo.",
  problemAgentLoginOn:
    "{agent} no ha iniciado sesión en {host}. Inicia sesión allí; Gitoodo lo reintenta solo.",
  problemStartFailedOn:
    "Los workers no consiguen iniciarse en {host} una y otra vez. Los demás equipos siguen trabajando y Gitoodo lo reintenta allí por sí solo; Ajustes → Equipos de workers y de pruebas muestra el motivo.",
  problemStartExits: "{agent} se cierra en {host} justo después de cada inicio: «{line}»",
  problemNoCheckout:
    "La copia de {repo} no se puede preparar en este ordenador una y otra vez. Comprueba el acceso a la forja en los ajustes; Gitoodo lo reintenta por sí solo.",
  problemNoCheckoutOn:
    "{host} no consigue crear su copia de {repo} una y otra vez. Comprueba allí el acceso a la forja; Gitoodo lo reintenta por sí solo.",
  problemLocalGitNetworkOn:
    "Este ordenador no llega a la forja con git, así que {host} no recibe ninguna copia de {repo}. En un Mac, permite Gitoodo en Ajustes del Sistema → Privacidad y seguridad → Red local, o cierra y vuelve a abrir Gitoodo si sus servicios siguen ejecutando un programa anterior; Gitoodo lo reintenta por sí solo.",
  problemOutdatedBuild:
    "Un equipo de workers no se puede actualizar automáticamente. Ajustes → Equipos de workers y de pruebas indica qué falta.",
  problemOutdatedBuildOn:
    "{host} no se puede actualizar automáticamente y hasta entonces no recibe workers nuevos. Ajustes → Equipos de workers y de pruebas indica qué falta.",
  problemStartConfirmation:
    "{agent} se detiene al iniciarse en este ordenador en una confirmación (confianza de carpeta, modo de permisos o una pantalla de primer uso como la elección del tema) que un worker no puede responder. Confírmala una vez en un terminal; después Gitoodo inicia los workers por sí solo.",
  problemStartConfirmationOn:
    "{agent} se detiene al iniciarse en {host} en una confirmación (confianza de carpeta, modo de permisos o una pantalla de primer uso como la elección del tema) que un worker no puede responder. Confírmala una vez en un terminal de {host}; después Gitoodo inicia allí los workers por sí solo.",
  theAgent: "El agente de programación",
  problemHostSignedOut:
    "Ya no hay ningún agente de programación con sesión iniciada en un equipo de trabajo.",
  problemHostSignedOutOn:
    "Ya no hay ningún agente de programación con sesión iniciada en {host}; allí no arranca ningún worker. Transfiere la sesión de este equipo o inicia sesión allí.",
  problemLoginItems:
    "macOS solo ejecuta los servicios en segundo plano cuando permites Gitoodo en Ítems de inicio.",
  noteServicesWait: "Espera a los servicios en segundo plano.",
  problemNetwork:
    "No se puede acceder al servidor desde hace varios minutos. Gitoodo sigue intentándolo; revisa la conexión y la dirección del servidor en los ajustes.",
  problemDelivery:
    "La rama de una máquina de trabajo no se pudo entregar varias veces. Gitoodo sigue intentándolo.",
  problemDeliveryOn:
    "La rama de {host} no se pudo entregar varias veces. Gitoodo sigue intentándolo.",
  problemForgeServer:
    "La forja responde con un error del servidor. Gitoodo lo reintenta en cada consulta; los demás issues siguen.",
  problemRateLimited: "El servidor está frenando las solicitudes ahora mismo.",
  problemOther: "Ocurrió un error inesperado.",
  problemServiceStopped: "El servicio está configurado, pero no responde.",
  problemClassifierDown: "El clasificador no se está ejecutando",
  actionGrantKeychain: "Permitir acceso",
  actionSignIn: "Volver a iniciar sesión",
  actionRestart: "Reiniciar servicio",
  actionStartClassifier: "Iniciar clasificador",
  actionSettings: "Abrir ajustes",
  actionDone: "Hecho. Se vuelve a leer el estado.",
  actionFailed: "No funcionó. Inténtalo en los ajustes.",
  stateNeedsYou: "Te necesita",
  stateIdle: "Listo, esperando trabajo",
  problemHostWait:
    "Hay issues listos esperando un equipo de workers que no existe aquí o está desconectado.",
  hostWaitCount: {
    one: "{count} issue listo espera un equipo de workers que no existe aquí o está desconectado.",
    many: "{count} issues listos esperan un equipo de workers que no existe aquí o está desconectado.",
    other:
      "{count} issues listos esperan un equipo de workers que no existe aquí o está desconectado.",
  },
  hostWaitUnknownOne: {
    one: "{count} issue está marcado para el equipo «{host}» (etiqueta host:{host}). Ese equipo no existe aquí.",
    many: "{count} issues están marcados para el equipo «{host}» (etiqueta host:{host}). Ese equipo no existe aquí.",
    other:
      "{count} issues están marcados para el equipo «{host}» (etiqueta host:{host}). Ese equipo no existe aquí.",
  },
  hostWaitUnknownMany: {
    one: "{count} issue está marcado para equipos que no existen aquí:",
    many: "{count} issues están marcados para equipos que no existen aquí:",
    other: "{count} issues están marcados para equipos que no existen aquí:",
  },
  hostWaitUnknownItem: "«{host}» (host:{host}): {count}",
  hostWaitLocal: "Este equipo se llama «{name}».",
  hostWaitName: "Sí, este equipo es «{host}»",
  hostWaitAsk: "¿Este equipo es «{host}»?",
  hostWaitYes: "Sí",
  hostWaitShowLabels: "Mostrar etiquetas",
  hostWaitAliased:
    "Este equipo ahora también responde a «{host}». Los issues empiezan en la próxima ronda.",
  hostWaitAliasFailed: "No se pudo aplicar «{host}»: {reason}",
  hostWaitNeedsMac: {
    one: "{count} issue necesita un Mac",
    many: "{count} issues necesitan un Mac",
    other: "{count} issues necesitan un Mac",
  },
  hostWaitNeedsWindows: {
    one: "{count} issue necesita un equipo Windows",
    many: "{count} issues necesitan un equipo Windows",
    other: "{count} issues necesitan un equipo Windows",
  },
  hostWaitNeedsLinux: {
    one: "{count} issue necesita un equipo Linux",
    many: "{count} issues necesitan un equipo Linux",
    other: "{count} issues necesitan un equipo Linux",
  },
  hostWaitNeedsOther: {
    one: "{count} issue necesita un equipo con {platform}",
    many: "{count} issues necesitan un equipo con {platform}",
    other: "{count} issues necesitan un equipo con {platform}",
  },
  hostWaitPlatformJoin: ", ",
  hostWaitPlatformLine: "{list}. Empiezan en cuanto se conecte uno.",
  hostWaitAddMachine: "Añadir equipo",
  hostWaitSleeping: "Hay Issues que esperan a equipos de ejecución en reposo.",
  hostWaitOffline: {
    one: "{count} issue espera un equipo de workers que no responde. Enciéndelo o revisa la conexión.",
    many: "{count} issues esperan un equipo de workers que no responde. Enciéndelo o revisa la conexión.",
    other:
      "{count} issues esperan un equipo de workers que no responde. Enciéndelo o revisa la conexión.",
  },
  hostWaitOfflineCause: "{step} Issues afectados: {count}.",
  hostWaitOfflineOn: {
    one: "{count} issue espera al equipo de workers «{host}», que no responde. Enciéndelo o revisa la conexión.",
    many: "{count} issues esperan al equipo de workers «{host}», que no responde. Enciéndelo o revisa la conexión.",
    other:
      "{count} issues esperan al equipo de workers «{host}», que no responde. Enciéndelo o revisa la conexión.",
  },
  hostWaitDisk: {
    one: "{count} issue espera al equipo de workers «{host}»: responde, pero su disco está casi lleno. Libera espacio allí y empezará.",
    many: "{count} issues esperan al equipo de workers «{host}»: responde, pero su disco está casi lleno. Libera espacio allí y empezarán.",
    other:
      "{count} issues esperan al equipo de workers «{host}»: responde, pero su disco está casi lleno. Libera espacio allí y empezarán.",
  },
  hostWaitDiskSome: {
    one: "{count} issue espera un equipo de workers cuyo disco está casi lleno. Libera espacio allí y empezará.",
    many: "{count} issues esperan un equipo de workers cuyo disco está casi lleno. Libera espacio allí y empezarán.",
    other:
      "{count} issues esperan un equipo de workers cuyo disco está casi lleno. Libera espacio allí y empezarán.",
  },
  hostWaitBuild: {
    one: "{count} issue espera a «{host}»: su compilación no cabe allí sin dejar menos libre de lo que mantienes libre para ti. Empezará cuando haya suficiente espacio libre allí, o baja el valor en Ajustes → Almacenamiento.",
    many: "{count} issues esperan a «{host}»: su compilación no cabe allí sin dejar menos libre de lo que mantienes libre para ti. Empezarán cuando haya suficiente espacio libre allí, o baja el valor en Ajustes → Almacenamiento.",
    other:
      "{count} issues esperan a «{host}»: su compilación no cabe allí sin dejar menos libre de lo que mantienes libre para ti. Empezarán cuando haya suficiente espacio libre allí, o baja el valor en Ajustes → Almacenamiento.",
  },
  hostWaitBuildSome: {
    one: "{count} issue espera porque su compilación no cabe en la máquina worker sin dejar menos libre de lo que mantienes libre para ti. Empezará cuando haya suficiente espacio libre allí, o baja el valor en Ajustes → Almacenamiento.",
    many: "{count} issues esperan porque su compilación no cabe en la máquina worker sin dejar menos libre de lo que mantienes libre para ti. Empezarán cuando haya suficiente espacio libre allí, o baja el valor en Ajustes → Almacenamiento.",
    other:
      "{count} issues esperan porque su compilación no cabe en la máquina worker sin dejar menos libre de lo que mantienes libre para ti. Empezarán cuando haya suficiente espacio libre allí, o baja el valor en Ajustes → Almacenamiento.",
  },
  hostWaitBuildHead: {
    one: "{count} issue espera a «{host}»: allí no hay espacio suficiente para su compilación.",
    many: "{count} issues esperan a «{host}»: allí no hay espacio suficiente para su compilación.",
    other: "{count} issues esperan a «{host}»: allí no hay espacio suficiente para su compilación.",
  },
  hostWaitBuildFigures:
    "La compilación de {repo} necesita unos {need} GB. Allí hay {free} GB libres; descontando los {keep} GB que mantienes libres para ti, quedan {room} GB: faltan {short} GB.",
  hostWaitBuildNoKeep:
    "La compilación de {repo} necesita unos {need} GB y allí solo hay {room} GB libres: faltan {short} GB.",
  hostWaitBuildCap:
    "La compilación de {repo} necesita unos {need} GB y el límite del archivo de configuración para las compilaciones de Gitoodo deja allí {room} GB: faltan {short} GB.",
  hostWaitBuildMore: "También esperan compilaciones de más repositorios: {count}.",
  hostWaitBuildStarts: "El trabajo empieza por sí solo en cuanto haya ese espacio libre.",
  hostWaitBuildCleaned:
    "Gitoodo ya limpió por sí mismo para ello y liberó {size}; todavía no es suficiente.",
  hostWaitBuildCleanedNothing:
    "Gitoodo ya limpió por sí mismo para ello, pero no encontró nada que pueda quitar sin ti.",
  hostWaitBuildFreeRepos: "Revisar la salida de compilación de tus repositorios ({size})",
  hostWaitBuildReserve: "Cambiar «Mantener libre para ti»",
  hostWaitBuildFreeing:
    "Encargado: Gitoodo quita su salida de compilación. El trabajo empieza en cuanto haya espacio suficiente.",
  hostWaitOs: {
    one: "{count} issue tiene etiquetas host: y os: que se contradicen: el equipo usa otro sistema. Quita una de las etiquetas.",
    many: "{count} issues tienen etiquetas host: y os: que se contradicen: el equipo usa otro sistema. Quita una de las etiquetas.",
    other:
      "{count} issues tienen etiquetas host: y os: que se contradicen: el equipo usa otro sistema. Quita una de las etiquetas.",
  },
  hostWaitAgent: {
    one: "{count} issue espera porque en su equipo de workers falta el agente de programación o no tiene sesión iniciada. Instálalo allí o inicia sesión.",
    many: "{count} issues esperan porque en su equipo de workers falta el agente de programación o no tiene sesión iniciada. Instálalo allí o inicia sesión.",
    other:
      "{count} issues esperan porque en su equipo de workers falta el agente de programación o no tiene sesión iniciada. Instálalo allí o inicia sesión.",
  },
  actionHosts: "Abrir equipos de workers",
  problemDesktopPermission:
    "Las pruebas de escritorio necesitan {permission} para Gitoodo Service. Hasta entonces, el trabajo que necesita el escritorio espera.",
  problemDesktopPermissionStale:
    "Tras la actualización, macOS ya no reconoce el permiso {permission} de Gitoodo Service. El trabajo que necesita el escritorio espera hasta que se conceda de nuevo.",
  problemDesktopPermissionOn:
    "Las pruebas de escritorio en {host} necesitan {permission}. Hasta entonces, los workers no usan el escritorio allí.",
  actionRequestPermission: "Solicitar",
  problemDesktopSession:
    "Las pruebas de escritorio en {host} esperan: allí no hay nadie con sesión iniciada, o la pantalla está bloqueada.",
  problemDesktopStuck:
    "La comprobación del escritorio de {host} no respondió a tiempo. Gitoodo volverá a comprobar el acceso.",
  actionRecheck: "Comprobar de nuevo",
  recoveryIntro: "Solo alguien frente al ordenador {host} puede solucionarlo:",
  recoveryGo: "Ve al ordenador {host}.",
  recoverySignIn:
    "Inicia sesión con la cuenta con la que Gitoodo está configurado allí, o desbloquea la pantalla.",
  recoveryKeep: "Deja la sesión iniciada y desbloqueada.",

  recoveryCheck:
    "Después pulsa «Comprobar de nuevo». El trabajo en espera arranca solo en cuanto la comprobación sale bien.",
  recoveryStill: "Todavía no funciona. Sigue los pasos y vuelve a comprobar.",
  recoveryBack: "Vuelve a funcionar.",
  noteMachineWait: {
    one: "{count} issue listo espera una máquina de trabajo con el sistema adecuado y empieza en cuanto se conecte una. Si en una hora no se conecta ninguna, Gitoodo quita su etiqueta host: u os:.",
    many: "{count} issues listos esperan una máquina de trabajo con el sistema adecuado y empiezan en cuanto se conecte una. Si en una hora no se conecta ninguna, Gitoodo quita sus etiquetas host: u os:.",
    other:
      "{count} issues listos esperan una máquina de trabajo con el sistema adecuado y empiezan en cuanto se conecte una. Si en una hora no se conecta ninguna, Gitoodo quita sus etiquetas host: u os:.",
  },
  noteBuildCleaning: {
    one: "{count} issue listo espera espacio para su compilación; Gitoodo está limpiando para ello ahora mismo.",
    many: "{count} issues listos esperan espacio para su compilación; Gitoodo está limpiando para ellos ahora mismo.",
    other:
      "{count} issues listos esperan espacio para su compilación; Gitoodo está limpiando para ellos ahora mismo.",
  },
  noteUsageLimit: "El límite de uso retiene nuevos workers.",
  noteUsageLimitUntil: "El límite de uso retiene nuevos workers hasta {time}.",
  notePaused: "Orquestador en pausa: no se inicia nada nuevo.",
  subjectAccount: "{name} ({host})",
  summaryStopped: "No están en marcha: {parts}.",
  componentResolver: "Resolver",
  stepHeld: "Esperando espacio en disco",
  stepSystemSlots: "Plazas del sistema: {used} de {total} en uso",
  stepWorking: "Trabajando en {issue}",
  stepWorkingOn: "Trabajando en {issue} en {host}",
  stepSince: "desde hace {age}",
  problemStepBudget:
    "Alcanzaste tu límite diario de triaje: los issues se vuelven a evaluar desde las {time}. Con un límite mayor o “Sin límite” sigue de inmediato.",
  problemStepStuck:
    "El triaje no avanza: hay issues esperando desde hace {age} sin que se evalúe ninguno. Reiniciar el servicio en segundo plano suele ayudar.",
  stepWaitsSlot: "esperando un puesto de worker libre",
  actionTriageLimit: "Cambiar límite",
  resolverOpen: "Mostrar issues atascados",
  problemStepAttempts:
    "Los últimos intentos han fallado seguidos. Gitoodo sigue intentándolo con los issues atascados nuevos; si no ayuda, revisa el inicio de sesión del agente de código o desactiva el Resolver en los ajustes.",
  problemStepRunaway:
    "El triaje hizo un número inusual de llamadas en poco tiempo y por eso se pausa una y otra vez durante una hora. Reiniciar el servicio en segundo plano suele ayudar; los workers siguen funcionando.",
  servicesStopped:
    "Mientras estén detenidos, Gitoodo no empieza trabajo nuevo. Vuelven a funcionar la próxima vez que inicies Gitoodo.",
  details: "Detalles",
  figures: "Cifras clave",
  figureWorkers: "Workers",
  figureWorkersOf: "de {max}",
  figureQueue: {
    one: "{count} issue en la cola",
    many: "{count} issues en la cola",
    other: "{count} issues en la cola",
  },
  figureQueueEmpty: "Cola vacía",
  figureStarts: "Iniciados, 24\u00a0h",
  figureRefused: {
    one: "{count} inicio rechazado",
    many: "{count} inicios rechazados",
    other: "{count} inicios rechazados",
  },
  figureRefusedNone: "ninguno rechazado",
  figureErrors: "Errores, 24\u00a0h",
  figureErrorsHint: "según los registros de los servicios",
  figureClear: "Sin fallos, 24\u00a0h",
  figureSeen: {
    one: "{count} h observada",
    many: "{count} h observadas",
    other: "{count} h observadas",
  },
  figureNotSeen: "aún sin historial",
  history: "Últimas 24 h: {ok} de {seen} h sin fallos",
  historyEmpty: "Últimas 24 h: aún no hay nada registrado",
  historyShare: "{ok}/{seen} h",
  markOk: "sin fallos",
  markNeeds: "te esperó",
  markError: "fallo",
  markStopped: "detenido",
  markNone: "sin registro",
  markHour: "{time}: {state}",
  factSlots: "{used} de {max} plazas ocupadas",
  factStarts: {
    one: "{count} inicio en 24 h",
    many: "{count} inicios en 24 h",
    other: "{count} inicios en 24 h",
  },
  factPolls: {
    one: "{count} consulta en 24 h",
    many: "{count} consultas en 24 h",
    other: "{count} consultas en 24 h",
  },
  factErrors: {
    one: "{count} error en 24 h",
    many: "{count} errores en 24 h",
    other: "{count} errores en 24 h",
  },
};

export const healthAr: Texts = {
  title: "الحالة",
  phoneTodo: "على الحاسوب: افتح الحالة واختر «{action}».",
  open: "حالة الخدمات",
  close: "إغلاق",
  refresh: "تحديث",
  refreshing: "جارٍ التحديث …",
  refreshed: "تم التحديث، {time}",
  asOf: "الحالة عند {time}",
  loading: "جارٍ تحميل الحالة …",
  loadFailed: "تعذّرت قراءة الحالة.",
  componentAppSync: "مزامنة التطبيق",
  componentClassifier: "المصنِّف",
  componentDispatcher: "الموزِّع",
  componentWorkers: "العمّال",
  componentKeychain: "سلسلة المفاتيح والرموز",
  stateRunning: "يعمل",
  stateStopped: "متوقف",
  stateError: "خطأ",
  lastActivity: "آخر نشاط {age}",
  componentTriage: "الفرز",
  stateOff: "متوقف",
  stepLast: "آخرها {issue} {age}",
  stepWaiting: {
    zero: "لا شيء في الانتظار",
    one: "واحدة في الانتظار",
    two: "اثنتان في الانتظار",
    few: "{count} في الانتظار",
    many: "{count} في الانتظار",
    other: "{count} في الانتظار",
  },
  problemStepNoModel:
    "لا يتوفر نموذج صغير: لا يوجد وكيل برمجة مثبّت على هذا الحاسوب. إلى أن تثبّت واحدًا تبقى المشكلات الجديدة دون تقييم، ويواصل العمّال العمل.",
  problemStepFailing:
    "تفشل الاستدعاءات إلى النموذج الصغير مرارًا. يعيد Gitoodo المحاولة في كل جلب؛ وإن لم ينفع ذلك فتحقّق من تسجيل دخول وكيل البرمجة.",
  problemStepTimeout:
    "يتأخر النموذج الصغير في الرد مرارًا. يعيد Gitoodo المحاولة في كل جلب، ويواصل العمّال العمل.",
  problemStepInvalid:
    "يعطي النموذج الصغير إجابات غير صالحة مرارًا. يعيد Gitoodo المحاولة مع المشكلة التالية؛ وإن لم ينفع ذلك فاختر نموذجًا آخر في الإعدادات.",
  problemStepLogin:
    "{agent} غير مسجَّل الدخول، لذلك لا يقيّم الفرز المشكلات الجديدة. سجّل الدخول إلى {agent} أو ثبّت وكيل برمجة آخر؛ يعيد Gitoodo المحاولة كل 15 دقيقة.",
  problemStepModel:
    "لا يستطيع {agent} استخدام نموذج الفرز المختار، لذلك لا يقيّم الفرز المشكلات الجديدة. اختر نموذج فرز آخر في الإعدادات؛ يعيد Gitoodo المحاولة فورًا بعد ذلك.",
  problemStepUnsupported:
    "هذا الإصدار من {agent} لا يدعم استدعاء الفرز، لذلك لا يقيّم الفرز المشكلات الجديدة. حدّث {agent}؛ يعيد Gitoodo المحاولة كل ساعة.",
  version: "الإصدار {version}",
  attentionNotifyTitle: "Gitoodo يحتاجك",
  attentionTitle: "يحتاجك",
  errorSubject: "يخص {subject}",
  problemKeychainApproval: "سلسلة المفاتيح تنتظر سماحك بالوصول إلى الرمز.",
  problemKeychainDenied: "رُفض الوصول إلى سلسلة المفاتيح.",
  problemTokenMissing: "لا يوجد رمز محفوظ لهذا الحساب.",
  problemTokenRejected: "رُفض الرمز؛ انتهت صلاحيته أو أُلغي.",
  problemMissingScope: "تنقص الرمز صلاحيات.",
  problemAgentLogin: "وكيل البرمجة غير مسجَّل الدخول.",
  problemAgentMissing: "وكيل البرمجة غير مثبَّت على هذا الجهاز.",
  problemStartFailed:
    "لا يمكن تشغيل العمّال على هذا الجهاز. ينتظر العمّال الجدد؛ يعيد Gitoodo المحاولة تلقائيًا وتبقى المهام في قائمة الانتظار.",
  problemAgentMissingNamed: "{agent} غير مثبَّت على هذا الحاسوب. ثبّته أو أدخل مساره في الإعدادات.",
  problemAgentMissingOn:
    "{agent} غير مثبَّت على {host}. ثبّته هناك؛ يعيد Gitoodo المحاولة تلقائيًا.",
  problemAgentLoginOn:
    "{agent} غير مسجَّل الدخول على {host}. سجّل الدخول هناك؛ يعيد Gitoodo المحاولة تلقائيًا.",
  problemStartFailedOn:
    "يتعذّر تشغيل العمّال على {host} مرارًا. تواصل الأجهزة الأخرى عملها ويعيد Gitoodo المحاولة هناك تلقائيًا؛ السبب في الإعدادات ← أجهزة العمل والاختبار.",
  problemStartExits: "يتوقف {agent} على {host} فور كل تشغيل: «{line}»",
  problemNoCheckout:
    "يتعذّر تجهيز نسخة {repo} على هذا الحاسوب مرارًا. تحقّق من الوصول إلى منصة الشيفرة في الإعدادات؛ يعيد Gitoodo المحاولة تلقائيًا.",
  problemNoCheckoutOn:
    "يتعذّر على {host} إنشاء نسخته من {repo} مرارًا. تحقّق هناك من الوصول إلى منصة الشيفرة؛ يعيد Gitoodo المحاولة تلقائيًا.",
  problemLocalGitNetworkOn:
    "لا يصل هذا الحاسوب إلى منصة الشيفرة عبر git، لذلك لا يحصل {host} على نسخة من {repo}. على جهاز Mac، اسمح لـ Gitoodo في إعدادات النظام ← الخصوصية والأمن ← الشبكة المحلية، أو أغلق Gitoodo وافتحه من جديد إذا كانت خدماته لا تزال تشغّل برنامجًا أقدم؛ يعيد Gitoodo المحاولة تلقائيًا.",
  problemOutdatedBuild:
    "يتعذّر تحديث أحد أجهزة العمل تلقائيًا. توضّح الإعدادات ← أجهزة العمل والاختبار ما الذي ينقص.",
  problemOutdatedBuildOn:
    "يتعذّر تحديث {host} تلقائيًا ولن يتلقى عمّالًا جددًا حتى ذلك الحين. توضّح الإعدادات ← أجهزة العمل والاختبار ما الذي ينقص.",
  problemStartConfirmation:
    "يتوقف {agent} عند بدء التشغيل على هذا الحاسوب عند تأكيد (الثقة بالمجلد أو وضع الأذونات أو شاشة التشغيل الأول مثل اختيار السمة) لا يستطيع العامل الإجابة عنه. أكّده مرة واحدة في الطرفية؛ بعدها يشغّل Gitoodo العمّال تلقائيًا.",
  problemStartConfirmationOn:
    "يتوقف {agent} عند بدء التشغيل على {host} عند تأكيد (الثقة بالمجلد أو وضع الأذونات أو شاشة التشغيل الأول مثل اختيار السمة) لا يستطيع العامل الإجابة عنه. أكّده مرة واحدة في طرفية على {host}؛ بعدها يشغّل Gitoodo العمّال هناك تلقائيًا.",
  theAgent: "وكيل البرمجة",
  problemHostSignedOut: "لم يعد أي وكيل برمجة مسجّل الدخول على أحد أجهزة العمل.",
  problemHostSignedOutOn:
    "لم يعد أي وكيل برمجة مسجّل الدخول على {host}؛ ولا يبدأ أي عامل هناك. انقل تسجيل دخول هذا الجهاز أو سجّل الدخول هناك.",
  problemLoginItems:
    "لا يشغّل macOS خدمات الخلفية إلا بعد أن تسمح لـ Gitoodo في عناصر تسجيل الدخول.",
  noteServicesWait: "ينتظر خدمات الخلفية.",
  problemNetwork:
    "يتعذّر الوصول إلى الخادم منذ عدة دقائق. يواصل Gitoodo المحاولة؛ تحقّق من الاتصال وعنوان الخادم في الإعدادات.",
  problemDelivery: "تعذّر تسليم فرع أحد أجهزة العمل عدة مرات. يواصل Gitoodo المحاولة.",
  problemDeliveryOn: "تعذّر تسليم الفرع من {host} عدة مرات. يواصل Gitoodo المحاولة.",
  problemForgeServer:
    "تردّ منصة الشيفرة بخطأ في الخادم. يعيد Gitoodo المحاولة في كل استطلاع، وتستمر بقية المشكلات.",
  problemRateLimited: "الخادم يبطّئ الطلبات حاليًا.",
  problemOther: "حدث خطأ غير متوقع.",
  problemServiceStopped: "الخدمة مُعدّة لكنها لا تستجيب.",
  problemClassifierDown: "المصنِّف لا يعمل",
  actionGrantKeychain: "السماح بالوصول",
  actionSignIn: "تسجيل الدخول من جديد",
  actionRestart: "إعادة تشغيل الخدمة",
  actionStartClassifier: "تشغيل المصنِّف",
  actionSettings: "فتح الإعدادات",
  actionDone: "تم. تُقرأ الحالة من جديد.",
  actionFailed: "لم ينجح ذلك. جرّب من الإعدادات.",
  stateNeedsYou: "يحتاجك",
  stateIdle: "جاهز، ينتظر العمل",
  problemHostWait: "مشكلات جاهزة تنتظر جهاز عمل غير موجود هنا أو غير متصل.",
  hostWaitCount: {
    zero: "لا مشكلات جاهزة تنتظر جهاز عمل.",
    one: "مشكلة جاهزة واحدة تنتظر جهاز عمل غير موجود هنا أو غير متصل.",
    two: "مشكلتان جاهزتان تنتظران جهاز عمل غير موجود هنا أو غير متصل.",
    few: "{count} مشكلات جاهزة تنتظر جهاز عمل غير موجود هنا أو غير متصل.",
    many: "{count} مشكلة جاهزة تنتظر جهاز عمل غير موجود هنا أو غير متصل.",
    other: "{count} مشكلة جاهزة تنتظر جهاز عمل غير موجود هنا أو غير متصل.",
  },
  hostWaitUnknownOne: {
    zero: "لا مشكلات معلَّمة للجهاز «{host}» (الوسم host:{host}).",
    one: "مشكلة واحدة معلَّمة للجهاز «{host}» (الوسم host:{host}). هذا الجهاز غير موجود هنا.",
    two: "مشكلتان معلَّمتان للجهاز «{host}» (الوسم host:{host}). هذا الجهاز غير موجود هنا.",
    few: "{count} مشكلات معلَّمة للجهاز «{host}» (الوسم host:{host}). هذا الجهاز غير موجود هنا.",
    many: "{count} مشكلة معلَّمة للجهاز «{host}» (الوسم host:{host}). هذا الجهاز غير موجود هنا.",
    other: "{count} مشكلة معلَّمة للجهاز «{host}» (الوسم host:{host}). هذا الجهاز غير موجود هنا.",
  },
  hostWaitUnknownMany: {
    zero: "لا مشكلات معلَّمة لأجهزة غير موجودة هنا.",
    one: "مشكلة واحدة معلَّمة لأجهزة غير موجودة هنا:",
    two: "مشكلتان معلَّمتان لأجهزة غير موجودة هنا:",
    few: "{count} مشكلات معلَّمة لأجهزة غير موجودة هنا:",
    many: "{count} مشكلة معلَّمة لأجهزة غير موجودة هنا:",
    other: "{count} مشكلة معلَّمة لأجهزة غير موجودة هنا:",
  },
  hostWaitUnknownItem: "«{host}» (host:{host}): {count}",
  hostWaitLocal: "اسم هذا الجهاز «{name}».",
  hostWaitName: "نعم، هذا الجهاز هو «{host}»",
  hostWaitAsk: "هل هذا الجهاز هو «{host}»؟",
  hostWaitYes: "نعم",
  hostWaitShowLabels: "عرض الوسوم",
  hostWaitAliased: "صار هذا الجهاز يستجيب أيضًا للاسم «{host}». تبدأ المشكلات في الجولة التالية.",
  hostWaitAliasFailed: "تعذّر تطبيق «{host}»: {reason}",
  hostWaitNeedsMac: {
    zero: "لا مشكلات تحتاج إلى جهاز Mac",
    one: "مشكلة واحدة تحتاج إلى جهاز Mac",
    two: "مشكلتان تحتاجان إلى جهاز Mac",
    few: "{count} مشكلات تحتاج إلى جهاز Mac",
    many: "{count} مشكلة تحتاج إلى جهاز Mac",
    other: "{count} مشكلة تحتاج إلى جهاز Mac",
  },
  hostWaitNeedsWindows: {
    zero: "لا مشكلات تحتاج إلى جهاز Windows",
    one: "مشكلة واحدة تحتاج إلى جهاز Windows",
    two: "مشكلتان تحتاجان إلى جهاز Windows",
    few: "{count} مشكلات تحتاج إلى جهاز Windows",
    many: "{count} مشكلة تحتاج إلى جهاز Windows",
    other: "{count} مشكلة تحتاج إلى جهاز Windows",
  },
  hostWaitNeedsLinux: {
    zero: "لا مشكلات تحتاج إلى جهاز Linux",
    one: "مشكلة واحدة تحتاج إلى جهاز Linux",
    two: "مشكلتان تحتاجان إلى جهاز Linux",
    few: "{count} مشكلات تحتاج إلى جهاز Linux",
    many: "{count} مشكلة تحتاج إلى جهاز Linux",
    other: "{count} مشكلة تحتاج إلى جهاز Linux",
  },
  hostWaitNeedsOther: {
    zero: "لا مشكلات تحتاج إلى جهاز بنظام {platform}",
    one: "مشكلة واحدة تحتاج إلى جهاز بنظام {platform}",
    two: "مشكلتان تحتاجان إلى جهاز بنظام {platform}",
    few: "{count} مشكلات تحتاج إلى جهاز بنظام {platform}",
    many: "{count} مشكلة تحتاج إلى جهاز بنظام {platform}",
    other: "{count} مشكلة تحتاج إلى جهاز بنظام {platform}",
  },
  hostWaitPlatformJoin: "، ",
  hostWaitPlatformLine: "{list}. ستبدأ فور توصيل جهاز.",
  hostWaitAddMachine: "إضافة جهاز",
  hostWaitSleeping: "هناك مشكلات تنتظر أجهزة عمل في وضع السكون.",
  hostWaitOffline: {
    zero: "لا مشكلات تنتظر جهاز عمل لا يستجيب.",
    one: "مشكلة واحدة تنتظر جهاز عمل لا يستجيب. شغّله أو افحص الاتصال.",
    two: "مشكلتان تنتظران جهاز عمل لا يستجيب. شغّله أو افحص الاتصال.",
    few: "{count} مشكلات تنتظر جهاز عمل لا يستجيب. شغّله أو افحص الاتصال.",
    many: "{count} مشكلة تنتظر جهاز عمل لا يستجيب. شغّله أو افحص الاتصال.",
    other: "{count} مشكلة تنتظر جهاز عمل لا يستجيب. شغّله أو افحص الاتصال.",
  },
  hostWaitOfflineCause: "{step} المشكلات المتأثرة: {count}.",
  hostWaitOfflineOn: {
    zero: "لا مشكلات تنتظر جهاز العمل «{host}».",
    one: "مشكلة واحدة تنتظر جهاز العمل «{host}» الذي لا يستجيب. شغّله أو افحص الاتصال.",
    two: "مشكلتان تنتظران جهاز العمل «{host}» الذي لا يستجيب. شغّله أو افحص الاتصال.",
    few: "{count} مشكلات تنتظر جهاز العمل «{host}» الذي لا يستجيب. شغّله أو افحص الاتصال.",
    many: "{count} مشكلة تنتظر جهاز العمل «{host}» الذي لا يستجيب. شغّله أو افحص الاتصال.",
    other: "{count} مشكلة تنتظر جهاز العمل «{host}» الذي لا يستجيب. شغّله أو افحص الاتصال.",
  },
  hostWaitDisk: {
    zero: "لا مشكلات تنتظر جهاز العمل «{host}».",
    one: "مشكلة واحدة تنتظر جهاز العمل «{host}»: إنه يستجيب، لكن قرصه ممتلئ تقريبًا. حرّر مساحة هناك لتبدأ.",
    two: "مشكلتان تنتظران جهاز العمل «{host}»: إنه يستجيب، لكن قرصه ممتلئ تقريبًا. حرّر مساحة هناك لتبدآ.",
    few: "{count} مشكلات تنتظر جهاز العمل «{host}»: إنه يستجيب، لكن قرصه ممتلئ تقريبًا. حرّر مساحة هناك لتبدأ.",
    many: "{count} مشكلة تنتظر جهاز العمل «{host}»: إنه يستجيب، لكن قرصه ممتلئ تقريبًا. حرّر مساحة هناك لتبدأ.",
    other:
      "{count} مشكلة تنتظر جهاز العمل «{host}»: إنه يستجيب، لكن قرصه ممتلئ تقريبًا. حرّر مساحة هناك لتبدأ.",
  },
  hostWaitDiskSome: {
    zero: "لا مشكلات تنتظر جهاز عمل قرصه ممتلئ.",
    one: "مشكلة واحدة تنتظر جهاز عمل قرصه ممتلئ تقريبًا. حرّر مساحة هناك لتبدأ.",
    two: "مشكلتان تنتظران جهاز عمل قرصه ممتلئ تقريبًا. حرّر مساحة هناك لتبدآ.",
    few: "{count} مشكلات تنتظر جهاز عمل قرصه ممتلئ تقريبًا. حرّر مساحة هناك لتبدأ.",
    many: "{count} مشكلة تنتظر جهاز عمل قرصه ممتلئ تقريبًا. حرّر مساحة هناك لتبدأ.",
    other: "{count} مشكلة تنتظر جهاز عمل قرصه ممتلئ تقريبًا. حرّر مساحة هناك لتبدأ.",
  },
  hostWaitBuild: {
    zero: "لا مشكلات تنتظر «{host}».",
    one: "مشكلة واحدة تنتظر «{host}»: لا يتسع بناؤها هناك دون أن تقل المساحة الحرة عمّا تُبقيه حرًا لك. ستبدأ حين تتوفر مساحة كافية هناك، أو اخفض القيمة من الإعدادات ← التخزين.",
    two: "مشكلتان تنتظران «{host}»: لا يتسع بناؤها هناك دون أن تقل المساحة الحرة عمّا تُبقيه حرًا لك. ستبدأ حين تتوفر مساحة كافية هناك، أو اخفض القيمة من الإعدادات ← التخزين.",
    few: "{count} مشكلات تنتظر «{host}»: لا يتسع بناؤها هناك دون أن تقل المساحة الحرة عمّا تُبقيه حرًا لك. ستبدأ حين تتوفر مساحة كافية هناك، أو اخفض القيمة من الإعدادات ← التخزين.",
    many: "{count} مشكلة تنتظر «{host}»: لا يتسع بناؤها هناك دون أن تقل المساحة الحرة عمّا تُبقيه حرًا لك. ستبدأ حين تتوفر مساحة كافية هناك، أو اخفض القيمة من الإعدادات ← التخزين.",
    other:
      "{count} مشكلة تنتظر «{host}»: لا يتسع بناؤها هناك دون أن تقل المساحة الحرة عمّا تُبقيه حرًا لك. ستبدأ حين تتوفر مساحة كافية هناك، أو اخفض القيمة من الإعدادات ← التخزين.",
  },
  hostWaitBuildSome: {
    zero: "لا مشكلات تنتظر بسبب المساحة الحرة.",
    one: "مشكلة واحدة تنتظر لأنه لا يتسع بناؤها على جهاز العامل دون أن تقل المساحة الحرة عمّا تُبقيه حرًا لك. ستبدأ حين تتوفر مساحة كافية هناك، أو اخفض القيمة من الإعدادات ← التخزين.",
    two: "مشكلتان تنتظران لأنه لا يتسع بناؤها على جهاز العامل دون أن تقل المساحة الحرة عمّا تُبقيه حرًا لك. ستبدأ حين تتوفر مساحة كافية هناك، أو اخفض القيمة من الإعدادات ← التخزين.",
    few: "{count} مشكلات تنتظر لأنه لا يتسع بناؤها على جهاز العامل دون أن تقل المساحة الحرة عمّا تُبقيه حرًا لك. ستبدأ حين تتوفر مساحة كافية هناك، أو اخفض القيمة من الإعدادات ← التخزين.",
    many: "{count} مشكلة تنتظر لأنه لا يتسع بناؤها على جهاز العامل دون أن تقل المساحة الحرة عمّا تُبقيه حرًا لك. ستبدأ حين تتوفر مساحة كافية هناك، أو اخفض القيمة من الإعدادات ← التخزين.",
    other:
      "{count} مشكلة تنتظر لأنه لا يتسع بناؤها على جهاز العامل دون أن تقل المساحة الحرة عمّا تُبقيه حرًا لك. ستبدأ حين تتوفر مساحة كافية هناك، أو اخفض القيمة من الإعدادات ← التخزين.",
  },
  hostWaitBuildHead: {
    zero: "لا مشكلات تنتظر «{host}».",
    one: "مشكلة واحدة تنتظر «{host}»: لا توجد هناك مساحة كافية لبنائها.",
    two: "مشكلتان تنتظران «{host}»: لا توجد هناك مساحة كافية لبنائهما.",
    few: "{count} مشكلات تنتظر «{host}»: لا توجد هناك مساحة كافية لبنائها.",
    many: "{count} مشكلة تنتظر «{host}»: لا توجد هناك مساحة كافية لبنائها.",
    other: "{count} مشكلة تنتظر «{host}»: لا توجد هناك مساحة كافية لبنائها.",
  },
  hostWaitBuildFigures:
    "يحتاج بناء {repo} نحو {need} GB. هناك {free} GB حرة؛ بعد خصم {keep} GB التي تُبقيها حرة لك يبقى {room} GB، وينقص {short} GB.",
  hostWaitBuildNoKeep:
    "يحتاج بناء {repo} نحو {need} GB، والمتاح هناك {room} GB فقط، وينقص {short} GB.",
  hostWaitBuildCap:
    "يحتاج بناء {repo} نحو {need} GB، والحد الأعلى لعمليات بناء Gitoodo في ملف الإعداد يترك هناك {room} GB، وينقص {short} GB.",
  hostWaitBuildMore: "وتنتظر أيضًا عمليات بناء مستودعات أخرى: {count}.",
  hostWaitBuildStarts: "يبدأ العمل تلقائيًا حين تتوفر هذه المساحة.",
  hostWaitBuildCleaned: "نظّف Gitoodo لذلك بنفسه وحرّر {size}، لكن هذا لا يكفي بعد.",
  hostWaitBuildCleanedNothing: "نظّف Gitoodo لذلك بنفسه، لكنه لم يجد شيئًا يجوز له إزالته من دونك.",
  hostWaitBuildFreeRepos: "مراجعة مخرجات البناء في مستودعاتك ({size})",
  hostWaitBuildReserve: "تغيير «أبقِ مساحة حرة لك»",
  hostWaitBuildFreeing:
    "تم الطلب – يزيل Gitoodo مخرجات البناء الخاصة به. يبدأ العمل حين تتوفر مساحة كافية.",
  hostWaitOs: {
    zero: "لا مشكلات بوسوم متعارضة.",
    one: "مشكلة واحدة تحمل وسمَي host: وos: متعارضين: الجهاز يعمل بنظام آخر. احذف أحد الوسمين.",
    two: "مشكلتان تحملان وسمَي host: وos: متعارضين: الجهاز يعمل بنظام آخر. احذف أحد الوسمين.",
    few: "{count} مشكلات تحمل وسمَي host: وos: متعارضين: الجهاز يعمل بنظام آخر. احذف أحد الوسمين.",
    many: "{count} مشكلة تحمل وسمَي host: وos: متعارضين: الجهاز يعمل بنظام آخر. احذف أحد الوسمين.",
    other: "{count} مشكلة تحمل وسمَي host: وos: متعارضين: الجهاز يعمل بنظام آخر. احذف أحد الوسمين.",
  },
  hostWaitAgent: {
    zero: "لا مشكلات تنتظر وكيل البرمجة.",
    one: "مشكلة واحدة تنتظر لأن وكيل البرمجة مفقود أو غير مسجَّل الدخول على جهاز العمل الخاص بها. ثبّته هناك أو سجّل الدخول.",
    two: "مشكلتان تنتظران لأن وكيل البرمجة مفقود أو غير مسجَّل الدخول على جهاز العمل الخاص بهما. ثبّته هناك أو سجّل الدخول.",
    few: "{count} مشكلات تنتظر لأن وكيل البرمجة مفقود أو غير مسجَّل الدخول على جهاز العمل الخاص بها. ثبّته هناك أو سجّل الدخول.",
    many: "{count} مشكلة تنتظر لأن وكيل البرمجة مفقود أو غير مسجَّل الدخول على جهاز العمل الخاص بها. ثبّته هناك أو سجّل الدخول.",
    other:
      "{count} مشكلة تنتظر لأن وكيل البرمجة مفقود أو غير مسجَّل الدخول على جهاز العمل الخاص بها. ثبّته هناك أو سجّل الدخول.",
  },
  actionHosts: "فتح أجهزة العمل",
  problemDesktopPermission:
    "تحتاج اختبارات سطح المكتب إلى {permission} لـ Gitoodo Service. حتى ذلك الحين ينتظر العمل الذي يحتاج سطح المكتب.",
  problemDesktopPermissionStale:
    "بعد التحديث لم يعد macOS يتعرّف على إذن {permission} لـ Gitoodo Service. ينتظر العمل الذي يحتاج سطح المكتب حتى يُمنح مجددًا.",
  problemDesktopPermissionOn:
    "تحتاج اختبارات سطح المكتب على {host} إلى {permission}. حتى ذلك الحين لا يستخدم العمّال سطح المكتب هناك.",
  actionRequestPermission: "طلب",
  problemDesktopSession:
    "اختبارات سطح المكتب على {host} تنتظر: لا أحد مسجّل الدخول هناك، أو الشاشة مقفلة.",
  problemDesktopStuck:
    "لم يستجب فحص سطح المكتب على {host} في الوقت المحدد. سيتحقق Gitoodo من إمكانية الوصول مرة أخرى.",
  actionRecheck: "التحقق مجددًا",
  recoveryIntro: "لا يستطيع إصلاح ذلك إلا شخص عند الحاسوب {host}:",
  recoveryGo: "اذهب إلى الحاسوب {host}.",
  recoverySignIn: "سجّل الدخول بالحساب الذي أُعدّ Gitoodo تحته هناك، أو افتح قفل الشاشة.",
  recoveryKeep: "أبقِ الجلسة مسجّلة الدخول وغير مقفلة.",

  recoveryCheck: "ثم اضغط «التحقق مجددًا». يبدأ العمل المنتظر من تلقاء نفسه حالما ينجح التحقق.",
  recoveryStill: "لا يعمل بعد. اتبع الخطوات ثم تحقّق مجددًا.",
  recoveryBack: "يعمل مجددًا.",
  noteMachineWait: {
    zero: "لا مشكلات جاهزة تنتظر جهاز عمل.",
    one: "مشكلة جاهزة واحدة تنتظر جهاز عمل بالنظام المناسب وتبدأ فور توصيله. إن لم يتصل أي جهاز خلال ساعة، يزيل Gitoodo وسمها host: أو os:.",
    two: "مشكلتان جاهزتان تنتظران جهاز عمل بالنظام المناسب وتبدآن فور توصيله. إن لم يتصل أي جهاز خلال ساعة، يزيل Gitoodo وسومهما host: أو os:.",
    few: "{count} مشكلات جاهزة تنتظر جهاز عمل بالنظام المناسب وتبدأ فور توصيله. إن لم يتصل أي جهاز خلال ساعة، يزيل Gitoodo وسومها host: أو os:.",
    many: "{count} مشكلة جاهزة تنتظر جهاز عمل بالنظام المناسب وتبدأ فور توصيله. إن لم يتصل أي جهاز خلال ساعة، يزيل Gitoodo وسومها host: أو os:.",
    other:
      "{count} مشكلة جاهزة تنتظر جهاز عمل بالنظام المناسب وتبدأ فور توصيله. إن لم يتصل أي جهاز خلال ساعة، يزيل Gitoodo وسومها host: أو os:.",
  },
  noteBuildCleaning: {
    zero: "لا مشكلات جاهزة تنتظر مساحة لبنائها.",
    one: "مشكلة جاهزة واحدة تنتظر مساحة لبنائها، ويُنظّف Gitoodo لها الآن بنفسه.",
    two: "مشكلتان جاهزتان تنتظران مساحة لبنائهما، ويُنظّف Gitoodo لهما الآن بنفسه.",
    few: "{count} مشكلات جاهزة تنتظر مساحة لبنائها، ويُنظّف Gitoodo لها الآن بنفسه.",
    many: "{count} مشكلة جاهزة تنتظر مساحة لبنائها، ويُنظّف Gitoodo لها الآن بنفسه.",
    other: "{count} مشكلة جاهزة تنتظر مساحة لبنائها، ويُنظّف Gitoodo لها الآن بنفسه.",
  },
  noteUsageLimit: "حدّ الاستخدام يؤخّر بدء عمّال جدد.",
  noteUsageLimitUntil: "حدّ الاستخدام يؤخّر بدء عمّال جدد حتى {time}.",
  notePaused: "المنسّق متوقف مؤقتًا – لن يبدأ شيء جديد.",
  subjectAccount: "{name} ({host})",
  summaryStopped: "لا يعمل: {parts}.",
  componentResolver: "Resolver",
  stepHeld: "ينتظر مساحة على القرص",
  stepSystemSlots: "أماكن النظام: {used} من {total} مستخدمة",
  stepWorking: "يعمل على {issue}",
  stepWorkingOn: "يعمل على {issue} على {host}",
  stepSince: "منذ {age}",
  problemStepBudget:
    "بلغتَ حدّك اليومي للفرز: تُقيَّم المشكلات من جديد ابتداءً من {time}. مع حد أعلى أو «بلا حد» يستمر فورًا.",
  problemStepStuck:
    "الفرز لا يتقدم: تنتظر مشكلات منذ {age} دون تقييم أي منها. إعادة تشغيل خدمة الخلفية تساعد عادةً.",
  stepWaitsSlot: "ينتظر مكان عامل شاغرًا",
  actionTriageLimit: "تغيير الحد",
  resolverOpen: "عرض المسائل المتعثّرة",
  problemStepAttempts:
    "فشلت المحاولات الأخيرة على التوالي. يواصل Gitoodo المحاولة مع المشكلات العالقة الجديدة؛ وإن لم يُجدِ ذلك، فتحقّق من تسجيل دخول وكيل البرمجة أو أوقف Resolver من الإعدادات.",
  problemStepRunaway:
    "أجرى الفرز عددًا غير معتاد من الاستدعاءات في وقت قصير، لذا يتوقف مرارًا لمدة ساعة. إعادة تشغيل خدمة الخلفية تساعد عادةً؛ ويواصل العمّال عملهم.",
  servicesStopped:
    "ما دامت متوقفة، لا يبدأ Gitoodo أي عمل جديد. تعمل من جديد عند تشغيل Gitoodo في المرة القادمة.",
  details: "التفاصيل",
  figures: "الأرقام الرئيسية",
  figureWorkers: "العمّال",
  figureWorkersOf: "من {max}",
  figureQueue: {
    zero: "لا مشكلات في الطابور",
    one: "مشكلة واحدة في الطابور",
    two: "مشكلتان في الطابور",
    few: "{count} مشكلات في الطابور",
    many: "{count} مشكلة في الطابور",
    other: "{count} مشكلة في الطابور",
  },
  figureQueueEmpty: "الطابور فارغ",
  figureStarts: "بدأت، 24\u00a0س",
  figureRefused: {
    zero: "لم يُرفض أي بدء",
    one: "رُفض بدء واحد",
    two: "رُفض بدءان",
    few: "رُفضت {count} عمليات بدء",
    many: "رُفضت {count} عملية بدء",
    other: "رُفضت {count} عملية بدء",
  },
  figureRefusedNone: "لم يُرفض شيء",
  figureErrors: "الأخطاء، 24\u00a0س",
  figureErrorsHint: "من سجلات الخدمات",
  figureClear: "بلا أعطال، 24\u00a0س",
  figureSeen: {
    zero: "لم تُرصد أي ساعة",
    one: "رُصدت ساعة واحدة",
    two: "رُصدت ساعتان",
    few: "رُصدت {count} ساعات",
    many: "رُصدت {count} ساعة",
    other: "رُصدت {count} ساعة",
  },
  figureNotSeen: "لا سجل بعد",
  history: "آخر 24 س: {ok} من {seen} س بلا أعطال",
  historyEmpty: "آخر 24 س: لم يُسجَّل شيء بعد",
  historyShare: "{ok}/{seen} س",
  markOk: "بلا أعطال",
  markNeeds: "انتظر قرارك",
  markError: "عطل",
  markStopped: "متوقف",
  markNone: "غير مسجَّل",
  markHour: "{time}: {state}",
  factSlots: "{used} من {max} أماكن مشغولة",
  factStarts: {
    zero: "لا بدء خلال 24 س",
    one: "بدء واحد خلال 24 س",
    two: "بدءان خلال 24 س",
    few: "{count} عمليات بدء خلال 24 س",
    many: "{count} عملية بدء خلال 24 س",
    other: "{count} عملية بدء خلال 24 س",
  },
  factPolls: {
    zero: "لا استطلاع خلال 24 س",
    one: "استطلاع واحد خلال 24 س",
    two: "استطلاعان خلال 24 س",
    few: "{count} استطلاعات خلال 24 س",
    many: "{count} استطلاعًا خلال 24 س",
    other: "{count} استطلاع خلال 24 س",
  },
  factErrors: {
    zero: "لا أخطاء خلال 24 س",
    one: "خطأ واحد خلال 24 س",
    two: "خطآن خلال 24 س",
    few: "{count} أخطاء خلال 24 س",
    many: "{count} خطأً خلال 24 س",
    other: "{count} خطأ خلال 24 س",
  },
};
