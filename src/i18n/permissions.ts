import { defineMessages } from "./define";

/** System permissions: calm hints with a way to the system settings, and the store-build folder step. */
export const permissions = defineMessages({
  de: {
    title: "Berechtigungen",
    fullDiskAccess: "Festplattenvollzugriff",
    fullDiskAccessHint:
      "Damit können Gitoodo und Gitoodo Service auf Repositorys und Arbeitskopien in geschützten Ordnern sowie auf Wechsel- und Netzlaufwerken zugreifen.",
    app: "Gitoodo-App",
    classifier: "Dienst (Klassifizierer)",
    dispatcher: "Dienst (Dispatcher)",
    accessibilityOverview: "Damit können Worker Fenster, Menüs und Tastatureingaben steuern.",
    localNetwork: "Lokales Netzwerk",
    localNetworkOverview:
      "Erlaubt Gitoodo den Zugriff auf Server im lokalen Netzwerk. Den Status siehst du in den Systemeinstellungen.",
    notifications: "Mitteilungen",
    unknown: "Unbekannt",
    unavailable: "Nicht verfügbar",
    checking: "Wird geprüft …",
    diskHintTitle: "Festplattenvollzugriff fehlt",
    diskHintText:
      "Gitoodo nutzt Ordner, die macOS schützt. Ohne Festplattenvollzugriff kann macOS nachfragen oder den Zugriff verweigern.",
    diskHintShow: "Berechtigungen ansehen",
    diskHintDismiss: "Nicht mehr fragen",
    synPermissions: "Datenschutz Sicherheit Zugriff Freigabe Benachrichtigungen",
    synFullDiskAccess: "FDA Dateizugriff Wechseldatenträger Netzlaufwerk",
    openSettings: "Systemeinstellungen öffnen",
    openFailed: "Die Systemeinstellungen ließen sich nicht öffnen.",

    notifyOffTitle: "Keine Mitteilungen zu sehen?",
    notifyOffText:
      "Gitoodo sendet Mitteilungen über das System. Sind sie dort für Gitoodo ausgeschaltet, erscheinen keine. Das lässt sich in den Systemeinstellungen ändern.",
    notifyDeniedTitle: "Mitteilungen sind ausgeschaltet",
    notifyDeniedText:
      "Gitoodo darf im System keine Mitteilungen zeigen. Du kannst sie in den Systemeinstellungen unter Mitteilungen für Gitoodo einschalten.",

    notifyUndecidedTitle: "Mitteilungen noch nicht erlaubt",
    notifyUndecidedText:
      "Gitoodo meldet sich über Systemmitteilungen, wenn etwas auf dich wartet. Bis du sie erlaubst, kommen keine. Das System fragt dann einmal nach.",
    notifyAllow: "Mitteilungen erlauben",

    autostartDenied:
      "Der Start bei der Anmeldung ist im System ausgeschaltet oder wartet auf deine Bestätigung. Du kannst ihn in den Systemeinstellungen freigeben.",

    localNetworkTitle: "Zugriff auf das lokale Netzwerk",
    localNetworkHint:
      "macOS lässt Gitoodo erst nach deiner Erlaubnis zu Servern im lokalen Netzwerk. Hast du bei der Abfrage „Nicht erlauben“ gewählt, erlaube es unter Systemeinstellungen › Datenschutz & Sicherheit › Lokales Netzwerk und prüfe dann erneut. Ist Gitoodo dort schon erlaubt, prüfe, ob der Server läuft und die Adresse stimmt.",
    localNetworkWaitTitle: "Wartet auf die macOS-Abfrage „Lokales Netzwerk“?",
    localNetworkWaitText:
      "Der Server liegt im lokalen Netzwerk. macOS fragt beim ersten Zugriff, ob Gitoodo Geräte im lokalen Netzwerk finden darf; die Abfrage kann hinter dem Gitoodo-Fenster liegen. Wähle dort „Erlauben“, dann geht die Prüfung weiter. Später änderst du es unter Systemeinstellungen › Datenschutz & Sicherheit › Lokales Netzwerk.",
    localNetworkBlocked: "Gitoodo erreicht den Server im lokalen Netzwerk nicht.",

    skillFolderTitle: "Zugriff auf den Ordner ~/.claude",
    skillFolderExplain:
      "Gitoodo darf nur Ordner öffnen, die du selbst bestätigst. Im nächsten Fenster ist der Ordner „skills“ in „.claude“ schon ausgewählt; du bestätigst nur. Gitoodo legt dort nur den Ordner gitoodo-questions an und liest sonst nichts. Das merkt sich Gitoodo, du wirst nur einmal gefragt. Für Codex wähle stattdessen ~/.agents/skills.",
    skillFolderRemoveExplain:
      "Zum Entfernen bestätigst du im nächsten Fenster den Ordner „skills“ in „.claude“. Gelöscht wird nur gitoodo-questions darin.",
    skillFolderChoose: "Ordner auswählen …",
    skillFolderPrompt: "Ordner „skills“ bestätigen",
    skillPanelMessage:
      "Bestätige den Ordner „skills“ (in „.claude“). Gitoodo legt dort nur den Ordner gitoodo-questions an.",
    skillPanelPrompt: "Bestätigen",
    skillFolderWrong:
      "Das ist nicht der richtige Ordner. Wähle „skills“ in „.claude“, „.claude“ selbst oder deinen Benutzerordner.",
    skillFolderCopy: "Terminal-Befehl kopieren",
    skillFolderCopied: "Befehl kopiert.",
    skillFolderCopyFailed: "Der Befehl ließ sich nicht kopieren.",
    skillFolderCopyHint:
      "Alternativ: Öffne die App „Terminal“, füge den Befehl mit Cmd+V ein und drücke die Eingabetaste.",
  },
  en: {
    title: "Permissions",
    fullDiskAccess: "Full Disk Access",
    fullDiskAccessHint:
      "Lets Gitoodo and Gitoodo Service reach repositories and working copies in protected folders and on removable or network drives.",
    app: "Gitoodo app",
    classifier: "Service (classifier)",
    dispatcher: "Service (dispatcher)",
    accessibilityOverview: "Lets workers operate windows, menus and keyboard controls.",
    localNetwork: "Local Network",
    localNetworkOverview:
      "Lets Gitoodo reach servers on your local network. You can check its status in System Settings.",
    notifications: "Notifications",
    unknown: "Unknown",
    unavailable: "Unavailable",
    checking: "Checking …",
    diskHintTitle: "Full Disk Access is missing",
    diskHintText:
      "Gitoodo uses folders that macOS protects. Without Full Disk Access, macOS may keep asking or refuse access.",
    diskHintShow: "View permissions",
    diskHintDismiss: "Don’t ask again",
    synPermissions: "privacy security authorization authorisation grants",
    synFullDiskAccess: "FDA file access removable drives network volumes",
    openSettings: "Open System Settings",
    openFailed: "System Settings could not be opened.",

    notifyOffTitle: "Not seeing notifications?",
    notifyOffText:
      "Gitoodo sends notifications through the system. If they are turned off there for Gitoodo, none appear. You can change this in the system settings.",
    notifyDeniedTitle: "Notifications are turned off",
    notifyDeniedText:
      "The system does not let Gitoodo show notifications. You can turn them on for Gitoodo in the system settings under Notifications.",

    notifyUndecidedTitle: "Notifications not allowed yet",
    notifyUndecidedText:
      "Gitoodo uses system notifications when something waits for you. None arrive until you allow them. The system then asks once.",
    notifyAllow: "Allow notifications",

    autostartDenied:
      "Starting at sign-in is turned off in the system or waits for your approval. You can allow it in the system settings.",

    localNetworkTitle: "Access to the local network",
    localNetworkHint:
      "macOS lets Gitoodo reach servers on your local network only after you allow it. If you chose “Don’t Allow” in the prompt, allow it in System Settings › Privacy & Security › Local Network and check again. If Gitoodo is already allowed there, check that the server is running and the address is right.",
    localNetworkWaitTitle: "Waiting for the macOS “Local Network” prompt?",
    localNetworkWaitText:
      "The server is on your local network. On the first connection, macOS asks whether Gitoodo may find devices on your local network; the prompt can sit behind the Gitoodo window. Choose “Allow” there and the check goes on. You can change it later in System Settings › Privacy & Security › Local Network.",
    localNetworkBlocked: "Gitoodo cannot reach the server on your local network.",

    skillFolderTitle: "Access to the ~/.claude folder",
    skillFolderExplain:
      "Gitoodo can only open folders you confirm yourself. In the next window the “skills” folder inside “.claude” is already selected; you only confirm. Gitoodo only creates the gitoodo-questions folder there and reads nothing else. Gitoodo remembers this, so you are asked only once. For Codex, choose ~/.agents/skills instead.",
    skillFolderRemoveExplain:
      "To remove it, confirm the “skills” folder inside “.claude” in the next window. Only gitoodo-questions inside it is deleted.",
    skillFolderChoose: "Choose folder …",
    skillFolderPrompt: "Confirm the “skills” folder",
    skillPanelMessage:
      "Confirm the “skills” folder (inside “.claude”). Gitoodo only creates the gitoodo-questions folder there.",
    skillPanelPrompt: "Confirm",
    skillFolderWrong:
      "That is not the right folder. Choose “skills” inside “.claude”, “.claude” itself or your home folder.",
    skillFolderCopy: "Copy Terminal command",
    skillFolderCopied: "Command copied.",
    skillFolderCopyFailed: "The command could not be copied.",
    skillFolderCopyHint:
      "Alternatively: open the Terminal app, paste the command with Cmd+V and press Return.",
  },
});
