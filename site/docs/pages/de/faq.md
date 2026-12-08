# Häufige Fragen

Kurze Antworten auf die Fragen, die am häufigsten kommen. Bei einem Problem in der App hilft zuerst die [Fehlerbehebung](doc:troubleshooting).

## Welche Forges unterstützt Gitoodo?

Forgejo, Gitea, GitHub und GitLab, auch selbst gehostet, in beiden Modi. Mehrere Konten auf verschiedenen Forges gleichzeitig sind möglich.

## Brauche ich einen API-Schlüssel für die Agenten?

Nein. Worker und der Orchestrator-Chat nutzen die Agenten-CLIs, die du schon verwendest (Claude Code, Codex oder Gemini CLI), mit deinem eigenen Abo. Gitoodo prüft, ob die CLI installiert und angemeldet ist; nach einem API-Schlüssel fragt es nie.

## Was unterscheidet Orchestrator und direkten Modus?

Als **Orchestrator** zerlegt Gitoodo Pläne in Issues, startet für jedes bereite Issue einen Coding-Agenten und merged das Ergebnis; Hintergrunddienste pflegen Labels und Warteschlange. Jedes Repository mit Autopilot arbeitet seine Issues selbst ab; du siehst die Sitzungen in seiner Ansicht und greifst bei Bedarf ein. Im **direkten Modus** bleibt nur **Fragen an mich**: was auf dich wartet (Fragen, Issues, Pull Requests, Status-Labels), und du startest die Arbeit selbst. Beide lesen dieselben Issues; Einstellungen → Betriebsart wechselt jederzeit. Siehe [Erste Schritte](doc:getting-started).

## Warum hat die Mac-App-Store-Version keinen Orchestrator?

Die Sandbox des Stores erlaubt keine Hintergrunddienste und keine Worker. Der Orchestrator kommt mit der Version zum direkten Download; die Store-Version bietet den direkten Modus mit **Fragen an mich**.

## Wo liegen meine Tokens?

Nur im Schlüsselspeicher des Systems: macOS-Schlüsselbund, Windows-Anmeldeinformationsverwaltung oder Secret Service. Dienste ohne Oberfläche lesen sie aus systemd-Credentials oder der Dienst-Umgebung. Tokens stehen nie in Einstellungsdateien, Logs, Fehlermeldungen oder der Oberfläche der App. Welche Berechtigungen ein Token braucht und warum, steht unter [Forge tokens](dev:forge-tokens) (Englisch).

## Welche Server kontaktiert Gitoodo?

Deine eingerichteten Forge-Server, den Webhook optionaler Chat-Benachrichtigungen, das Feedback-Relay nur, wenn du auf Senden drückst, und die anonyme Nutzungsstatistik, solange du sie nicht ausschaltest. Die vollständige Liste mit allem, was gesendet wird, ist das [Network inventory](dev:network-inventory) (Englisch).

## Kann ich die Nutzungsstatistik ausschalten?

Ja. Der letzte Schritt der Einführung zeigt den Schalter mit dem, was gesendet wird, und unter Einstellungen → Allgemein findest du ihn jederzeit. Vor dem Ende der Einführung wird nichts gesendet, und die Statistik enthält nie Repo- oder Kontonamen, Inhalte, Tokens oder Serveradressen.

## Muss ich jedes Issue selbst schreiben?

Nein, es gibt zwei Wege. Du kannst Issues selbst schreiben, auf der Forge oder mit **Neue Aufgabe** in der Ansicht eines Repositorys. Oder du lässt sie anlegen: Beschreibe im Tab **Chat** dein Ziel, dann entwirft der Orchestrator die Issues, jedes als eigene Karte mit Titel, Text und Labels; angelegt wird ein Issue erst, wenn du **Übernehmen** klickst. Gitoodo behandelt beide gleich: Der Chat schreibt mit deinem verbundenen Konto, das Issue ist also so oder so deins, wird mit vollständiger Beschreibung von selbst bereit, und ein Worker nimmt es auf. Siehe [Chat](doc:chat). Außerdem kann ein Worker ein Folge-Issue vorschlagen, wenn er Arbeit außerhalb seines Issues findet. Gitoodo legt es mit Verweis auf das Ursprungs-Issue an, und es kommt wie deine eigenen Issues in die Warteschlange. Willst du jeden Vorschlag vorher lesen, schalte in den Repo-Einstellungen unter Worker **Jeden Folgevorschlag vor der Arbeit freigeben** ein; dann wartet er unter **Fragen an mich** auf dein Ja.

## Wie fragen mich Agenten etwas?

Ein Worker, der eine Entscheidung braucht, schreibt einen Frageblock in sein Issue, im offenen [Fragenformat](dev:question-format). Gitoodo zeigt ihn unter **Fragen an mich** als Antwortkarte mit vorausgewählten Empfehlungen; Senden schreibt einen kurzen Kommentar wie `1b 2 ja`. Du kannst auch jederzeit mit einem normalen Kommentar auf der Forge antworten. Die Liste zeigt zuerst nur, was in Repositories mit eingeschaltetem Autopilot wartet, nach Repository gruppiert, Fragen vor Aufgaben; der Rest steht hinter dem Hinweis „N weitere aus Repos ohne Autopilot – anzeigen“ am Listenende und zählt nirgends mit. Wer alles sehen und zählen will, schaltet unter Einstellungen → Benachrichtigungen „Fragen auch aus Repos ohne Autopilot“ ein. Siehe [Fragen](doc:questions).

## Brauche ich den Skill `gitoodo-questions`?

Nein, er ist optional. Er bringt Coding-Agenten bei, genau im Gitoodo-Format zu fragen. Ohne ihn erscheinen handgeschriebene Fragen als Text mit freiem Kommentarfeld. Für Claude Code installierst du ihn in den Einstellungen unter Skill; für Codex und andere Agenten kopierst du den Abschnitt aus `skill/agents-section.md` in die `AGENTS.md` deines Repos.

## Wie merged Gitoodo Pull Requests?

Der Dispatcher merged einen fertigen Pull Request, sobald seine Checks bestehen, in dem Merge-Stil, den du unter Einstellungen → Dispatcher wählst (Standard: Squash), global oder pro Repo. Erlaubt das Repo diesen Stil nicht, nimmt er den ersten erlaubten aus Squash, nur Fast-Forward, Merge-Commit und Rebase. Halte- und Veto-Labels stoppen einzelne Pull Requests; siehe [Merge und Release](doc:merge-and-release) und die [Dispatcher-Referenz](dev:dispatcher) (Englisch).

## Können Worker auf anderen Rechnern laufen?

Ja. Weitere Rechner führen Worker über SSH aus: `gitoodo host add <name> <ssh-ziel>` meldet einen Rechner an, der `gitoodo` im `PATH` braucht. Siehe [Satellites](dev:satellites) (Englisch).

## Wie aktualisiere oder entferne ich Gitoodo?

Auf macOS aktualisiert sich Gitoodo selbst: Gibt es eine neue Version, lädt die App sie, prüft SHA-256-Summe, Developer-ID-Signatur und Beglaubigung wie die Installationszeile und startet neu, sobald das Fenster geschlossen ist. Beim ersten Start erklärt ein Hinweis das; abschalten lässt es sich jederzeit unter Einstellungen → Über Gitoodo („Automatisch aktualisieren“), dort gibt es auch „Jetzt aktualisieren“. Ein Paket, dessen Prüfsumme oder Signatur nicht stimmt, wird verworfen, und nichts ändert sich. Die Installationszeile, erneut ausgeführt, aktualisiert weiterhin an Ort und Stelle. Die Deinstallationszeile entfernt App, Befehl, Dienste, Einstellungen, Caches, Logs, gespeicherte Tokens und den Skill; siehe [Erste Schritte](doc:getting-started#installieren).

## Wo melde ich einen Fehler oder wünsche mir etwas?

Über **Feedback senden** im Menü Hilfe & Feedback oder unter Einstellungen → Über Gitoodo; gesendet wird erst, wenn du auf Senden drückst. Code-Änderungen kommen als Pull Request gegen `dev`.
