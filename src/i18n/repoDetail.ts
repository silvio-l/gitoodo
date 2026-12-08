import { defineMessages } from "./define";

/**
 * One place per repository (#430): the repo list with search, "Add repository", and the detail
 * view with its three parts (forge, this computer, Gitoodo).
 */
export const repoDetail = defineMessages({
  de: {
    back: "Repos",
    add: "Repo hinzufügen",
    addTitle: "Repo hinzufügen",
    addHint:
      "Lege ein neues Repo an oder wähle ein bestehendes. Danach geht es in der Ansicht des Repos weiter.",
    search: "Repos durchsuchen",
    searchPlaceholder: "Name enthält …",
    noMatch: "Kein Repo dieses Kontos passt zur Suche.",

    adopt: "Empfohlene Einstellungen übernehmen",

    localLoading: "Arbeitskopie wird geprüft …",
    localFailed: "Die Arbeitskopie ließ sich nicht prüfen.",
    sourceOverride: "Eigener Pfad",
    sourceCloneRoot: "Im Klon-Ordner",
    pathLabel: "Eigener Pfad",
    pathClear: "Automatisch suchen",
    pathFailed: "Der Pfad ließ sich nicht speichern.",
    sourceFound: "Gefunden (Projekt- oder Klon-Ordner)",
    pathHint:
      "Ein Ordner mit einer Kopie dieses Repos oder ein leerer Ordner, in den Gitoodo klont. Leer lassen, um automatisch zu suchen.",
    choose: "Ordner wählen …",
    chooseTitle: "Lokale Kopie wählen",
    chooseMessage:
      "Wähle den Ordner mit der Kopie von {repo} oder einen leeren Ordner, in den Gitoodo klonen soll.",
    choosePrompt: "Verwenden",
    chooseFailed: "Die Ordnerauswahl ließ sich nicht öffnen.",
    pathForeign:
      "Dieser Ordner ist ein Klon eines anderen Repos. Wähle den Ordner mit {repo} oder einen leeren Ordner.",
    pathNoOrigin:
      "Dieser Ordner ist ein Repo ohne „origin“. Wähle den Ordner mit {repo} oder einen leeren Ordner.",
    pathNotRepo:
      "Dieser Ordner enthält Dateien, ist aber kein Repo. Wähle den Ordner mit {repo} oder einen leeren Ordner.",
    cloneTarget: "Hier liegt noch keine Kopie. Gitoodo klont das Repo in diesen Ordner.",
    cloneRootLabel: "Klon-Ordner",
    cloneRootHint:
      "Hier legt Gitoodo neue Klone als <Besitzer>/<Repo> an und findet vorhandene Klone. Gilt für alle Repos.",
    cloneRootChange: "Ändern …",
    cloneRootTitle: "Klon-Ordner wählen",
    cloneRootMessage:
      "Wähle den Ordner, in dem deine Klone liegen, zum Beispiel ~/Developer/repos.",
    cloneRootFailed: "Der Klon-Ordner ließ sich nicht speichern.",
    cloneNeedsActive: "Klonen ist möglich, sobald Gitoodo für dieses Repo aktiv ist.",
    foldersTitle: "Projektordner",
    foldersHint:
      "Ordner, in denen Gitoodo nach vorhandenen Kopien sucht, einer pro Zeile. Gilt für alle Repos.",
    humanLabel: "Mensch für Rückfragen",
    humanHint:
      "Offene Rückfragen werden diesem Login zugewiesen. Leer lassen, um niemanden zuzuweisen.",
    routesLabel: "Fragen nach Label weiterleiten",
    routesHint:
      "Trägt ein Issue eines dieser Labels, geht die Rückfrage an den Login daneben statt an den Menschen für Rückfragen. Die erste passende Regel gilt.",
    routeRow: "Regel {number}",
    routeLabel: "Label",
    routeTo: "Login",
    routeRemove: "Regel {number} entfernen",
    routeAdd: "Regel hinzufügen",
    releasesLabel: "Release-Planung",
    releasesHint:
      "Issues mit release:next sind das nächste Release und gehen vor. Aus, wenn das Repo keine Releases hat.",
    labelSpecLinkLabel: "Format-Link im Label",
    labelSpecLinkHint:
      "Die Beschreibung des Labels needs-human verlinkt die Beschreibung des Fragenformats, damit Fremde sehen, wie Fragen funktionieren. Standardmäßig aus.",
    workerGuardLabel: "Worker mit Rechteprüfung",
    workerGuardHint:
      "An: Worker laufen mit den Rechteprüfungen und der Sandbox ihres Agenten (Claude Code „auto“, Codex „workspace-write“, Gemini-Sandbox) und sehen Kommentare von Personen ohne Schreibrecht als markiertes Zitat. Aus (Standard): Worker laufen ohne Rückfragen und lesen nur das Issue und Kommentare vertrauenswürdiger Personen. Für öffentliche Repos die vorsichtigere Wahl. Gilt auch für deine eigenen Sitzungen in diesem Repository.",
    workerFollowUpsLabel: "Worker dürfen Folge-Issues vorschlagen",
    workerFollowUpsHint:
      "An (Standard): Findet ein Worker Arbeit außerhalb seines Issues, legt Gitoodo ein Folge-Issue mit Verweis auf das Ursprungs-Issue an (höchstens drei pro Lauf, Folge-Issues von Folge-Issues höchstens drei Ebenen tief). Es kommt wie jedes andere Issue in die Warteschlange. Aus: Worker erwähnen solche Funde nur im Pull Request.",
    workerFollowUpsHintApproval:
      "An (Standard): Findet ein Worker Arbeit außerhalb seines Issues, legt Gitoodo ein Folge-Issue mit Verweis auf das Ursprungs-Issue an (höchstens drei pro Lauf, Folge-Issues von Folge-Issues höchstens drei Ebenen tief). Es wartet auf deine Freigabe, bevor ein Worker es übernimmt. Aus: Worker erwähnen solche Funde nur im Pull Request.",
    workerMcpServersLabel: "MCP-Server für Worker",
    workerMcpServersNone: "Keine (Standard)",
    workerMcpServersHint:
      "Worker starten schlank: ohne deine MCP-Server, Plugins, Skills und Slash-Befehle, aber mit den Anweisungen des Repositorys. Braucht ein Worker hier einen MCP-Server, trag seinen Namen aus deiner Agenten-Konfiguration ein, durch Kommas getrennt.",
    worktreeFilesLabel: "Dateien für jeden Worker",
    worktreeFilesNone: "Keine (Standard)",
    worktreeFilesHint:
      "Lokale Dateien und Ordner, die nicht in git liegen (etwa .env oder testdaten/), relativ zum Repository, einer pro Zeile. Sie kommen in jeden neuen Worktree, an andere Rechner höchstens 1 GiB. Zugangsdaten wie .env nur mit genauem Pfad.",
    worktreeFilesSpace:
      "„{path}“ enthält ein Leerzeichen. Pfade mit Leerzeichen gehen hier nicht; jeden Eintrag in eine eigene Zeile schreiben.",
    worktreeFilesOutside:
      "„{path}“ liegt nicht im Repository. Pfade relativ zum Repository angeben, etwa .env oder testdaten/.",
    worktreeFilesGit:
      "„{path}“ liegt im .git-Ordner, den git selbst verwaltet. Eine andere Datei oder einen anderen Ordner angeben.",
    worktreeFilesChar:
      "„{path}“ enthält „{char}“. Muster und Sonderzeichen gehen nicht: Datei oder Ordner direkt nennen.",
    worktreeFilesLong: "„{path}“ ist länger als {max} Zeichen.",
    worktreeFilesMany:
      "{count} Einträge, höchstens {max} gehen. Besser den gemeinsamen Ordner nennen.",
    worktreeFilesMissing:
      "Nicht in der Arbeitskopie: {paths}. Worker bekommen nur, was dort liegt.",
    worktreeFilesSuggested:
      "Worker brauchen vermutlich {paths}: von git ignoriert, mit Vorlage im Repository. Ohne Freigabe bekommen sie es nicht.",
    worktreeFilesSuggestedAdd: "Freigeben",
    checkoutFilesLabel: "Checkout-Dateien",
    checkoutFilesHint:
      "Von git ignorierte Dateien wie .env oder ein Keystore, die jeder Worker braucht. Gitoodo kopiert sie privat in jeden Worktree, auch auf Worker-Rechnern, hält sie aus git heraus und lehnt Commits ab, die sie enthalten. Hier stehen nur die Pfade, nie der Inhalt.",
    checkoutFilesNone: "Noch keine.",
    checkoutFilesRoot: "Repository-Wurzel",
    checkoutFilesTo: "nach",
    checkoutFilesMissing: "Fehlt auf diesem Rechner",
    checkoutFilesRemove: "Entfernen",
    checkoutFilesRemoveFor: "{path} entfernen",
    checkoutFilesProposals:
      "In der Arbeitskopie gefunden und noch nicht eingerichtet. Übernommen wird nur, was du hinzufügst.",
    checkoutFilesLink: "löst einen Link der Arbeitskopie auf",
    checkoutFilesAdd: "Hinzufügen",
    checkoutFilesAddFor: "{path} hinzufügen",
    checkoutFilesAddAll: "Alle hinzufügen",
    checkoutFilesSource: "Quelle auf diesem Rechner",
    checkoutFilesSourcePlaceholder: "~/pfad/zur/.env",
    checkoutFilesTarget: "Ziel im Repository",
    checkoutFilesTargetPlaceholder: "Leer: Repository-Wurzel",
    checkoutFilesErrorSource:
      "„{path}“ ist kein vollständiger Pfad. Die Quelle mit / oder ~/ beginnen.",
    checkoutFilesErrorParent: "„{path}“ enthält „..“. Den Pfad direkt angeben.",
    checkoutFilesErrorTarget:
      "„{path}“ liegt nicht im Repository. Einen Pfad relativ zum Repository angeben oder für die Repository-Wurzel leer lassen.",
    checkoutFilesErrorTwice: "„{path}“ ist mit diesem Ziel schon eingerichtet.",
    checkoutFilesErrorMany:
      "Höchstens {max} Checkout-Dateien. Besser einen Ordner nennen, dann kommen alle seine Dateien mit.",
    checkoutFilesNoCopy: "Keine Arbeitskopie auf diesem Rechner, daher keine Vorschläge.",
    workerSubAgentsLabel: "Worker dürfen Sub-Agenten nutzen",
    workerSubAgentsHint:
      "Aus (Standard): Jeder Worker arbeitet als eine einzige Agenten-Sitzung. Gitoodo schaltet die Sub-Agenten von Claude Code, Codex und Gemini CLI für den Lauf ab und beendet weitere Agenten, die ein Worker selbst startet. An: Worker dürfen die Sub-Agenten ihres Agenten nutzen; das verbraucht mehr von deinem Abo.",
    forgeLanguageDefault: "Wie in den Einstellungen ({language})",
    forgeLanguageHint: "Gilt nur für dieses Repository und geht der Einstellung unter Sprache vor.",
    optionsSave: "Regeln speichern",
    optionsSaved: "Gespeichert",
    optionsFailed: "Die Regeln ließen sich nicht speichern.",
    optionsLoading: "Regeln werden geladen …",
    scoreOwnLabel: "Eigene Gewichte",
    scoreOwnHint: "Aus: es gelten die globalen Gewichte.",
    score_p0: "Priorität p0",
    score_p1: "Priorität p1",
    score_p2: "Priorität p2",
    score_p3: "Priorität p3",
    score_age_per_hour: "Pro Stunde Alter",
    score_boost: "Vorrang-Zuschlag",
    score_release_bonus: "Bonus fürs nächste Release",
    score_release_due_days: "Bonus wächst ab (Tage vor Fälligkeit)",
    score_release_far_percent: "Bonus bei fernem Termin (%)",
    score_boost_label: "Name des Boost-Labels",
    checksLabel: "Zusätzlich verlangte Prüfungen",
    checksHint:
      "Namen der Prüfungen, eine pro Zeile. Leer: es zählen nur die Pflichtprüfungen der Forge. Bei Angaben mergt Gitoodo selbst, sobald alle grün sind.",
    policyFailed: "Die Einstellungen ließen sich nicht speichern.",

    openRepo: "Repo öffnen",
    assistantRepos: "Repos einrichten",
    assistantReposHint:
      "Lokale Kopien, empfohlene Einstellungen und die Aktivierung stehen in den Einstellungen jedes Repositorys: Zahnrad im Kopf der Repository-Ansicht.",
  },
  en: {
    back: "Repos",
    add: "Add repository",
    addTitle: "Add repository",
    addHint:
      "Create a new repository or pick an existing one. You then continue in the repository's view.",
    search: "Search repositories",
    searchPlaceholder: "Name contains …",
    noMatch: "No repository of this account matches the search.",

    adopt: "Adopt recommended settings",

    localLoading: "Checking the working copy …",
    localFailed: "The working copy could not be checked.",
    sourceOverride: "Own path",
    sourceCloneRoot: "In the clone folder",
    pathLabel: "Own path",
    pathClear: "Search automatically",
    pathFailed: "The path could not be saved.",
    sourceFound: "Found (projects or clone folder)",
    pathHint:
      "A folder with a copy of this repository, or an empty folder Gitoodo clones into. Leave empty to search automatically.",
    choose: "Choose folder…",
    chooseTitle: "Choose the local copy",
    chooseMessage:
      "Choose the folder with the copy of {repo}, or an empty folder Gitoodo should clone into.",
    choosePrompt: "Use",
    chooseFailed: "The folder picker could not be opened.",
    pathForeign:
      "This folder is a clone of another repository. Choose the folder with {repo} or an empty folder.",
    pathNoOrigin:
      "This folder is a repository without “origin”. Choose the folder with {repo} or an empty folder.",
    pathNotRepo:
      "This folder holds files but is no repository. Choose the folder with {repo} or an empty folder.",
    cloneTarget: "There is no copy here yet. Gitoodo clones the repository into this folder.",
    cloneRootLabel: "Clone folder",
    cloneRootHint:
      "Gitoodo puts new clones here as <owner>/<repo> and finds the clones already in it. Applies to all repositories.",
    cloneRootChange: "Change…",
    cloneRootTitle: "Choose the clone folder",
    cloneRootMessage: "Choose the folder your clones live in, for example ~/Developer/repos.",
    cloneRootFailed: "The clone folder could not be saved.",
    cloneNeedsActive: "Cloning becomes possible once Gitoodo is active for this repository.",
    foldersTitle: "Projects folders",
    foldersHint:
      "Folders Gitoodo searches for existing copies, one per line. Applies to all repositories.",
    humanLabel: "Human for questions",
    humanHint: "Pending questions are assigned to this login. Leave empty to assign no one.",
    routesLabel: "Route questions by label",
    routesHint:
      "When an issue carries one of these labels, the question goes to the login next to it instead of the human for questions. The first matching rule wins.",
    routeRow: "Rule {number}",
    routeLabel: "Label",
    routeTo: "Login",
    routeRemove: "Remove rule {number}",
    routeAdd: "Add rule",
    releasesLabel: "Release planning",
    releasesHint:
      "Issues with release:next form the next release and go first. Off when the repository has no releases.",
    labelSpecLinkLabel: "Format link in the label",
    labelSpecLinkHint:
      "The description of the needs-human label links the question format, so outsiders see how questions work. Off by default.",
    workerGuardLabel: "Workers with permission checks",
    workerGuardHint:
      "On: workers run with their agent's permission checks and sandbox (Claude Code “auto”, Codex “workspace-write”, Gemini sandbox) and see comments by people without write access as marked quotes. Off (default): workers run without prompts and read only the issue and comments of trusted people. The more careful choice for public repositories. Also applies to your own sessions in this repository.",
    workerFollowUpsLabel: "Workers may propose follow-up issues",
    workerFollowUpsHint:
      "On (default): when a worker finds work outside its issue, Gitoodo opens a follow-up issue that links back to the original one (at most three per run, follow-ups of follow-ups at most three levels deep). It goes into the queue like any other issue. Off: workers only mention such findings in the pull request.",
    workerFollowUpsHintApproval:
      "On (default): when a worker finds work outside its issue, Gitoodo opens a follow-up issue that links back to the original one (at most three per run, follow-ups of follow-ups at most three levels deep). It waits for your approval before a worker picks it up. Off: workers only mention such findings in the pull request.",
    workerMcpServersLabel: "MCP servers for workers",
    workerMcpServersNone: "None (default)",
    workerMcpServersHint:
      "Workers start lean: without your MCP servers, plugins, skills and slash commands, but with the repository's instructions. If a worker here needs an MCP server, enter its name from your agent's configuration; separate several with commas.",
    worktreeFilesLabel: "Files for every worker",
    worktreeFilesNone: "None (default)",
    worktreeFilesHint:
      "Local files and folders that are not in git (such as .env or testdata/), relative to the repository, one per line. They go into every new worktree, at most 1 GiB to other machines. Credentials such as .env only by their exact path.",
    worktreeFilesSpace:
      "“{path}” contains a space. Paths with spaces do not work here; put each entry on its own line.",
    worktreeFilesOutside:
      "“{path}” is not inside the repository. Enter paths relative to the repository, such as .env or testdata/.",
    worktreeFilesGit:
      "“{path}” is inside the .git folder, which git manages itself. Enter another file or folder.",
    worktreeFilesChar:
      "“{path}” contains “{char}”. Patterns and special characters do not work: name the file or folder itself.",
    worktreeFilesLong: "“{path}” is longer than {max} characters.",
    worktreeFilesMany:
      "{count} entries, at most {max} are allowed. Name their common folder instead.",
    worktreeFilesMissing: "Not in the working copy: {paths}. Workers only get what is there.",
    worktreeFilesSuggested:
      "Workers probably need {paths}: ignored by git, with a template in the repository. They do not get it unless you release it.",
    worktreeFilesSuggestedAdd: "Release",
    checkoutFilesLabel: "Checkout files",
    checkoutFilesHint:
      "Git-ignored files such as .env or a keystore that every worker needs. Gitoodo copies them privately into every worktree, also on worker machines, keeps them out of git and refuses commits that contain them. Only the paths are shown here, never the contents.",
    checkoutFilesNone: "None yet.",
    checkoutFilesRoot: "repository root",
    checkoutFilesTo: "to",
    checkoutFilesMissing: "Missing on this computer",
    checkoutFilesRemove: "Remove",
    checkoutFilesRemoveFor: "Remove {path}",
    checkoutFilesProposals:
      "Found in the working copy and not set up yet. Nothing is taken until you add it.",
    checkoutFilesLink: "resolves a link in the working copy",
    checkoutFilesAdd: "Add",
    checkoutFilesAddFor: "Add {path}",
    checkoutFilesAddAll: "Add all",
    checkoutFilesSource: "Source on this computer",
    checkoutFilesSourcePlaceholder: "~/path/to/.env",
    checkoutFilesTarget: "Target in the repository",
    checkoutFilesTargetPlaceholder: "Empty: repository root",
    checkoutFilesErrorSource: "“{path}” is not a full path. Start the source with / or ~/.",
    checkoutFilesErrorParent: "“{path}” contains “..”. Name the path directly.",
    checkoutFilesErrorTarget:
      "“{path}” is not inside the repository. Enter a path relative to the repository, or leave it empty for the repository root.",
    checkoutFilesErrorTwice: "“{path}” is already set up with this target.",
    checkoutFilesErrorMany:
      "At most {max} checkout files. Name a folder instead to take all its files.",
    checkoutFilesNoCopy: "No working copy on this computer, so there is nothing to suggest.",
    workerSubAgentsLabel: "Workers may use sub-agents",
    workerSubAgentsHint:
      "Off (default): each worker is a single agent session. Gitoodo switches off the sub-agents of Claude Code, Codex and Gemini CLI for the run and ends other agents a worker starts itself. On: workers may use their agent's sub-agents, which uses more of your subscription.",
    forgeLanguageDefault: "As in the settings ({language})",
    forgeLanguageHint:
      "Applies to this repository only and takes precedence over the setting under Language.",
    optionsSave: "Save rules",
    optionsSaved: "Saved",
    optionsFailed: "The rules could not be saved.",
    optionsLoading: "Loading rules …",
    scoreOwnLabel: "Own weights",
    scoreOwnHint: "Off: the global weights apply.",
    score_p0: "Priority p0",
    score_p1: "Priority p1",
    score_p2: "Priority p2",
    score_p3: "Priority p3",
    score_age_per_hour: "Per hour of age",
    score_boost: "Boost",
    score_release_bonus: "Next release bonus",
    score_release_due_days: "Bonus grows from (days before due)",
    score_release_far_percent: "Bonus when due far off (%)",
    score_boost_label: "Boost label name",
    checksLabel: "Additionally required checks",
    checksHint:
      "Check names, one per line. Empty: only the forge's required checks count. With entries Gitoodo merges itself once all are green.",
    policyFailed: "The settings could not be saved.",

    openRepo: "Open repository",
    assistantRepos: "Set up repositories",
    assistantReposHint:
      "Local copies, recommended settings and activation live in each repository's settings: the gear in the repository view header.",
  },
});
