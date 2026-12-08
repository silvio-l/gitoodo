import { defineMessages } from "./define";

/**
 * Agent session per repository (#433): the dialog that opens the user's own coding agent in the
 * system terminal, and the primer template editor on the AI assist page.
 */
export const agentSession = defineMessages({
  de: {
    open: "Agent-Sitzung öffnen",
    openFor: "Agent-Sitzung für {repo} öffnen",
    title: "Agent-Sitzung für {repo}",
    intro:
      "{agent} startet in einem eigenen Terminalfenster mit einem kurzen Gitoodo-Kontext und wartet auf deine erste Nachricht. Es nutzt deine eigene Anmeldung, nie einen API-Schlüssel.",
    which: "Welcher Agent?",
    where: "Wo arbeitet der Agent?",
    localCopy: "Lokale Arbeitskopie",
    localCopyHint:
      "Der Agent arbeitet in deinem Repo-Ordner auf dem Branch, der dort gerade ausgecheckt ist; seine Änderungen landen direkt zwischen deinen. Passt für Fragen, kurze Korrekturen oder wenn du dort gerade nicht selbst arbeitest.",
    worktree: "Neuer Worktree",
    worktreeHint:
      "Der Agent bekommt einen eigenen Ordner auf einem neuen Branch vom Standard-Branch. Deine Arbeitskopie bleibt unberührt, und mehrere Sitzungen kommen sich nicht in die Quere. Empfohlen für Änderungen, die als Pull Request enden.",
    remembered: "Vorausgewählt ist deine letzte Wahl für dieses Repo.",
    cancel: "Abbrechen",
    start: "Im Terminal öffnen",
    starting: "Wird geöffnet …",
    opened: "Agent-Sitzung für {repo} geöffnet.",
    noTarget: "Für eine Agent-Sitzung zuerst ein Repository auswählen oder öffnen.",
    errNoLocalCopy:
      "Dieses Repo hat auf diesem Rechner noch keine Arbeitskopie. Lege sie in der Ansicht des Repos an.",
    errAgentMissing:
      "{agent} ist auf diesem Rechner nicht installiert. Installiere es oder wähle in den Einstellungen unter Coding-Agenten einen anderen Agenten für den Chat.",
    errNoTerminal:
      "Kein Terminal gefunden. Setze die Umgebungsvariable TERMINAL auf dein Terminal-Programm.",
    errWorktree: "Der Worktree ließ sich nicht anlegen.",
    errNoTargetBranch:
      "Für dieses Repository ist kein Ziel-Branch bestimmbar. Stelle ihn in den Einstellungen des Repositorys ein.",
    errStart: "Das Terminal ließ sich nicht öffnen.",
    errUnknown: "Die Agent-Sitzung ließ sich nicht öffnen.",

    primerTitle: "Kontext für Agent-Sitzungen",
    primerHint:
      "Diesen Text bekommt der Agent zu Beginn jeder Agent-Sitzung. Er bleibt kurz, enthält nie Zugangsdaten und wird auf rund 400 Tokens gekürzt.",
    primerLangNote: "Die Standardvorlage ist englisch; der Agent bekommt den Text auf Englisch.",
    primerLabel: "Vorlage",
    primerPlaceholders: "Platzhalter",
    primerCount: "{count} von {max} Zeichen",
    primerReset: "Auf Standard zurücksetzen",
    primerSaved: "Gespeichert",
    primerUndo: "Rückgängig",
    primerLoading: "Vorlage wird geladen …",
  },
  en: {
    open: "Open agent session",
    openFor: "Open agent session for {repo}",
    title: "Agent session for {repo}",
    intro:
      "{agent} starts in its own terminal window with a short Gitoodo context and waits for your first message. It uses your own sign-in, never an API key.",
    which: "Which agent?",
    where: "Where does the agent work?",
    localCopy: "Local working copy",
    localCopyHint:
      "The agent works in your repo folder on the branch checked out there right now; its changes land right next to yours. Fits questions, small fixes, or when you are not working there yourself.",
    worktree: "New worktree",
    worktreeHint:
      "The agent gets a folder of its own on a new branch from the default branch. Your working copy stays untouched, and several sessions stay out of each other's way. Recommended for changes that should end in a pull request.",
    remembered: "Your last choice for this repo is preselected.",
    cancel: "Cancel",
    start: "Open in terminal",
    starting: "Opening …",
    opened: "Agent session for {repo} opened.",
    noTarget: "Select or open a repository first to start an agent session.",
    errNoLocalCopy:
      "This repo has no working copy on this computer yet. Set it up in the repo's view.",
    errAgentMissing:
      "{agent} is not installed on this computer. Install it or pick another chat agent under Coding agents in the settings.",
    errNoTerminal:
      "No terminal found. Set the TERMINAL environment variable to your terminal program.",
    errWorktree: "The worktree could not be created.",
    errNoTargetBranch:
      "No target branch can be determined for this repository. Set it in the repository's settings.",
    errStart: "The terminal could not be opened.",
    errUnknown: "The agent session could not be opened.",

    primerTitle: "Context for agent sessions",
    primerHint:
      "The agent gets this text at the start of every agent session. It stays short, never holds credentials and is cut to about 400 tokens.",
    primerLangNote: "The default template is in English; the agent receives the text in English.",
    primerLabel: "Template",
    primerPlaceholders: "Placeholders",
    primerCount: "{count} of {max} characters",
    primerReset: "Reset to default",
    primerSaved: "Saved",
    primerUndo: "Undo",
    primerLoading: "Loading template …",
  },
});
