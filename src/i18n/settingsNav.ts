import { defineMessages } from "./define";

/** Settings structure (#426): the top-level groups, the "Advanced" section and the settings search. */
export const settingsNav = defineMessages({
  de: {
    accounts: "Konten & Repos",
    accountsHint: "Anmeldung, Worker-Konto, Ansichten, Abgleich",
    agents: "KI-Agenten",
    agentsHint: "Coding-Agenten, KI-Assistenz, Skills, Prompt-Bibliothek, Memory",
    automation: "Orchestrierung",
    automationHint: "Betriebsart, Dispatcher, Automationen, Worker- und Testrechner",
    notifications: "Benachrichtigungen & Feedback",
    notificationsHint: "Hinweise, Chat, Wochenrückblick, Bewertung",
    general: "Allgemein",
    generalHint: "Sprache, Darstellung, globales Tastenkürzel, Sichern, Speicherplatz, Hilfe, Über",
    advanced: "Erweitert",
    search: "Einstellungen durchsuchen",
    searchPlaceholder: "Einstellung suchen …",
    searchNone: "Keine Einstellung gefunden.",
    restoreDefaults: "Standard wiederherstellen",
    restoreDefaultsConfirm:
      "Die Einstellungen dieser Seite auf ihre Standardwerte zurücksetzen? Konten und Tokens bleiben unberührt.",
    restoreDefaultsYes: "Wiederherstellen",
    restoreDefaultsDone: "Standardwerte wiederhergestellt.",
    restoreDefaultsFailed: "Die Standardwerte konnten nicht wiederhergestellt werden",
    intervalReset: "Standard ({interval})",
    synLanguage: "Sprache Gebietsschema Übersetzung Deutsch Englisch Chinesisch Spanisch Arabisch",
    synFirstWeekday:
      "Wochenbeginn Wochenanfang Woche Kalenderwoche Wochentag Montag Samstag Sonntag Region",
    synTheme:
      "Design Thema dunkel hell Dunkelmodus Farbe Aussehen Akzent Kontrast Textgröße Schrift Schriftgröße größer Zoom Lupe Screenreader Bedienungshilfen Barrierefreiheit Terminal",
    synNotifications: "Benachrichtigung Mitteilung Hinweis Ton Erinnerung Frist",
    synShortcut: "Tastenkürzel Tastaturkürzel global Tastenkombination Hotkey Taste",
    synAutostart: "Autostart Anmeldung Systemstart starten",
    synDocked: "Andocken Menüleiste Taskleiste Fenster Fenstermodus Popover Symbol",
    synBackup: "Sicherung Export Import Übertragen",
    synViews: "Ansicht Abfrage Intervall Aktualisierung Zähler",
    synInterval: "Abgleich Abfrage Intervall Aktualisierung",
    synAccounts:
      "Konto Anmeldung Zugang Token Forge abmelden entfernen löschen erneuern GitHub GitLab Gitea Forgejo",
    synWorker: "Worker-Konto Worker Bot separates Konto eigenes Konto Agent schreibt als",
    synRepos:
      "Repository Repositories Projekt Repo Autopilot pausieren pausiert anhalten fortsetzen aktivieren aktiviert einschalten ausschalten deaktivieren hinzufügen anlegen",
    synChat: "Chat Slack Teams Matrix Webhook",
    synLog: "Protokoll Fehler Diagnose",
    synWindowSize: "Fenstergröße Größe Fenster",
    synAbout: "Über Version Lizenz Update Feedback Fehler melden Datenschutz",
    synOrchestration: "Automatisierung Orchestrierung",
    synMode: "Modus Orchestrator Einrichtung Dienste Hintergrunddienste",
    synAssist:
      "KI KI-Chat Chat Assistent Modell Modelle Agent Kontext Vorlage Sitzung Budget Kosten Abrechnung Triage",
    synDispatcher:
      "Klon klonen Kopie Kopien Ordner Branch Basis-Branch Worktree Nutzungsgrenze Limit Kontingent parallel gleichzeitig Worker",
    synAutomations:
      "Zeitplan geplant planen regelmäßig wiederkehrend Cron Intervall Uhrzeit täglich stündlich Vorlage",
    synHosts:
      "Host Hosts Remote Server Maschine Rechner Rechnername Hostname Computer Satellit SSH Worker-Rechner entfernter Rechner",
    synMerge: "Merge zusammenführen Squash Rebase Fast-Forward",
    synFollowUps: "Folgevorschläge Folge-Issues Freigabe freigeben",
    orchestratorOnly: "Wirkt nur im Orchestrator-Modus",
    orchestratorOnlyNote:
      "Gitoodo arbeitet gerade direkt. Diese Einstellungen wirken erst im Orchestrator-Modus; was du hier einstellst, bleibt bis dahin gespeichert.",
    orchestratorOnlyOpen: "Betriebsart ändern",
    synSupport: "Unterstützen Spenden Spende Sponsor Trinkgeld Kaffee",
    searchCount: { one: "{count} Treffer", other: "{count} Treffer" },
  },
  en: {
    accounts: "Accounts & repositories",
    accountsHint: "Sign-in, worker account, views, sync",
    agents: "AI agents",
    agentsHint: "Coding agents, AI assist, skills, prompt library, memory",
    automation: "Orchestration",
    automationHint: "Mode, dispatcher, automations, worker and test machines",
    notifications: "Notifications & feedback",
    notificationsHint: "Alerts, chat, weekly review, rating",
    general: "General",
    generalHint: "Language, appearance, shortcut, backup, storage, help, about",
    advanced: "Advanced",
    search: "Search settings",
    searchPlaceholder: "Find a setting …",
    searchNone: "No setting found.",
    restoreDefaults: "Restore defaults",
    restoreDefaultsConfirm:
      "Reset the settings on this page to their defaults? Accounts and tokens stay untouched.",
    restoreDefaultsYes: "Restore",
    restoreDefaultsDone: "Defaults restored.",
    restoreDefaultsFailed: "The defaults could not be restored",
    intervalReset: "Default ({interval})",
    synLanguage: "language locale translation German English Chinese Spanish Arabic",
    synFirstWeekday: "week start begin calendar week weekday Monday Saturday Sunday region",
    synTheme:
      "theme appearance design dark light mode color colour accent contrast text size font bigger larger zoom magnify screen reader assistive accessibility terminal",
    synNotifications: "notification alert sound reminder deadline",
    synShortcut: "shortcut shortcuts hotkey keyboard key",
    synAutostart: "autostart login startup launch",
    synDocked: "dock docked menu bar taskbar window popover panel tray",
    synBackup: "backup export import transfer",
    synViews: "view poll interval refresh counter badge",
    synInterval: "poll interval sync refresh",
    synAccounts:
      "account login sign in token forge sign out remove delete renew GitHub GitLab Gitea Forgejo",
    synWorker: "worker account worker bot separate account own account agent writes as",
    synRepos:
      "repository repositories project repo autopilot pause paused resume activate enable disable turn on turn off add",
    synChat: "chat slack teams matrix webhook",
    synLog: "log error debug diagnostics",
    synWindowSize: "window size resize",
    synAbout: "about version license update feedback bug report privacy",
    synOrchestration: "automation orchestration",
    synMode: "mode orchestrator setup services background services",
    synAssist:
      "AI AI chat chat assistant model models agent context template session budget cost billing triage",
    synDispatcher:
      "clone cloning copy copies folder branch base branch worktree usage limit quota parallel concurrent workers",
    synAutomations: "schedule scheduled recurring repeat cron interval time daily hourly preset",
    synHosts:
      "host hosts remote server machine computer machine name hostname satellite SSH worker machine",
    synMerge: "merge squash rebase fast-forward",
    synFollowUps: "follow-ups follow-up issues approval approve",
    orchestratorOnly: "Takes effect only in orchestrator mode",
    orchestratorOnlyNote:
      "Gitoodo works directly right now. These settings take effect only in orchestrator mode; what you set here is kept until then.",
    orchestratorOnlyOpen: "Change mode",
    synSupport: "support donate donation sponsor tip coffee",
    searchCount: { one: "{count} result", other: "{count} results" },
  },
});
