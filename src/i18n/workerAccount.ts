import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Worker account (#764): who the orchestrator acts as per forge host. The onboarding step with the
 * recommendation and the guide per forge, the settings section, the status line and the one-time
 * hint for existing installs.
 */
export const workerAccount = defineMessages({
  de: {
    stepTitle: "Worker-Konto",
    stepText:
      "Ein Worker-Konto ist ein zweites Konto nur für Gitoodo: Damit kommentiert der Orchestrator, öffnet Pull Requests und führt sie zusammen.",
    panelTitle: "Ein Konto für die Arbeit",
    panelText: "Ein eigenes Worker-Konto trennt, was die Agenten tun, von dem, was du selbst tust.",
    noHosts:
      "Verbinde zuerst ein Konto. Danach legst du hier fest, als wer der Orchestrator schreibt.",
    loading: "Konten werden geladen …",
    loadFailed: "Die Konten ließen sich nicht laden.",
    retry: "Erneut laden",
    saveFailed: "Die Auswahl ließ sich nicht speichern.",

    actingWorker: "Schreibt als Worker-Konto @{login}",
    storedGitLogin:
      "Auf diesem Rechner ist für {host} ein Git-Zugang als @{other} gespeichert. Sitzungen, die Gitoodo startet, pushen trotzdem als @{login}; dein eigenes Terminal nutzt weiter @{other}.",
    actingPersonal: "Schreibt als dein Konto @{login}",
    choiceLabel: "Konto des Orchestrators auf {host}",
    choiceBot: "Eigenes Worker-Konto (empfohlen)",
    choiceBotHint: "Ein zweites Konto nur für Gitoodo.",
    choiceOwn: "Mein eigenes Konto",
    choiceOwnHint: "Kein zweites Konto nötig.",
    reasonsTitle: "Warum ein Worker-Konto?",
    reasonHistory: "Klare Historie: Was der Orchestrator getan hat, steht unter dem Worker-Konto.",
    reasonRights: "Getrennte Rechte: Das Worker-Konto bekommt nur Schreibzugriff auf seine Repos.",
    reasonRevoke: "Widerrufbar: Worker-Konto oder sein Token sperren, ohne deins anzufassen.",
    reasonNotify:
      "Saubere Benachrichtigungen: Pull Requests und Fragen des Worker-Kontos erreichen dich wie die einer Kollegin.",
    reasonReview:
      "Branch-Schutz kann eine Freigabe durch einen Menschen verlangen, und du kannst sie geben.",
    ownNote:
      "Das funktioniert: Fragen, Antworten und Merges laufen normal, denn Gitoodo erkennt seine eigenen Kommentare an einer unsichtbaren Markierung. Rechne aber damit, dass in der Historie und an den Pull Requests dein Name steht, die Forge dich über diese Aktionen nicht benachrichtigt und ein Branch-Schutz mit Pflicht-Review deine eigenen Pull Requests aufhalten kann. Du kannst jederzeit wechseln.",

    guideTitle: "So richtest du das Worker-Konto ein",
    guideAccount:
      "Konto anlegen: Registriere ein neues Konto als Worker-Konto, etwa „gitoodo-worker“, mit einer eigenen E-Mail-Adresse.",
    guideAccessGitea:
      "Schreibzugriff geben: Füge das Worker-Konto in jedem Repo unter Einstellungen › Mitarbeiter mit Schreibrecht hinzu, oder in einer Organisation über ein Team mit Schreibrecht.",
    guideAccessGithub:
      "Schreibzugriff geben: Lade das Worker-Konto in jedem Repo unter Settings › Collaborators ein (in Organisationen über ein Team mit Write) und nimm die Einladung als Worker-Konto an.",
    guideAccessGitlab:
      "Schreibzugriff geben: Füge das Worker-Konto im Projekt oder in der Gruppe unter Verwaltung › Mitglieder als Developer hinzu, als Maintainer, wenn es in geschützte Branches zusammenführen soll.",
    guideToken:
      "Token erstellen: Melde dich im Browser als Worker-Konto an und erstelle dort ein Token mit den Rechten unten.",
    guideMergeGitea:
      "Zusammenführen erlauben: Ist der Basis-Branch geschützt, trage das Worker-Konto in der Schutzregel bei den Konten ein, die zusammenführen dürfen.",
    guideMergeGithub:
      "Zusammenführen erlauben: Ist der Basis-Branch geschützt, lass das Worker-Konto in den Regeln zusammenführen, und verlange bei Bedarf eine Freigabe durch dich.",
    guideMergeGitlab:
      "Zusammenführen erlauben: Bei geschützten Branches muss „Allowed to merge“ die Rolle des Worker-Kontos einschließen.",
    openSignUp: "Registrierung öffnen",
    openTokens: "Token-Seite öffnen",
    openFailed: "Die Seite ließ sich nicht öffnen.",
    rightsTitle: "Diese Rechte braucht das Token des Worker-Kontos:",
    connect: "Worker-Konto verbinden",
    connectAnother: "Anderes Worker-Konto verbinden",
    pickLabel: "Worker-Konto",
    botLabel: "Gitoodo-Worker ({host})",

    check: "Prüfen",
    checkLabel: "Worker-Konto auf {host} prüfen",
    checking: "Wird geprüft …",
    checkOk: "@{login} kann in allen geprüften Repos arbeiten.",
    checkNoRepos: "@{login} ist verbunden. Es gibt noch keine Repos zum Prüfen.",
    checkScopes:
      "Dem Token von @{login} fehlen Rechte: {scopes}. Erstelle ein neues Token mit den Rechten oben und verbinde es erneut.",
    checkRepos: "@{login} kann in diesen Repos noch nicht arbeiten:",
    repoHidden: "sieht das Repo nicht",
    repoMissing: "fehlt: {rights}",
    repoFix: "Zugriff geben",
    repoFixLabel: "Zugriff geben: {repo}",
    fixHint: "Gib dem Worker-Konto dort Schreibzugriff (Schritt 2) und prüfe dann erneut.",
    checkFailed: "Die Prüfung ist fehlgeschlagen. Ist das Token noch gültig?",

    sectionTitle: "Orchestrator-Konto",
    sectionHint: "Unter welchem Konto der Orchestrator in deinen Repos schreibt, je Forge.",
    change: "Ändern",
    changeLabel: "Orchestrator-Konto auf {host} ändern",
    close: "Fertig",
    personalWarn:
      "Empfohlen: ein eigenes Worker-Konto, damit Historie und Benachrichtigungen getrennt bleiben.",

    hintTitle: "Ein eigenes Konto für den Orchestrator",
    hintText:
      "Der Orchestrator schreibt bisher als du. Ein Worker-Konto hält deine Historie und Benachrichtigungen sauber und lässt sich einzeln widerrufen. Bis du wechselst, ändert sich nichts.",
    hintDismiss: "Nicht jetzt",

    createTitle: "Worker-Konto automatisch anlegen",
    createText:
      "@{admin} ist Administrator auf {host}. Gitoodo legt das Konto an, gibt ihm Schreibzugriff auf deine Repos und speichert sein Token sicher.",
    createPlanFailed: "Ob Gitoodo das Worker-Konto selbst anlegen kann, ließ sich nicht prüfen.",
    createLogin: "Name des Worker-Kontos",
    createLoginHint: "Buchstaben, Ziffern, „-“, „_“ und „.“, höchstens 39 Zeichen.",
    createLoginInvalid:
      "Dieser Name geht nicht. Nutze Buchstaben, Ziffern, „-“, „_“ oder „.“ und beginne und ende mit einem Buchstaben oder einer Ziffer.",
    createLoginTaken: "@{login} gehört schon einem anderen Konto. Wähle einen anderen Namen.",
    createEmail: "E-Mail-Adresse des Worker-Kontos",
    createEmailHint:
      "Die Forge verlangt eine eigene Adresse. Benachrichtigungen an das Worker-Konto landen dort.",
    createEmailInvalid: "Gib eine gültige E-Mail-Adresse ein.",
    createReview: "Weiter",
    createChecking: "Wird geprüft …",
    createSummaryTitle: "Das richtet Gitoodo ein, sobald du bestätigst:",
    createSumUser:
      "Das Konto @{login} mit {email}. Es sieht nur die Repos, in die es aufgenommen wird. Sein Passwort ist zufällig, wird nirgends gespeichert und niemandem gezeigt, anmelden kann sich damit also niemand.",
    createSumResume:
      "Das Konto @{login} gibt es schon: Gitoodo hat es früher angelegt und macht damit weiter.",
    createSumAccess: "Schreibzugriff auf diese Repos ({count}):",
    createSumAccessGitlab:
      "Rolle Developer in diesen Projekten ({count}), Maintainer, wo nur Maintainer in den geschützten Branch zusammenführen dürfen:",
    createSumNoRepos: "Noch keine Repos: Zugriff gibst du später unter Einstellungen › Konten.",
    createSumToken:
      "Ein Token mit den Rechten {scopes}. Es landet nur im Schlüsselbund deines Systems, und der Orchestrator arbeitet ab dann als @{login}.",
    createSumExpiry: "Das Token läuft nach einem Jahr ab; erneuere es dann in den Einstellungen.",
    createSumMerge:
      "Wo eine Schutzregel das Zusammenführen auf bestimmte Konten beschränkt, trägt Gitoodo das Worker-Konto dort ein.",
    createConfirm: "Anlegen",
    createBack: "Zurück",
    createStepUser: "Konto anlegen",
    createStepAccess: "Schreibzugriff geben",
    createStepMerge: "Zusammenführen erlauben",
    createStepToken: "Token erstellen und sicher speichern",
    stepWaiting: "wartet",
    stepRunning: "läuft …",
    stepDone: "erledigt",
    stepAttention: "erledigt, Rest von Hand",
    stepFailed: "fehlgeschlagen",
    createRetry: "Erneut versuchen",
    createDone: "Das Worker-Konto @{login} ist eingerichtet.",
    createLeftTitle: "Das bleibt für dich zu tun:",
    createContinue: "Weiter zur Prüfung",
    errForbidden: "Die Forge hat das verweigert. Hat das Token das Admin-Recht?",
    errRejected: "Die Forge hat das Token abgelehnt. Ist es noch gültig?",
    errUnreachable: "Die Forge ist nicht erreichbar.",
    errKeychain: "Das Token ließ sich nicht im Schlüsselbund speichern.",
    errForge: "Die Forge hat den Schritt abgelehnt: {message}",
    errUnknown: "Der Schritt ist fehlgeschlagen.",
    repoFailed: "{repo}: fehlgeschlagen ({reason})",
    repoAcceptInvitation:
      "{repo}: Nimm die Einladung als Worker-Konto an (sein Token kann Einladungen nicht lesen).",
    repoMergeNobody:
      "{repo}: In den geschützten Branch darf niemand zusammenführen. Lege in der Schutzregel fest, wer darf.",
    repoMergeRule: "{repo}: Erlaube dem Worker-Konto in den Branch-Regeln das Zusammenführen.",
    grantAll: "Zugriff automatisch geben",
    grantRunning: "Zugriff wird gegeben …",
    grantFailed: "Der Zugriff ließ sich nicht geben.",
    grantHint:
      "Gitoodo gibt dem Worker-Konto von deinem Konto aus Schreibzugriff; dafür brauchst du Admin-Rechte im Repo.",
    grantHintGithub:
      "Gitoodo lädt das Worker-Konto von deinem Konto aus ein und nimmt die Einladung mit seinem Token an; dafür brauchst du Admin-Rechte im Repo.",
    statusAuto: "Gitoodo legt das Worker-Konto für dich an.",
    statusGuide: "Anleitung: So legst du das Worker-Konto selbst an.",
    statusReady: "Das Worker-Konto ist eingerichtet.",
    whyGithub:
      "GitHub lässt Programme keine Konten anlegen. So richtest du das Worker-Konto selbst ein:",
    whyNotAdmin:
      "@{admin} ist kein Administrator dieser Instanz, daher legst du das Worker-Konto selbst an:",
    manualShow: "Lieber selbst anlegen",
    manualHide: "Anleitung ausblenden",
    ownTitle: "Ohne Worker-Konto weiter?",
    useOwn: "Wieder als mein Konto schreiben",
    createTextElevate:
      "@{admin} ist Administrator auf {host}. Gitoodo legt das Konto an, gibt ihm Schreibzugriff auf deine Repos und speichert sein Token sicher. Deinem Token fehlt dafür das Admin-Recht; du bestätigst es gleich einmalig.",
    createProgress: "Fortschritt der Einrichtung",
    elevateTitle: "Admin-Recht einmalig bestätigen",
    elevatePasswordText:
      "Gitoodo erstellt damit ein Admin-Token nur für diese Einrichtung und löscht es gleich danach. Das Passwort wird nicht gespeichert.",
    elevatePassword: "Passwort von @{admin} auf {host}",
    elevateOtp: "Code aus deiner Authenticator-App",
    elevateOtpHint: "Dein Konto nutzt Zwei-Faktor-Anmeldung.",
    elevateScopes: "Rechte des kurzlebigen Tokens: {scopes}",
    elevateTokenText:
      "Erstelle auf {host} ein Token mit Admin-Recht und füge es hier ein. Gitoodo nutzt es nur für diese Einrichtung und speichert es nicht; lösche es danach wieder.",
    elevateTokenTextGitlab:
      "Erstelle auf {host} als Administrator ein Token und füge es hier ein. Gitoodo nutzt es nur für diese Einrichtung und speichert es nicht; lösche es danach wieder.",
    elevateToken: "Admin-Token",
    elevateTokenScopes: "Rechte: „admin“, „repository“ und „user“, jeweils Lesen und Schreiben.",
    elevateTokenScopesGitlab: "Recht „api“, bei eingeschaltetem Admin-Modus auch „admin_mode“.",
    elevateUseToken: "Stattdessen ein Admin-Token einfügen",
    elevateUsePassword: "Stattdessen mit Passwort bestätigen",
    elevateRenew: "Token mit Admin-Recht erneuern",
    elevatePasswordMissing: "Gib dein Passwort ein.",
    elevateTokenMissing: "Füge das Admin-Token ein.",
    elevateRunning: "Admin-Recht wird bestätigt …",
    elevateTokenLeft:
      "Das kurzlebige Token „{name}“ ließ sich nicht löschen. Lösche es auf {host} unter Einstellungen › Anwendungen.",
    errOtpRequired: "Gib den Code aus deiner Authenticator-App ein.",
    errOtpInvalid: "Der Code stimmt nicht oder ist abgelaufen. Gib den aktuellen ein.",
    errWrongPassword: "Das Passwort stimmt nicht.",
    errPasswordBlocked:
      "Die Forge erlaubt hier keine Bestätigung per Passwort. Füge stattdessen ein Admin-Token ein.",
    errTokenNotAdmin: "Dieses Token hat kein Admin-Recht.",
    adminScopeOptional:
      "Optional, wenn du Administrator der Instanz bist: Mit „admin“ Lesen und Schreiben legt Gitoodo das Worker-Konto später selbst an.",
    adminScopeNeeded:
      "Wähle zusätzlich „admin“ Lesen und Schreiben, damit Gitoodo das Worker-Konto selbst anlegen kann.",
    adminScopeOptionalGitlab:
      "Optional, wenn du Administrator der Instanz bist: Mit „api“ (bei Admin-Modus auch „admin_mode“) legt Gitoodo das Worker-Konto später selbst an.",
    adminScopeNeededGitlab:
      "Wähle „api“ und bei eingeschaltetem Admin-Modus auch „admin_mode“, damit Gitoodo das Worker-Konto selbst anlegen kann.",
  },
  en: {
    stepTitle: "Worker account",
    stepText:
      "A worker account is a second account just for Gitoodo: the orchestrator comments, opens pull requests and merges them with it.",
    panelTitle: "An account for the work",
    panelText:
      "A separate worker account keeps what the agents do apart from what you do yourself.",
    noHosts: "Connect an account first. Then choose here who the orchestrator writes as.",
    loading: "Loading accounts …",
    loadFailed: "The accounts could not be loaded.",
    retry: "Load again",
    saveFailed: "The choice could not be saved.",

    actingWorker: "Writes as the worker account @{login}",
    storedGitLogin:
      "This computer has a git login for {host} stored as @{other}. Sessions Gitoodo starts push as @{login} anyway; your own terminal keeps using @{other}.",
    actingPersonal: "Writes as your account @{login}",
    choiceLabel: "Orchestrator account on {host}",
    choiceBot: "A separate worker account (recommended)",
    choiceBotHint: "A second account just for Gitoodo.",
    choiceOwn: "My own account",
    choiceOwnHint: "No second account needed.",
    reasonsTitle: "Why a worker account?",
    reasonHistory: "Clear history: what the orchestrator did shows under the worker account.",
    reasonRights: "Separate rights: the worker account gets write access to its repos only.",
    reasonRevoke: "Revocable: block the worker account or its token without touching yours.",
    reasonNotify:
      "Clean notifications: the worker account's pull requests and questions reach you like a colleague's.",
    reasonReview: "Branch protection can require a human approval, and you can give it.",
    ownNote:
      "This works: questions, answers and merges run as usual, because Gitoodo recognises its own comments by an invisible marker. Expect your name in the history and on the pull requests, no notifications from the forge about these actions, and branch protection with required reviews holding up your own pull requests. You can switch at any time.",

    guideTitle: "How to set up the worker account",
    guideAccount:
      "Create the account: register a new account to serve as the worker account, such as “gitoodo-worker”, with its own email address.",
    guideAccessGitea:
      "Give write access: add the worker account in every repo under Settings › Collaborators with write permission, or in an organisation through a team with write permission.",
    guideAccessGithub:
      "Give write access: invite the worker account in every repo under Settings › Collaborators (in organisations through a team with Write) and accept the invitation as the worker account.",
    guideAccessGitlab:
      "Give write access: add the worker account to the project or group under Manage › Members as Developer, as Maintainer if it should merge into protected branches.",
    guideToken:
      "Create the token: sign in as the worker account in your browser and create a token there with the rights below.",
    guideMergeGitea:
      "Allow merging: if the base branch is protected, add the worker account to the accounts allowed to merge in the protection rule.",
    guideMergeGithub:
      "Allow merging: if the base branch is protected, let the worker account merge in the rules, and require your approval if you want.",
    guideMergeGitlab:
      "Allow merging: on protected branches, “Allowed to merge” must include the worker account's role.",
    openSignUp: "Open sign-up",
    openTokens: "Open token page",
    openFailed: "The page could not be opened.",
    rightsTitle: "The worker account's token needs these rights:",
    connect: "Connect worker account",
    connectAnother: "Connect another worker account",
    pickLabel: "Worker account",
    botLabel: "Gitoodo worker ({host})",

    check: "Check",
    checkLabel: "Check the worker account on {host}",
    checking: "Checking …",
    checkOk: "@{login} can work in every checked repo.",
    checkNoRepos: "@{login} is connected. There are no repos to check yet.",
    checkScopes:
      "The token of @{login} lacks rights: {scopes}. Create a new token with the rights above and connect it again.",
    checkRepos: "@{login} cannot work in these repos yet:",
    repoHidden: "cannot see the repo",
    repoMissing: "missing: {rights}",
    repoFix: "Give access",
    repoFixLabel: "Give access to {repo}",
    fixHint: "Give the worker account write access there (step 2), then check again.",
    checkFailed: "The check failed. Is the token still valid?",

    sectionTitle: "Orchestrator account",
    sectionHint: "The account the orchestrator writes with in your repos, per forge.",
    change: "Change",
    changeLabel: "Change the orchestrator account on {host}",
    close: "Done",
    personalWarn:
      "Recommended: a separate worker account, so history and notifications stay apart.",

    hintTitle: "A separate account for the orchestrator",
    hintText:
      "The orchestrator writes as you so far. A worker account keeps your history and notifications clean and can be revoked on its own. Nothing changes until you switch.",
    hintDismiss: "Not now",

    createTitle: "Create the worker account automatically",
    createText:
      "@{admin} is an administrator on {host}. Gitoodo creates the account, gives it write access to your repos and stores its token securely.",
    createPlanFailed: "Gitoodo could not check whether it can create the worker account itself.",
    createLogin: "Name of the worker account",
    createLoginHint: "Letters, digits, “-”, “_” and “.”, at most 39 characters.",
    createLoginInvalid:
      "This name does not work. Use letters, digits, “-”, “_” or “.” and start and end with a letter or digit.",
    createLoginTaken: "@{login} already belongs to another account. Choose another name.",
    createEmail: "Email address of the worker account",
    createEmailHint:
      "The forge requires an address of its own. Notifications to the worker account go there.",
    createEmailInvalid: "Enter a valid email address.",
    createReview: "Next",
    createChecking: "Checking …",
    createSummaryTitle: "Gitoodo sets this up once you confirm:",
    createSumUser:
      "The account @{login} with {email}. It only sees the repos it is added to. Its password is random, stored nowhere and shown to nobody, so nobody can sign in with it.",
    createSumResume:
      "The account @{login} exists already: Gitoodo created it earlier and continues with it.",
    createSumAccess: "Write access to these repos ({count}):",
    createSumAccessGitlab:
      "Developer role in these projects ({count}), Maintainer where only maintainers may merge into the protected branch:",
    createSumNoRepos: "No repos yet: give access later under Settings › Accounts.",
    createSumToken:
      "A token with the rights {scopes}. It goes into your system's keychain only, and from then on the orchestrator works as @{login}.",
    createSumExpiry: "The token expires after a year; renew it in the settings then.",
    createSumMerge:
      "Where a protection rule limits merging to certain accounts, Gitoodo adds the worker account there.",
    createConfirm: "Create",
    createBack: "Back",
    createStepUser: "Create account",
    createStepAccess: "Give write access",
    createStepMerge: "Allow merging",
    createStepToken: "Create token and store it safely",
    stepWaiting: "waiting",
    stepRunning: "running …",
    stepDone: "done",
    stepAttention: "done, rest by hand",
    stepFailed: "failed",
    createRetry: "Try again",
    createDone: "The worker account @{login} is set up.",
    createLeftTitle: "Left for you to do:",
    createContinue: "Continue to the check",
    errForbidden: "The forge refused. Does the token have the admin right?",
    errRejected: "The forge rejected the token. Is it still valid?",
    errUnreachable: "The forge cannot be reached.",
    errKeychain: "The token could not be stored in the keychain.",
    errForge: "The forge refused the step: {message}",
    errUnknown: "The step failed.",
    repoFailed: "{repo}: failed ({reason})",
    repoAcceptInvitation:
      "{repo}: accept the invitation as the worker account (its token cannot read invitations).",
    repoMergeNobody:
      "{repo}: nobody may merge into the protected branch. Set in the protection rule who may.",
    repoMergeRule: "{repo}: allow the worker account to merge in the branch rules.",
    grantAll: "Give access automatically",
    grantRunning: "Giving access …",
    grantFailed: "Access could not be given.",
    grantHint:
      "Gitoodo gives the worker account write access from your account; this needs admin rights in the repo.",
    grantHintGithub:
      "Gitoodo invites the worker account from your account and accepts the invitation with its token; this needs admin rights in the repo.",
    statusAuto: "Gitoodo creates the worker account for you.",
    statusGuide: "Guide: set up the worker account yourself.",
    statusReady: "The worker account is set up.",
    whyGithub: "GitHub does not let apps create accounts. Set up the worker account yourself:",
    whyNotAdmin:
      "@{admin} is not an administrator of this instance, so you set up the worker account yourself:",
    manualShow: "Set it up myself instead",
    manualHide: "Hide the guide",
    ownTitle: "Continue without a worker account?",
    useOwn: "Write as my own account again",
    createTextElevate:
      "@{admin} is an administrator on {host}. Gitoodo creates the account, gives it write access to your repos and stores its token securely. Your token lacks the admin right for this; you confirm it once in a moment.",
    createProgress: "Setup progress",
    elevateTitle: "Confirm admin rights once",
    elevatePasswordText:
      "Gitoodo uses it to create an admin token for this setup only and deletes it right after. The password is not stored.",
    elevatePassword: "Password of @{admin} on {host}",
    elevateOtp: "Code from your authenticator app",
    elevateOtpHint: "Your account uses two-factor sign-in.",
    elevateScopes: "Rights of the short-lived token: {scopes}",
    elevateTokenText:
      "Create a token with admin rights on {host} and paste it here. Gitoodo uses it for this setup only and does not store it; delete it afterwards.",
    elevateTokenTextGitlab:
      "Create a token as an administrator on {host} and paste it here. Gitoodo uses it for this setup only and does not store it; delete it afterwards.",
    elevateToken: "Admin token",
    elevateTokenScopes: "Rights: “admin”, “repository” and “user”, each read and write.",
    elevateTokenScopesGitlab: "Scope “api”, with admin mode on also “admin_mode”.",
    elevateUseToken: "Paste an admin token instead",
    elevateUsePassword: "Confirm with password instead",
    elevateRenew: "Renew token with admin rights",
    elevatePasswordMissing: "Enter your password.",
    elevateTokenMissing: "Paste the admin token.",
    elevateRunning: "Confirming admin rights …",
    elevateTokenLeft:
      "The short-lived token “{name}” could not be deleted. Delete it on {host} under Settings › Applications.",
    errOtpRequired: "Enter the code from your authenticator app.",
    errOtpInvalid: "The code is wrong or expired. Enter the current one.",
    errWrongPassword: "The password is wrong.",
    errPasswordBlocked:
      "The forge does not allow confirming by password here. Paste an admin token instead.",
    errTokenNotAdmin: "This token has no admin rights.",
    adminScopeOptional:
      "Optional, if you administer the instance: with “admin” read and write, Gitoodo can create the worker account itself later.",
    adminScopeNeeded:
      "Also choose “admin” read and write so Gitoodo can create the worker account itself.",
    adminScopeOptionalGitlab:
      "Optional, if you administer the instance: with “api” (in admin mode also “admin_mode”), Gitoodo can create the worker account itself later.",
    adminScopeNeededGitlab:
      "Choose “api”, with admin mode on also “admin_mode”, so Gitoodo can create the worker account itself.",
  },
});

type Texts = Translation["workerAccount"];

export const workerAccountEs: Texts = {
  stepTitle: "Cuenta worker",
  stepText:
    "Una cuenta worker es una segunda cuenta solo para Gitoodo: con ella el orquestador comenta, abre pull requests y los fusiona.",
  panelTitle: "Una cuenta para el trabajo",
  panelText: "Una cuenta worker propia separa lo que hacen los agentes de lo que haces tú.",
  noHosts: "Conecta primero una cuenta. Después eliges aquí como quién escribe el orquestador.",
  loading: "Cargando cuentas …",
  loadFailed: "No se pudieron cargar las cuentas.",
  retry: "Volver a cargar",
  saveFailed: "No se pudo guardar la elección.",

  actingWorker: "Escribe como la cuenta worker @{login}",
  storedGitLogin:
    "Este equipo tiene guardado un acceso de git para {host} como @{other}. Las sesiones que inicia Gitoodo hacen push igualmente como @{login}; tu propio terminal sigue usando @{other}.",
  actingPersonal: "Escribe como tu cuenta @{login}",
  choiceLabel: "Cuenta del orquestador en {host}",
  choiceBot: "Una cuenta worker propia (recomendado)",
  choiceBotHint: "Una segunda cuenta solo para Gitoodo.",
  choiceOwn: "Mi propia cuenta",
  choiceOwnHint: "No hace falta una segunda cuenta.",
  reasonsTitle: "¿Por qué una cuenta worker?",
  reasonHistory: "Historial claro: lo que hizo el orquestador aparece bajo la cuenta worker.",
  reasonRights: "Permisos separados: la cuenta worker solo recibe escritura en sus repositorios.",
  reasonRevoke: "Revocable: bloquea la cuenta worker o su token sin tocar la tuya.",
  reasonNotify:
    "Notificaciones limpias: los pull requests y preguntas de la cuenta worker te llegan como los de un colega.",
  reasonReview:
    "La protección de ramas puede exigir la aprobación de una persona, y tú puedes darla.",
  ownNote:
    "Funciona: preguntas, respuestas y fusiones siguen como siempre, porque Gitoodo reconoce sus propios comentarios por una marca invisible. Pero cuenta con que tu nombre aparezca en el historial y en los pull requests, con que la forja no te avise de estas acciones y con que una protección de ramas con revisión obligatoria detenga tus propios pull requests. Puedes cambiar en cualquier momento.",

  guideTitle: "Cómo configurar la cuenta worker",
  guideAccount:
    "Crear la cuenta: registra una cuenta nueva como cuenta worker, por ejemplo «gitoodo-worker», con su propia dirección de correo.",
  guideAccessGitea:
    "Dar acceso de escritura: añade la cuenta worker en cada repositorio en Ajustes › Colaboradores con permiso de escritura, o en una organización mediante un equipo con escritura.",
  guideAccessGithub:
    "Dar acceso de escritura: invita a la cuenta worker en cada repositorio en Settings › Collaborators (en organizaciones mediante un equipo con Write) y acepta la invitación como cuenta worker.",
  guideAccessGitlab:
    "Dar acceso de escritura: añade la cuenta worker al proyecto o grupo en Gestionar › Miembros como Developer, o como Maintainer si debe fusionar en ramas protegidas.",
  guideToken:
    "Crear el token: inicia sesión como cuenta worker en el navegador y crea allí un token con los permisos de abajo.",
  guideMergeGitea:
    "Permitir fusionar: si la rama base está protegida, añade la cuenta worker a las cuentas que pueden fusionar en la regla de protección.",
  guideMergeGithub:
    "Permitir fusionar: si la rama base está protegida, deja que la cuenta worker fusione en las reglas y exige tu aprobación si quieres.",
  guideMergeGitlab:
    "Permitir fusionar: en ramas protegidas, «Allowed to merge» debe incluir el rol de la cuenta worker.",
  openSignUp: "Abrir registro",
  openTokens: "Abrir página de tokens",
  openFailed: "No se pudo abrir la página.",
  rightsTitle: "El token de la cuenta worker necesita estos permisos:",
  connect: "Conectar cuenta worker",
  connectAnother: "Conectar otra cuenta worker",
  pickLabel: "Cuenta worker",
  botLabel: "Worker de Gitoodo ({host})",

  check: "Comprobar",
  checkLabel: "Comprobar la cuenta worker en {host}",
  checking: "Comprobando …",
  checkOk: "@{login} puede trabajar en todos los repositorios comprobados.",
  checkNoRepos: "@{login} está conectado. Aún no hay repositorios que comprobar.",
  checkScopes:
    "Al token de @{login} le faltan permisos: {scopes}. Crea un token nuevo con los permisos de arriba y vuelve a conectarlo.",
  checkRepos: "@{login} aún no puede trabajar en estos repositorios:",
  repoHidden: "no ve el repositorio",
  repoMissing: "falta: {rights}",
  repoFix: "Dar acceso",
  repoFixLabel: "Dar acceso a {repo}",
  fixHint: "Da a la cuenta worker acceso de escritura allí (paso 2) y vuelve a comprobar.",
  checkFailed: "La comprobación falló. ¿Sigue siendo válido el token?",

  sectionTitle: "Cuenta del orquestador",
  sectionHint: "La cuenta con la que el orquestador escribe en tus repositorios, por forja.",
  change: "Cambiar",
  changeLabel: "Cambiar la cuenta del orquestador en {host}",
  close: "Listo",
  personalWarn:
    "Recomendado: una cuenta worker propia, para que el historial y las notificaciones queden separados.",

  hintTitle: "Una cuenta propia para el orquestador",
  hintText:
    "Hasta ahora el orquestador escribe como tú. Una cuenta worker mantiene limpios tu historial y tus notificaciones y se puede revocar por separado. Nada cambia hasta que cambies.",
  hintDismiss: "Ahora no",

  createTitle: "Crear la cuenta worker automáticamente",
  createText:
    "@{admin} es administrador en {host}. Gitoodo crea la cuenta, le da acceso de escritura a tus repos y guarda su token de forma segura.",
  createPlanFailed: "No se pudo comprobar si Gitoodo puede crear la cuenta worker por sí mismo.",
  createLogin: "Nombre de la cuenta worker",
  createLoginHint: "Letras, dígitos, «-», «_» y «.», como máximo 39 caracteres.",
  createLoginInvalid:
    "Este nombre no sirve. Usa letras, dígitos, «-», «_» o «.» y empieza y termina con una letra o un dígito.",
  createLoginTaken: "@{login} ya pertenece a otra cuenta. Elige otro nombre.",
  createEmail: "Dirección de correo de la cuenta worker",
  createEmailHint:
    "La forja exige una dirección propia. Las notificaciones para la cuenta worker llegan allí.",
  createEmailInvalid: "Introduce una dirección de correo válida.",
  createReview: "Siguiente",
  createChecking: "Comprobando …",
  createSummaryTitle: "Gitoodo configura esto en cuanto confirmes:",
  createSumUser:
    "La cuenta @{login} con {email}. Solo ve los repositorios a los que se añada. Su contraseña es aleatoria, no se guarda en ningún sitio y no se muestra a nadie, así que nadie puede iniciar sesión con ella.",
  createSumResume: "La cuenta @{login} ya existe: Gitoodo la creó antes y continúa con ella.",
  createSumAccess: "Acceso de escritura a estos repositorios ({count}):",
  createSumAccessGitlab:
    "Rol Developer en estos proyectos ({count}), Maintainer donde solo los maintainers pueden fusionar en la rama protegida:",
  createSumNoRepos: "Aún no hay repositorios: da acceso más tarde en Ajustes › Cuentas.",
  createSumToken:
    "Un token con los permisos {scopes}. Solo se guarda en el llavero de tu sistema, y a partir de entonces el orquestador trabaja como @{login}.",
  createSumExpiry: "El token caduca al cabo de un año; renuévalo entonces en los ajustes.",
  createSumMerge:
    "Donde una regla de protección limita la fusión a ciertas cuentas, Gitoodo añade allí la cuenta worker.",
  createConfirm: "Crear",
  createBack: "Atrás",
  createStepUser: "Crear la cuenta",
  createStepAccess: "Dar acceso de escritura",
  createStepMerge: "Permitir fusionar",
  createStepToken: "Crear el token y guardarlo de forma segura",
  stepWaiting: "en espera",
  stepRunning: "en curso …",
  stepDone: "hecho",
  stepAttention: "hecho, el resto a mano",
  stepFailed: "falló",
  createRetry: "Reintentar",
  createDone: "La cuenta worker @{login} está configurada.",
  createLeftTitle: "Te queda por hacer:",
  createContinue: "Continuar con la comprobación",
  errForbidden: "La forja lo denegó. ¿Tiene el token el permiso de administración?",
  errRejected: "La forja rechazó el token. ¿Sigue siendo válido?",
  errUnreachable: "No se puede acceder a la forja.",
  errKeychain: "No se pudo guardar el token en el llavero.",
  errForge: "La forja rechazó el paso: {message}",
  errUnknown: "El paso falló.",
  repoFailed: "{repo}: falló ({reason})",
  repoAcceptInvitation:
    "{repo}: acepta la invitación como cuenta worker (su token no puede leer invitaciones).",
  repoMergeNobody:
    "{repo}: nadie puede fusionar en la rama protegida. Define en la regla de protección quién puede.",
  repoMergeRule: "{repo}: permite a la cuenta worker fusionar en las reglas de la rama.",
  grantAll: "Dar acceso automáticamente",
  grantRunning: "Dando acceso …",
  grantFailed: "No se pudo dar el acceso.",
  grantHint:
    "Gitoodo da acceso de escritura a la cuenta worker desde tu cuenta; para ello necesitas permisos de administrador en el repositorio.",
  grantHintGithub:
    "Gitoodo invita a la cuenta worker desde tu cuenta y acepta la invitación con su token; para ello necesitas permisos de administrador en el repositorio.",
  statusAuto: "Gitoodo crea la cuenta worker por ti.",
  statusGuide: "Guía: crea tú la cuenta worker.",
  statusReady: "La cuenta worker está lista.",
  whyGithub: "GitHub no permite que las apps creen cuentas. Configura tú la cuenta worker:",
  whyNotAdmin: "@{admin} no es administrador de esta instancia, así que creas tú la cuenta worker:",
  manualShow: "Prefiero crearla yo",
  manualHide: "Ocultar la guía",
  ownTitle: "¿Seguir sin cuenta worker?",
  useOwn: "Volver a escribir con mi cuenta",
  createTextElevate:
    "@{admin} es administrador en {host}. Gitoodo crea la cuenta, le da acceso de escritura a tus repos y guarda su token de forma segura. A tu token le falta el permiso de administrador; lo confirmas una vez en un momento.",
  createProgress: "Progreso de la configuración",
  elevateTitle: "Confirmar el permiso de administrador una vez",
  elevatePasswordText:
    "Gitoodo crea con ella un token de administrador solo para esta configuración y lo borra justo después. La contraseña no se guarda.",
  elevatePassword: "Contraseña de @{admin} en {host}",
  elevateOtp: "Código de tu app de autenticación",
  elevateOtpHint: "Tu cuenta usa inicio de sesión en dos pasos.",
  elevateScopes: "Permisos del token de corta duración: {scopes}",
  elevateTokenText:
    "Crea en {host} un token con permiso de administrador y pégalo aquí. Gitoodo lo usa solo para esta configuración y no lo guarda; bórralo después.",
  elevateTokenTextGitlab:
    "Crea en {host} un token como administrador y pégalo aquí. Gitoodo lo usa solo para esta configuración y no lo guarda; bórralo después.",
  elevateToken: "Token de administrador",
  elevateTokenScopes: "Permisos: «admin», «repository» y «user», cada uno de lectura y escritura.",
  elevateTokenScopesGitlab:
    "Permiso «api»; con el modo de administrador activo, también «admin_mode».",
  elevateUseToken: "Pegar un token de administrador",
  elevateUsePassword: "Confirmar con contraseña",
  elevateRenew: "Renovar el token con permiso de administrador",
  elevatePasswordMissing: "Introduce tu contraseña.",
  elevateTokenMissing: "Pega el token de administrador.",
  elevateRunning: "Confirmando el permiso de administrador …",
  elevateTokenLeft:
    "No se pudo borrar el token de corta duración «{name}». Bórralo en {host} en Configuración › Aplicaciones.",
  errOtpRequired: "Introduce el código de tu app de autenticación.",
  errOtpInvalid: "El código no es correcto o ha caducado. Introduce el actual.",
  errWrongPassword: "La contraseña no es correcta.",
  errPasswordBlocked:
    "La forja no permite confirmar con contraseña aquí. Pega un token de administrador.",
  errTokenNotAdmin: "Este token no tiene permiso de administrador.",
  adminScopeOptional:
    "Opcional, si administras la instancia: con «admin» de lectura y escritura, Gitoodo podrá crear la cuenta worker más adelante.",
  adminScopeNeeded:
    "Elige también «admin» de lectura y escritura para que Gitoodo pueda crear la cuenta worker.",
  adminScopeOptionalGitlab:
    "Opcional, si administras la instancia: con «api» (en modo de administrador también «admin_mode»), Gitoodo podrá crear la cuenta worker más adelante.",
  adminScopeNeededGitlab:
    "Elige «api» y, con el modo de administrador activo, también «admin_mode» para que Gitoodo pueda crear la cuenta worker.",
};

export const workerAccountHi: Texts = {
  stepTitle: "वर्कर खाता",
  stepText:
    "वर्कर खाता केवल Gitoodo के लिए एक दूसरा खाता है: ऑर्केस्ट्रेटर इसी से टिप्पणी करता है, पुल रिक्वेस्ट खोलता है और उन्हें मर्ज करता है।",
  panelTitle: "काम के लिए एक खाता",
  panelText: "अलग वर्कर खाता एजेंटों के काम को आपके अपने काम से अलग रखता है।",
  noHosts: "पहले एक खाता जोड़ें। फिर यहाँ चुनें कि ऑर्केस्ट्रेटर किस नाम से लिखे।",
  loading: "खाते लोड हो रहे हैं …",
  loadFailed: "खाते लोड नहीं हो सके।",
  retry: "फिर से लोड करें",
  saveFailed: "चुनाव सहेजा नहीं जा सका।",

  actingWorker: "वर्कर खाते @{login} के रूप में लिखता है",
  storedGitLogin:
    "इस कंप्यूटर पर {host} के लिए git लॉगिन @{other} के रूप में सहेजा है। Gitoodo जो सत्र शुरू करता है, वे फिर भी @{login} के रूप में push करते हैं; आपका अपना टर्मिनल @{other} का ही उपयोग करता रहता है।",
  actingPersonal: "आपके खाते @{login} के रूप में लिखता है",
  choiceLabel: "{host} पर ऑर्केस्ट्रेटर का खाता",
  choiceBot: "अलग वर्कर खाता (सुझाया गया)",
  choiceBotHint: "सिर्फ़ Gitoodo के लिए दूसरा खाता।",
  choiceOwn: "मेरा अपना खाता",
  choiceOwnHint: "दूसरे खाते की ज़रूरत नहीं।",
  reasonsTitle: "वर्कर खाता क्यों?",
  reasonHistory: "साफ़ इतिहास: ऑर्केस्ट्रेटर ने जो किया, वह वर्कर खाते के नाम दिखता है।",
  reasonRights: "अलग अधिकार: वर्कर खाते को सिर्फ़ अपने रिपो में लिखने का अधिकार मिलता है।",
  reasonRevoke: "रद्द करने योग्य: अपने खाते को छुए बिना वर्कर खाते या उसके टोकन को रोकें।",
  reasonNotify:
    "साफ़ सूचनाएँ: वर्कर खाते के pull requests और सवाल आप तक किसी सहकर्मी की तरह पहुँचते हैं।",
  reasonReview: "ब्रांच सुरक्षा किसी इंसान की मंज़ूरी माँग सकती है, और आप उसे दे सकते हैं।",
  ownNote:
    "यह काम करता है: सवाल, जवाब और merge सामान्य रूप से चलते हैं, क्योंकि Gitoodo अपनी टिप्पणियों को एक अदृश्य चिह्न से पहचानता है। लेकिन ध्यान रखें कि इतिहास और pull requests पर आपका नाम दिखेगा, फ़ोर्ज इन कार्यों की सूचना आपको नहीं देगा, और अनिवार्य समीक्षा वाली ब्रांच सुरक्षा आपके अपने pull requests रोक सकती है। आप कभी भी बदल सकते हैं।",

  guideTitle: "वर्कर खाता ऐसे सेट करें",
  guideAccount:
    "खाता बनाएँ: वर्कर खाते के रूप में एक नया खाता पंजीकृत करें, जैसे “gitoodo-worker”, अपने अलग ईमेल पते के साथ।",
  guideAccessGitea:
    "लिखने का अधिकार दें: हर रिपो में Settings › Collaborators में वर्कर खाते को लिखने के अधिकार के साथ जोड़ें, या संगठन में लिखने के अधिकार वाली टीम से।",
  guideAccessGithub:
    "लिखने का अधिकार दें: हर रिपो में Settings › Collaborators में वर्कर खाते को आमंत्रित करें (संगठनों में Write वाली टीम से) और वर्कर खाते के रूप में आमंत्रण स्वीकार करें।",
  guideAccessGitlab:
    "लिखने का अधिकार दें: प्रोजेक्ट या समूह में Manage › Members में वर्कर खाते को Developer के रूप में जोड़ें, सुरक्षित ब्रांचों में merge के लिए Maintainer के रूप में।",
  guideToken:
    "टोकन बनाएँ: ब्राउज़र में वर्कर खाते के रूप में साइन इन करें और वहाँ नीचे दिए अधिकारों वाला टोकन बनाएँ।",
  guideMergeGitea:
    "merge की अनुमति दें: अगर बेस ब्रांच सुरक्षित है, तो सुरक्षा नियम में merge कर सकने वाले खातों में वर्कर खाता जोड़ें।",
  guideMergeGithub:
    "merge की अनुमति दें: अगर बेस ब्रांच सुरक्षित है, तो नियमों में वर्कर खाते को merge करने दें, और चाहें तो अपनी मंज़ूरी अनिवार्य करें।",
  guideMergeGitlab:
    "merge की अनुमति दें: सुरक्षित ब्रांचों पर “Allowed to merge” में वर्कर खाते की भूमिका होनी चाहिए।",
  openSignUp: "पंजीकरण खोलें",
  openTokens: "टोकन पेज खोलें",
  openFailed: "पेज खोला नहीं जा सका।",
  rightsTitle: "वर्कर खाते के टोकन को ये अधिकार चाहिए:",
  connect: "वर्कर खाता जोड़ें",
  connectAnother: "दूसरा वर्कर खाता जोड़ें",
  pickLabel: "वर्कर खाता",
  botLabel: "Gitoodo वर्कर ({host})",

  check: "जाँचें",
  checkLabel: "{host} पर वर्कर खाता जाँचें",
  checking: "जाँच हो रही है …",
  checkOk: "@{login} सभी जाँचे गए रिपो में काम कर सकता है।",
  checkNoRepos: "@{login} जुड़ा है। अभी जाँचने के लिए कोई रिपो नहीं है।",
  checkScopes:
    "@{login} के टोकन में अधिकार कम हैं: {scopes}। ऊपर दिए अधिकारों वाला नया टोकन बनाएँ और फिर से जोड़ें।",
  checkRepos: "@{login} इन रिपो में अभी काम नहीं कर सकता:",
  repoHidden: "रिपो नहीं दिखता",
  repoMissing: "कमी: {rights}",
  repoFix: "पहुँच दें",
  repoFixLabel: "{repo} की पहुँच दें",
  fixHint: "वहाँ वर्कर खाते को लिखने का अधिकार दें (चरण 2), फिर दोबारा जाँचें।",
  checkFailed: "जाँच विफल रही। क्या टोकन अभी भी मान्य है?",

  sectionTitle: "ऑर्केस्ट्रेटर खाता",
  sectionHint: "हर फ़ोर्ज पर वह खाता जिससे ऑर्केस्ट्रेटर आपके रिपो में लिखता है।",
  change: "बदलें",
  changeLabel: "{host} पर ऑर्केस्ट्रेटर खाता बदलें",
  close: "हो गया",
  personalWarn: "सुझाव: एक अलग वर्कर खाता, ताकि इतिहास और सूचनाएँ अलग रहें।",

  hintTitle: "ऑर्केस्ट्रेटर के लिए अलग खाता",
  hintText:
    "अब तक ऑर्केस्ट्रेटर आपके नाम से लिखता है। वर्कर खाता आपका इतिहास और सूचनाएँ साफ़ रखता है और अलग से रद्द किया जा सकता है। जब तक आप नहीं बदलते, कुछ नहीं बदलता।",
  hintDismiss: "अभी नहीं",

  createTitle: "वर्कर खाता अपने आप बनाएँ",
  createText:
    "@{admin} {host} पर एडमिनिस्ट्रेटर है। Gitoodo खाता बनाता है, उसे आपके रिपो में लिखने की अनुमति देता है और उसका टोकन सुरक्षित रखता है।",
  createPlanFailed: "यह जाँचा नहीं जा सका कि Gitoodo वर्कर खाता खुद बना सकता है या नहीं।",
  createLogin: "वर्कर खाते का नाम",
  createLoginHint: "अक्षर, अंक, “-”, “_” और “.”, अधिकतम 39 वर्ण।",
  createLoginInvalid:
    "यह नाम नहीं चलेगा। अक्षर, अंक, “-”, “_” या “.” इस्तेमाल करें और नाम किसी अक्षर या अंक से शुरू और खत्म करें।",
  createLoginTaken: "@{login} पहले से किसी दूसरे खाते का है। कोई दूसरा नाम चुनें।",
  createEmail: "वर्कर खाते का ईमेल पता",
  createEmailHint: "फ़ोर्ज को एक अलग पता चाहिए। वर्कर खाते की सूचनाएँ वहीं पहुँचती हैं।",
  createEmailInvalid: "मान्य ईमेल पता दर्ज करें।",
  createReview: "आगे",
  createChecking: "जाँच हो रही है …",
  createSummaryTitle: "आपकी पुष्टि होते ही Gitoodo यह सेट करेगा:",
  createSumUser:
    "खाता @{login}, {email} के साथ। यह सिर्फ़ उन्हीं रिपो को देखता है जिनमें इसे जोड़ा जाता है। इसका पासवर्ड यादृच्छिक है, कहीं सहेजा नहीं जाता और किसी को दिखाया नहीं जाता, इसलिए इससे कोई साइन इन नहीं कर सकता।",
  createSumResume:
    "खाता @{login} पहले से मौजूद है: Gitoodo ने इसे पहले बनाया था और इसी के साथ आगे बढ़ता है।",
  createSumAccess: "इन रिपो में लिखने का अधिकार ({count}):",
  createSumAccessGitlab:
    "इन प्रोजेक्ट्स में Developer भूमिका ({count}), और Maintainer वहाँ जहाँ सिर्फ़ Maintainer सुरक्षित ब्रांच में merge कर सकते हैं:",
  createSumNoRepos: "अभी कोई रिपो नहीं: पहुँच बाद में सेटिंग्स › खाते में दें।",
  createSumToken:
    "{scopes} अधिकारों वाला एक टोकन। यह सिर्फ़ आपके सिस्टम की कीचेन में रहता है, और उसके बाद ऑर्केस्ट्रेटर @{login} के रूप में काम करता है।",
  createSumExpiry: "टोकन एक साल बाद समाप्त हो जाता है; तब उसे सेटिंग्स में नया करें।",
  createSumMerge:
    "जहाँ कोई सुरक्षा नियम merge को कुछ खातों तक सीमित करता है, वहाँ Gitoodo वर्कर खाता जोड़ देता है।",
  createConfirm: "बनाएँ",
  createBack: "वापस",
  createStepUser: "खाता बनाएँ",
  createStepAccess: "लिखने का अधिकार दें",
  createStepMerge: "merge की अनुमति दें",
  createStepToken: "टोकन बनाएँ और सुरक्षित रूप से सहेजें",
  stepWaiting: "प्रतीक्षा में",
  stepRunning: "चल रहा है …",
  stepDone: "हो गया",
  stepAttention: "हो गया, बाकी हाथ से",
  stepFailed: "विफल",
  createRetry: "फिर से कोशिश करें",
  createDone: "वर्कर खाता @{login} सेट हो गया है।",
  createLeftTitle: "आपके लिए बाकी काम:",
  createContinue: "जाँच पर आगे बढ़ें",
  errForbidden: "फ़ोर्ज ने मना कर दिया। क्या टोकन में एडमिन अधिकार है?",
  errRejected: "फ़ोर्ज ने टोकन अस्वीकार कर दिया। क्या यह अभी भी मान्य है?",
  errUnreachable: "फ़ोर्ज तक पहुँचा नहीं जा सकता।",
  errKeychain: "टोकन कीचेन में सहेजा नहीं जा सका।",
  errForge: "फ़ोर्ज ने यह चरण अस्वीकार कर दिया: {message}",
  errUnknown: "यह चरण विफल रहा।",
  repoFailed: "{repo}: विफल ({reason})",
  repoAcceptInvitation:
    "{repo}: वर्कर खाते के रूप में आमंत्रण स्वीकार करें (उसका टोकन आमंत्रण नहीं पढ़ सकता)।",
  repoMergeNobody:
    "{repo}: सुरक्षित ब्रांच में कोई merge नहीं कर सकता। सुरक्षा नियम में तय करें कि कौन कर सकता है।",
  repoMergeRule: "{repo}: ब्रांच नियमों में वर्कर खाते को merge करने की अनुमति दें।",
  grantAll: "पहुँच अपने-आप दें",
  grantRunning: "पहुँच दी जा रही है …",
  grantFailed: "पहुँच नहीं दी जा सकी।",
  grantHint:
    "Gitoodo आपके खाते से वर्कर खाते को लिखने का अधिकार देता है; इसके लिए रिपो में आपके पास एडमिन अधिकार होने चाहिए।",
  grantHintGithub:
    "Gitoodo आपके खाते से वर्कर खाते को आमंत्रित करता है और उसके टोकन से आमंत्रण स्वीकार करता है; इसके लिए रिपो में आपके पास एडमिन अधिकार होने चाहिए।",
  statusAuto: "Gitoodo आपके लिए वर्कर खाता बनाता है।",
  statusGuide: "गाइड: वर्कर खाता खुद बनाएँ।",
  statusReady: "वर्कर खाता तैयार है।",
  whyGithub: "GitHub ऐप्स को खाते बनाने नहीं देता। वर्कर खाता खुद सेट करें:",
  whyNotAdmin: "@{admin} इस इंस्टेंस का एडमिनिस्ट्रेटर नहीं है, इसलिए वर्कर खाता आप खुद बनाएँ:",
  manualShow: "खुद बनाना पसंद है",
  manualHide: "गाइड छिपाएँ",
  ownTitle: "वर्कर खाते के बिना आगे बढ़ें?",
  useOwn: "फिर से अपने खाते से लिखें",
  createTextElevate:
    "@{admin} {host} पर एडमिनिस्ट्रेटर है। Gitoodo खाता बनाता है, उसे आपके रिपो में लिखने की अनुमति देता है और उसका टोकन सुरक्षित रखता है। इसके लिए आपके टोकन में एडमिन अधिकार नहीं है; आप इसे अभी एक बार पुष्टि करेंगे।",
  createProgress: "सेटअप की प्रगति",
  elevateTitle: "एडमिन अधिकार एक बार पुष्टि करें",
  elevatePasswordText:
    "Gitoodo इससे केवल इस सेटअप के लिए एक एडमिन टोकन बनाता है और तुरंत बाद उसे हटा देता है। पासवर्ड सहेजा नहीं जाता।",
  elevatePassword: "{host} पर @{admin} का पासवर्ड",
  elevateOtp: "आपके ऑथेंटिकेटर ऐप का कोड",
  elevateOtpHint: "आपका खाता दो-चरणीय साइन-इन इस्तेमाल करता है।",
  elevateScopes: "अल्पकालिक टोकन के अधिकार: {scopes}",
  elevateTokenText:
    "{host} पर एडमिन अधिकार वाला टोकन बनाएँ और यहाँ चिपकाएँ। Gitoodo इसे केवल इस सेटअप के लिए इस्तेमाल करता है और सहेजता नहीं; बाद में इसे हटा दें।",
  elevateTokenTextGitlab:
    "{host} पर एडमिनिस्ट्रेटर के रूप में टोकन बनाएँ और यहाँ चिपकाएँ। Gitoodo इसे केवल इस सेटअप के लिए इस्तेमाल करता है और सहेजता नहीं; बाद में इसे हटा दें।",
  elevateToken: "एडमिन टोकन",
  elevateTokenScopes: "अधिकार: “admin”, “repository” और “user”, हर एक पढ़ना और लिखना।",
  elevateTokenScopesGitlab: "स्कोप “api”; एडमिन मोड चालू हो तो “admin_mode” भी।",
  elevateUseToken: "इसके बजाय एडमिन टोकन चिपकाएँ",
  elevateUsePassword: "इसके बजाय पासवर्ड से पुष्टि करें",
  elevateRenew: "एडमिन अधिकार के साथ टोकन नवीनीकृत करें",
  elevatePasswordMissing: "अपना पासवर्ड दर्ज करें।",
  elevateTokenMissing: "एडमिन टोकन चिपकाएँ।",
  elevateRunning: "एडमिन अधिकार की पुष्टि हो रही है …",
  elevateTokenLeft:
    "अल्पकालिक टोकन “{name}” हटाया नहीं जा सका। इसे {host} पर Settings › Applications में हटाएँ।",
  errOtpRequired: "अपने ऑथेंटिकेटर ऐप का कोड दर्ज करें।",
  errOtpInvalid: "कोड गलत है या समाप्त हो गया है। मौजूदा कोड दर्ज करें।",
  errWrongPassword: "पासवर्ड गलत है।",
  errPasswordBlocked:
    "यह फ़ोर्ज यहाँ पासवर्ड से पुष्टि की अनुमति नहीं देता। इसके बजाय एडमिन टोकन चिपकाएँ।",
  errTokenNotAdmin: "इस टोकन में एडमिन अधिकार नहीं है।",
  adminScopeOptional:
    "वैकल्पिक, अगर आप इंस्टेंस के एडमिनिस्ट्रेटर हैं: “admin” पढ़ना और लिखना से Gitoodo बाद में वर्कर खाता खुद बना सकता है।",
  adminScopeNeeded: "“admin” पढ़ना और लिखना भी चुनें, ताकि Gitoodo वर्कर खाता खुद बना सके।",
  adminScopeOptionalGitlab:
    "वैकल्पिक, अगर आप इंस्टेंस के एडमिनिस्ट्रेटर हैं: “api” (एडमिन मोड में “admin_mode” भी) से Gitoodo बाद में वर्कर खाता खुद बना सकता है।",
  adminScopeNeededGitlab:
    "“api” चुनें और एडमिन मोड चालू हो तो “admin_mode” भी, ताकि Gitoodo वर्कर खाता खुद बना सके।",
};

export const workerAccountZhHans: Texts = {
  stepTitle: "Worker 账户",
  stepText: "工作账户是专供 Gitoodo 使用的第二个账户：编排器用它发表评论、创建并合并拉取请求。",
  panelTitle: "专用于工作的账户",
  panelText: "独立的 Worker 账户把代理的操作与你本人的操作分开。",
  noHosts: "请先连接一个账户，然后在这里选择编排器以谁的身份写入。",
  loading: "正在加载账户 …",
  loadFailed: "无法加载账户。",
  retry: "重新加载",
  saveFailed: "无法保存所选项。",

  actingWorker: "以 Worker 账户 @{login} 写入",
  storedGitLogin:
    "这台电脑为 {host} 保存了 git 登录 @{other}。Gitoodo 启动的会话仍以 @{login} 推送；你自己的终端继续使用 @{other}。",
  actingPersonal: "以你的账户 @{login} 写入",
  choiceLabel: "{host} 上的编排器账户",
  choiceBot: "独立的 Worker 账户（推荐）",
  choiceBotHint: "仅供 Gitoodo 使用的第二个账户。",
  choiceOwn: "我自己的账户",
  choiceOwnHint: "无需第二个账户。",
  reasonsTitle: "为什么使用 Worker 账户？",
  reasonHistory: "历史清晰：编排器的操作记在 Worker 账户名下。",
  reasonRights: "权限分离：Worker 账户只获得其 Repo 的写入权限。",
  reasonRevoke: "可撤销：停用 Worker 账户或其令牌，不影响你的账户。",
  reasonNotify: "通知干净：Worker 账户的拉取请求和问题像同事的一样送达你。",
  reasonReview: "分支保护可以要求人工批准，而你可以批准。",
  ownNote:
    "这样也可行：问题、回答和合并照常进行，因为 Gitoodo 通过不可见的标记识别自己的评论。但请注意：历史和拉取请求上会显示你的名字，平台不会就这些操作通知你，而要求审查的分支保护可能会卡住你自己的拉取请求。你可以随时切换。",

  guideTitle: "如何设置 Worker 账户",
  guideAccount:
    "创建账户：注册一个新账户作为 Worker 账户，例如“gitoodo-worker”，并使用单独的电子邮件地址。",
  guideAccessGitea:
    "授予写入权限：在每个 Repo 的“设置 › 协作者”中以写入权限添加 Worker 账户，或在组织中通过具有写入权限的团队添加。",
  guideAccessGithub:
    "授予写入权限：在每个 Repo 的 Settings › Collaborators 中邀请 Worker 账户（组织中通过具有 Write 的团队），并以 Worker 账户身份接受邀请。",
  guideAccessGitlab:
    "授予写入权限：在项目或群组的“管理 › 成员”中将 Worker 账户添加为 Developer；如需合并到受保护分支，则添加为 Maintainer。",
  guideToken: "创建令牌：在浏览器中以 Worker 账户身份登录，并在那里创建具有下列权限的令牌。",
  guideMergeGitea: "允许合并：如果基础分支受保护，请在保护规则中把 Worker 账户加入允许合并的账户。",
  guideMergeGithub:
    "允许合并：如果基础分支受保护，请在规则中允许 Worker 账户合并，并可按需要求你的批准。",
  guideMergeGitlab: "允许合并：在受保护分支上，“Allowed to merge”必须包含 Worker 账户的角色。",
  openSignUp: "打开注册页",
  openTokens: "打开令牌页",
  openFailed: "无法打开该页面。",
  rightsTitle: "Worker 账户的令牌需要以下权限：",
  connect: "连接 Worker 账户",
  connectAnother: "连接其他 Worker 账户",
  pickLabel: "Worker 账户",
  botLabel: "Gitoodo Worker（{host}）",

  check: "检查",
  checkLabel: "检查 {host} 上的 Worker 账户",
  checking: "正在检查 …",
  checkOk: "@{login} 可以在所有已检查的 Repo 中工作。",
  checkNoRepos: "@{login} 已连接。目前还没有可检查的 Repo。",
  checkScopes: "@{login} 的令牌缺少权限：{scopes}。请用上面的权限创建新令牌并重新连接。",
  checkRepos: "@{login} 目前还无法在这些 Repo 中工作：",
  repoHidden: "看不到该 Repo",
  repoMissing: "缺少：{rights}",
  repoFix: "授予访问权限",
  repoFixLabel: "授予访问权限：{repo}",
  fixHint: "在那里授予 Worker 账户写入权限（第 2 步），然后重新检查。",
  checkFailed: "检查失败。令牌是否仍然有效？",

  sectionTitle: "编排器账户",
  sectionHint: "编排器在你的 Repo 中写入时使用的账户，按平台区分。",
  change: "更改",
  changeLabel: "更改 {host} 上的编排器账户",
  close: "完成",
  personalWarn: "推荐：使用单独的 Worker 账户，让历史记录和通知保持分开。",

  hintTitle: "为编排器使用独立账户",
  hintText:
    "到目前为止，编排器以你的身份写入。Worker 账户能让你的历史和通知保持干净，并可单独撤销。在你切换之前，一切保持不变。",
  hintDismiss: "暂不",

  createTitle: "自动创建工作账户",
  createText:
    "@{admin} 是 {host} 的管理员。Gitoodo 会创建账户，授予它对你的 Repo 的写入权限，并安全地保存它的令牌。",
  createPlanFailed: "无法检查 Gitoodo 能否自行创建 Worker 账户。",
  createLogin: "Worker 账户名称",
  createLoginHint: "字母、数字、“-”、“_”和“.”，最多 39 个字符。",
  createLoginInvalid: "此名称不可用。请使用字母、数字、“-”、“_”或“.”，并以字母或数字开头和结尾。",
  createLoginTaken: "@{login} 已属于其他账户。请选择其他名称。",
  createEmail: "Worker 账户的电子邮件地址",
  createEmailHint: "平台要求使用单独的地址。发给 Worker 账户的通知会送到那里。",
  createEmailInvalid: "请输入有效的电子邮件地址。",
  createReview: "下一步",
  createChecking: "正在检查 …",
  createSummaryTitle: "你确认后，Gitoodo 将设置以下内容：",
  createSumUser:
    "账户 @{login}，邮箱 {email}。它只能看到被加入的 Repo。其密码是随机生成的，不会保存在任何地方，也不会向任何人显示，因此没有人能用它登录。",
  createSumResume: "账户 @{login} 已存在：Gitoodo 之前创建过它，将继续使用它。",
  createSumAccess: "这些 Repo 的写入权限（{count}）：",
  createSumAccessGitlab:
    "这些项目中的 Developer 角色（{count}），在只有 Maintainer 才能合并到受保护分支的地方为 Maintainer：",
  createSumNoRepos: "还没有 Repo：之后可在“设置 → 账户”中授予访问权限。",
  createSumToken:
    "一个具有 {scopes} 权限的令牌。它只保存在你系统的钥匙串中，此后编排器以 @{login} 的身份工作。",
  createSumExpiry: "令牌在一年后过期；届时请在设置中续期。",
  createSumMerge: "如果保护规则将合并限制为特定账户，Gitoodo 会把 Worker 账户加入其中。",
  createConfirm: "创建",
  createBack: "返回",
  createStepUser: "创建账户",
  createStepAccess: "授予写入权限",
  createStepMerge: "允许合并",
  createStepToken: "创建令牌并安全保存",
  stepWaiting: "等待中",
  stepRunning: "进行中 …",
  stepDone: "已完成",
  stepAttention: "已完成，其余需手动处理",
  stepFailed: "失败",
  createRetry: "重试",
  createDone: "Worker 账户 @{login} 已设置完成。",
  createLeftTitle: "还需要你完成：",
  createContinue: "继续检查",
  errForbidden: "平台拒绝了该操作。令牌是否具有管理员权限？",
  errRejected: "平台拒绝了该令牌。它是否仍然有效？",
  errUnreachable: "无法连接到平台。",
  errKeychain: "无法将令牌保存到钥匙串中。",
  errForge: "平台拒绝了此步骤：{message}",
  errUnknown: "此步骤失败。",
  repoFailed: "{repo}：失败（{reason}）",
  repoAcceptInvitation: "{repo}：请以 Worker 账户身份接受邀请（其令牌无法读取邀请）。",
  repoMergeNobody: "{repo}：没有人可以合并到受保护分支。请在保护规则中设置谁可以合并。",
  repoMergeRule: "{repo}：请在分支规则中允许 Worker 账户合并。",
  grantAll: "自动授予访问权限",
  grantRunning: "正在授予访问权限 …",
  grantFailed: "无法授予访问权限。",
  grantHint: "Gitoodo 从你的账户为 Worker 账户授予写入权限；这需要你在该 Repo 中拥有管理员权限。",
  grantHintGithub:
    "Gitoodo 从你的账户邀请 Worker 账户，并用其令牌接受邀请；这需要你在该 Repo 中拥有管理员权限。",
  statusAuto: "Gitoodo 会为你创建工作账户。",
  statusGuide: "指南：自行创建工作账户。",
  statusReady: "工作账户已设置好。",
  whyGithub: "GitHub 不允许应用创建账户。请自行设置工作账户：",
  whyNotAdmin: "@{admin} 不是此实例的管理员，因此请自行创建工作账户：",
  manualShow: "我想自己创建",
  manualHide: "隐藏指南",
  ownTitle: "不使用工作账户继续？",
  useOwn: "改回用我的账户写入",
  createTextElevate:
    "@{admin} 是 {host} 的管理员。Gitoodo 会创建账户，授予它对你的 Repo 的写入权限，并安全地保存它的令牌。你的令牌缺少管理员权限；稍后你只需确认一次。",
  createProgress: "设置进度",
  elevateTitle: "一次性确认管理员权限",
  elevatePasswordText:
    "Gitoodo 用它创建一个仅用于本次设置的管理员令牌，并在完成后立即删除。密码不会被保存。",
  elevatePassword: "@{admin} 在 {host} 上的密码",
  elevateOtp: "身份验证器应用中的验证码",
  elevateOtpHint: "你的账户启用了两步验证。",
  elevateScopes: "短期令牌的权限：{scopes}",
  elevateTokenText:
    "在 {host} 上创建一个具有管理员权限的令牌并粘贴到这里。Gitoodo 仅在本次设置中使用它，不会保存；之后请将其删除。",
  elevateTokenTextGitlab:
    "以管理员身份在 {host} 上创建一个令牌并粘贴到这里。Gitoodo 仅在本次设置中使用它，不会保存；之后请将其删除。",
  elevateToken: "管理员令牌",
  elevateTokenScopes: "权限：“admin”、“repository”和“user”，均为读写。",
  elevateTokenScopesGitlab: "范围“api”；开启管理员模式时还需“admin_mode”。",
  elevateUseToken: "改为粘贴管理员令牌",
  elevateUsePassword: "改为用密码确认",
  elevateRenew: "以管理员权限续期令牌",
  elevatePasswordMissing: "请输入你的密码。",
  elevateTokenMissing: "请粘贴管理员令牌。",
  elevateRunning: "正在确认管理员权限 …",
  elevateTokenLeft: "无法删除短期令牌“{name}”。请在 {host} 的“设置 › 应用”中删除它。",
  errOtpRequired: "请输入身份验证器应用中的验证码。",
  errOtpInvalid: "验证码错误或已过期。请输入当前的验证码。",
  errWrongPassword: "密码不正确。",
  errPasswordBlocked: "该代码托管平台不允许在此用密码确认。请改为粘贴管理员令牌。",
  errTokenNotAdmin: "此令牌没有管理员权限。",
  adminScopeOptional:
    "可选，如果你是实例管理员：加上“admin”读写权限，Gitoodo 之后可以自行创建工作账户。",
  adminScopeNeeded: "请另外选择“admin”读写权限，以便 Gitoodo 自行创建工作账户。",
  adminScopeOptionalGitlab:
    "可选，如果你是实例管理员：有了“api”（管理员模式下还需“admin_mode”），Gitoodo 之后可以自行创建工作账户。",
  adminScopeNeededGitlab:
    "请选择“api”，开启管理员模式时还需“admin_mode”，以便 Gitoodo 自行创建工作账户。",
};

export const workerAccountAr: Texts = {
  stepTitle: "حساب العامل",
  stepText: "حساب العامل حساب ثانٍ خاص بـ Gitoodo: به يعلّق المنسّق ويفتح طلبات السحب ويدمجها.",
  panelTitle: "حساب مخصّص للعمل",
  panelText: "يفصل حساب العامل المستقل ما يفعله الوكلاء عمّا تفعله أنت بنفسك.",
  noHosts: "اربط حسابًا أولًا، ثم اختر هنا باسم من يكتب المنسّق.",
  loading: "جارٍ تحميل الحسابات …",
  loadFailed: "تعذّر تحميل الحسابات.",
  retry: "إعادة التحميل",
  saveFailed: "تعذّر حفظ الاختيار.",

  actingWorker: "يكتب بحساب العامل @{login}",
  storedGitLogin:
    "يحفظ هذا الحاسوب دخول git إلى {host} باسم @{other}. الجلسات التي يبدؤها Gitoodo تدفع مع ذلك باسم @{login}، وتبقى طرفيتك الخاصة تستخدم @{other}.",
  actingPersonal: "يكتب بحسابك @{login}",
  choiceLabel: "حساب المنسّق على {host}",
  choiceBot: "حساب العامل المستقل (موصى به)",
  choiceBotHint: "حساب ثانٍ لـ Gitoodo فقط.",
  choiceOwn: "حسابي الخاص",
  choiceOwnHint: "لا حاجة إلى حساب ثانٍ.",
  reasonsTitle: "لماذا حساب العامل؟",
  reasonHistory: "سجل واضح: ما فعله المنسّق يظهر باسم حساب العامل.",
  reasonRights: "صلاحيات منفصلة: يحصل حساب العامل على صلاحية الكتابة في مستودعاته فقط.",
  reasonRevoke: "قابل للإلغاء: أوقف حساب العامل أو رمزه دون المساس بحسابك.",
  reasonNotify: "إشعارات نظيفة: تصلك طلبات السحب والأسئلة من حساب العامل كما تصلك من زميل.",
  reasonReview: "يمكن لحماية الفروع أن تشترط موافقة إنسان، ويمكنك أنت أن تمنحها.",
  ownNote:
    "هذا يعمل: الأسئلة والأجوبة والدمج تسير كالمعتاد، لأن Gitoodo يتعرّف على تعليقاته بعلامة غير مرئية. لكن توقّع أن يظهر اسمك في السجل وعلى طلبات السحب، وألا ترسل لك المنصة إشعارات عن هذه الإجراءات، وأن توقف حماية الفروع ذات المراجعة الإلزامية طلبات السحب الخاصة بك. يمكنك التبديل في أي وقت.",

  guideTitle: "كيف تُعدّ حساب العامل",
  guideAccount:
    "أنشئ الحساب: سجّل حسابًا جديدًا ليكون حساب العامل، مثل «gitoodo-worker»، بعنوان بريد إلكتروني خاص به.",
  guideAccessGitea:
    "امنح صلاحية الكتابة: أضف حساب العامل في كل مستودع من الإعدادات › المتعاونون بصلاحية الكتابة، أو في مؤسسة عبر فريق بصلاحية الكتابة.",
  guideAccessGithub:
    "امنح صلاحية الكتابة: ادعُ حساب العامل في كل مستودع من Settings › Collaborators (في المؤسسات عبر فريق بصلاحية Write) واقبل الدعوة بحساب العامل.",
  guideAccessGitlab:
    "امنح صلاحية الكتابة: أضف حساب العامل إلى المشروع أو المجموعة من Manage › Members بدور Developer، أو Maintainer إن كان سيدمج في فروع محمية.",
  guideToken: "أنشئ الرمز: سجّل الدخول بحساب العامل في المتصفح وأنشئ هناك رمزًا بالصلاحيات أدناه.",
  guideMergeGitea:
    "اسمح بالدمج: إن كان الفرع الأساسي محميًا، أضف حساب العامل إلى الحسابات المسموح لها بالدمج في قاعدة الحماية.",
  guideMergeGithub:
    "اسمح بالدمج: إن كان الفرع الأساسي محميًا، اسمح لحساب العامل بالدمج في القواعد، واشترط موافقتك إن أردت.",
  guideMergeGitlab:
    "اسمح بالدمج: في الفروع المحمية يجب أن يشمل «Allowed to merge» دور حساب العامل.",
  openSignUp: "فتح صفحة التسجيل",
  openTokens: "فتح صفحة الرموز",
  openFailed: "تعذّر فتح الصفحة.",
  rightsTitle: "يحتاج رمز حساب العامل إلى هذه الصلاحيات:",
  connect: "ربط حساب العامل",
  connectAnother: "ربط حساب عامل آخر",
  pickLabel: "حساب العامل",
  botLabel: "عامل Gitoodo ({host})",

  check: "فحص",
  checkLabel: "فحص حساب العامل على {host}",
  checking: "جارٍ الفحص …",
  checkOk: "يستطيع @{login} العمل في كل المستودعات التي فُحصت.",
  checkNoRepos: "@{login} مرتبط. لا توجد مستودعات لفحصها بعد.",
  checkScopes:
    "ينقص رمز @{login} صلاحيات: {scopes}. أنشئ رمزًا جديدًا بالصلاحيات أعلاه واربطه من جديد.",
  checkRepos: "لا يستطيع @{login} العمل في هذه المستودعات بعد:",
  repoHidden: "لا يرى المستودع",
  repoMissing: "ينقص: {rights}",
  repoFix: "منح الوصول",
  repoFixLabel: "منح الوصول إلى {repo}",
  fixHint: "امنح حساب العامل صلاحية الكتابة هناك (الخطوة 2) ثم افحص من جديد.",
  checkFailed: "فشل الفحص. هل ما زال الرمز صالحًا؟",

  sectionTitle: "حساب المنسّق",
  sectionHint: "الحساب الذي يكتب به المنسّق في مستودعاتك، لكل منصة.",
  change: "تغيير",
  changeLabel: "تغيير حساب المنسّق على {host}",
  close: "تم",
  personalWarn: "يوصى بحساب عامل منفصل، حتى يبقى السجل والإشعارات منفصلين.",

  hintTitle: "حساب مستقل للمنسّق",
  hintText:
    "حتى الآن يكتب المنسّق باسمك. يحافظ حساب العامل على نظافة سجلك وإشعاراتك ويمكن إلغاؤه وحده. لا يتغيّر شيء حتى تقرّر التبديل.",
  hintDismiss: "ليس الآن",

  createTitle: "إنشاء حساب العامل تلقائيًا",
  createText:
    "@{admin} مسؤول على {host}. ينشئ Gitoodo الحساب ويمنحه صلاحية الكتابة في مستودعاتك ويحفظ رمزه بأمان.",
  createPlanFailed: "تعذّر التحقق مما إذا كان Gitoodo يستطيع إنشاء حساب العامل بنفسه.",
  createLogin: "اسم حساب العامل",
  createLoginHint: "حروف وأرقام و«-» و«_» و«.»، بحد أقصى 39 حرفًا.",
  createLoginInvalid:
    "هذا الاسم غير صالح. استخدم الحروف أو الأرقام أو «-» أو «_» أو «.» وابدأ واختم بحرف أو رقم.",
  createLoginTaken: "@{login} يخص حسابًا آخر بالفعل. اختر اسمًا آخر.",
  createEmail: "عنوان البريد الإلكتروني لحساب العامل",
  createEmailHint: "تشترط المنصة عنوانًا خاصًا به. تصل إليه إشعارات حساب العامل.",
  createEmailInvalid: "أدخل عنوان بريد إلكتروني صالحًا.",
  createReview: "التالي",
  createChecking: "جارٍ الفحص …",
  createSummaryTitle: "سيُعدّ Gitoodo ما يلي بمجرد أن تؤكد:",
  createSumUser:
    "الحساب @{login} بالبريد {email}. لا يرى إلا المستودعات التي يُضاف إليها. كلمة سره عشوائية، لا تُحفظ في أي مكان ولا تُعرض على أحد، لذا لا يستطيع أحد تسجيل الدخول بها.",
  createSumResume: "الحساب @{login} موجود بالفعل: أنشأه Gitoodo من قبل ويواصل العمل به.",
  createSumAccess: "صلاحية الكتابة في هذه المستودعات ({count}):",
  createSumAccessGitlab:
    "دور Developer في هذه المشاريع ({count})، وMaintainer حيث لا يُسمح بالدمج في الفرع المحمي إلا لـ Maintainer:",
  createSumNoRepos: "لا مستودعات بعد: امنح الوصول لاحقًا من الإعدادات › الحسابات.",
  createSumToken:
    "رمز بالصلاحيات {scopes}. يُحفظ في سلسلة المفاتيح في نظامك فقط، ومن حينها يعمل المنسّق باسم @{login}.",
  createSumExpiry: "تنتهي صلاحية الرمز بعد سنة؛ جدّده حينها من الإعدادات.",
  createSumMerge: "حيث تقصر قاعدة حماية الدمج على حسابات معيّنة، يضيف Gitoodo حساب العامل إليها.",
  createConfirm: "إنشاء",
  createBack: "رجوع",
  createStepUser: "إنشاء الحساب",
  createStepAccess: "منح صلاحية الكتابة",
  createStepMerge: "السماح بالدمج",
  createStepToken: "إنشاء الرمز وحفظه بأمان",
  stepWaiting: "في الانتظار",
  stepRunning: "قيد التنفيذ …",
  stepDone: "تم",
  stepAttention: "تم، والباقي يدويًا",
  stepFailed: "فشل",
  createRetry: "إعادة المحاولة",
  createDone: "تم إعداد حساب العامل @{login}.",
  createLeftTitle: "ما تبقّى عليك فعله:",
  createContinue: "المتابعة إلى الفحص",
  errForbidden: "رفضت المنصة ذلك. هل يملك الرمز صلاحية الإدارة؟",
  errRejected: "رفضت المنصة الرمز. هل ما زال صالحًا؟",
  errUnreachable: "تعذّر الوصول إلى المنصة.",
  errKeychain: "تعذّر حفظ الرمز في سلسلة المفاتيح.",
  errForge: "رفضت المنصة الخطوة: {message}",
  errUnknown: "فشلت الخطوة.",
  repoFailed: "{repo}: فشل ({reason})",
  repoAcceptInvitation: "{repo}: اقبل الدعوة بحساب العامل (لا يستطيع رمزه قراءة الدعوات).",
  repoMergeNobody:
    "{repo}: لا يُسمح لأحد بالدمج في الفرع المحمي. حدّد في قاعدة الحماية من يُسمح له.",
  repoMergeRule: "{repo}: اسمح لحساب العامل بالدمج في قواعد الفرع.",
  grantAll: "منح الوصول تلقائيًا",
  grantRunning: "جارٍ منح الوصول …",
  grantFailed: "تعذّر منح الوصول.",
  grantHint:
    "يمنح Gitoodo حساب العامل صلاحية الكتابة من حسابك؛ ويتطلب ذلك أن تملك صلاحيات المسؤول في المستودع.",
  grantHintGithub:
    "يدعو Gitoodo حساب العامل من حسابك ويقبل الدعوة برمزه؛ ويتطلب ذلك أن تملك صلاحيات المسؤول في المستودع.",
  statusAuto: "ينشئ Gitoodo حساب العامل لك.",
  statusGuide: "الدليل: أنشئ حساب العامل بنفسك.",
  statusReady: "حساب العامل جاهز.",
  whyGithub: "لا يسمح GitHub للتطبيقات بإنشاء حسابات. أعدّ حساب العامل بنفسك:",
  whyNotAdmin: "@{admin} ليس مسؤولًا عن هذا الخادم، لذا تنشئ حساب العامل بنفسك:",
  manualShow: "أفضّل إنشاءه بنفسي",
  manualHide: "إخفاء الدليل",
  ownTitle: "المتابعة دون حساب عامل؟",
  useOwn: "العودة إلى الكتابة بحسابي",
  createTextElevate:
    "@{admin} مسؤول على {host}. ينشئ Gitoodo الحساب ويمنحه صلاحية الكتابة في مستودعاتك ويحفظ رمزه بأمان. ينقص رمزك صلاحية المسؤول لذلك؛ ستؤكدها مرة واحدة بعد قليل.",
  createProgress: "تقدّم الإعداد",
  elevateTitle: "تأكيد صلاحية المسؤول مرة واحدة",
  elevatePasswordText:
    "ينشئ Gitoodo بها رمز مسؤول لهذا الإعداد فقط ويحذفه بعده مباشرة. لا تُحفظ كلمة المرور.",
  elevatePassword: "كلمة مرور @{admin} على {host}",
  elevateOtp: "الرمز من تطبيق المصادقة",
  elevateOtpHint: "يستخدم حسابك تسجيل الدخول بخطوتين.",
  elevateScopes: "صلاحيات الرمز قصير الأمد: {scopes}",
  elevateTokenText:
    "أنشئ على {host} رمزًا بصلاحية المسؤول والصقه هنا. يستخدمه Gitoodo لهذا الإعداد فقط ولا يحفظه؛ احذفه بعد ذلك.",
  elevateTokenTextGitlab:
    "أنشئ على {host} رمزًا بصفتك مسؤولًا والصقه هنا. يستخدمه Gitoodo لهذا الإعداد فقط ولا يحفظه؛ احذفه بعد ذلك.",
  elevateToken: "رمز المسؤول",
  elevateTokenScopes: "الصلاحيات: ‏«admin» و«repository» و«user»، كلٌّ منها قراءة وكتابة.",
  elevateTokenScopesGitlab: "النطاق ‏«api»، ومع تشغيل وضع المسؤول أيضًا ‏«admin_mode».",
  elevateUseToken: "لصق رمز مسؤول بدلًا من ذلك",
  elevateUsePassword: "التأكيد بكلمة المرور بدلًا من ذلك",
  elevateRenew: "تجديد الرمز بصلاحية المسؤول",
  elevatePasswordMissing: "أدخل كلمة المرور.",
  elevateTokenMissing: "الصق رمز المسؤول.",
  elevateRunning: "جارٍ تأكيد صلاحية المسؤول …",
  elevateTokenLeft:
    "تعذّر حذف الرمز قصير الأمد «{name}». احذفه على {host} من الإعدادات › التطبيقات.",
  errOtpRequired: "أدخل الرمز من تطبيق المصادقة.",
  errOtpInvalid: "الرمز غير صحيح أو منتهي الصلاحية. أدخل الرمز الحالي.",
  errWrongPassword: "كلمة المرور غير صحيحة.",
  errPasswordBlocked: "لا تسمح المنصة هنا بالتأكيد بكلمة المرور. الصق رمز مسؤول بدلًا من ذلك.",
  errTokenNotAdmin: "هذا الرمز ليس له صلاحية المسؤول.",
  adminScopeOptional:
    "اختياري إن كنت مسؤول الخادم: مع ‏«admin» قراءة وكتابة ينشئ Gitoodo حساب العامل بنفسه لاحقًا.",
  adminScopeNeeded: "اختر أيضًا ‏«admin» قراءة وكتابة ليتمكن Gitoodo من إنشاء حساب العامل بنفسه.",
  adminScopeOptionalGitlab:
    "اختياري إن كنت مسؤول الخادم: مع ‏«api» (وفي وضع المسؤول أيضًا ‏«admin_mode») ينشئ Gitoodo حساب العامل بنفسه لاحقًا.",
  adminScopeNeededGitlab:
    "اختر ‏«api»، ومع تشغيل وضع المسؤول أيضًا ‏«admin_mode»، ليتمكن Gitoodo من إنشاء حساب العامل بنفسه.",
};
