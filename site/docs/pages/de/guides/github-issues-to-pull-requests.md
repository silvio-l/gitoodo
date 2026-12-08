<!-- description: Coding-Agenten nehmen deine bereiten GitHub-Issues, öffnen je einen Pull Request und mergen ihn nach den Pflicht-Checks. Auf GitLab mit Merge Requests. -->

# Coding-Agenten arbeiten deine GitHub-Issues ab

Mit Gitoodo wird aus einem bereiten GitHub-Issue ein gemergter Pull Request, ohne dass du eine Sitzung startest: Ein Worker übernimmt das Issue und öffnet einen Pull Request, und der Dispatcher merged ihn, sobald die Checks bestanden sind, die dein Repository verlangt. Hier siehst du jeden Schritt auf dem Weg und was du einmal einrichtest. GitLab funktioniert genauso, nur mit Merge Requests.

## Was du brauchst

- Ein GitHub-Konto und ein Token. Der Token-Assistent öffnet die Seite für klassische Tokens von GitHub mit vorausgewählten Rechten und erklärt jedes davon; ein feingranulares Token geht auch, die Rechte setzt du dort von Hand. Die Liste steht unter [Forge tokens](dev:forge-tokens) (Englisch).
- Eine Agenten-CLI, die du schon nutzt und in der du angemeldet bist: Claude Code, Codex oder Gemini CLI. Worker laufen mit deinem Abo; Gitoodo braucht keinen API-Schlüssel.
- Gitoodo im Orchestrator-Modus; die [ersten Schritte](doc:getting-started) führen dich durch die Einrichtung.

## Vom Issue zum Merge

1. **Das Issue wird bereit.** Ein Issue von jemandem, dem du vertraust (du, Leute mit Schreibrechten, Mitglieder der Organisation, der das Repository gehört, deine vertrauenswürdigen Autoren), ist bereit, sobald seine Beschreibung vollständig ist oder es das Label `ready` trägt. Issues von allen anderen bekommen zuerst eine Freigabefrage und starten nie von selbst einen Worker.
2. **Ein Worker startet.** Für jedes bereite Issue startet der Dispatcher einen Worker in einem eigenen Worktree und Branch, etwa `gitoodo/42-login-fix`. Du siehst ihn als Sitzung unter dem Repository in der Seitenleiste und kannst jederzeit übernehmen.
3. **Fehlt eine Entscheidung, fragt der Agent.** Er schreibt die Frage ins Issue; Gitoodo zeigt sie unter **Fragen an mich** als Antwortkarte mit vorausgewählter Empfehlung. Deine Antwort geht als kurzer Kommentar zurück, und der Worker macht weiter. Siehe [Fragen](doc:questions).
4. **Ein Pull Request entsteht.** Der Worker pusht seinen Branch und öffnet einen Pull Request mit `Closes #42`. Ein eigenes Token hat er nicht: Gitoodo pusht für ihn mit dem verbundenen Konto. Das Issue wechselt auf `in-review`.
5. **Die Checks entscheiden.** Gitoodo liest die Pflicht-Checks aus dem Branch-Schutz und den Rulesets des Basis-Branches. Schlägt ein Check fehl, geht der Pull Request mit der Fehlermeldung zurück an seinen Worker; liegt der Branch hinter der Basis, bringt Gitoodo ihn auf den neuesten Stand.
6. **Der Merge.** Gitoodo merged in dem Stil, den dein Repository erlaubt (Standard: Squash), und zwar genau den geprüften Commit, schließt das Issue und räumt den Worktree weg.

## Einmal einrichten

- **Pflicht-Checks.** Gibt es gar keinen Check, wartet Gitoodo drei Minuten, ob einer auftaucht, und merged dann. Leg einen CI-Workflow an und mach ihn im Branch-Schutz oder Ruleset zur Pflicht. [Sicheres Auto-Merge](doc:safe-auto-merge) zählt alles auf, was vor einem Merge stimmen muss.
- **Merge-Konto.** Schränkt deine Regel ein, wer pushen darf, muss das Merge-Konto auf dieser Liste stehen. **Merge-Konto erlauben** trägt einen Nutzer ein; ein Team änderst du auf GitHub selbst. Details unter [Branch rules](dev:branch-rules) (Englisch).
- **Merge-Stil.** Den Standard wählst du unter Einstellungen → Dispatcher, den eigenen Stil eines Repositorys in dessen Einstellungen unter **Mergen**; siehe [Merge und Release](doc:merge-and-release).

## GitLab: Issues und Merge Requests

Auf GitLab öffnen Worker Merge Requests. Ist „Pipelines must succeed“ eingeschaltet, entscheidet die Pipeline des neuesten Commits; bei Projekten mit Fast-Forward- oder semi-linearen Merges rebased GitLab den Branch selbst. Das Merge-Konto braucht **Allowed to merge** auf dem geschützten Basis-Branch. GitLabs Branch-Regeln liest Gitoodo noch nicht: Wird ein Merge abgelehnt, verlinkt eine Karte auf die Einstellung.

## Loslegen

[Lade Gitoodo herunter](site:de/#download) und folge den [ersten Schritten](doc:getting-started) von der Installation bis zum ersten gemergten Pull Request.
