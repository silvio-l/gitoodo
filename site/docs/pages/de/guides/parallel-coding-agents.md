<!-- description: Mehrere Coding-Agenten gleichzeitig: ein Worktree pro Issue, nie zwei Agenten an einem Issue, Worker-Plätze, weitere Rechner per SSH und Aufräumen. -->

# Mehrere Coding-Agenten parallel laufen lassen

Gitoodo lässt mehrere Coding-Agenten gleichzeitig arbeiten, bis zu der Grenze, die du setzt und deine Rechner tragen, jeden an seinem eigenen Issue in seinem eigenen Worktree. Hier liest du, wie die Arbeit verteilt wird, wie du die Grenzen setzt, wie weitere Rechner per SSH mitarbeiten und wie Gitoodo hinter sich aufräumt.

## Ein Issue, ein Worktree, ein Worker

- Für jedes bereite Issue startet der Dispatcher einen Worker in einem eigenen Git-Worktree und Branch, etwa `gitoodo/42-login-fix`. Worker teilen sich nie ein Arbeitsverzeichnis.
- Bevor ein Worker startet, wird das Issue per Lease belegt und mit `in-progress` markiert. Zwei Worker arbeiten nie am selben Issue, auch nicht auf zwei Rechnern.
- Ein hängender Worker startet im selben Worktree neu; auch nach einer Frage oder einem fehlgeschlagenen Check geht es auf demselben Branch weiter.
- Laufende Worker überstehen ein Update oder einen Neustart der App und ihrer Dienste.

## Wie viele gleichzeitig

- **Insgesamt:** standardmäßig zwei Worker, damit eine erste Einrichtung nicht in vielen Repositorys auf einmal loslegt. Die Grenze erhöhst du in den Dispatcher-Einstellungen.
- **Pro Rechner:** Jeder Rechner führt ab Werk einen Worker pro zwei Prozessorkernen aus. Unter **Worker-Rechner** setzt du für einen schwächeren Rechner im Feld **Gleichzeitige Worker** eine kleinere Zahl.
- **Fair über Repositorys:** Jedes Repository mit bereiter Arbeit bekommt reihum seinen Anteil der Plätze. Einen Platz, den kein Repository nutzen kann, bekommt eines mit mehr bereiter Arbeit, damit kein Platz frei bleibt. Ein Issue mit `priority:p0` kommt zuerst dran.
- **Nutzungslimits:** Bei Claude Code und Codex startet kein neuer Worker mehr, sobald 90 % eines Nutzungsfensters verbraucht sind (einstellbar). Eine Claude-Code-Sitzung, die ihr Limit erreicht, wartet auf den Reset und macht dann weiter.

Die Übersicht unter **Alle Repos** zeigt, wie viele Worker-Plätze belegt sind und wie viele Issues warten.

## Weitere Rechner per SSH

Ein anderer Rechner kann Worker für dich ausführen. Füge ihn unter Einstellungen → **Worker-Rechner** mit seiner SSH-Adresse hinzu. Gitoodo kopiert sein Kommandozeilenprogramm per SSH dorthin, prüft es anhand der SHA-256-Prüfsumme und kann die Coding-Agenten einrichten. Es wird kein Port geöffnet, und dein Forge-Token bleibt auf deinem Rechner: Der andere Rechner klont und holt mit seinem eigenen Git-Zugang zur Forge und schickt den fertigen Branch zurück, dein Rechner pusht ihn und öffnet den Pull Request. Ein Rechner, der offline ist, bekommt keine neue Arbeit; seine laufenden Issues werden nach einer Schonfrist freigegeben und gehen an die anderen. Details unter [Satellites](dev:satellites) (Englisch).

## Aufräumen

- Nach jedem Merge und alle fünf Minuten entfernt Gitoodo die Worktrees und lokalen Branches gemergter oder geschlossener Issues.
- In deinen eigenen Checkouts entfernt es nur seine eigenen Worktrees und `gitoodo/…`-Branches. Deine Branches, Stashes, der Index und deine nicht committeten Änderungen bleiben unberührt.
- Arbeit, die verloren ginge, etwa nicht committete Dateien, entfernt Gitoodo nie stillschweigend. Es sichert sie nach einer Stunde als Backup-Branch oder listet sie unter [Reste](doc:settings#leftovers), damit du entscheidest.
- Entfernte `gitoodo/…`-Branches ohne offenen Pull Request werden nach 24 Stunden gelöscht.

Alles zum Aufräumen steht unter [Repo hygiene](dev:repo-hygiene) (Englisch).

## Loslegen

[Lade Gitoodo herunter](site:de/#download) und folge den [ersten Schritten](doc:getting-started); der erste Worker läuft auf deinem eigenen Rechner, weitere Rechner kommen später dazu.
