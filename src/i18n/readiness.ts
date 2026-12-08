import { defineMessages } from "./define";

/**
 * Repo readiness checklist (#380): forge settings of one repo against the recommended profile.
 * `steps*` texts are one step per line.
 */
export const readiness = defineMessages({
  de: {
    open: "Forge-Einstellungen prüfen",
    previewOpen: "Forge-Einstellungen dieses Repos prüfen",
    title: "Forge-Einstellungen von {repo}",
    intro: "Was der Dispatcher von der Forge erwartet. Gitoodo ändert nur, was du bestätigst.",
    summary: "{fits} von {judged} passen",
    loading: "Einstellungen werden gelesen …",
    failed:
      "Die Einstellungen ließen sich nicht lesen. Prüfe die Verbindung und versuche es erneut.",
    recheck: "Erneut prüfen",
    slowRead: "Die Forge antwortet gerade langsam. Du kannst warten oder abbrechen.",
    slowFix: "Die Forge antwortet gerade langsam; die Änderung läuft weiter.",
    stop: "Abbrechen",
    stopped: "Prüfung abgebrochen. Mit „Erneut prüfen“ startest du sie neu.",
    close: "Schließen",

    stateFits: "Passt",
    stateNeedsChange: "Ändern nötig",
    stateDenied: "Mit diesem Token nicht lesbar",
    stateUnsupported: "Von dieser Forge nicht unterstützt",

    itemTokenPermissions: "Token-Rechte",
    itemTargetBranch: "Ziel-Branch",
    itemMergeStyles: "Merge-Stil",
    itemDeleteBranchAfterMerge: "Branch nach dem Merge löschen",
    itemBranchProtection: "Schutz des Basis-Branches",
    itemRequiredChecks: "Pflicht-Prüfungen",
    itemLabels: "Label-Katalog",

    fitsTokenPermissions: "Das Token hat Admin-Rechte im Repo.",
    fitsTargetBranch: "Der Ziel-Branch existiert.",
    fitsMergeStyles: "Der eingestellte Merge-Stil ist erlaubt.",
    fitsDeleteBranchAfterMerge: "Branches werden nach dem Merge gelöscht.",
    fitsBranchProtection: "Der Basis-Branch hat eine Schutzregel.",
    fitsRequiredChecks: "Vor dem Merge müssen Prüfungen bestehen.",
    fitsLabels: "Alle Gitoodo-Labels sind vorhanden.",

    reasonTokenNotAdmin:
      "Das Token hat keine Admin-Rechte. Außer Labels kann Gitoodo hier nichts ändern.",
    reasonTargetBranchMissing:
      "Der Ziel-Branch „{detail}“ existiert auf dem Forge nicht. Lege ihn an oder stelle einen anderen ein.",
    reasonTargetBranchMissingUnknown:
      "Der Forge nennt keinen Standard-Branch (das Repository ist vermutlich leer). Lege einen ersten Commit an oder stelle den Ziel-Branch ein.",
    reasonMethodNotAllowed:
      "Der eingestellte Merge-Stil ist abgeschaltet. Gitoodo merged deshalb per {detail}.",
    reasonNoMethodAllowed: "Die Forge erlaubt keinen Merge-Stil, den Gitoodo nutzen kann.",
    reasonBranchNotDeleted: "Gemergte Branches bleiben stehen und sammeln sich an.",
    reasonNotProtected:
      "Der Basis-Branch hat keine Schutzregel. Force-Push und Löschen sind möglich.",
    reasonNoRequiredChecks: "Pulls lassen sich mergen, ohne dass Prüfungen bestanden sind.",
    reasonLabelsMissing: "Es fehlen: {detail}.",
    reasonLabelsMissingUnknown: "Es fehlen Labels aus dem Gitoodo-Katalog.",
    reasonDenied: "Das Token darf das nicht lesen. Die anderen Punkte gelten trotzdem.",
    reasonUnsupported: "Diese Forge meldet das nicht. Sieh bei Bedarf selbst nach.",

    stepsTokenPermissions:
      "Öffne die Token-Seite der Forge.\nErstelle ein Token mit Admin-Rechten für dieses Repo.\nFüge es unter Konten mit „Token ersetzen …“ ein.",
    stepsTargetBranch:
      "Öffne das Repository auf dem Forge.\nLege den Ziel-Branch an oder stelle in Gitoodo einen vorhandenen Branch als Ziel ein.\nPrüfe hier erneut.",
    stepsMergeStyles:
      "Öffne die Repo-Einstellungen, Bereich Pull- bzw. Merge-Requests.\nErlaube den Merge-Stil, der beim Dispatcher eingestellt ist.\nSpeichere und prüfe hier erneut.",
    stepsDeleteBranchAfterMerge:
      "Öffne die Repo-Einstellungen, Bereich Pull- bzw. Merge-Requests.\nSchalte das Löschen des Branches nach dem Merge ein.\nSpeichere und prüfe hier erneut.",
    stepsBranchProtection:
      "Öffne die Branch-Einstellungen des Repos.\nLege für den Basis-Branch eine Schutzregel an, die Force-Push und Löschen verbietet.\nSpeichere und prüfe hier erneut.",
    stepsRequiredChecks:
      "Öffne die Schutzregel des Basis-Branches.\nVerlange vor dem Merge die Status-Prüfungen deiner CI.\nSpeichere und prüfe hier erneut.",
    stepsLabels:
      "Öffne die Labels des Repos.\nLege die fehlenden Labels mit genau diesen Namen an.\nPrüfe hier erneut.",

    fixMergeStyles: "Erlaubt den eingestellten Merge-Stil. Andere Stile bleiben, wie sie sind.",
    fixDeleteBranchAfterMerge: "Schaltet das Löschen des Branches nach dem Merge ein.",
    fixBranchProtection:
      "Legt eine Schutzregel an, die Force-Push und Löschen verbietet. Eine vorhandene Regel bleibt unberührt.",
    fixLabels: "Legt die fehlenden Labels an. Vorhandene Labels bleiben unverändert.",
    fixGeneric: "Ändert diese Einstellung in der Forge.",
    setupTitle: "Die Branch-Regel von {repo} bremst den Autopiloten",
    setupHint:
      "Der Autopilot ist trotzdem an. Dieselben Punkte stehen in den Forge-Einstellungen des Repos.",
    setupClose: "Ausblenden",
    setupDone: "Erledigt. Die Regel passt jetzt.",
    itemMergeAccount: "Merge-Konten",
    itemWorkerPush: "Push-Rechte des Merge-Kontos",
    itemReportingChecks: "Pflicht-Checks melden sich",
    itemApprovals: "Freigaben",
    fitsMergeAccount: "Alle Konten, mit denen Gitoodo mergt, dürfen in den Basis-Branch mergen.",
    fitsWorkerPush: "Das Merge-Konto darf in das Repo pushen.",
    fitsReportingChecks: "Jeder Pflicht-Check meldet sich beim Pull-Request.",
    fitsApprovals: "Der Basis-Branch verlangt keine Freigaben.",
    reasonMergeAccountNotAllowed: "Diese Konten dürfen nicht in den Basis-Branch mergen: {detail}.",
    reasonCannotPush:
      "Das Merge-Konto {detail} darf nicht pushen, Arbeits-Branches kommen nicht an.",
    reasonCheckNeverReports:
      "Der Pflicht-Check {detail} meldet auf keinem der letzten Commits ein Ergebnis, daher bleibt jeder Merge hängen.",
    reasonApprovalsRequired:
      "Der Basis-Branch verlangt {detail} Freigaben. Der Autopilot mergt erst, wenn jemand freigibt.",
    stepsMergeAccount:
      "Öffne die Schutzregel des Basis-Branches.\nTrage diese Konten unter „Merge erlauben“ ein.\nSpeichere und prüfe hier erneut.",
    stepsWorkerPush:
      "Öffne die Mitarbeiter- bzw. Zugriffs-Einstellungen des Repos.\nGib dem Merge-Konto Schreibrechte.\nSpeichere und prüfe hier erneut.",
    stepsReportingChecks:
      "Öffne die Schutzregel des Basis-Branches.\nLass die Pipeline den Pflicht-Check unter genau diesem Namen melden. Gibt es die Prüfung nicht, entferne sie aus der Regel.\nSpeichere und prüfe hier erneut.",
    stepsApprovals:
      "Öffne die Schutzregel des Basis-Branches.\nSenke die Zahl der nötigen Freigaben, wenn der Autopilot ohne Freigabe mergen soll.\nSonst gib die Pull-Requests selbst frei.",
    fixMergeAccount:
      "Trägt diese Konten in der Regel des Basis-Branches unter „Merge erlauben“ ein. Sonst bleibt die Regel unverändert.",

    itemBasePush: "Direkte Pushes auf den Basis-Branch",
    itemReviewCheck: "Prüfung als Pflicht-Check",
    itemApprovalsCheck: "Freigaberegeln als Pflicht-Check",
    fitsBasePush: "Niemand pusht am Pull-Request vorbei oder per Force-Push auf den Basis-Branch.",
    fitsReviewCheck:
      "Der Basis-Branch verlangt gitoodo/review. Ungeprüftes lässt sich auch von Hand nicht mergen.",
    fitsApprovalsCheck:
      "Der Basis-Branch verlangt gitoodo/approvals. Die Freigaberegeln gelten auch beim Mergen von Hand.",
    reasonForcePushAllowed: "Force-Push auf den Basis-Branch dürfen: {detail}.",
    reasonForcePushAllowedAll: "Jeder mit Schreibrechten darf auf den Basis-Branch force-pushen.",
    reasonDirectPushAllowed:
      "Direkt auf den Basis-Branch pushen dürfen: {detail}. Diese Commits umgehen Prüfung und Freigaben.",
    reasonDirectPushAllowedAll:
      "Jeder mit Schreibrechten darf direkt auf den Basis-Branch pushen und so Prüfung und Freigaben umgehen.",
    reasonCheckNotRequired:
      "Der Basis-Branch verlangt {detail} nicht. Gitoodo wartet selbst darauf, wer von Hand mergt, aber nicht. Der Autopilot läuft trotzdem.",
    stepsBasePush:
      "Öffne die Schutzregel des Basis-Branches.\nVerbiete Force-Push und erlaube direkte Pushes niemandem oder nur wenigen Konten; Änderungen kommen über Pull-Requests.\nSpeichere und prüfe hier erneut.",
    stepsReviewCheck:
      "Öffne die Schutzregel des Basis-Branches.\nNimm gitoodo/review unter die verlangten Status-Checks auf. Vorhandene Checks bleiben.\nSpeichere und prüfe hier erneut.",
    stepsApprovalsCheck:
      "Öffne die Schutzregel des Basis-Branches.\nNimm gitoodo/approvals unter die verlangten Status-Checks auf. Vorhandene Checks bleiben.\nSpeichere und prüfe hier erneut.",
    fixBasePush:
      "Verbietet Force-Push in der Regel des Basis-Branches. Sonst bleibt die Regel unverändert.",
    fixBasePushAll:
      "Verbietet in der Regel des Basis-Branches direkte Pushes und Force-Push. Merges über Pull-Requests gehen weiter, sonst bleibt die Regel unverändert.",
    fixReportingChecks:
      "Fehlt nur der Gate-Check, legt Gitoodo den Gate-Workflow auf einem Runner der Forge an. Sonst, oder wenn das nicht geht, nimmt es die Checks, die sich nie melden, aus der Regel. Danach bleibt kein Merge an ihnen hängen.",
    fixReviewCheck:
      "Nimmt gitoodo/review unter die Pflicht-Checks des Basis-Branches auf. Vorhandene Pflicht-Checks bleiben.",
    fixApprovalsCheck:
      "Nimmt gitoodo/approvals unter die Pflicht-Checks des Basis-Branches auf. Vorhandene Pflicht-Checks bleiben.",

    fix: "Ändern",
    fixTitle: "{item} in {repo} ändern?",
    fixConfirm: "Jetzt ändern",
    fixCancel: "Abbrechen",
    fixing: "Wird geändert …",
    fixFailed: "Die Änderung ist fehlgeschlagen. Die Liste zeigt den zuletzt gelesenen Stand.",
    steps: "So geht's",
    openForge: "In der Forge öffnen",
    lookForge: "In der Forge nachsehen",
    openFailed: "Die Seite ließ sich nicht öffnen.",
  },
  en: {
    open: "Check forge settings",
    previewOpen: "Check this repo's forge settings",
    title: "Forge settings of {repo}",
    intro: "What the dispatcher expects from the forge. Gitoodo changes only what you confirm.",
    summary: "{fits} of {judged} fit",
    loading: "Reading the settings …",
    failed: "The settings could not be read. Check the connection and try again.",
    recheck: "Check again",
    slowRead: "The forge is answering slowly. You can wait or stop.",
    slowFix: "The forge is answering slowly; the change keeps running.",
    stop: "Stop",
    stopped: "Check stopped. “Check again” starts it again.",
    close: "Close",

    stateFits: "Fits",
    stateNeedsChange: "Needs change",
    stateDenied: "Not readable with this token",
    stateUnsupported: "Not supported by this forge",

    itemTokenPermissions: "Token permissions",
    itemTargetBranch: "Target branch",
    itemMergeStyles: "Merge style",
    itemDeleteBranchAfterMerge: "Delete branch after merge",
    itemBranchProtection: "Base branch protection",
    itemRequiredChecks: "Required checks",
    itemLabels: "Label catalogue",

    fitsTokenPermissions: "The token has admin rights on the repo.",
    fitsTargetBranch: "The target branch exists.",
    fitsMergeStyles: "The configured merge style is allowed.",
    fitsDeleteBranchAfterMerge: "Branches are deleted after the merge.",
    fitsBranchProtection: "The base branch has a protection rule.",
    fitsRequiredChecks: "Checks must pass before a merge.",
    fitsLabels: "All Gitoodo labels exist.",

    reasonTokenNotAdmin:
      "The token has no admin rights. Apart from labels, Gitoodo cannot change anything here.",
    reasonTargetBranchMissing:
      "The target branch “{detail}” does not exist on the forge. Create it or choose another.",
    reasonTargetBranchMissingUnknown:
      "The forge names no default branch (the repository is probably empty). Make a first commit or set the target branch.",
    reasonMethodNotAllowed:
      "The configured merge style is switched off, so Gitoodo merges with {detail} instead.",
    reasonNoMethodAllowed: "The forge allows no merge style Gitoodo can use.",
    reasonBranchNotDeleted: "Merged branches stay and pile up.",
    reasonNotProtected:
      "The base branch has no protection rule. Force-push and deletion are possible.",
    reasonNoRequiredChecks: "Pulls can be merged without any checks passing.",
    reasonLabelsMissing: "Missing: {detail}.",
    reasonLabelsMissingUnknown: "Labels of the Gitoodo catalogue are missing.",
    reasonDenied: "The token may not read this. The other items still apply.",
    reasonUnsupported: "This forge does not report it. Look it up yourself if needed.",

    stepsTokenPermissions:
      "Open the forge's token page.\nCreate a token with admin rights on this repo.\nPaste it under Accounts with “Replace token …”.",
    stepsTargetBranch:
      "Open the repository on the forge.\nCreate the target branch, or choose an existing branch as the target in Gitoodo.\nCheck again here.",
    stepsMergeStyles:
      "Open the repo settings, pull or merge request section.\nAllow the merge style configured for the dispatcher.\nSave and check again here.",
    stepsDeleteBranchAfterMerge:
      "Open the repo settings, pull or merge request section.\nTurn on deleting the branch after the merge.\nSave and check again here.",
    stepsBranchProtection:
      "Open the repo's branch settings.\nAdd a protection rule for the base branch that forbids force-push and deletion.\nSave and check again here.",
    stepsRequiredChecks:
      "Open the protection rule of the base branch.\nRequire your CI's status checks before merging.\nSave and check again here.",
    stepsLabels:
      "Open the repo's labels.\nCreate the missing labels with exactly these names.\nCheck again here.",

    fixMergeStyles: "Allows the configured merge style. Other styles stay as they are.",
    fixDeleteBranchAfterMerge: "Turns on deleting the branch after the merge.",
    fixBranchProtection:
      "Adds a protection rule that forbids force-push and deletion. An existing rule stays untouched.",
    fixLabels: "Creates the missing labels. Existing labels stay unchanged.",
    fixGeneric: "Changes this setting on the forge.",
    setupTitle: "The branch rule of {repo} holds the autopilot back",
    setupHint: "The autopilot is on anyway. The same items are in the repo's forge settings.",
    setupClose: "Dismiss",
    setupDone: "Done. The rule fits now.",
    itemMergeAccount: "Merge accounts",
    itemWorkerPush: "Merge account may push",
    itemReportingChecks: "Required checks report",
    itemApprovals: "Approvals",
    fitsMergeAccount: "Every account Gitoodo merges with may merge into the base branch.",
    fitsWorkerPush: "The merge account may push to the repo.",
    fitsReportingChecks: "Every required check reports on the pull request.",
    fitsApprovals: "The base branch requires no approvals.",
    reasonMergeAccountNotAllowed: "These accounts may not merge into the base branch: {detail}.",
    reasonCannotPush: "The merge account {detail} may not push, so work branches never arrive.",
    reasonCheckNeverReports:
      "The required check {detail} reports no result on any recent commit, so every merge gets stuck.",
    reasonApprovalsRequired:
      "The base branch requires {detail} approvals. The autopilot merges only once someone approves.",
    stepsMergeAccount:
      "Open the protection rule of the base branch.\nAdd these accounts to “Allowed to merge”.\nSave and check again here.",
    stepsWorkerPush:
      "Open the repo's collaborator or access settings.\nGive the merge account write access.\nSave and check again here.",
    stepsReportingChecks:
      "Open the protection rule of the base branch.\nMake the pipeline report the required check under exactly this name. If the check does not exist, remove it from the rule.\nSave and check again here.",
    stepsApprovals:
      "Open the protection rule of the base branch.\nLower the number of required approvals if the autopilot should merge without one.\nOtherwise approve the pull requests yourself.",
    fixMergeAccount:
      "Adds these accounts to “Allowed to merge” in the base branch's rule. Nothing else in the rule changes.",

    itemBasePush: "Direct pushes to the base branch",
    itemReviewCheck: "Review as a required check",
    itemApprovalsCheck: "Approval policy as a required check",
    fitsBasePush: "Nobody pushes or force-pushes to the base branch past pull requests.",
    fitsReviewCheck:
      "The base branch requires gitoodo/review. Unreviewed work cannot be merged by hand either.",
    fitsApprovalsCheck:
      "The base branch requires gitoodo/approvals. The approval policy holds for merges by hand too.",
    reasonForcePushAllowed: "Allowed to force-push to the base branch: {detail}.",
    reasonForcePushAllowedAll: "Everyone with write access may force-push to the base branch.",
    reasonDirectPushAllowed:
      "Allowed to push to the base branch directly: {detail}. Such commits skip the review and the approvals.",
    reasonDirectPushAllowedAll:
      "Everyone with write access may push to the base branch directly and so skip the review and the approvals.",
    reasonCheckNotRequired:
      "The base branch does not require {detail}. Gitoodo waits for it itself, but a merge by hand does not. The autopilot keeps running.",
    stepsBasePush:
      "Open the protection rule of the base branch.\nForbid force-push and allow direct pushes to nobody or only a few accounts; changes arrive through pull requests.\nSave and check again here.",
    stepsReviewCheck:
      "Open the protection rule of the base branch.\nAdd gitoodo/review to the required status checks. Existing checks stay.\nSave and check again here.",
    stepsApprovalsCheck:
      "Open the protection rule of the base branch.\nAdd gitoodo/approvals to the required status checks. Existing checks stay.\nSave and check again here.",
    fixBasePush: "Forbids force-push in the base branch's rule. Nothing else in the rule changes.",
    fixBasePushAll:
      "Forbids direct pushes and force-push in the base branch's rule. Merges through pull requests go on; nothing else in the rule changes.",
    fixReportingChecks:
      "If only the gate check is missing, Gitoodo adds the gate workflow on one of the forge's runners. Otherwise, or if that is not possible, it takes the checks that never report off the rule. No merge gets stuck on them afterwards.",
    fixReviewCheck:
      "Adds gitoodo/review to the base branch's required checks. Existing required checks stay.",
    fixApprovalsCheck:
      "Adds gitoodo/approvals to the base branch's required checks. Existing required checks stay.",

    fix: "Change",
    fixTitle: "Change {item} in {repo}?",
    fixConfirm: "Change now",
    fixCancel: "Cancel",
    fixing: "Changing …",
    fixFailed: "The change failed. The list shows the state last read.",
    steps: "How to",
    openForge: "Open in the forge",
    lookForge: "Look it up in the forge",
    openFailed: "The page could not be opened.",
  },
});
