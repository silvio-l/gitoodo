# Datenschutz

Gitoodo läuft auf deinem Rechner und spricht mit den Servern, die du einrichtest. Diese Seite fasst zusammen, was das praktisch bedeutet; verbindlich ist die [Datenschutzerklärung](site:de/privacy/).

## Deine Tokens

Forge-Tokens liegen nur im Schlüsselspeicher des Systems (macOS-Schlüsselbund, Windows-Anmeldeinformationsverwaltung, Secret Service). Dienste ohne Oberfläche lesen sie aus systemd-Credentials oder der Dienst-Umgebung. Sie stehen nie in Einstellungsdateien, Logs oder Fehlermeldungen, und die Oberfläche der App sieht sie nie: Jeder Netzwerkzugriff läuft im Rust-Kern der App.

## Welche Verbindungen Gitoodo aufbaut

- **Deine Forges.** Abgleich von Issues, Pull Requests und Labels mit den Forgejo-, Gitea-, GitHub- oder GitLab-Servern, die du hinzugefügt hast.
- **Chat-Benachrichtigungen** (optional). Nur an den Webhook, den du einrichtest.
- **Feedback.** Nur wenn du im Feedback-Dialog auf **Senden** drückst. Text und Kategorie gehen immer mit; technische Details, Logs, Bildschirmfotos und eine Antwortadresse nur, wenn du das für diese Nachricht wählst, mit Vorschau.
- **Anonyme Nutzungsstatistik.** Standardmäßig an, abschaltbar im letzten Schritt der Einführung und jederzeit unter Einstellungen → Allgemein. Vor dem Ende der Einführung wird nichts gesendet, und sie enthält nie Repo- oder Kontonamen, Inhalte, Tokens oder Serveradressen.

Jede Verbindung mit Ziel und Inhalt steht im [Network inventory](dev:network-inventory) (Englisch).

## Agenten und Worker

Worker und der Orchestrator-Chat nutzen die Agenten-CLIs auf deinem Rechner (oder auf Rechnern, die du über SSH hinzufügst) mit deinem eigenen Abo. Was diese Agenten an ihre Anbieter senden, regeln deren Bedingungen; Gitoodo fügt keinen API-Schlüssel und keinen Proxy hinzu.

## Diese Seiten

Die Dokumentation ist statisch: kein Tracking, keine Cookies und keine Anfragen an Dritte. Die Suche läuft in deinem Browser über einen Index, der mit den Seiten kommt.

## Mehr

- [Datenschutzerklärung](site:de/privacy/) von Website und App
- [Privacy policy im Repository](dev:privacy-policy) (Englisch), mit den Details zum Feedback-Relay
- [Network inventory](dev:network-inventory) (Englisch)
