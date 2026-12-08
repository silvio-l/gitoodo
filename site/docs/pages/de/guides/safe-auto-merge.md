<!-- description: Wann Gitoodo den Pull Request eines Coding-Agenten selbst merged: Pflicht-Checks, Reviews, Anhalten und Einspruch, vertrauenswürdige Autoren, Rechteprüfung. -->

# Sicheres Auto-Merge für Pull Requests von Coding-Agenten

Gitoodo merged den Pull Request eines Workers selbst, aber nur, wenn die Regeln deines Repositorys es zulassen. Diese Seite zeigt, was vor einem Merge stimmen muss, was du jederzeit stoppen kannst und wessen Text einen Worker überhaupt steuern darf. Jeder Punkt verlinkt auf die ausführliche Referenz.

## Was vor einem Merge stimmen muss

- **Die Pflicht-Checks sind bestanden.** Gitoodo liest sie von deiner Forge: Branch-Schutz und Rulesets auf GitHub, die Schutzregel des Basis-Branches auf Forgejo und Gitea, „Pipelines must succeed“ auf GitLab. Verlangt die Forge nichts, muss jeder Check bestehen, der für den Pull Request gemeldet wurde. Eigene zusätzliche Checks legst du pro Repository in dessen Einstellungen beim Mergen fest.
- **Gemergt wird genau der geprüfte Commit.** Jeder Merge ist an den Commit gebunden, dessen Checks bestanden haben. Ein neuerer Push muss die Checks erneut bestehen.
- **Verlangte Reviews liegen vor.** Fordert deine Regel Freigaben, wartet der Pull Request auf einen Menschen, und eine Karte zeigt, wie viele noch fehlen. Gitoodo gibt seine eigene Arbeit nie selbst frei.
- **Die Regel lässt das Merge-Konto mergen.** Sonst lehnt die Forge den Merge ab, Gitoodo versucht es erst wieder, wenn sich die Regel ändert, und zeigt unter **Fragen an mich** eine Karte mit Ursache und Lösung, etwa **Merge-Konto erlauben**. Siehe [Branch rules](dev:branch-rules) (Englisch).

Ein fehlgeschlagener Check schickt den Pull Request mit der Fehlermeldung zurück an seinen Worker. Einen echten Merge-Konflikt erzwingt Gitoodo nie: Der Pull Request bekommt einen Kommentar mit den betroffenen Dateien, und das Issue wartet auf dich.

## Ohne CI: zuerst einrichten

Hat ein Pull Request gar keinen Check, wartet Gitoodo drei Minuten, ob einer auftaucht, und merged dann. So bleiben Repositorys ohne CI nicht stecken, aber den Code prüft dann niemand. Gib deshalb jedem Repository mit eingeschaltetem Autopiloten einen CI-Job und mach ihn in der Branch-Regel zur Pflicht. **Projekt einrichten** in den Einstellungen legt dir auf Wunsch einen Start-Workflow als Gate an, den du mit deinen echten Prüfungen füllst.

## Was du jederzeit stoppen kannst

- **Anhalten** für einen einzelnen Pull Request: Er wartet, bis du ihn freigibst. **Einspruch**: Er wird nie automatisch gemergt, und das Issue wartet auf dich. Beides unter [Merge und Release](doc:merge-and-release#control).
- **Pausieren** eines Repositorys mit dem Schalter in seiner Zeile in der Seitenleiste oder in seiner Ansicht: Dort startet kein neuer Worker mehr.
- **Alles anhalten** in der Titelleiste, im Menü des Symbols in der Menüleiste bzw. im Infobereich oder mit Cmd/Strg+Umschalt+H stoppt alles auf einmal: Kein Worker läuft, nichts wird gemergt, nichts auf die Forge geschrieben. **Fortsetzen** stellt jedes Repository wieder her, wie es war.

Eine Grenze gibt es: Ein Auto-Merge, der auf der Forge schon eingeschaltet ist, lässt sich nur dort stoppen.

## Wessen Text einen Worker erreicht

- Nur Issues von vertrauenswürdigen Personen werden von selbst bereit: du, dein Worker-Konto, Leute mit Schreibrechten, Mitglieder der Organisation, der das Repository gehört, und die Logins unter **Vertrauenswürdige Autoren**. Issues von allen anderen warten auf deine Freigabe.
- Kommentare von nicht vertrauenswürdigen Personen steuern nie einen Worker und zählen nie als Antwort.
- Pull Requests von nicht vertrauenswürdigen Autoren werden nie automatisch gemergt.

## Worker mit Rechteprüfung

Worker laufen standardmäßig ohne Rückfragen zu Berechtigungen, weil niemand da ist, der sie beantwortet, und nur vertrauenswürdiger Text sie erreicht. Für Repositorys, bei denen mehr auf dem Spiel steht, meist öffentliche, schaltest du in den Einstellungen des Repositorys **Worker mit Rechteprüfung** ein: Dann gelten zusätzlich der Berechtigungsmodus und die Sandbox des Agenten selbst. Details im [Sicherheitsmodell](dev:security) (Englisch).

## Nachsehen, was passiert ist

Das Aktivitätsprotokoll auf der [Statusseite](doc:status#activity) listet jeden Schreibzugriff auf die Forge, Merges eingeschlossen, mit Zeit, Repository, Eintrag und Grund.

## Loslegen

[Lade Gitoodo herunter](site:de/#download) und folge den [ersten Schritten](doc:getting-started); die Einrichtung prüft deine Branch-Regeln, sobald du den Autopiloten einschaltest.
