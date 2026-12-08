<!-- description: Coding-Agenten arbeiten die Issues auf deinem eigenen Forgejo- oder Gitea-Server ab: Konto, Token, Labels, Autopilot und Branch-Regeln Schritt für Schritt. -->

# Coding-Agenten auf deinem selbst gehosteten Forgejo oder Gitea

Gitoodo macht aus den Issues auf deinem eigenen Forgejo- oder Gitea-Server Arbeit für Coding-Agenten: ein Worker pro bereitem Issue, am Ende ein Pull Request, gemergt in dem Stil, den dein Repository erlaubt. Diese Anleitung führt dich von der Serveradresse bis zum ersten gemergten Pull Request und zeigt, welche Branch-Regeln der Autopilot braucht.

## Warum das zu einer eigenen Forge passt

- Forgejo und Gitea sind genauso unterstützt wie GitHub und GitLab, unter jeder Adresse und neben Konten auf anderen Forges.
- Dazwischen steht kein Gitoodo-Server: Die App und ihre Hintergrunddienste sprechen direkt von deinem Rechner aus mit deiner Forge. Welche Adressen Gitoodo sonst kontaktiert und warum, steht im [Netzwerk-Inventar](dev:network-inventory) (Englisch).
- Worker nutzen die Agenten-CLI, die du schon verwendest und in der du angemeldet bist (Claude Code, Codex oder Gemini CLI), mit deinem eigenen Abo. Gitoodo braucht keinen API-Schlüssel.
- Tokens liegen nur im Schlüsselspeicher des Systems, nie in einer Datei oder einem Log.

## 1. Konto verbinden

Installiere Gitoodo wie unter [Erste Schritte](doc:getting-started) beschrieben und wähle in der Einführung **Orchestrator**. Dann gibst du die Adresse deines Servers und ein Token ein. Forgejo und Gitea können Token-Rechte nicht per Link vorauswählen. Deshalb öffnet der Token-Assistent die Token-Seite deines Servers und nennt jedes Recht mit Zugriffsstufe und Grund. Setz die Rechte, füge das Token ein und klicke **Prüfen**. Die vollständige Liste je Betriebsart steht unter [Forge tokens](dev:forge-tokens) (Englisch).

Die Einrichtung empfiehlt ein eigenes **Worker-Konto**, damit auf der Forge dessen Name in der Historie steht statt deiner. Ist dein Konto Administrator des Servers, legt Gitoodo es für dich an, sobald du eine Zusammenfassung bestätigt hast: ein eingeschränktes Konto mit Schreibzugriff auf genau die Repositorys, die du einschaltest, und ein Token nur mit den Worker-Rechten. Du kannst auch einfach mit deinem eigenen Konto weiterarbeiten. Details: [Orchestrator setup](dev:orchestrator-setup#2-account-and-token) (Englisch).

## 2. Repositorys und Labels wählen

Schalte die Repositorys ein, in denen Gitoodo arbeiten soll; anfangs sind alle aus. Bevor etwas geschrieben wird, zeigt Gitoodo für jedes Repository, welche Labels es behält, umbenennt oder neu anlegt. Gelöscht wird nie ein Label. Ab dann tragen die Labels den Stand jedes Issues: `ready`, `in-progress`, `in-review`, `needs-human` und die übrigen, die unter [Labels](doc:labels) erklärt sind.

Außerdem entscheidest du, was mit schon offenen Issues passiert: nur neue Issues bearbeiten, die vorhandenen als bereit übernehmen oder sie prüfen und dich vorher fragen.

## 3. Die lokale Kopie

Jeder Worker arbeitet in einem eigenen Worktree einer lokalen Kopie. Fehlt die Kopie, klont Gitoodo sie mit dem verbundenen Konto in seinen eigenen Klon-Ordner (standardmäßig `~/gitoodo/repos`). Dein Rechner braucht dafür weder SSH-Schlüssel noch Git-Credential-Helper, auch nicht bei privaten Repositorys. Liegt das Repository schon in einem Ordner von dir, zeig der Einrichtung diesen Ordner: Gitoodo holt dort dann nur Änderungen ab und legt seine eigenen `gitoodo/…`-Branches und Worktrees an. Es wechselt nie deinen Branch, setzt nichts zurück und räumt dein Arbeitsverzeichnis nicht auf.

## 4. Autopilot einschalten

Die Einrichtung installiert die Hintergrunddienste und schaltet den Autopiloten ein. Ab dann ist ein Issue bereit, wenn jemand, dem du vertraust, es mit vollständiger Beschreibung geschrieben hat oder wenn es das Label `ready` trägt. Issues von allen anderen bekommen zuerst eine Freigabefrage. Für jedes bereite Issue startet der Dispatcher einen Worker in einem eigenen Branch, etwa `gitoodo/42-login-fix`. Mit dem Schalter in der Zeile des Repositorys in der Seitenleiste pausierst du den Autopiloten wieder.

## 5. Branch-Regeln für den Merge

Gitoodo merged mit dem Merge-Konto: dem Worker-Konto oder, wenn es keins gibt, deinem eigenen. Öffne in Forgejo oder Gitea **Einstellungen → Branches** und dort die Regel deines Basis-Branches:

- **Merge-Whitelist:** Ist sie eingeschaltet, muss das Merge-Konto darauf stehen. **Merge-Konto erlauben** in Gitoodo trägt es ein; dafür brauchst du Admin-Rechte am Repository.
- **Statusprüfung:** Die eingetragenen Checks müssen genau so heißen wie die, die deine CI bei Pull Requests wirklich meldet. Ein umbenannter Check blockiert jeden Merge.
- **Erforderliche Freigaben:** Dann wartet jeder Pull Request auf einen Menschen. Gitoodo gibt seine eigene Arbeit nie selbst frei.
- **Merge bei veraltetem Branch blockieren:** kein Problem, Gitoodo bringt den Branch selbst auf den neuesten Stand.

Sobald du ein Repository einschaltest, liest Gitoodo diese Regel und nennt alles, was den Autopiloten aufhalten würde, zusammen mit der passenden Aktion. Mehr unter [Branch rules](dev:branch-rules) (Englisch).

## Repositorys mit nur Fast-Forward

Manche selbst gehosteten Repositorys erlauben nur Fast-Forward-Merges. Gitoodo nutzt einen Stil, den dein Repository erlaubt; ist der gewählte nicht erlaubt, nimmt es den ersten erlaubten aus Squash, nur Fast-Forward, Merge-Commit und Rebase. Bei nur Fast-Forward rebased es einen Worker-Branch, der hinter der Basis liegt, auf die Basis, wartet erneut auf die Checks und merged genau den geprüften Commit. Einen echten Konflikt erzwingt es nie: Der Pull Request bekommt einen Kommentar mit den betroffenen Dateien, und das Issue wartet auf dich.

## Zuerst CI einrichten

Gibt es gar keinen Check, wartet Gitoodo drei Minuten, ob einer auftaucht, und merged dann. Gib dem Repository deshalb einen CI-Job, den deine Branch-Regel verlangt, zum Beispiel mit Forgejo Actions oder Gitea Actions. **Projekt einrichten** in den Einstellungen legt dir auf Wunsch einen Start-Workflow als Gate an, den du mit deinen echten Prüfungen füllst. Was sonst vor einem Merge stimmen muss, steht unter [Sicheres Auto-Merge](doc:safe-auto-merge).

## Loslegen

[Lade Gitoodo herunter](site:de/#download) und folge den [ersten Schritten](doc:getting-started) von der Installation bis zum ersten Worker.
