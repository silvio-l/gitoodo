<!-- after: lead -->

**Alle Repos** zeigt alle deine Repositories an einem Ort und ist in Unterseiten geteilt. Im Orchestrator-Modus sind das **Sitzungen**, **Issues** und **Release**, im direkten Modus **In Arbeit**, **Issues** und **Pull Requests**. Der Überblick mit der Statistik gehört nicht dazu: Er ist die Startseite, mit der die App öffnet; zurück führt der erste Eintrag der Navigation, **Überblick**, oder das Gitoodo-Logo oben links. Gitoodo merkt sich die zuletzt genutzte Unterseite und öffnet sie wieder, auch nach einem Neustart. Hast du das Fenster in der Ansicht eines Repositorys geschlossen, öffnet die App wieder dort. Ein Klick auf ein Issue öffnet überall in **Alle Repos** seine Details: Repository, Zustand, Labels, Priorität, wovon es abhängt, Meilenstein, wer daran arbeitet und, wenn es zum nächsten Release gehört, warum.

<!-- after: now -->

Nur im direkten Modus: Die Seite zeigt, was dich braucht: wie viele Fragen in **Fragen an mich** warten, die Zähler **Frage offen**, **Blockiert**, **CI rot** und **Veraltet** (ein Klick filtert die Liste unter **Issues**), den Durchsatz der letzten Zeit und einen Link zu den offenen Pull Requests.

<!-- after: work -->

**Issues** listet alle Issues und Pull Requests deiner eingeschalteten Repositories. Im Orchestrator-Modus sind sie nach Repository gruppiert: **Board durchsuchen** findet Einträge per Text, **Filter** grenzen die Liste nach Repository, Zustand oder Label ein, und **Filter zurücksetzen** zeigt wieder alles. Im großen Fenster stehen Liste und Details des gewählten Eintrags nebeneinander.

Über der Liste zeigen **Schnellfilter** mit einem Klick, was früher eigene Seiten hatte: **Merges angehalten** (jeder Pull Request, den du angehalten oder abgelehnt hast, mit **Freigeben** daneben), **Checks fehlgeschlagen**, **Blockiert**, **Hängt** und **Als Nächstes**. Jeder nennt seine Anzahl und erscheint nur, wenn er etwas findet; gewählte Repositories und die Suche bleiben, ein zweiter Klick hebt ihn auf.

Im Orchestrator-Modus trägt jede Zeile die Aktionen, die zu ihrem Zustand passen: **Terminal** bei einem laufenden Worker; **Anhalten** (oder **Fortsetzen**), **Neu starten** oder **Abbrechen**, um einen Worker zu steuern (Abbrechen und Neustarten fragen vorher nach); **Vorziehen**, um ein bereites Issue an den Anfang der Warteschlange zu ziehen; und **Merge steuern**, um den Pull Request eines Issues im Review anzuhalten oder Einspruch einzulegen. Im direkten Modus wechselt **Gruppieren nach** zwischen **Status**, **Repo**, **Konto**, **Zahlen** (eine Tabelle mit Zählern; ein Klick auf eine Zahl öffnet die gefilterte Liste) und **Braucht dich**.

<!-- after: pulls -->

Nur im direkten Modus: alle offenen Pull Requests deiner Repositories, nach Repository gruppiert. Jeder zeigt, ob seine Checks grün sind, fehlgeschlagen (mit dem Namen des ersten fehlgeschlagenen Checks), noch laufen oder fehlen, ob er sich mergen lässt oder einen Konflikt hat und welche Issues er schließt. Pull Requests, die einen Blick brauchen, sind hervorgehoben, und **In Arbeit** zählt sie. Ein Klick öffnet den Pull Request auf der Forge.

<!-- after: release -->

**Release-Stand je Repository** zeigt, wie weit das nächste Release jedes Repositorys ist und was darin noch offen ist. **Zusammenfassung kopieren** kopiert den Release-Plan als Text; mit **Link zu Gitoodo anhängen** endet er mit einem Link zu Gitoodo.

<!-- after: sessions -->

**Sitzungen** zeigt die laufenden Sitzungen aller Repositories als Live-Kacheln, die kleiner werden, je mehr es sind; ein Klick vergrößert eine Kachel über die ganze Breite. Daneben steht die **Warteschlange**: die bereiten Issues aller Repositories in der Reihenfolge, in der der Autopilot sie nimmt, jeweils mit Repository und Nummer. Die Repo-Ansicht zeigt dasselbe für ein einzelnes Repository.

In der vergrößerten Kachel füllt das Terminal die Ansicht; nur es scrollt. Es folgt der neuen Ausgabe; scrollst du nach oben, bleibt es stehen, und **Zum Neuesten** springt zurück. Ein Klick ins Terminal, und du tippst direkt in die Eingabezeile des Agenten: Alle Tasten, auch Esc, Tab und Strg-C, gehen an den Agenten, nichts auf die Forge. Kopieren: ⌘C auf macOS (Strg-C geht dort an den Agenten), auf Windows und Linux Strg-C bei markiertem Text oder Strg-Umschalt-C. Ein Klick daneben oder Umschalt-Esc verlässt das Terminal; außerhalb führt Esc zurück zu allen Sitzungen. Eine Anweisung von Gitoodo wartet, solange im Terminal eine angefangene Eingabe steht: Schick sie ab oder lösch sie.

Eine Sitzung (ein **Worker**) ist eine KI-Coding-Sitzung, die Gitoodo für ein Issue gestartet hat und die gerade läuft, auf diesem Gerät oder auf einem Worker-Rechner, dessen Name dabeisteht. Nur sie zählen auf dieser Seite und in der Zahl am Reiter. **Auf anderen Rechnern** listet Issues, die ein anderer, namentlich bekannter Rechner mit einer noch gültigen Reservierung hält. Die Kachel **Worker-Plätze** im Überblick zählt dieselben Worker. Die Aktionen sind dieselben wie unter **Issues**: **Terminal** öffnet das Live-Terminal (macOS und Linux), **Trennen** verlässt es, der Worker läuft weiter; **Anhalten** hält den Agenten sanft an: Er beendet seinen aktuellen Schritt und wartet, die Kachel zeigt „Angehalten“, und Gitoodo startet ihn in dieser Zeit nicht als „hängend“ neu; **Fortsetzen** lässt ihn weitermachen. **Neu starten** setzt einen frischen Agenten an dasselbe Issue im selben Worktree, **Abbrechen** beendet die Sitzung und legt das Issue zurück in die Warteschlange. Dieselben Knöpfe trägt eine vergrößerte Kachel in der Ansicht eines Repositorys.

**Verwaist** sind Issues, die noch „in Arbeit“ tragen, für die aber kein Worker läuft, etwa weil der Dispatcher beendet wurde, während Worker liefen. Jede Zeile nennt den Grund: **ohne Reservierung**, **Reservierung abgelaufen**, **Worker beendet** (der Dispatcher dieses Rechners hatte es übernommen) oder **Reservierung ohne bekannten Rechner**. Verwaiste Issues belegen keinen Worker-Platz und halten nichts auf, kommen aber nicht von selbst zurück in die Warteschlange. Beim nächsten Start gibt der Dispatcher die Issues seiner eigenen beendeten Worker selbst frei. Alle übrigen wählst du einzeln, je Repository oder alle aus und setzt sie mit **Zurücksetzen** nach einer Rückfrage auf „bereit“. Gitoodo liest jedes Issue dafür frisch und lässt es unberührt, wenn doch ein Worker dafür läuft.
