<!-- description: Du kommst von einer anderen App für Coding-Agenten? Was sich ändert, wenn deine Issues die Warteschlange sind, was bleibt und wie du mit Gitoodo anfängst. -->

# Umstieg von einer anderen App für Coding-Agenten

Wenn du Coding-Agenten schon mit einer anderen App parallel laufen lässt, ändert Gitoodo vor allem eines: Du startest nicht mehr jede Sitzung selbst. Deine Issues sind die Warteschlange, und Gitoodo startet einen Worker, sobald eines bereit ist. Hier liest du, was sich ändert, was bleibt, wie es ist, und wie du es mit einem einzigen Repository ausprobierst.

## Was sich ändert

- **Issues statt selbst gestarteter Sitzungen.** Du schreibst Issues auf deiner Forge oder in Gitoodo, oder du beschreibst im Chat einen Plan und lässt Gitoodo die Issues entwerfen. Jedes bereite Issue bekommt seinen eigenen Worker, Worktree und Branch.
- **Fragen kommen zu dir.** Braucht ein Worker eine Entscheidung, fragt er in seinem Issue. Du antwortest auf einer Karte unter **Fragen an mich**, statt Terminals nach einer Rückfrage abzusuchen.
- **Das Ergebnis ist ein Pull Request.** Jeder Worker endet mit einem Pull Request, und Gitoodo merged ihn nach den Checks, die dein Repository verlangt, in dem Stil, den es erlaubt.
- **Der Stand liegt auf der Forge.** Labels, Kommentare und Pull Requests halten fest, was passiert ist. Gitoodo baut seine Ansicht daraus auf; hörst du auf, es zu nutzen, bleiben die Arbeit und ihr Verlauf auf der Forge.

## Was bleibt, wie es ist

- **Deine Agenten-CLI und ihre Anmeldung.** Worker nutzen Claude Code, Codex oder Gemini CLI so, wie sie auf deinem Rechner installiert sind, angemeldet mit deinem Konto und über dein Abo. Gitoodo braucht keinen API-Schlüssel. Einstellungen zu Berechtigungen und Sandbox gelten für die jeweilige Sitzung und landen nicht in der Konfiguration des Agenten.
- **Deine Checkouts.** In einer Kopie von dir holt Gitoodo nur Änderungen ab und legt seine eigenen `gitoodo/…`-Branches und Worktrees in einem eigenen Ordner an. Es wechselt nie deinen Branch, setzt nichts zurück, räumt dein Arbeitsverzeichnis nicht auf und rührt weder deine Branches und Stashes noch die Worktrees anderer Werkzeuge an.
- **Deine Forge und deine Regeln.** Branch-Schutz, Pflicht-Checks und Reviews bleiben maßgeblich; Gitoodo wartet auf sie.
- **Du kannst jederzeit eingreifen.** Jeder Worker ist eine Sitzung, die du öffnen, übernehmen, mit einer Anweisung versehen, pausieren oder abbrechen kannst.

## Erste Schritte

1. [Lade Gitoodo herunter](site:de/#download), installiere es und wähle in der Einführung **Orchestrator**.
2. Verbinde deine Forge und schalte ein einziges Repository ein. Wähle für offene Issues, dass nur neue bearbeitet werden, damit nichts Altes von selbst startet.
3. Lass die Einrichtung deine Branch-Regeln prüfen und die Hintergrunddienste installieren. Achte darauf, dass das Repository einen CI-Job hat; siehe [Sicheres Auto-Merge](doc:safe-auto-merge).
4. Leg in der Ansicht des Repositorys mit **Neue Aufgabe** eine kleine Testaufgabe an, oder gib einem vorhandenen Issue das Label `ready`.
5. Verfolge den Worker als Sitzung unter dem Repository, beantworte seine Fragen unter **Fragen an mich** und sieh dir den Pull Request an, den er öffnet.

Läuft das, schaltest du weitere Repositorys ein und erhöhst die Zahl der Worker; siehe [Mehrere Coding-Agenten parallel laufen lassen](doc:parallel-coding-agents).

## Loslegen

Die [ersten Schritte](doc:getting-started) beschreiben Installation und Einführung im Detail.
