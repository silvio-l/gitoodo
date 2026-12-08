import { defineMessages } from "./define";

/**
 * Texts the Rust side shows: tray menu and tooltip, system notifications, chat webhook messages.
 * The frontend resolves the language and pushes them (see `pushNativeTexts`), so tray and UI
 * always switch together. Placeholders are filled in Rust with the digits of the language.
 */
export const native = defineMessages({
  de: {
    menuOpen: "Öffnen",
    menuSync: "Jetzt abgleichen",
    menuSettings: "Einstellungen",
    menuQuit: "Beenden",
    menuAppSettings: "Einstellungen …",
    tooltipWaiting: "Gitoodo · Wartend: {total}",
    tooltipUnseen: "Gitoodo · Wartend: {total} · Neu: {unseen}",
    toastQuestion: "Neue Frage",
    toastSummary: "Neue Fragen: {questions}",
    chatRepo: "Repo",
    chatDue: "Frist",
    chatOpen: "Öffnen",
    chatMore: "Weitere wartende Fragen: {count}",
    chatTestTitle: "Gitoodo-Testnachricht",
    chatDigest: "Heute wartende Fragen: {count}",
    chatForwarded: "Frage weitergeleitet: {title}",
    reminderTitle: "Frage bald fällig",
    menuBarFile: "Ablage",
    menuBarEdit: "Bearbeiten",
    menuBarView: "Darstellung",
    menuBarWindow: "Fenster",
    menuBarAbout: "Über {app}",
    menuBarServices: "Dienste",
    menuBarHide: "{app} ausblenden",
    menuBarHideOthers: "Andere ausblenden",
    menuBarQuit: "{app} beenden",
    menuBarUndo: "Widerrufen",
    menuBarRedo: "Wiederholen",
    menuBarCut: "Ausschneiden",
    menuBarCopy: "Kopieren",
    menuBarPaste: "Einsetzen",
    menuBarSelectAll: "Alles auswählen",
    menuBarFullscreen: "Vollbildmodus",
    menuBarMinimize: "Im Dock ablegen",
    menuBarZoom: "Zoomen",
    menuBarCloseWindow: "Fenster schließen",
    controlMenuPause: "Alles anhalten",
    controlMenuResume: "Fortsetzen",
    controlTooltipPaused: "Angehalten",
    controlAlertQuestion: "Ein Worker hat eine Frage",
    controlAlertStalled: "Ein Issue braucht dich",
    controlAlertMergeFailed: "Ein Merge braucht dich",
    controlAlertHostWait: "Ein Issue wartet auf seinen Worker-Rechner",
    controlAlertWaitEscalated: "Blockiert, bis du handelst",
    controlAlertHostWaitMissing:
      "#{number} in {repo} ist für den Rechner „{host}“ markiert (Label host:{host}), den es hier nicht gibt. Unter Einstellungen → Worker- und Testrechner kannst du diesen Rechner so nennen, ihn einrichten oder das Label entfernen.",
    controlAlertHostWaitOffline:
      "#{number} in {repo} wartet auf den Worker-Rechner „{host}“, der nicht antwortet. Starte ihn oder prüfe ihn unter Einstellungen → Worker- und Testrechner.",
    controlAlertHostWaitCause:
      "#{number} in {repo} wartet auf den Worker-Rechner „{host}“. {cause} Details unter Einstellungen → Worker- und Testrechner.",
    controlAlertHostWaitDisk:
      "#{number} in {repo} wartet auf den Worker-Rechner „{host}“: Er antwortet, aber sein Speicherplatz ist fast voll. Gib dort Platz frei, dann startet das Issue.",
    controlAlertHostWaitBuild:
      "#{number} in {repo} wartet auf „{host}“: Gitoodos Build-Ausgabe hat dort ihr Budget erreicht. Das Issue startet, sobald laufende Worker ihre Build-Ausgabe aufgeräumt haben, oder du erhöhst das Budget unter Einstellungen → Speicherplatz.",
    controlAlertHostWaitTool:
      "#{number} in {repo} wartet auf einen Rechner mit dem Befehl „{host}“, den kein Rechner hat. Holt dieser Befehl nur von git ignorierte Dateien wie .env, richte sie unter Einstellungen → das Repository → Worker als Checkout-Dateien ein und entferne das Label tool:.",
    controlAlertHostWaitOs:
      "#{number} in {repo} braucht einen Worker-Rechner mit „{host}“, und hier ist keiner eingerichtet. Füge unter Einstellungen → Worker- und Testrechner einen hinzu oder entferne das Label.",
    controlAlertHostWaitAgent:
      "#{number} in {repo} wartet auf „{host}“, wo der Coding-Agent fehlt oder abgemeldet ist. Installiere ihn dort oder melde dich an.",
    controlAlertMergeAuth:
      "#{number} in {repo} ist fertig, aber Gitoodo darf es nicht mergen: Die Forge hat den Zugriff verweigert. Prüfe unter Einstellungen → Konten & Repos das Token des Kontos und sein Recht zu mergen.",
    controlAlertBlockAllowlist:
      "#{number} in {repo} wartet: Das Konto {login} darf nicht in {branch} mergen. Erlaube es unter „Fragen an mich“.",
    controlAlertBlockCheckMissing:
      "#{number} in {repo} wartet auf den Pflicht-Check {checks}, der kein Ergebnis meldet. Details unter „Fragen an mich“.",
    controlAlertBlockCheckNotRun:
      "#{number} in {repo} wartet: Der Pflicht-Check {checks} läuft auf anderen Commits, für diesen lief er nicht – auch nicht, nachdem Gitoodo ihn neu angestoßen hat. Details unter „Fragen an mich“.",
    controlAlertBlockApprovals:
      "#{number} in {repo} wartet auf Freigaben ({approvals} von {required}). Details unter „Fragen an mich“.",
    controlAlertBlockPromise:
      "#{number} in {repo} wartet: Die Zusage {checks} wurde nicht geprüft oder ihre Prüfung schlug fehl. Details unter „Fragen an mich“.",
    controlAlertBlockUnknown:
      "#{number} in {repo} ließ sich nicht mergen: Der Branch-Schutz von {branch} hat es abgelehnt. Details unter „Fragen an mich“.",
    controlAlertConfigInvalid: "Die Orchestrator-Einstellungen sind ungültig",
    controlAlertConfigInvalidBody:
      "{path} ist nicht verwendbar. Laufende Worker arbeiten mit den letzten gültigen Einstellungen weiter; neue Arbeit startet erst, wenn die Datei repariert ist.",
    controlAlertConfigInvalidAt:
      "{path} ist nicht verwendbar (Zeile {line}, Spalte {column}). Laufende Worker arbeiten mit den letzten gültigen Einstellungen weiter; neue Arbeit startet erst, wenn die Datei repariert ist.",
    controlAlertCheckoutMissing: "Checkout-Datei fehlt",
    controlAlertCheckoutMissingBody:
      "{repo}: Die Quelle der Checkout-Datei {files} fehlt auf diesem Rechner. Worker starten ohne sie; korrigiere den Pfad unter Einstellungen → das Repository → Worker → Checkout-Dateien.",
    controlAlertQuestionBody: "#{number} in {repo}: {question}",
    controlAlertQuestionWaiting: "#{number} in {repo} wartet auf deine Antwort.",
    controlAlertStalledBody:
      "#{number} in {repo}: Gitoodo kommt auch nach mehreren Versuchen nicht allein weiter. Öffne es, um zu sehen, woran es hängt, und entscheide, wie es weitergeht.",
    controlAlertItem: "#{number} in {repo}",
    controlAlertMore: "Dazu {count} weitere dieser Art.",
    controlAlertMachineAgent: "Coding-Agent auf diesem Computer nicht gefunden",
    controlAlertMachineLogin: "Der Coding-Agent ist auf diesem Computer abgemeldet",
    controlAlertMachineStart: "Worker starten auf diesem Computer nicht",
    controlAlertMachineRemote: "Worker starten auf {host} nicht",
    controlAlertMachineAgentBody:
      "Neue Worker pausieren. Installiere den Coding-Agent oder trage seinen vollen Pfad unter Einstellungen → Dispatcher → Worker-Programm ein. Gitoodo versucht es selbst erneut.",
    controlAlertMachineLoginBody:
      "Neue Worker pausieren. Melde dich auf diesem Computer beim Coding-Agent an. Gitoodo versucht es selbst erneut; die Issues bleiben in der Warteschlange.",
    controlAlertMachineStartBody:
      "Neue Worker pausieren; der Status zeigt den Grund. Gitoodo versucht es selbst erneut; die Issues bleiben in der Warteschlange.",
    controlAlertMachineRemoteBody:
      "Neue Worker auf {host} pausieren. Prüfe dort den Coding-Agent und seine Anmeldung. Gitoodo versucht es selbst erneut; die Issues bleiben in der Warteschlange.",
    controlAlertMachineCheckoutBody:
      "Auf {host} fehlt die Kopie von {repo}, und {host} konnte sie nicht anlegen. Gitoodo schickt die Kopie von diesem Rechner aus und versucht es selbst erneut; die Issues bleiben in der Warteschlange.",
    controlAlertMachineLocalGitBody:
      "Dieser Rechner erreicht die Forge mit git nicht, darum bekommt {host} keine Kopie von {repo}. Auf dem Mac: Erlaube Gitoodo unter Systemeinstellungen → Datenschutz & Sicherheit → Lokales Netzwerk, oder beende Gitoodo und öffne es neu, falls seine Dienste noch ein älteres Programm ausführen. Gitoodo versucht es selbst erneut; die Issues bleiben in der Warteschlange.",
    controlAlertMachineOutdatedBody:
      "Gitoodo konnte {host} nicht automatisch aktualisieren: {reason}. Neue Worker dort warten, laufende arbeiten weiter. „Aktualisieren“ unter Einstellungen → Worker- und Testrechner versucht es erneut.",
    controlAlertMachineNoBuildBody:
      "Für das System von {host} gibt es keinen passenden Gitoodo-Build, daher wird {host} nicht automatisch aktualisiert. Neue Worker dort warten, laufende arbeiten weiter.",
  },
  en: {
    menuOpen: "Open",
    menuSync: "Sync now",
    menuSettings: "Settings",
    menuQuit: "Quit",
    menuAppSettings: "Settings…",
    tooltipWaiting: "Gitoodo · Waiting: {total}",
    tooltipUnseen: "Gitoodo · Waiting: {total} · New: {unseen}",
    toastQuestion: "New question",
    toastSummary: "New questions: {questions}",
    chatRepo: "Repo",
    chatDue: "Due",
    chatOpen: "Open",
    chatMore: "More questions waiting: {count}",
    chatTestTitle: "Gitoodo test message",
    chatDigest: "Questions waiting today: {count}",
    chatForwarded: "Question forwarded: {title}",
    reminderTitle: "Question due soon",
    menuBarFile: "File",
    menuBarEdit: "Edit",
    menuBarView: "View",
    menuBarWindow: "Window",
    menuBarAbout: "About {app}",
    menuBarServices: "Services",
    menuBarHide: "Hide {app}",
    menuBarHideOthers: "Hide Others",
    menuBarQuit: "Quit {app}",
    menuBarUndo: "Undo",
    menuBarRedo: "Redo",
    menuBarCut: "Cut",
    menuBarCopy: "Copy",
    menuBarPaste: "Paste",
    menuBarSelectAll: "Select All",
    menuBarFullscreen: "Toggle Full Screen",
    menuBarMinimize: "Minimize",
    menuBarZoom: "Zoom",
    menuBarCloseWindow: "Close Window",
    controlMenuPause: "Stop all",
    controlMenuResume: "Resume",
    controlTooltipPaused: "Stopped",
    controlAlertQuestion: "A worker asks a question",
    controlAlertStalled: "An issue needs you",
    controlAlertMergeFailed: "A merge needs you",
    controlAlertHostWait: "An issue waits for its worker machine",
    controlAlertWaitEscalated: "Blocked until you act",
    controlAlertHostWaitMissing:
      "#{number} in {repo} is marked for the machine “{host}” (label host:{host}), which does not exist here. Under Settings → Worker and test machines, give this machine that name, set it up or remove the label.",
    controlAlertHostWaitOffline:
      "#{number} in {repo} waits for the worker machine “{host}”, which does not answer. Start it or check it under Settings → Worker and test machines.",
    controlAlertHostWaitCause:
      "#{number} in {repo} waits for the worker machine “{host}”. {cause} Details under Settings → Worker and test machines.",
    controlAlertHostWaitDisk:
      "#{number} in {repo} waits for the worker machine “{host}”: it answers, but its disk is nearly full. Free up space there and the issue starts.",
    controlAlertHostWaitBuild:
      "#{number} in {repo} waits for “{host}”: Gitoodo's build output there has reached its budget. The issue starts once running workers have cleaned up their build output, or raise the budget under Settings → Storage.",
    controlAlertHostWaitTool:
      "#{number} in {repo} waits for a machine with the command “{host}”, which no machine has. If that command only fetches git-ignored files such as .env, set them up as checkout files under Settings → the repository → Workers and remove the tool: label.",
    controlAlertHostWaitOs:
      "#{number} in {repo} needs a worker machine with “{host}”, and none is set up here. Add one under Settings → Worker and test machines or remove the label.",
    controlAlertHostWaitAgent:
      "#{number} in {repo} waits for “{host}”, where the coding agent is missing or signed out. Install it there or sign in.",
    controlAlertMergeAuth:
      "#{number} in {repo} is done, but Gitoodo may not merge it: the forge refused access. Check the account's token and its right to merge under Settings → Accounts & repositories.",
    controlAlertBlockAllowlist:
      "#{number} in {repo} waits: the account {login} may not merge into {branch}. Allow it under “Asked of me”.",
    controlAlertBlockCheckMissing:
      "#{number} in {repo} waits for the required check {checks}, which reports no result. Details under “Asked of me”.",
    controlAlertBlockCheckNotRun:
      "#{number} in {repo} waits: the required check {checks} runs on other commits but did not run for this one, even after Gitoodo started it again. Details under “Asked of me”.",
    controlAlertBlockApprovals:
      "#{number} in {repo} waits for approvals ({approvals} of {required}). Details under “Asked of me”.",
    controlAlertBlockPromise:
      "#{number} in {repo} waits: the promise {checks} was not checked or its check failed. Details under “Asked of me”.",
    controlAlertBlockUnknown:
      "#{number} in {repo} could not be merged: the branch protection of {branch} refused it. Details under “Asked of me”.",
    controlAlertConfigInvalid: "The orchestrator settings are invalid",
    controlAlertConfigInvalidBody:
      "{path} cannot be used. Running workers continue with the last valid settings; no new work starts until the file is fixed.",
    controlAlertConfigInvalidAt:
      "{path} cannot be used (line {line}, column {column}). Running workers continue with the last valid settings; no new work starts until the file is fixed.",
    controlAlertCheckoutMissing: "Checkout file missing",
    controlAlertCheckoutMissingBody:
      "{repo}: the source of the checkout file {files} is missing on this computer. Workers start without it; fix the path under Settings → the repository → Workers → Checkout files.",
    controlAlertQuestionBody: "#{number} in {repo}: {question}",
    controlAlertQuestionWaiting: "#{number} in {repo} waits for your answer.",
    controlAlertStalledBody:
      "#{number} in {repo}: Gitoodo could not finish it on its own, even after several tries. Open it to see where it is stuck and decide how to go on.",
    controlAlertItem: "#{number} in {repo}",
    controlAlertMore: "And {count} more like it.",
    controlAlertMachineAgent: "Coding agent not found on this computer",
    controlAlertMachineLogin: "The coding agent is signed out on this computer",
    controlAlertMachineStart: "Workers cannot start on this computer",
    controlAlertMachineRemote: "Workers cannot start on {host}",
    controlAlertMachineAgentBody:
      "New workers are paused. Install the coding agent or enter its full path under Settings → Dispatcher → Worker program. Gitoodo retries by itself; the issues stay in the queue.",
    controlAlertMachineLoginBody:
      "New workers are paused. Sign in to the coding agent on this computer. Gitoodo retries by itself; the issues stay in the queue.",
    controlAlertMachineStartBody:
      "New workers are paused; the status page shows the reason. Gitoodo retries by itself; the issues stay in the queue.",
    controlAlertMachineRemoteBody:
      "New workers on {host} are paused. Check the coding agent and its sign-in there. Gitoodo retries by itself; the issues stay in the queue.",
    controlAlertMachineCheckoutBody:
      "{host} has no copy of {repo} and could not create one. Gitoodo sends the copy from this computer and retries by itself; the issues stay in the queue.",
    controlAlertMachineLocalGitBody:
      "This computer cannot reach the forge with git, so {host} gets no copy of {repo}. On a Mac, allow Gitoodo in System Settings → Privacy & Security → Local Network, or quit and reopen Gitoodo if its services still run an older program. Gitoodo retries by itself; the issues stay in the queue.",
    controlAlertMachineOutdatedBody:
      "Gitoodo could not update {host} automatically: {reason}. New workers there wait; running ones go on. “Update” in Settings → Worker and test machines tries again.",
    controlAlertMachineNoBuildBody:
      "No Gitoodo build fits the system of {host}, so it is not updated automatically. New workers there wait; running ones go on.",
  },
});
