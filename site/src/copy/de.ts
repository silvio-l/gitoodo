import type { SiteCopy } from "./types";

export const de: SiteCopy = {
  meta: {
    title: "Gitoodo – KI-Coding-Agenten arbeiten deine Issues ab (Open Source)",
    description:
      "Open-Source-Orchestrator für macOS und Windows: KI-Coding-Agenten arbeiten deine Issues ab und mergen nach den Pflicht-Checks. Forgejo, Gitea, GitHub, GitLab.",
  },
  nav: {
    label: "Hauptnavigation",
    skip: "Zum Inhalt springen",
    menu: "Menü",
    how: "Ablauf",
    features: "Funktionen",
    faq: "FAQ",
    download: "Installieren",
    theme: {
      system: "System",
      light: "Hell",
      dark: "Dunkel",
      switch: "Darstellung: {current}, wechseln zu {next}",
    },
  },
  cta: {
    mac: "Für macOS herunterladen",
    windows: "Für Windows herunterladen",
    other: "Alle Downloads und Systeme",
    github: "Quellcode auf GitHub",
    note: "Kostenlos · Open Source (MIT) · macOS (Apple Silicon) und Windows 10/11",
    meta: "Version {version} · {size}",
    unsigned:
      "Der Installer ist noch nicht signiert, daher kann Windows warnen: „Weitere Informationen“ und dann „Trotzdem ausführen“ wählen.",
    windowsRemove:
      "Entfernen unter Einstellungen → Apps lässt einen eingerichteten Hintergrunddienst, Einstellungen und Tokens zurück; die Deinstallationszeile unter „Erste Schritte“ entfernt alles.",
    share: "Link an mich schicken",
    shareSubject: "Gitoodo für den Desktop",
    shareText: "Gitoodo: Coding-Agenten arbeiten deine Issues ab, bis zum Merge.",
    install: {
      title: "Oder im Terminal installieren",
      tabs: "Installationsbefehl für",
      mac: "macOS · Terminal",
      windows: "Windows · PowerShell",
      copy: "Kopieren",
      copied: "Kopiert",
      copyFailed: "Kopieren hat nicht geklappt. Markiere den Befehl und kopiere ihn selbst.",
      what: "Was macht das?",
      checks: "Prüft vor der Installation die SHA-256-Prüfsumme und die Signatur.",
      windowsUnsigned:
        "Der PowerShell-Befehl folgt, sobald der Windows-Installer signiert ist. Bis dahin stattdessen das Windows-Setup herunterladen.",
    },
  },
  hero: {
    eyebrow: "Open-Source-Orchestrator für KI-Coding-Agenten",
    headline: "Coding-Agenten arbeiten deine Issues ab, bis zum Merge.",
    sub: "Gitoodo startet deine Coding-Agenten für bereite Issues und mergt nach den Checks, die dein Repo verlangt. Du nutzt die Anmeldung, die du schon hast, und beantwortest Rückfragen als Karte in der App.",
    worksWithLabel: "Arbeitet mit",
    videoLabel:
      "Video ohne Ton: Ein Issue wird bereit, ein Agent übernimmt es, stellt eine Frage, bekommt die Antwort, und der Pull Request wird gemergt.",
    videoPlay: "Video abspielen",
    videoPause: "Video anhalten",
  },
  showcase: {
    label: "Ansichten der App",
    tabs: [
      {
        id: "orchestrate",
        tab: "Ablauf",
        alt: "",
        caption: "Vom bereiten Issue bis zum Merge, als kurzes Video ohne Ton.",
      },
      {
        id: "overview",
        tab: "Überblick",
        alt: "Der Überblick: Merges, geschlossene Issues und Antworten der Woche, die Auslastung der Worker-Plätze und die Aktivität der letzten Wochen.",
        caption:
          "Der Überblick zeigt deine Woche in Zahlen: Merges, Antworten, Auslastung und Aktivität.",
      },
      {
        id: "chat",
        tab: "Chat",
        alt: "Der Orchestrator-Chat mit einer Vorschlagskarte, die auf „Übernehmen“ wartet.",
        caption: "Der Chat schlägt Änderungen vor. Geschrieben wird erst nach „Übernehmen“.",
      },
      {
        id: "board",
        tab: "Alle Repos",
        alt: "„Alle Repos“ → Issues: offene Issues aller Repos mit Status, Abhängigkeiten und Pull Requests.",
        caption: "„Alle Repos“ liest den Stand aus deinen Issues und Labels.",
      },
      {
        id: "release",
        tab: "Releases",
        alt: "Die Release-Ansicht: je Repository das nächste Release mit Fortschritt, spätere Releases und die Issues ohne Release.",
        caption:
          "Releases sind Meilensteine deiner Forge. Der Autopilot arbeitet das nächste zuerst ab.",
      },
      {
        id: "questions",
        tab: "Fragen an mich",
        alt: "„Fragen an mich“: offene Fragen der Agenten mit Frist und Repo.",
        caption: "Jede offene Frage eines Agenten, mit Frist und Repo.",
      },
      {
        id: "steer",
        tab: "Sitzungen",
        alt: "Die Sitzungen unter „Alle Repos“: jeder laufende Agent als Kachel mit Live-Terminal, Anhalten, Neustart und Abbrechen.",
        caption:
          "Jede laufende Sitzung als Kachel: zuschauen, ins Terminal tippen, anweisen, anhalten oder neu starten.",
      },
    ],
  },
  stage: {
    label: "Ein Vorhaben auf dem Weg zum Release",
    release: "Nächstes Release",
    steps: [
      {
        title: "Vorhaben",
        text: "Du beschreibst im Chat, was entstehen soll, oder lässt dich von der KI dazu interviewen.",
      },
      {
        title: "Issues",
        text: "Daraus werden Issues mit Abhängigkeiten und Prioritäten, eingeplant ins nächste Release.",
      },
      {
        title: "Triage",
        text: "Das kleinste Modell schätzt Typ, Priorität und Größe, wo noch niemand es getan hat.",
      },
      { title: "Bereit", text: "#41 war blockiert durch #38. Nach dessen Merge ist es bereit." },
      {
        title: "Agent",
        text: "Ein Agent bearbeitet das Issue in einer eigenen Arbeitskopie (Worktree) und öffnet den Pull Request.",
      },
      { title: "Merge", text: "Gemergt im Stil deines Repos, Worktree und Branch sind weg." },
    ],
  },
  features: {
    title: "Deine Issues geben die Arbeit vor. Du entscheidest bei Rückfragen.",
    intro:
      "Gitoodo führt kein eigenes Ticket-System. Was zu tun ist, steht in deinen Issues, und dort landet auch jedes Ergebnis: als Pull Request, Kommentar oder Label.",
  },
  idea: {
    title: "Im Chat besprichst du, was entstehen soll.",
    text: "Im Chat schlägt dein gewählter Coding-Agent Issues, Labels und Kommentare als Karten vor. Erst wenn du „Übernehmen“ klickst, schreibt Gitoodo die Änderung in die Forge.",
    commands:
      "Mit `/` rufst du Befehle wie `/status` oder `/pause` auf, mit `#` Issues und Pull Requests, mit `@` Repos und Dateien. Hakt etwas, prüft `/doctor` Konten, Dienste und Agenten in einer Liste.",
    plan: "Ein größeres Vorhaben zerlegst du gemeinsam mit ihm: Jedes neue Issue schlägt er als eigene Karte vor, mit Titel, Text und Labels. Ist eine Idee noch unscharf, stellt dir das Interview beim Anlegen einer Aufgabe ein paar Runden Fragen und schreibt daraus die Beschreibung.",
    shotAlt: "Der Orchestrator-Chat mit einer Vorschlagskarte, die auf „Übernehmen“ wartet.",
  },
  forge: {
    title: "Was als Nächstes dran ist, steht schon in deinen Issues.",
    text: "Gitoodo liest Labels, Abhängigkeiten und Prioritäten und berechnet daraus, welches Issue bereit ist. Zyklen in den Abhängigkeiten meldet es. Startet Gitoodo neu, liest es den Stand wieder aus der Forge.",
    releases:
      "Planst du Releases, nimmt sich Gitoodo zuerst die Issues des nächsten Releases vor, samt ihren Abhängigkeiten. Deine Releases bleiben Meilensteine in deiner Forge. Beim Abschluss prüfst du den Plan; nach deinem OK schreibt Gitoodo die Release-Notizen, setzt das Tag und legt einen Release-Entwurf an.",
    labels:
      "Die Status-Labels `ready`, `in-progress`, `in-review`, `blocked`, `needs-human` und `stalled` pflegt es selbst. Je Repo zeigt ein Balken, wie viel vom nächsten Release erledigt ist.",
    shotAlt:
      "„Alle Repos“: offene Issues aller Repos mit Status, Abhängigkeiten und Pull Requests.",
  },
  flow: {
    title: "Für jedes bereite Issue ein Agent, bis zum Merge.",
    text: "Du greifst nur ein, wenn ein Agent fragt oder der Resolver ein festgefahrenes Issue nicht lösen kann. Scheitert ein Issue, laufen die anderen weiter.",
    steps: [
      "Ein Agent startet im eigenen Worktree. Zwei Agenten nehmen nie dasselbe Issue.",
      "Hängt ein Agent oder scheitern die Checks, startet Gitoodo ihn im selben Branch neu.",
      "Bleibt ein Issue nach den Neustarts stecken oder gibt es einen Merge-Konflikt, versucht der Resolver einmal, die Ursache zu beheben.",
      "Der Pull Request wird aktualisiert und im Stil gemergt, den dein Repo erlaubt: Squash, Merge, Rebase oder Fast-Forward.",
      "Danach räumt Gitoodo Worktree und Branch auf.",
    ],
    shotAlt: "Die Sitzungen: laufende Agenten je Issue mit Anhalten, Neustart und Terminal.",
  },
  steer: {
    text: "Du kannst jeden Worker anhalten, neu starten oder abbrechen, ein Issue vorziehen und ein Repo pausieren; ⌘⇧H hält alles an. Bei jedem Worker schaltest du dich ins laufende Terminal.",
    usage:
      "Für Claude Code, Codex und Gemini CLI mit Google-Anmeldung zeigt Gitoodo, wie viel vom Kontingent deines Abos verbraucht ist. Ab 90 % (einstellbar) startet es mit diesem Agenten keine neuen Worker. Läuft einer dieser Agenten über einen API-Key, setzt du ein Monatsbudget und siehst die geschätzten Kosten dagegen; anhalten musst du dann selbst.",
    terminal:
      "Mit ⌘⇧A öffnest du eine eigene Agenten-Sitzung in der App, in der Arbeitskopie oder in einem frischen Worktree, oder ein Terminal ohne Agent.",
  },
  questions: {
    title: "Braucht der Agent eine Entscheidung, fragt er dich.",
    text: "Rückfragen erscheinen als Karte in Gitoodo und als Kommentar am Issue. Die Empfehlung des Agenten ist vorausgewählt; du antwortest auf der Karte mit einem Klick oder direkt im Issue.",
    details:
      "Der Zähler im Tray zeigt, was auf dich wartet: Fragen, Freigaben und festgefahrene Issues. Mit „Mit KI besprechen“ entwirft Gitoodo eine Antwort, die erst nach deinem OK ans Issue geht.",
    shotAlt: "Eine Fragekarte mit zwei Optionen, die Empfehlung des Agenten ist vorausgewählt.",
  },
  more: {
    title: "Was im Alltag hilft",
    intro:
      "Repos einrichten, Fragen weitergeben, weitere Rechner mitarbeiten lassen: was sonst Handarbeit oder ein eigenes Skript wäre.",
    items: [
      {
        id: "agents",
        title: "Der Agent deiner Wahl, auch lokal",
        text: "Für Chat, Triage und Worker wählst du je einen Agenten und ein Modell. Über OpenCode und Pi laufen auch lokale Modelle, über ACP weitere Agenten.",
      },
      {
        id: "forward",
        title: "Fragen an die richtige Person",
        text: "Eine Frage gibst du an eine vertraute Person weiter, Regeln je Repo schicken sie nach Label direkt dorthin. Über Slack, Teams oder Matrix wird erwähnt, wer gefragt ist.",
        alt: "Der Dialog „Weiterleiten“ mit der Auswahl einer Person.",
      },
      {
        id: "merge",
        title: "Merge-Stil nach deiner Wahl",
        text: "Squash, Merge, Rebase oder Fast-Forward, für alle Repos oder je Repo. Gitoodo hält den Branch vor dem Merge aktuell.",
        alt: "Die Einstellung des Merge-Stils mit den vier Varianten.",
      },
      {
        id: "setup",
        title: "Startklar ohne Skript",
        text: "Das Onboarding prüft, ob dein Agent angemeldet ist, verbindet das Konto und schaltet den Orchestrator für die gewählten Repos ein. Der Einrichtungsassistent legt fehlende Labels an, zeigt fehlende Repo-Einstellungen und überträgt alte Labels erst nach einer Vorschau.",
        alt: "Der Einrichtungsassistent mit einer Checkliste für ein Repo.",
      },
      {
        id: "accounts",
        title: "Mehrere Konten, Tokens im Schlüsselbund",
        text: "Mehrere Konten je Forge, auch selbst gehostet. Der Token-Assistent nennt genau die Rechte, die der Modus braucht. Fragt das System nach einer Freigabe, zeigt Gitoodo „Zugriff erlauben“.",
        alt: "Die Kontenliste mit zwei Forges und dem Token-Assistenten.",
      },
      {
        id: "memory",
        title: "Ein Gedächtnis über alle Repos",
        text: "Was sich wiederholt, etwa wie du etwas gelöst haben willst, merkt sich Gitoodo als kurzen Eintrag und gibt es passenden Workern mit. Vorschläge der Worker gelten erst nach deinem OK.",
      },
      {
        id: "intake",
        title: "Beiträge von Fremden im Stapel",
        text: "Issues von Fremden sammelt Gitoodo zur Freigabe, je Eintrag Ja oder Nein. Issues vertrauter Autoren mit einer Beschreibung gelten direkt als bereit; ein Nein schließt das Issue.",
      },
      {
        id: "hosts",
        title: "Der zweite Rechner arbeitet mit",
        text: "Worker laufen auch per SSH auf weiteren Macs, PCs oder Linux-Rechnern. Den Host-Key prüft Gitoodo, die Forge-Tokens bleiben auf dem Hauptrechner.",
      },
      {
        id: "automations",
        title: "Arbeit, die von selbst anfängt",
        text: "Automationen starten einen Prompt nach Zeitplan oder bei einem Ereignis. Dazu kommen neun eingebaute Regeln je Repo, jede einzeln abschaltbar.",
      },
      {
        id: "reviews",
        title: "Review-Kommentare gehen an den Agenten",
        text: "Wünscht ein vertrauter Reviewer Änderungen am Pull Request, startet der Worker im selben Branch neu und geht jeden Punkt durch. Nach drei Runden fragt Gitoodo dich.",
      },
      {
        id: "phone",
        title: "Fragen vom Smartphone beantworten",
        text: "Die Gitoodo-App für iPhone und Android, einmal per QR-Code gekoppelt, zeigt „Fragen an mich“, beantwortet Karten, schaltet den Autopiloten je Repo und meldet neue Fragen. Ende-zu-Ende verschlüsselt zu deinem eigenen Rechner und ab Werk aus.",
      },
      {
        id: "halt",
        title: "Alles anhalten mit einem Griff",
        text: "⌘⇧H stoppt alle Worker, und Gitoodo schreibt nichts mehr in die Forge. Fortsetzen stellt jedes Repo wieder her, wie es war.",
      },
    ],
  },
  versus: {
    title: "Was Gitoodo dir abnimmt",
    intro:
      "Verglichen mit einem Agenten, den du selbst im Terminal startest, und mit dem Issue-Tracker allein.",
    feature: "Aufgabe",
    self: "Agent selbst starten",
    tracker: "Issue-Tracker allein",
    yes: "Ja",
    no: "Nein",
    rows: [
      {
        label: "Für jedes bereite Issue startet ein Agent",
        self: "Einzeln von Hand",
        tracker: "",
      },
      {
        label: "Das nächste Issue folgt aus Abhängigkeiten, Priorität und Release-Plan",
        self: "",
        tracker: "Du sortierst selbst",
      },
      {
        label: "Fragen des Agenten erreichen dich als Karte mit Empfehlung",
        self: "Nur im offenen Terminal",
        tracker: "Als Kommentar",
      },
      {
        label: "Eigener Worktree je Issue, danach aufgeräumt",
        self: "Von Hand",
        tracker: "",
      },
      {
        label: "Merge im Stil, den dein Repo erlaubt",
        self: "Von Hand",
        tracker: "Von Hand",
      },
      {
        label: "Gemergt erst nach Pflicht-Checks und verlangten Reviews",
        self: "Von Hand",
        tracker: "Von Hand",
      },
      {
        label: "Der Stand liegt in deinen Issues",
        self: "",
        tracker: "Ja",
      },
    ],
  },
  privacy: {
    appLink: "Datenschutz der App",
  },
  contact: {
    launcher: "Nachricht an Silvio und Maik schreiben",
    greetingTitle: "Hallo!",
    greetingText:
      "Fragen zu Gitoodo oder etwas gefunden, das nicht klappt? Schreib uns direkt hier.",
    greetingFrom: "Silvio und Maik, die Gitoodo bauen",
    greetingDismiss: "Begrüßung schließen",
    title: "Schreib uns",
    intro: "Die Nachricht geht per E-Mail an uns und wird nicht veröffentlicht.",
    close: "Schließen",
    category: "Worum geht es?",
    categories: { problem: "Problem", idea: "Idee", other: "Sonstiges" },
    message: "Nachricht",
    messageHint: "Bitte keine Tokens oder Zugangsdaten eintragen.",
    email: "E-Mail für eine Antwort (optional)",
    emailHint: "Ohne Adresse können wir dir nicht antworten.",
    privacy:
      "Gesendet werden deine Nachricht, die Kategorie, die Adresse, falls angegeben, sowie Sprache und Pfad dieser Seite.",
    privacyLink: "Datenschutz",
    send: "Senden",
    again: "Neue Nachricht",
    noScript: "Ohne JavaScript erreichst du uns per E-Mail:",
    mailFallback: "Du erreichst uns auch per E-Mail:",
    status: {
      sending: "Wird gesendet …",
      sent: "Danke, deine Nachricht ist angekommen. Referenz: {reference}",
      sentNoReference: "Danke, deine Nachricht ist angekommen.",
      invalidMessage: "Schreib zuerst ein paar Worte.",
      invalidEmail: "Bitte eine gültige E-Mail-Adresse eingeben oder das Feld leer lassen.",
      rateLimited:
        "Gerade kamen zu viele Nachrichten an. Versuch es in {time} noch einmal, dein Text bleibt stehen.",
      rejected: "Die Nachricht wurde nicht angenommen. Prüf die Angaben und sende sie noch einmal.",
      tooLong: "Die Nachricht ist zu lang. Bitte kürze sie.",
      unavailable:
        "Der Versand klappt gerade nicht. Dein Text bleibt stehen, versuch es in {time} noch einmal.",
      unreachable: "Der Versand ist von hier aus gerade nicht möglich. Dein Text bleibt stehen.",
    },
  },
  legal: {
    title: "Datenschutz: Website und Smartphone-App",
    description:
      "Welche Daten die Gitoodo-Website und die Smartphone-App verarbeiten: Hosting, Downloads, Kontaktformular, die cookiefreie, selbst gehostete Statistik mit Matomo und die Smartphone-App ohne Konto und Tracking.",
    back: "← Zurück zur Startseite",
    intro:
      "Diese Seite beschreibt, welche Daten beim Besuch der Gitoodo-Website und bei der Nutzung der Smartphone-App verarbeitet werden. Für die Desktop-App gilt ein eigenes Dokument, siehe unten.",
    controllerTitle: "Verantwortlich",
    controllerText: "Verantwortlich für diese Website und die Smartphone-App ist:",
    hostingTitle: "Hosting",
    hostingText:
      "Die Website ist statisch und wird über GitHub Pages ausgeliefert, einen Dienst der GitHub Inc. (USA). Beim Abruf verarbeitet GitHub technisch notwendige Zugriffsdaten: IP-Adresse, Zeitpunkt, abgerufene Adresse und Browserkennung. Rechtsgrundlage ist Art. 6 Abs. 1 lit. f DSGVO (berechtigtes Interesse an einer erreichbaren Website). Die Übermittlung in die USA ist durch das EU-U.S. Data Privacy Framework und Standardvertragsklauseln (Art. 46 Abs. 2 lit. c DSGVO) abgesichert. Schriften, Bilder und Skripte liegen auf dieser Website selbst, ein CDN wird nicht eingebunden.",
    releasesTitle: "Downloads",
    releasesText:
      "Die Download-Knöpfe führen zu den Installern auf GitHub (`github.com`). Erst wenn du auf einen klickst, lädt dein Browser die Datei von GitHub; dabei erhält GitHub deine IP-Adresse und die Browserkennung. Rechtsgrundlage ist Art. 6 Abs. 1 lit. f DSGVO. Die Seite selbst fragt beim Laden nichts bei GitHub ab.",
    analyticsTitle: "Statistik mit Matomo",
    analyticsWhat:
      "Um zu verstehen, wer die Website besucht und was dabei hilft, nutzen wir die Open-Source-Software Matomo. Erfasst werden die auf zwei Bytes gekürzte IP-Adresse, Browser, Betriebssystem, Gerätetyp, Bildschirmauflösung und Browsersprache, das daraus abgeleitete Land und die Region, die Seite, von der du kommst, Kampagnenangaben im Link (etwa `utm_campaign`) sowie die besuchten Seiten mit Sprache, Uhrzeit und Verweildauer. Dazu kommen Ereignisse ohne Inhalte: Klicks auf Download, Quellcode, Unterstützen und andere Knöpfe, ein Wechsel der Sprache, welche Abschnitte ins Bild kamen, welche FAQ-Einträge geöffnet wurden, ob das Video gestartet wurde, dass eine Kontaktnachricht gesendet wurde (nur ihre Kategorie), und technische Ladezeitwerte (Core Web Vitals).",
    analyticsWhere:
      "Matomo läuft auf unserem eigenen Server (`matomo.silvio-und-maik.de`) bei der netcup GmbH in Deutschland. Die Daten werden nicht an Dritte weitergegeben. Es gibt keine Profilbildung und kein geräteübergreifendes Tracking; ausgewertet wird nur in Summe.",
    analyticsCookies:
      "Matomo setzt hier keine Cookies und liest nichts von deinem Gerät aus. Deshalb ist nach § 25 TDDDG keine Einwilligung nötig, und es gibt kein Cookie-Banner. Rechtsgrundlage ist Art. 6 Abs. 1 lit. f DSGVO, unser berechtigtes Interesse, Website und App bedarfsgerecht weiterzuentwickeln. Die Do-not-Track-Einstellung des Browsers wertet Matomo nicht aus; widersprechen kannst du über das Feld unten.",
    analyticsRetention:
      "Rohdaten werden nach 180 Tagen gelöscht. Danach bleiben nur zusammengefasste Berichte ohne Personenbezug.",
    analyticsOptOut:
      "Du kannst der Erfassung jederzeit widersprechen (Art. 21 DSGVO): Nimm dazu im folgenden Feld das Häkchen heraus. Damit der Widerspruch wirkt, legt Matomo in deinem Browser für diese Website das Cookie `mtm_consent_removed` ab. Löschst du es, wirst du wieder erfasst.",
    analyticsOptOutFallback:
      "Das Widerspruchsfeld konnte nicht geladen werden, etwa weil JavaScript oder die Adresse von Matomo blockiert ist. Solange das so ist, wird auch nichts erfasst. Widersprechen kannst du auch per E-Mail.",
    storageTitle: "Speicher im Browser",
    storageText:
      "Wählst du eine Sprache (oben in der Kopfzeile oder unten auf der Seite), merkt sich die Website diese Wahl im lokalen Speicher deines Browsers (`gitoodo.site.language`), damit die Startseite beim nächsten Besuch in dieser Sprache erscheint. Der Eintrag verlässt dein Gerät nicht und ist für diese Funktion nötig (§ 25 Abs. 2 Nr. 2 TDDDG). Das Kontaktformular speichert nichts in deinem Browser außer dem Vermerk, dass du die Begrüßung neben dem Kontaktknopf gesehen oder geschlossen hast (`gitoodo.site.contact.greeted`), damit sie nicht bei jedem Besuch wieder erscheint. Dein Entwurf bleibt nur, solange die Seite offen ist. Wählst du oben „Hell“ oder „Dunkel“, merkt sich die Website das unter `gitoodo-theme`, damit die Seite beim nächsten Besuch gleich so erscheint; „System“ löscht den Eintrag. Auch er verlässt dein Gerät nicht und dient nur dieser Funktion.",
    contactTitle: "Kontaktformular",
    contactText:
      "Über den runden Knopf unten auf der Seite kannst du uns schreiben. Erst wenn du auf „Senden“ drückst, schickt dein Browser deine Nachricht, die gewählte Kategorie, deine E-Mail-Adresse, falls du eine angibst, sowie Sprache und Pfad der Seite an unser Relay (`relay.silvio-und-maik.de`). Rechtsgrundlage ist Art. 6 Abs. 1 lit. b und f DSGVO: die Bearbeitung deiner Anfrage.",
    contactPath:
      "Das Relay läuft bei der netcup GmbH in Deutschland hinter Cloudflare (der Verkehr läuft durch das Netz von Cloudflare) und schickt die Nachricht über seinen Mailanbieter per E-Mail an unser Postfach; deine Adresse wird dabei zur Antwortadresse. Den Inhalt speichert das Relay nicht. Gegen Missbrauch zählt es eine Stunde lang Anfragen je gehashter IP-Adresse, und es protokolliert nur Absenderkennung, Zeit, Referenz, Ergebnis, Größe und einen Hash deiner IP-Adresse mit täglich wechselndem Salt; dieses Protokoll wird nach 14 Tagen gelöscht. Die E-Mail bleibt in unserem Postfach, bis die Sache erledigt ist.",
    appTitle: "Die App",
    appText:
      "Die Desktop-App ist von dieser Website getrennt. Sie braucht kein Konto, ihre Tokens bleiben im Schlüsselbund des Systems, und sie sendet eine anonyme Nutzungsstatistik ohne Cookies an unseren eigenen Server in der EU: an ab Werk, nie mit Repo-Namen, Inhalten oder Tokens, und jederzeit abschaltbar, schon im Onboarding oder unter Einstellungen → Allgemein. Die Einzelheiten stehen im Datenschutzdokument der App.",
    phoneTitle: "Die Smartphone-App",
    phoneText: [
      "Die Smartphone-App von Gitoodo für iPhone und Android (`de.gitoodo.app.mobile`) zeigt dir die Fragen deiner eigenen Gitoodo-Desktop-App und schickt deine Antworten dorthin. Sie braucht kein Konto und enthält keine Statistik, keine Werbung und kein Tracking; was der Scanner unter Android an Google meldet, steht weiter unten.",
      "Du koppelst die App einmal, indem du den QR-Code scannst, den deine Desktop-App anzeigt; ohne Kamera kannst du die Adresse darunter auch eintippen. Fragen und Antworten tauscht die App mit diesem Computer im lokalen Netz aus: Sie nimmt nur Adressen aus dem lokalen Netz an, geht nie über einen Proxy, und jede Anfrage ist Ende-zu-Ende verschlüsselt (X25519, HKDF-SHA256, ChaCha20-Poly1305). Wer im Netz mitliest, sieht nur verschlüsselte Daten. Das System fragt dafür einmal nach dem Zugriff auf das lokale Netz. Übertragen werden die Fragen, die dein Computer unter „Fragen an mich“ zeigt (mit Konto, Repository, Nummer, Titel und Inhalt), deine Antworten, Kommentare und Aktionen, die Liste deiner Repositorys mit dem Zustand des Autopiloten und ihren laufenden Sitzungen sowie ein grober Gerätename wie „iPhone · App“, unter dem dein Computer das Smartphone auflistet. Deine Antworten veröffentlicht die Desktop-App als Kommentare unter deinem Konto auf deiner Forge; dort gelten deren Datenschutzbestimmungen.",
      "Auf dem Smartphone speichert die App nur drei Dinge. Die Kopplung (Adresse und Name des Computers, eine Geräte-ID und der Schlüssel) liegt im sicheren Speicher des Systems: im iOS-Schlüsselbund ohne Synchronisierung, unter Android verschlüsselt mit einem Schlüssel aus dem Android Keystore. Die Datei `seen.json` im Datenordner der App hält für die Einträge, die sie dir schon gezeigt hat, nur Konto, Repository, Nummer und den Beginn der Wartezeit fest, damit dir keine Frage zweimal gemeldet wird; Titel oder Inhalte stehen nicht darin. Und im Speicher der App-Ansicht steht, ob du Mitteilungen eingeschaltet oder auf später verschoben hast (`gitoodo.mobile.notify`). Fragen und Antworten zeigt die App nur an, sie speichert sie nicht dauerhaft.",
      "Die Kamera nutzt die App nur zum Scannen des Kopplungscodes und erst, nachdem du sie erlaubt hast. Die Bilder werden auf dem Gerät ausgewertet und weder gespeichert noch versendet. Unter iOS liest das System selbst den Code. Unter Android übernimmt das Google ML Kit über die Google-Play-Dienste; laut Google (developers.google.com/ml-kit/android-data-disclosure) sendet ML Kit dabei Geräte- und App-Angaben, Geräte- oder Installationskennungen, Leistungswerte und Fehlercodes verschlüsselt an Google, zur Diagnose und Nutzungsanalyse. Rechtsgrundlage ist Art. 6 Abs. 1 lit. f DSGVO (unser berechtigtes Interesse an einem zuverlässigen Scanner). Wenn du die Kamera nicht nutzen möchtest, tippe die Adresse ein.",
      "Mitteilungen bleiben aus, bis du sie in der App einschaltest und das System zustimmt. Solange das System die App im Hintergrund laufen lässt, fragt sie alle 15 Sekunden beim gekoppelten Computer nach und entfernt Mitteilungen zu erledigten Einträgen. Unterstützt der Computer kein Push, meldet die App neue Fragen und Freigabeanfragen bei diesen Abfragen lokal. Unterstützt er Push, registriert dein Smartphone sein Geräte-Token beim Push-Relay und gibt es an deinen gekoppelten Computer weiter. Der Computer schickt Mitteilungen über das Relay an Apples Push-Dienst (APNs) für iOS oder an Firebase Cloud Messaging (FCM) für Android. FCM verwendet eine Installations-ID. Das Relay verarbeitet das Token für die Zustellung und verwirft es danach. Wenn du Fragedetails anzeigen lässt, verschlüsselt dein Computer sie für dein Smartphone. Das Relay sieht diese Details nur als verschlüsselten Umschlag und kann den Fragetext nicht lesen. Was auf dem Sperrbildschirm erscheint, legst du in den Systemeinstellungen fest. Vibration und Töne als Rückmeldung erzeugt das Smartphone lokal.",
      "Du erhältst die App über den App Store von Apple oder über Google Play. Was dort beim Herunterladen anfällt (Konto, Kauf, Installation), verarbeiten Apple bzw. Google als eigene Verantwortliche nach ihren Datenschutzbestimmungen. Teilst du in den Systemeinstellungen Absturzberichte mit Entwicklern, können die Stores uns diese Berichte bereitstellen.",
      "„Auf diesem Smartphone entkoppeln“ löscht die Kopplung auf dem Smartphone, „Entkoppeln“ in den Einstellungen der Desktop-App macht sie auf dem Computer ungültig. Beim Deinstallieren löscht das System die Daten der App; unter iOS kann der Eintrag im Schlüsselbund eine Deinstallation überdauern, entkopple deshalb vorher.",
    ],
    rightsTitle: "Deine Rechte",
    rightsText:
      "Du hast das Recht auf Auskunft, Berichtigung, Löschung, Einschränkung der Verarbeitung, Datenübertragbarkeit und Widerspruch. Außerdem kannst du dich bei einer Datenschutz-Aufsichtsbehörde beschweren. Für Anfragen genügt eine E-Mail an die Adresse oben.",
    imprint: "Impressum",
    updated: "Stand: November 2026",
  },
  faq: {
    title: "Häufige Fragen",
    items: [
      {
        q: "Was übernimmt Gitoodo zusätzlich zu meiner Coding-CLI?",
        a: "Alles um den Agenten herum: Gitoodo startet ihn für bereite Issues, achtet auf Abhängigkeiten und Releases, gibt jedem Issue einen eigenen Worktree, sammelt Rückfragen als Karten, startet hängende Läufe neu und mergt nach den verlangten Checks und Reviews. Issues, Pull Requests und Ergebnisse bleiben in deiner Forge.",
      },
      {
        q: "Was kostet Gitoodo?",
        a: "Die App nichts: Sie steht unter der MIT-Lizenz, und alles, was diese Seite beschreibt, ist dabei. Die Worker laufen über den Zugang deines Coding-Agenten, den du ohnehin hast; Unterstützung für Gitoodo ist freiwillig.",
      },
      {
        q: "Welches Abo brauche ich? Brauche ich einen API-Key?",
        a: "Kein bestimmtes: Gitoodo startet die Kommandozeile deines Agenten mit der Anmeldung, die bei dir schon läuft, sei es ein Abo, ein API-Key in der Anmeldung des Agenten oder ein lokales Modell über OpenCode oder Pi. Gitoodo selbst fragt nie nach einem API-Key. Ob der Agent installiert und angemeldet ist, prüft das Onboarding vorher.",
      },
      {
        q: "Wie viel vom Kontingent meines Agenten verbrauchen die Worker?",
        a: "So viel wie jede Sitzung, die du selbst startest, denn sie laufen über denselben Zugang. Ab Werk arbeiten höchstens zwei Worker gleichzeitig. Bei Claude Code, Codex und Gemini CLI mit Google-Anmeldung startet Gitoodo ab 90 % des Kontingents keine neuen Worker mehr; laufende arbeiten weiter. Für Agenten mit API-Key setzt du ein Monatsbudget. Alles das stellst du in den Einstellungen ein.",
      },
      {
        q: "Welche Coding-Agenten kann ich nutzen?",
        a: "Claude Code, Codex, Gemini CLI, OpenCode, Pi und jeden Agenten, der ACP spricht; über OpenCode und Pi auch lokale Modelle. Den Orchestrator-Chat führen alle außer Pi. In den Einstellungen wählst du für jeden Schritt den Agenten und das Modell.",
      },
      {
        q: "Ist automatisches Mergen sicher? Wer prüft den Code?",
        a: "Dein Repo legt die Merge-Voraussetzungen fest: Gitoodo wartet auf die verlangten Checks und Reviews. Ohne CI mergt Gitoodo ab Werk nach drei Minuten Wartezeit, richte deshalb zuerst CI ein. Jeden Pull Request kannst du anhalten oder per Einspruch sperren und ein Repo oder alles pausieren. Issues von Leuten, denen du nicht vertraust, starten erst nach deiner Freigabe einen Worker. Bleibt ein Issue stecken, etwa an einem Merge-Konflikt, versucht zuerst der Resolver, es zu lösen, sonst landet es als Frage bei dir; die anderen laufen weiter.",
      },
      {
        q: "Was darf ein Worker auf meinem Rechner?",
        a: "Ab Werk arbeitet ein Worker ohne Rückfragen nach Berechtigungen, denn niemand sitzt davor, um sie zu beantworten; dafür erreicht ihn nur Text von Leuten, denen du vertraust. Für Repos, bei denen mehr auf dem Spiel steht, etwa öffentliche, schaltest du „Worker mit Rechteprüfung“ ein: Dann gelten die Rechteprüfung und die Sandbox des Agenten selbst. OpenCode- und Pi-Worker laufen nur in Repos ohne Rechteprüfung.",
      },
      {
        q: "Funktioniert das mit einem Agenten, den ich selbst starte?",
        a: "Ja. Kopiere die Anleitung aus dem Skill in die Anweisungsdatei deines Repos, etwa `AGENTS.md`. Dann fragt auch dieser Agent im Fragenformat, und Gitoodo zeigt seine Frage als Karte. Skill und Fragenformat sind unten auf der Seite verlinkt.",
      },
      {
        q: "Muss ich jedes Issue selbst schreiben?",
        a: "Nein. Schreib Issues selbst in deiner Forge oder in der Ansicht eines Repositorys, oder beschreib im Chat, was du bauen willst: Er schlägt jedes Issue als eigene Karte vor und legt es an, sobald du „Übernehmen“ klickst. So oder so nimmt ein Agent das Issue auf, sobald es bereit ist. Auch Agenten können Folge-Issues für Arbeit vorschlagen, die ihnen unterwegs auffällt; die kommen ebenfalls in die Warteschlange oder warten auf deine Freigabe, wenn du das für das Repo einschaltest.",
      },
      {
        q: "Wo laufen Gitoodo und meine Agenten?",
        a: "Gitoodo startet die Agenten auf deinen Rechnern; ob das Modell dahinter lokal läuft oder beim Anbieter, entscheidet die Anmeldung deines Agenten. Der Stand liegt in deiner Forge, ein Gitoodo-Konto brauchst du nicht, und deine Tokens bleiben im Schlüsselbund des Systems. Die App sendet eine anonyme Nutzungsstatistik an unseren eigenen Server in der EU: an ab Werk, ohne Cookies, nie mit Repo-Namen, Inhalten oder Tokens, und jederzeit abschaltbar.",
      },
      {
        q: "Was passiert mit meiner Arbeit, wenn es Gitoodo nicht mehr gibt?",
        a: "Sie bleibt, wo sie ist. Issues, Labels, Pull Requests und Code liegen in deiner Forge und deinen Git-Repos, nicht in Gitoodo; die App liest ihren Stand bei jedem Start von dort. Der Quellcode steht unter der MIT-Lizenz, und ein Konto, das gekündigt werden könnte, gibt es nicht.",
      },
      {
        q: "Welche Forges werden unterstützt?",
        a: "Forgejo, Gitea, GitHub und GitLab, auch selbst gehostet und mit mehreren Konten.",
      },
      {
        q: "Auf welchen Systemen läuft Gitoodo?",
        a: "Auf macOS mit Apple Silicon und auf Windows 10/11. Intel-Macs werden nicht unterstützt. Für Linux gibt es noch keine App. Linux-Rechner arbeiten aber per SSH als Worker mit oder betreiben den Orchestrator ohne Bildschirm als Server, eingerichtet über die Kommandozeile; beides mit selbst gebautem `gitoodo`. Die App gibt es in sechs Sprachen, Arabisch von rechts nach links, hell und dunkel, und sie lässt sich ganz mit der Tastatur bedienen.",
      },
      {
        q: "Gibt es Gitoodo im App Store oder Microsoft Store?",
        a: "Noch nicht. Eine Store-Version ist vorbereitet, kann wegen der Store-Sandbox aber nur Fragen beantworten und zeigen, was auf dich wartet: Agenten starten und mergen geht nur mit dem Download von dieser Seite.",
      },
    ],
  },
  final: {
    title: "Gib Gitoodo das nächste Issue.",
    sub: "Kostenlos und Open Source, für macOS (Apple Silicon) und Windows 10/11. Issues, Pull Requests und Code bleiben in deiner Forge.",
    version: "Version {version}",
    installLabel: "Für Entwickler: selbst bauen",
    installNote:
      "Du brauchst Git, Rust (stable), Node.js (LTS) und die Tauri-2-Voraussetzungen deines Systems. Unter Windows führst du die `bash`-Zeile in Git Bash aus. Das fertige Programm liegt danach in `target/release/bundle/`.",
    installLink: "Ausführliche Anleitung",
  },
  soon: {
    nav: "Benachrichtigen",
    badge: "Bald verfügbar",
    title: "Das erste Release ist unterwegs.",
    text: "Gitoodo ist noch nicht veröffentlicht. Die erste Version für macOS und Windows wird gerade fertig, mit ihr wird auch der Quellcode unter MIT-Lizenz öffentlich. Hinterlass deine E-Mail-Adresse, dann schreiben wir dir einmal, sobald es so weit ist.",
    notify: "Zum Start benachrichtigen",
    message: "Bitte gebt mir Bescheid, sobald Gitoodo erscheint.",
    note: "Bald verfügbar · Kostenlos · Open Source (MIT) ab dem ersten Release · macOS (Apple Silicon) und Windows 10/11",
  },
  languageHint: {
    text: "Diese Seite gibt es auch auf Deutsch.",
    dismiss: "Hinweis schließen",
  },
  footer: {
    tagline:
      "Orchestrator für Coding-Agenten, gesteuert über Issues und Pull Requests in deiner Forge.",
    product: "Produkt",
    docs: "Doku",
    community: "Community",
    legal: "Rechtliches",
    changelog: "Änderungen",
    issues: "Fehler melden",
    discussions: "Diskussionen",
    guide: "Dokumentation",
    spec: "Fragenformat",
    skill: "Skill für Agenten",
    imprint: "Impressum",
    privacy: "Datenschutz",
    contact: "Kontakt",
    license: "MIT-Lizenz",
    trademarks:
      "GitHub, GitLab, Forgejo und Gitea sowie ihre Logos sind Marken ihrer jeweiligen Inhaber. Sie zeigen nur, mit welchen Forges Gitoodo arbeitet, und bedeuten keine Empfehlung durch sie. Forgejo-Logo: Caesar Schinas, {license}.",
    language: "Sprache",
    support: "Unterstützen",
  },
};
