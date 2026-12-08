import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Help center (src/views/help/topics.ts): the user guide, one entry per topic. `{name}` marks a UI
 * label the topic fills in from the app's own text, so the guide never quotes a stale label.
 */
export const guide = defineMessages({
  de: {
    title: "Hilfe-Center",
    close: "Hilfe schließen",
    search: "Hilfe durchsuchen",
    empty: "Kein Thema passt zu „{query}“.",
    topics: "Themen",
    allTopics: "Alle Themen",
    about: "Hilfe zu {topic}",
    tourStart: "Einstiegstour starten",
    docsLink: "Ausführliche Doku",
    docsLinkHint: "Öffnet die Online-Dokumentation zu diesem Thema im Browser",

    introTitle: "Was ist Gitoodo?",
    introLead:
      "Gitoodo ist ein Orchestrator für KI-Coding-Agenten. Die Arbeit steht in Issues auf deiner Forge: Du schreibst sie selbst, oder du beschreibst im Chat dein Ziel und lässt sie dir anlegen. Gitoodo verteilt sie an Agenten, und die liefern Pull Requests.",
    introLedger:
      "Die Forge bleibt die einzige Wahrheit: Labels, Kommentare und Pull Requests zeigen jederzeit, wer woran arbeitet. Du greifst nur ein, wenn eine Frage, eine Freigabe oder ein Fehler auf dich wartet.",
    introStep1:
      "Ein Issue entsteht: Du schreibst es selbst auf der Forge oder mit {newIssue} in der Ansicht eines Repositorys, oder der {chat} entwirft es aus deinem Ziel und legt es nach deinem OK an. Auch ein Worker kann ein Folge-Issue für Arbeit außerhalb seines Issues vorschlagen; es kommt direkt in die Warteschlange, außer ein Repository verlangt deine Freigabe.",
    introStep2: "Der Klassifizierer prüft es und markiert es als bereit.",
    introStep3:
      "Der Dispatcher startet einen Agenten. Der arbeitet in einer eigenen Arbeitskopie und öffnet einen Pull Request.",
    introStep4:
      "Sind alle Checks grün, führt Gitoodo den Pull Request zusammen und schließt das Issue.",
    introDirectHeading: "Ohne Orchestrator",
    introDirect:
      "Ohne Orchestrator (direkter Modus, auch die Store-Version) startet Gitoodo keine Agenten. Unter {allRepos} stehen die offenen Issues und Pull Requests all deiner Repositorys und Konten, unter {questions}, was auf deine Antwort wartet, mit Zähler und Benachrichtigungen. Die Betriebsart wechselst du in den {settings} unter {automation}.",
    introLeadDirect:
      "Gitoodo zeigt die Arbeit all deiner Repositorys und Konten an einem Ort und meldet sich, wenn etwas auf dich wartet. Die Arbeit steht in Issues und Pull Requests auf deiner Forge.",
    dailyLeadDirect: "Ein Tag mit Gitoodo hat drei kurze Schritte:",
    daily3Direct:
      "Unter {allRepos} siehst du die offenen Issues und Pull Requests aller Repositorys; Suche und Filter grenzen sie ein.",
    overviewLeadDirect:
      "Der Überblick ist die Startseite: Die App öffnet mit ihm, und der erste Eintrag der Navigation, „Überblick“, führt jederzeit zurück (ebenso das Gitoodo-Logo oben). Er zeigt nur Statistik: {strip} der laufenden Woche mit dem Trend zur Vorwoche, {activity} der letzten zwölf Wochen und {achievements}. Einzelne Issues oder Repositories nennt er nicht.",
    overviewPrimaryDirect:
      "Eine Kachel führt höchstens zu einer gefilterten Liste: Die fehlschlagenden Checks öffnen {issues} gefiltert.",
    questionsLeadDirect:
      "Hier steht, was in deinen Repositorys auf deine Antwort wartet, nach Repository gruppiert: zuerst Fragen, dann Aufgaben.",
    boardLeadDirect:
      "Hier stehen alle Repositorys an einem Ort: offene Issues und Pull Requests mit ihrem Zustand, verteilt auf Unterseiten. Suche und Filter grenzen es auf Repositories, Zustände oder Labels ein.",
    reposLeadDirect:
      "Die Seitenleiste listet die Repositories deiner Konten. Ein Klick öffnet die Ansicht eines Repositorys mit seinen offenen Issues und Pull Requests.",
    settingsAutomationDirect:
      "Betriebsart: Hier schaltest du den Orchestrator ein, der deine Issues an KI-Coding-Agenten verteilt.",

    dailyTitle: "So arbeitest du mit Gitoodo",
    dailyLead: "Ein Tag mit Gitoodo hat vier kurze Schritte:",
    daily1:
      "Ein Blick in die Kopfzeile genügt: {ok}, oder wie viele Dinge dich brauchen. Ein Klick führt hin.",
    daily2:
      "Beantworte unter {questions} die Fragen der Agenten. Deine Antwort geht als Kommentar ans Issue, und die Arbeit läuft weiter.",
    daily3:
      "Lege neue Arbeit in der Ansicht eines Repositorys mit {newIssue} an oder plane sie im {chat}. Der Autopilot nimmt bereite Issues selbst auf.",
    daily4:
      "Unter jedem Repository in der Seitenleiste stehen seine laufenden Sitzungen. In der Ansicht des Repositorys ist jede eine Kachel; ein Klick vergrößert sie, und dort tippst du per Klick ins Terminal direkt hinein oder hältst an.",
    dailyRest:
      "Den Rest erledigt Gitoodo im Hintergrund. Die App muss dafür nicht offen sein; sie meldet sich, wenn etwas auf dich wartet.",

    overviewLead:
      "Der Überblick ist die Startseite: Die App öffnet mit ihm, und der erste Eintrag der Navigation, „Überblick“, führt jederzeit zurück (ebenso das Gitoodo-Logo oben). Er zeigt nur Statistik: {strip} der laufenden Woche mit dem Trend zur Vorwoche, die {utilisation} der Worker-Plätze, {activity} der letzten zwölf Wochen und {achievements}. Einzelne Issues oder Repositories nennt er nicht.",
    overviewPrimary:
      "Eine Kachel führt höchstens zu einer gefilterten Liste: fehlschlagende Checks und die Warteschlange öffnen {issues} gefiltert, die Worker-Plätze {sessions}, das Agent-Limit den {status}. Die Zahlen des Autopiloten zählen nur Repositories mit eingeschaltetem Autopiloten.",
    overviewQuiet:
      "{streak} zählt die Tage am Stück, an deren Ende keine Frage länger als einen Tag auf dich gewartet hat; ein einzelner verpasster Tag bricht sie nicht. {answerTime} ist der Median.",

    waitingLead:
      "Alles, was ohne dich nicht weitergeht, zählt zu {needsYou}. Fragen und Aufgaben warten in {questions}, fehlschlagende Checks unter {issues} mit dem Schnellfilter {checks}. Jeder Eintrag nennt seinen Grund.",
    waitingQuestion:
      "Ein Agent oder der Orchestrator fragt dich etwas, etwa nach einer Entscheidung oder einer Freigabe. Das Issue trägt dann das Label needs-human.",
    waitingQuestionFix:
      "So löst du es: Zeile öffnen, Antwort wählen oder schreiben und {send}. Danach geht die Arbeit von selbst weiter.",
    waitingOverdue:
      "Die Frage hat eine Frist, und die ist abgelaufen. Oft warten weitere Issues auf dieselbe Antwort.",
    waitingOverdueFix:
      "So löst du es: wie bei einer Frage antworten. Kannst du noch nicht entscheiden, stell sie unter {questions} zurück; sie kommt später wieder.",
    waitingChecks:
      "Ein Pull Request hat rote Checks, zum Beispiel weil Tests oder der Build fehlschlagen. So wird er nicht zusammengeführt.",
    waitingChecksFix:
      "So löst du es: {failing} öffnet den Lauf auf der Forge. Im Orchestrator-Modus versucht es der Dispatcher meist selbst noch einmal. Hängt das Issue nach drei Versuchen, entscheidest du: Fehler beheben, Issue schärfen oder schließen.",
    waitingResolver:
      "Bevor ein hängendes Issue bei dir landet, versucht der {resolver} es genau einmal: ein KI-Agent mit Vorrang vor neuen Issues, im Worktree und auf dem Branch des Issues. Er sucht die Ursache, behebt sie und liefert wie ein Worker; danach geht das Issue zurück in die Warteschlange. Klappt das nicht, stellt er dir eine Frage mit Ursache, Versuch und Empfehlung. Eine Anmeldung oder ein Zugriff, den nur du erteilen kannst, wird sofort zur Frage. Abschalten: {setting} in den Dispatcher-Einstellungen oder je Repository.",

    questionsLead:
      "Hier steht, was in Repositorys mit eingeschaltetem Autopiloten auf deine Antwort wartet, nach Repository gruppiert: zuerst Fragen, dann Aufgaben. Was in anderen Repositorys wartet, blendet der Hinweis am Listenende ein, dauerhaft ein Schalter in den Einstellungen.",
    questionsAnswer:
      "Öffne eine Frage, um sie zu beantworten. Bei Fragen im Gitoodo-Format wählst du eine Option; {recommendations} übernimmt die Vorschläge des Agenten.",
    questionsSnooze:
      "{snooze} blendet eine Frage für eine Stunde, bis morgen oder eine Woche aus. Der Hinweis danach bietet „Rückgängig“; zurückgestellte Fragen findest du am Ende der Liste unter „Zurückgestellt“.",
    questionsAi: "{aiPrompt} kopiert Frage und Kontext als Prompt für eine KI deiner Wahl.",
    questionsKeys: "Alle Tastaturkürzel zeigt {shortcuts} im Hilfe-Menü.",
    questionsApprovalsHeading: "Freigaben und vertrauenswürdige Autoren",
    questionsApprovals:
      "Issues und Pull Requests von Personen ohne Schreibrecht warten unter {list}, bis du entscheidest. Dein eigenes Konto, dein Worker-Konto und die Worker-Konten, mit denen Gitoodo früher geschrieben hat, sind automatisch vertrauenswürdig und warten nie.",
    questionsFollowUps:
      "Folge-Issues, die Worker vorschlagen, kommen direkt in die Warteschlange. Nur wenn ein Repository es verlangt, warten sie hier auf dein Ja: In seinen {repoSettings} unter {workers} schaltest du {approve} ein oder aus; ausgeschaltet laufen wartende Vorschläge weiter. Den Standard für alle Repositorys legst du unter {settings} › {dispatcher} fest.",
    questionsTrust:
      "{trust} an einer Freigabe lässt alles von dieser Person künftig ohne Rückfrage durch und trägt sie unter {settings} › {dispatcher} › {authors} ein; ihre wartenden Beiträge laufen ohne Antwort weiter. {undo} nimmt das sofort zurück, später entfernst du den Login dort.",

    boardLead:
      "Hier stehen alle Repositorys an einem Ort: jedes offene Issue mit Status, Score und dem Agenten, der daran arbeitet, verteilt auf Unterseiten. Suche und Filter grenzen es auf Repositories, Zustände oder Labels ein.",
    boardNew:
      "In der Ansicht eines Repositorys legt {newIssue} eine Aufgabe an: Du beschreibst sie, Gitoodo gibt ihr einen kurzen Titel und macht daraus ein bereites Issue, und der Autopilot arbeitet es ab.",
    boardSession: "{session} zeigt die laufende Sitzung eines Agenten im Terminal.",
    boardDiscuss: "{discuss} übergibt ein Issue an den Chat.",
    boardPause:
      "{pause} hält alles an: keine neue Arbeit, kein Zusammenführen. Laufende Agenten geben ihre Issues zurück in die Warteschlange.",

    chatLead:
      "Der Chat ist ein KI-Agent mit Zugriff auf Gitoodos Aufgabenbuch. Aus dem, was du beschreibst, entwirft er Issues, schärft sie, nennt den Stand und pausiert Repositories. Code schreibt er nicht, und er führt nichts zusammen.",
    chatProposal:
      "Auf deinen ausdrücklichen Wunsch sendet er Anweisungen direkt an laufende Sitzungen. Andere Änderungen schlägt er als Karten vor und führt sie erst nach deinem OK aus.",
    chatCommandsHeading: "Befehle",
    chatTriggers:
      "Tippe / für Befehle, # für Issues und Pull Requests und @ für Repositories und Dateien. Ein ? im leeren Feld zeigt alle Kürzel.",

    reposLead:
      "Die Seitenleiste listet die Repositories deiner Konten und unter jedem seine laufenden Sitzungen mit ihrem Zustand. Ein Klick öffnet die Ansicht eines Repositorys: oben die laufenden Sitzungen, darunter Issues und Pull Requests in Abarbeitungsreihenfolge.",
    reposGroups:
      "Mit {newGroup} ordnest du Repositories in eigene Gruppen. Ziehen oder M verschiebt ein Repository, Alt+Pfeil ordnet um, F2 benennt um. Was in keiner Gruppe liegt, steht unter {ungrouped}.",
    reposFilter:
      "{search} findet ein Repository nach Namen. {filters} grenzt nach Forge, Konto, Besitzer und Zustand ein, {sort} ändert die Reihenfolge.",
    reposStates:
      "Jedes Repository hat einen Schalter: Autopilot an (Gitoodo arbeitet seine Issues ab) oder pausiert (keine neue Sitzung startet, laufende enden normal; seine Fragen stehen in „Fragen an mich“ eingeklappt unter „weitere aus Repos ohne Autopilot“). Umschalten kannst du in der Seitenleiste und in den {settings} unter {accounts}.",
    reposSettings:
      "Was Gitoodo in einem Repository tut, steht in seinen {repoSettings}: über das Zahnrad im Kopf seiner Ansicht oder {menu} im Menü seiner Zeile. Die allgemeinen {settings} halten nur, was überall gleich ist, und die Standards für neue Repositorys. Jede Änderung wird sofort gespeichert.",
    reposLegend:
      "Vor jedem Issue und jedem Repository steht ein Zeichen für seinen Zustand; das Repository zeigt den dringendsten:",
    legendWaiting:
      "Magenta Kreis mit Fragezeichen: braucht dich, eine Frage oder Freigabe ist offen.",
    legendWorking: "Drehender Ring: ein Worker arbeitet gerade daran. Nur das dreht sich.",
    legendBlocked:
      "Kreis mit Querstrich: wartet auf ein anderes Issue, einen Worker-Rechner oder kommt nicht weiter. Der Tooltip nennt den Grund.",
    legendFailing: "Dreieck mit Ausrufezeichen: die Checks des Pull Requests schlagen fehl.",
    legendReview: "Raute: ein Pull Request ist offen.",
    legendClaimed: "Ring mit Punkt: ein Worker eines anderen Orchestrators hält das Issue.",
    legendReady: "Gestrichelter Ring: bereit, startet, sobald ein Platz frei ist.",
    legendDone: "Haken: ein Worker ist gerade fertig geworden; verschwindet nach einer Weile.",

    statusLead:
      "Das Symbol mit der Herzlinie oben rechts öffnet den {status}. Oben sagt ein Satz, ob alles läuft, mit denselben Worten wie die Kopfzeile; darunter steht für jeden Teil eine Zeile mit seinem Zustand. Hat ein Teil ein Problem, sagt seine Zeile, was es bedeutet, und bietet den einen Schritt an, der es behebt.",
    statusHint:
      "Braucht ein Teil dich unvermeidlich, etwa wegen eines abgelaufenen Tokens, steht der Hinweis mit der passenden Aktion am betroffenen Repository und unter {allRepos}, und du bekommst eine Benachrichtigung.",

    statusQuiet:
      "Über den Zeilen stehen Kennzahlen für das ganze System, etwa die Fehler und die störungsfreien Stunden der letzten 24 Stunden. Jede Zeile zeigt, was der Teil gerade tut und zuletzt getan hat, und einen Streifen mit einer Marke pro Stunde des letzten Tages. Er stammt aus den Protokollen der Hintergrunddienste und aus dem, was die App bei ihren Abfragen gesehen hat; leere Marken sind Stunden ohne Aufzeichnung.",
    leftoversPlace:
      "Reste, also Arbeit, die Gitoodo nicht selbst sichern kann, findest du unter {settings} › {storage}, beim automatischen Aufräumen.",
    labelsTitle: "Status-Labels und Ablauf",
    labelsLead:
      "Der Orchestrator führt jedes Issue über Labels auf der Forge. Jede Label-Gruppe gehört genau einem Dienst, nur er setzt sie.",
    labelsReady: "Darf bearbeitet werden. Der Dispatcher nimmt es in die Warteschlange.",
    labelsBlocked:
      "Wartet auf ein anderes offenes Issue. Ist das geschlossen, wird es wieder bereit.",
    labelsClarify:
      "Etwas widerspricht sich, etwa Abhängigkeiten oder der Bezug eines Pull Requests. Ein Agent versucht, es zu klären.",
    labelsProgress: "Ein Agent arbeitet daran.",
    labelsReview: "Der Pull Request ist offen und wartet auf grüne Checks.",
    labelsHuman: "Braucht dich: eine Frage oder Freigabe ist offen.",
    labelsStalled: "Auch nach drei Versuchen schlägt es fehl und wartet auf deine Entscheidung.",
    labelsFlow:
      "Der übliche Weg: bereit, in Arbeit, im Review, zusammengeführt. Fragen, Abhängigkeiten und Fehler zweigen ab und kehren zurück, sobald sie gelöst sind.",
    labelsPriority:
      "priority:p0 bis p3 legt die Reihenfolge fest, p0 kommt sofort dran. Eigene Label-Namen ordnest du in den {settings} zu.",

    servicesTitle: "Klassifizierer, Dispatcher und Worker",
    servicesLead:
      "Im Orchestrator-Modus arbeiten eigene Dienste im Hintergrund. Sie laufen auch weiter, wenn die App geschlossen ist.",
    servicesClassifier:
      "Liest Issues und Pull Requests, setzt Bereitschaft und Abhängigkeiten, erkennt deine Antworten und plant Releases.",
    servicesDispatcher:
      "Verteilt bereite Issues an Worker, achtet auf Grenzen und hängende Sitzungen und führt grüne Pull Requests zusammen.",
    servicesTriage:
      "Schätzt jedes neue Issue mit dem kleinsten Modell ein: Typ, Priorität, Größe, Abhängigkeiten. Fehlt etwas, fragt sie nach. „Aus“ heißt: in keinem Repository eingeschaltet.",
    servicesWorkers:
      "Ein Coding-Agent je Issue, in einer eigenen Arbeitskopie. Er liefert einen Pull Request und endet.",
    servicesKeychain:
      "Deine Forge-Tokens liegen nur im Schlüsselbund des Systems, nie in Dateien. Die App und ihre Hintergrunddienste lesen sie ohne Rückfrage, auch nach Updates. Nur falls macOS doch nachfragt (etwa nach einem Wechsel zwischen App-Store- und Direktversion): {grant} und dann „Immer erlauben“ wählen.",
    servicesSetup:
      "Eingerichtet werden die Dienste in den {settings} unter {automation}. Antwortet einer nicht, zeigt es der {status}.",

    mergeTitle: "Merge-Kontrolle",
    releasesTitle: "Releases",
    mergeLead:
      "Der Orchestrator führt einen Pull Request zusammen, sobald alle Checks grün sind. Den Standard-Merge-Stil stellst du in den {settings} unter {automation} ein, einen eigenen pro Repository in den {repoSettings}; das Repository muss ihn erlauben.",
    mergeHold: "{hold}: Der Pull Request wartet, bis du ihn freigibst.",
    mergeVeto: "{veto}: Er wird nie automatisch zusammengeführt, und das Issue wartet auf dich.",
    mergeRelease: "{release} hebt beides wieder auf.",
    mergeLimit:
      "Eine automatische Zusammenführung, die auf der Forge schon eingeschaltet ist, lässt sich nur dort stoppen.",
    releaseLead:
      "Ein Release ist ein Ziel pro Repository: welche Issues fertig sein müssen, bevor du veröffentlichst. Der Autopilot arbeitet sie zuerst ab, samt allem, wovon sie abhängen. Auf der Forge ist ein Release ein Meilenstein mit einer Version als Titel; ohne ihn sammelt das Label release:next das nächste Release.",
    releasePlan:
      "{new} am Repository legt ein Release an und schlägt seine Version vor. Mit der Fahne an einer Issue-Zeile oder im Issue nimmst du es ins nächste, ein späteres oder kein Release.",
    releaseFocus:
      "Neben dem Release wählst du, woran der Autopilot arbeitet: nur am nächsten Release (Standard), nur an einem bestimmten oder an allen Issues. Was ein Release braucht, gehört immer dazu.",
    releaseManage:
      "Das Menü am Release bearbeitet Version, Datum und Beschreibung, schließt oder entfernt es. Unter „N geschlossen“ am Repository stehen seine geschlossenen Releases; „Wieder öffnen“ holt eins zurück.",
    releaseSettings:
      "In den {settings} am Repository wählst du einmal eine Vorlage und passt sie an: wie die Version weiterzählt, welche Regeln Issues zuordnen oder vorschlagen, welche Schritte beim Abschließen laufen und was die Release-Sitzung tun soll.",
    releaseSession:
      "Eine {session} gibt einem Coding-Agenten oder einem Terminal Version, Issues und Notes, um das Release vorzubereiten.",
    releaseComplete:
      "{complete} zeigt zuerst den Plan: wohin offene Issues gehen und jeden Schritt, die nicht umkehrbaren markiert. Erst deine Bestätigung führt ihn aus; ein fehlgeschlagener Schritt lässt sich wiederholen oder überspringen.",
    releaseCommands:
      "Befehlsschritte führen Skripte aus, die dein Repository mitbringt (etwa unter scripts/release/), in deiner lokalen Arbeitskopie und ohne Token.",
    releaseDue:
      "Das Fälligkeitsdatum ist ein Entscheidungspunkt: Gitoodo fragt, ob du veröffentlichst, verschiebst oder verlängerst. Es wird nie automatisch etwas gestrichen.",
    releaseOptional: "Ob ein Repository Releases plant, legst du auf seiner Detailseite fest.",
    releaseRights:
      "Bevor etwas geschrieben wird, prüft Gitoodo, ob der Token die Rechte für die Schritte hat (Releases und Issues ändern, Tags und Releases anlegen). Fehlt eines, nennt der Plan es und ändert nichts.",

    settingsLead:
      "Das Zahnrad oben rechts öffnet die Einstellungen. {search} findet jede Einstellung nach Stichwort.",

    troubleTitle: "Fehlerbehebung",
    troubleLead:
      "Gitoodo meldet Probleme dort, wo sie auftreten: als Leiste unter der Kopfzeile oder im {status}. {fix} führt direkt zur passenden Einstellung.",
    troubleToken:
      "Erstelle ein neues Token und füge es unter „Token ersetzen …“ am Konto ein. Der Dialog zeigt, welche Rechte es braucht.",
    troubleKeychain: "Wähle {grant}. Falls macOS nachfragt, bestätige mit „Immer erlauben“.",
    troubleNetwork:
      "Prüfe Netz, VPN und die Adresse der Forge. Gitoodo versucht es von selbst wieder.",
    troubleRate: "Die Forge bremst. Warte ein paar Minuten; der nächste Abgleich holt alles nach.",
    troubleAgent:
      "Melde dich im Terminal neu beim Coding-Agenten an. Danach startet der Dispatcher wieder Worker.",
    troubleService: "{restart} im Status hilft meistens. Sonst starte die App neu.",
    troubleMore: "Hilft nichts davon: {log} zeigt Details, und mit {feedback} erreichst du uns.",
    overviewAchievements:
      "{achievements} bleiben ruhig: die {streak}, die beste Woche und der beste Tag der gelesenen Wochen und der erreichte Merge-Meilenstein. Es erscheint nur, was erreicht ist.",
    boardQuick:
      "Schnellfilter über der Liste zeigen mit einem Klick, worauf es ankommt: {held}, {checks}, {blocked}, {stalled} und {next}. Jeder nennt seine Anzahl und erscheint nur, wenn er etwas findet; ein zweiter Klick hebt ihn auf.",
    boardDone:
      "Am Ende jedes Repositorys steht die Gruppe {done}, zugeklappt: die zuletzt geschlossenen Issues, neueste zuerst, mit Datum, „nicht geplant“, wo die Forge es vermerkt, und dem Pull Request, der sie geschlossen hat. Gelesen wird erst beim Aufklappen, {more} holt ältere. Der Schnellfilter {quick} zeigt die in dieser Woche erledigten; mit {include} durchsuchen Suche und Labels auch die erledigten.",
    mergeWhere:
      "Einen Pull Request hältst du in seiner Zeile unter {issues} mit {gate} an oder legst ein Veto ein. Der Schnellfilter {held} sammelt alle angehaltenen und abgelehnten Pull Requests an einem Ort, mit der Schaltfläche zum Freigeben.",
    statusActivity:
      "Jeder Schreibzugriff des Orchestrators auf die Forge, neueste zuerst: welches Issue oder welcher Pull Request, was geschrieben wurde und warum, OK oder fehlgeschlagen. Es lädt erst, wenn du es öffnest.",
  },
  en: {
    title: "Help center",
    close: "Close help",
    search: "Search help",
    empty: "No topic matches “{query}”.",
    topics: "Topics",
    allTopics: "All topics",
    about: "Help on {topic}",
    tourStart: "Start the tour",
    docsLink: "Full documentation",
    docsLinkHint: "Opens the online documentation for this topic in the browser",

    introTitle: "What is Gitoodo?",
    introLead:
      "Gitoodo is an orchestrator for AI coding agents. The work lives in issues on your forge: you write them yourself, or you describe your goal in the chat and have them created. Gitoodo hands them to agents, and they deliver pull requests.",
    introLedger:
      "The forge stays the single source of truth: labels, comments and pull requests always show who works on what. You only step in when a question, an approval or a failure waits for you.",
    introStep1:
      "An issue comes in: you write it yourself on the forge or with {newIssue} in a repository's view, or the {chat} drafts it from your goal and creates it after your OK. A worker can also propose a follow-up issue for work outside its own; it goes straight into the queue unless a repository asks for your approval.",
    introStep2: "The classifier checks it and marks it ready.",
    introStep3:
      "The dispatcher starts an agent. It works in its own working copy and opens a pull request.",
    introStep4: "Once every check is green, Gitoodo merges the pull request and closes the issue.",
    introDirectHeading: "Without the orchestrator",
    introDirect:
      "Without the orchestrator (direct mode, also the store version) Gitoodo starts no agents. {allRepos} shows the open issues and pull requests of all your repositories and accounts, {questions} what waits for your answer, with a counter and notifications. Switch the mode in {settings} under {automation}.",
    introLeadDirect:
      "Gitoodo shows the work of all your repositories and accounts in one place and speaks up when something waits for you. The work lives in issues and pull requests on your forge.",
    dailyLeadDirect: "A day with Gitoodo has three short steps:",
    daily3Direct:
      "{allRepos} shows the open issues and pull requests of every repository; search and filters narrow them down.",
    overviewLeadDirect:
      "The overview is the start page: the app opens with it, and the first navigation entry, “Overview”, brings you back at any time (as does the Gitoodo logo at the top). It shows statistics only: {strip} of the current week with the trend against the week before, {activity} of the last twelve weeks and {achievements}. It names no single issue or repository.",
    overviewPrimaryDirect:
      "A tile leads at most to a filtered list: the failing checks open {issues} filtered.",
    questionsLeadDirect:
      "Here is what waits for your answer in your repositories, grouped by repository: questions first, then tasks.",
    boardLeadDirect:
      "Every repository in one place: open issues and pull requests with their state, spread over subpages. Search and filters narrow it down to repositories, states or labels.",
    reposLeadDirect:
      "The sidebar lists the repositories of your accounts. A click opens a repository's view with its open issues and pull requests.",
    settingsAutomationDirect:
      "Mode: here you switch on the orchestrator, which hands your issues to AI coding agents.",

    dailyTitle: "How to work with Gitoodo",
    dailyLead: "A day with Gitoodo has four short steps:",
    daily1:
      "A glance at the header is enough: {ok}, or how many things need you. A click takes you there.",
    daily2:
      "Answer the agents' questions in {questions}. Your answer goes to the issue as a comment, and the work carries on.",
    daily3:
      "Add new work with {newIssue} in a repository's view or plan it in the {chat}. The autopilot picks up ready issues itself.",
    daily4:
      "Under each repository in the sidebar are its running sessions. In the repository's view each one is a tile; a click enlarges it, and there you click into the terminal to type straight into it, or pause.",
    dailyRest:
      "Gitoodo does the rest in the background. The app does not need to stay open; it tells you when something waits for you.",

    overviewLead:
      "The overview is the start page: the app opens on it, and the first navigation entry, “Overview”, leads back to it at any time (so does the Gitoodo logo at the top). It holds statistics only: {strip} of the running week with the trend against last week, {utilisation} of the worker slots, {activity} of the last twelve weeks and {achievements}. It names no single issue or repository.",
    overviewPrimary:
      "A tile leads at most to a filtered list: failing checks and the queue open {issues} filtered, the worker slots {sessions}, the agent limit the {status}. The autopilot figures count only repositories with the autopilot on.",
    overviewQuiet:
      "{streak} counts the days in a row that ended with no question waiting on you for more than a day; a single missed day does not break it. {answerTime} is the median.",

    waitingLead:
      "Everything that cannot move on without you counts towards {needsYou}. Questions and tasks wait in {questions}, failing checks under {issues} with the quick filter {checks}. Each one names its reason.",
    waitingQuestion:
      "An agent or the orchestrator asks you something, such as a decision or an approval. The issue then carries the needs-human label.",
    waitingQuestionFix:
      "How to resolve it: open the row, pick or write an answer and {send}. The work then carries on by itself.",
    waitingOverdue:
      "The question has a deadline, and it has passed. Often other issues wait for the same answer.",
    waitingOverdueFix:
      "How to resolve it: answer it like any question. If you cannot decide yet, snooze it in {questions}; it comes back later.",
    waitingChecks:
      "A pull request has failing checks, for example because tests or the build fail. It is not merged like this.",
    waitingChecksFix:
      "How to resolve it: {failing} opens the run on the forge. In orchestrator mode the dispatcher usually tries again itself. If the issue is stuck after three attempts, you decide: fix the failure, sharpen the issue or close it.",
    waitingResolver:
      "Before a stuck issue reaches you, the {resolver} tries it exactly once: an AI agent ahead of new issues, in the issue's worktree and branch. It finds the cause, fixes it and delivers like a worker; the issue then goes back into the queue. If that does not work, it asks you a question with the cause, what it tried and a recommendation. A sign-in or access only you can grant becomes a question right away. To switch it off: {setting} in the dispatcher settings or per repository.",

    questionsLead:
      "What waits for your answer in repositories with the autopilot on, grouped by repository: questions first, then tasks. The note at the end of the list shows what waits in other repositories; a switch in the settings shows it for good.",
    questionsAnswer:
      "Open a question to answer it. For questions in the Gitoodo format you pick an option; {recommendations} takes the agent's suggestions.",
    questionsSnooze:
      "{snooze} hides a question for an hour, until tomorrow or for a week. The note that follows offers “Undo”; snoozed questions wait at the end of the list under “Snoozed”.",
    questionsAi:
      "{aiPrompt} copies the question and its context as a prompt for an AI of your choice.",
    questionsKeys: "{shortcuts} in the help menu lists every keyboard shortcut.",
    questionsApprovalsHeading: "Approvals and trusted authors",
    questionsApprovals:
      "Issues and pull requests by people without write access wait under {list} until you decide. Your own account, your worker account and the worker accounts Gitoodo wrote with before are trusted automatically and never wait.",
    questionsFollowUps:
      "Follow-up issues that workers propose go straight into the queue. Only when a repository asks for it do they wait here for your yes: in its {repoSettings} under {workers} you switch {approve} on or off; switched off, waiting proposals go ahead. The default for all repositories is under {settings} › {dispatcher}.",
    questionsTrust:
      "{trust} on an approval lets everything by that person through from now on and adds them under {settings} › {dispatcher} › {authors}; their waiting contributions go ahead without an answer. {undo} takes it back right away; later you remove the login there.",

    boardLead:
      "All repositories in one place: every open issue with its status, score and the agent working on it, split into subpages. Search and filters narrow it to repositories, states or labels.",
    boardNew:
      "In a repository's view, {newIssue} adds a task: you describe it, Gitoodo gives it a short title and turns it into a ready issue, and the autopilot works on it.",
    boardSession: "{session} shows an agent's running session in a terminal.",
    boardDiscuss: "{discuss} hands an issue to the chat.",
    boardPause:
      "{pause} stops everything: no new work, no merges. Running agents return their issues to the queue.",

    chatLead:
      "The chat is an AI agent with access to Gitoodo's ledger. It drafts issues from what you describe, sharpens them, reports where things stand and pauses repositories. It does not write code and merges nothing.",
    chatProposal:
      "When you explicitly ask, it sends instructions directly to running sessions. It proposes other changes as cards and applies them only after your OK.",
    chatCommandsHeading: "Commands",
    chatTriggers:
      "Type / for commands, # for issues and pull requests and @ for repositories and files. A ? in the empty field shows every shortcut.",

    reposLead:
      "The sidebar lists the repositories of your accounts and, under each, its running sessions with their state. A click opens a repository's view: running sessions on top, issues and pull requests in work order below.",
    reposGroups:
      "{newGroup} sorts repositories into your own groups. Drag or press M to move a repository, Alt+Arrow to reorder, F2 to rename. Anything outside a group sits under {ungrouped}.",
    reposFilter:
      "{search} finds a repository by name. {filters} narrows by forge, account, owner and state, {sort} changes the order.",
    reposStates:
      "Each repository has one switch: autopilot on (Gitoodo works through its issues) or paused (no new session starts, running ones finish normally; its questions sit folded in “Asked of me” under “more from repos without autopilot”). Switch it in the sidebar and in {settings} under {accounts}.",
    reposSettings:
      "What Gitoodo does in a repository is in its {repoSettings}: the gear in its view's header, or {menu} in the menu of its row. The app {settings} keep only what is the same everywhere and the defaults for new repositories. Every change saves at once.",
    reposLegend:
      "Every issue and repository shows a mark for its state; a repository shows its most urgent one:",
    legendWaiting:
      "Magenta circle with a question mark: needs you, a question or approval is open.",
    legendWorking: "Turning ring: a worker is working on it right now. Nothing else turns.",
    legendBlocked:
      "Circle with a bar: waits for another issue or a worker machine, or stalled. The tooltip names the reason.",
    legendFailing: "Triangle with an exclamation mark: the pull request's checks fail.",
    legendReview: "Diamond: a pull request is open.",
    legendClaimed: "Ring with a dot: a worker of another orchestrator holds the issue.",
    legendReady: "Dashed ring: ready, starts as soon as a slot is free.",
    legendDone: "Check mark: a worker just finished; it goes away after a while.",

    statusLead:
      "The pulse icon at the top right opens the {status}. One sentence on top says whether everything runs, in the same words as the header; below it, each part has one line with its state. A part with a problem says what it means and offers the one step that fixes it.",
    statusHint:
      "When a part truly needs you, for example because a token expired, the note with the fitting action sits at the affected repository and in {allRepos}, and you get a notification.",

    statusQuiet:
      "Above the lines, key figures cover the whole system, such as the errors and the trouble-free hours of the last 24 hours. Each line shows what the part does now and did last, and a strip with one mark per hour of the last day. It comes from the background services' records and from what the app saw at its reads; empty marks are hours without a record.",
    leftoversPlace:
      "Leftovers, work Gitoodo cannot save by itself, are in {settings} › {storage}, with the automatic cleanup.",
    labelsTitle: "Status labels and workflow",
    labelsLead:
      "The orchestrator steers every issue through labels on the forge. Each label group belongs to exactly one service, and only that service sets it.",
    labelsReady: "May be worked on. The dispatcher puts it in the queue.",
    labelsBlocked: "Waits for another open issue. Once that is closed, it becomes ready again.",
    labelsClarify:
      "Something contradicts itself, such as dependencies or a pull request's link. An agent tries to clear it up.",
    labelsProgress: "An agent is working on it.",
    labelsReview: "The pull request is open and waits for green checks.",
    labelsHuman: "Needs you: a question or approval is open.",
    labelsStalled: "It still fails after three attempts and waits for your decision.",
    labelsFlow:
      "The usual path: ready, in progress, in review, merged. Questions, dependencies and failures branch off and come back once resolved.",
    labelsPriority:
      "priority:p0 to p3 sets the order, p0 goes first. Map your own label names in {settings}.",

    servicesTitle: "Classifier, dispatcher and workers",
    servicesLead:
      "In orchestrator mode, dedicated services work in the background. They keep running when the app is closed.",
    servicesClassifier:
      "Reads issues and pull requests, sets readiness and dependencies, detects your answers and plans releases.",
    servicesDispatcher:
      "Hands ready issues to workers, watches limits and stuck sessions and merges green pull requests.",
    servicesTriage:
      'Assesses each new issue with the smallest model: type, priority, size, dependencies. If something is missing, it asks. "Off" means it is switched on in no repository.',
    servicesWorkers:
      "One coding agent per issue, in its own working copy. It delivers a pull request and ends.",
    servicesKeychain:
      "Your forge tokens live only in the system keychain, never in files. The app and its background services read them without a question, also after updates. Only if macOS asks anyway (for example after switching between the App Store version and the direct download): choose {grant}, then “Always Allow”.",
    servicesSetup:
      "Set the services up in {settings} under {automation}. If one does not answer, the {status} shows it.",

    mergeTitle: "Merge control",
    releasesTitle: "Releases",
    mergeLead:
      "The orchestrator merges a pull request once every check is green. Choose the default merge style in {settings} under {automation}, or a repository's own in its {repoSettings}; the repository must allow it.",
    mergeHold: "{hold}: the pull request waits until you release it.",
    mergeVeto: "{veto}: it is never merged automatically, and the issue waits for you.",
    mergeRelease: "{release} lifts either one.",
    mergeLimit: "Auto-merge that is already switched on at the forge can only be stopped there.",
    releaseLead:
      "A release is one goal per repository: which issues must be done before you publish. The autopilot works on them first, along with everything they depend on. On the forge a release is a milestone with a version as its title; without one, the label release:next collects the next release.",
    releasePlan:
      "{new} on the repository creates a release and suggests its version. The flag on an issue row or in the issue puts the issue into the next release, a later one or none.",
    releaseFocus:
      "Beside the release, choose what the autopilot works on: only the next release (the default), only one chosen release, or all issues. Whatever a release needs always belongs to it.",
    releaseManage:
      'The release\'s menu edits its version, date and description, closes or removes it. Under "N closed" on the repository are its closed releases; "Reopen" brings one back.',
    releaseSettings:
      "In the {settings} of the repository, pick a template once and adjust it: how the version counts up, which rules assign or suggest issues, which steps run on completion and what the release session should do.",
    releaseSession:
      "A {session} hands a coding agent or a terminal the version, issues and notes to prepare the release.",
    releaseComplete:
      "{complete} shows the plan first: where open issues go and every step, the irreversible ones marked. Only your confirmation runs it; a failed step can be retried or skipped.",
    releaseCommands:
      "Command steps run scripts your repository provides (for example under scripts/release/), in your local working copy and without a token.",
    releaseDue:
      "The due date is a decision point: Gitoodo asks whether you release, move or extend. Nothing is ever cut automatically.",
    releaseOptional: "Whether a repository plans releases is set on its detail page.",
    releaseRights:
      "Before anything is written, Gitoodo checks that the token has the rights the steps need (change releases and issues, create tags and releases). If one is missing, the plan names it and changes nothing.",

    settingsLead:
      "The gear at the top right opens the settings. {search} finds any setting by keyword.",

    troubleTitle: "Troubleshooting",
    troubleLead:
      "Gitoodo reports problems where they happen: as a bar below the header or in the {status}. {fix} goes straight to the right setting.",
    troubleToken:
      "Create a new token and paste it in “Replace token …” on the account. The dialog shows which permissions it needs.",
    troubleKeychain: "Choose {grant}. If macOS asks, confirm with “Always Allow”.",
    troubleNetwork: "Check the network, VPN and the forge address. Gitoodo tries again by itself.",
    troubleRate: "The forge is throttling. Wait a few minutes; the next sync catches up.",
    troubleAgent:
      "Sign in to the coding agent again in a terminal. The dispatcher then starts workers again.",
    troubleService: "{restart} in the status usually helps. Otherwise restart the app.",
    troubleMore: "If nothing helps: {log} shows details, and {feedback} reaches us.",
    overviewAchievements:
      "{achievements} stay calm: the {streak}, the best week and day of the weeks read and the merge milestone reached. Only what was reached shows.",
    boardQuick:
      "Quick filters above the list show what matters with one click: {held}, {checks}, {blocked}, {stalled} and {next}. Each shows its count and appears only when it finds something; a second click clears it.",
    boardDone:
      "Each repository ends with the group {done}, collapsed: the recently closed issues, newest first, with their date, “not planned” where the forge records it, and the pull request that closed them. They are read only when you expand it; {more} fetches older ones. The quick filter {quick} shows those done this week; with {include}, search and labels cover the done ones too.",
    mergeWhere:
      "Hold or veto a pull request on its row under {issues} with {gate}. The quick filter {held} gathers every held or vetoed pull request in one place, with the button to release it.",
    statusActivity:
      "Every write of the orchestrator to the forge, newest first: which issue or pull request, what was written and why, OK or failed. It loads only when you open it.",
  },
});

type Texts = Translation["guide"];

export const guideZhHans: Texts = {
  title: "帮助中心",
  close: "关闭帮助",
  search: "搜索帮助",
  empty: "没有与“{query}”匹配的主题。",
  topics: "主题",
  allTopics: "全部主题",
  about: "关于{topic}的帮助",
  tourStart: "开始入门导览",
  docsLink: "完整文档",
  docsLinkHint: "在浏览器中打开此主题的在线文档",

  introTitle: "Gitoodo 是什么？",
  introLead:
    "Gitoodo 是 AI 编程智能体的编排器。工作写在你代码托管平台上的 Issue 里：你可以自己编写，也可以在对话中描述目标，让它为你创建。Gitoodo 把它们分派给智能体，智能体交付拉取请求。",
  introLedger:
    "代码托管平台始终是唯一的事实来源：标签、评论和拉取请求随时显示谁在做什么。只有当问题、审批或故障在等你时，你才需要介入。",
  introStep1:
    "Issue 的产生：你可以在 Forge 上或在 Repo 视图中用{newIssue}自己编写，也可以让{chat}根据你的目标起草，并在你确认后创建。Worker 也可以为其 Issue 之外的工作提议后续 Issue；它会直接进入队列，除非 Repo 要求你先批准。",
  introStep2: "分类器检查它并标记为就绪。",
  introStep3: "调度器启动一个智能体。它在自己的工作副本中工作，并打开一个拉取请求。",
  introStep4: "所有检查通过后，Gitoodo 合并拉取请求并关闭 Issue。",
  introDirectHeading: "没有编排器时",
  introDirect:
    "没有编排器时（直接模式，商店版本也是如此），Gitoodo 不会启动智能体。{allRepos}显示你所有 Repo 和账户中未关闭的 Issue 和拉取请求，{questions}显示等你回答的事项，并提供计数和通知。在{settings}的{automation}中切换模式。",
  introLeadDirect:
    "Gitoodo 把你所有 Repo 和账户中的工作集中在一处，有事项等你时会通知你。工作写在你代码托管平台上的 Issue 和拉取请求里。",
  dailyLeadDirect: "使用 Gitoodo 的一天只有三个简短步骤：",
  daily3Direct: "在{allRepos}中查看所有 Repo 未关闭的 Issue 和拉取请求；搜索和筛选可缩小范围。",
  overviewLeadDirect:
    "概览是首页：应用启动时显示它，随时点击导航中的第一项“概览”（或顶部的 Gitoodo 标志）即可返回。它只显示统计：本周的{strip}及与上周相比的趋势、最近十二周的{activity}以及{achievements}。它不列出单个 Issue 或 Repo。",
  overviewPrimaryDirect: "磁贴最多通向一个筛选后的列表：失败的检查会打开筛选后的{issues}。",
  questionsLeadDirect: "这里列出你的 Repo 中等你回答的事项，按 Repo 分组：先是问题，然后是任务。",
  boardLeadDirect:
    "所有 Repo 集中在一处：未关闭的 Issue 和拉取请求及其状态，分布在各个子页面中。搜索和筛选可按 Repo、状态或标签缩小范围。",
  reposLeadDirect:
    "侧边栏列出你账户中的 Repo。点击即可打开 Repo 视图，其中显示它未关闭的 Issue 和拉取请求。",
  settingsAutomationDirect: "模式：在这里开启编排器，它会把你的 Issue 分派给 AI 编程智能体。",

  dailyTitle: "如何使用 Gitoodo",
  dailyLead: "使用 Gitoodo 的一天只有四个简短步骤：",
  daily1: "看一眼标题栏就够了：{ok}，或者有多少事项需要你。点击即可前往。",
  daily2: "在{questions}中回答智能体的问题。你的回答会作为评论发到 Issue 上，工作随即继续。",
  daily3:
    "在 Repo 视图中用{newIssue}添加新工作，或在{chat}中规划。自动驾驶会自行接手就绪的 Issue。",
  daily4:
    "侧边栏中每个 Repo 下方列出其正在运行的会话。在 Repo 视图中每个会话是一个磁贴；点击即可放大，你可以在那里点击终端直接输入，或暂停。",
  dailyRest: "其余的事 Gitoodo 在后台完成。应用无需保持打开；有事等你时它会通知你。",

  overviewLead:
    "概览是首页：应用启动时显示它，随时点击导航中的第一项“概览”（或顶部的 Gitoodo 标志）即可返回。它只显示统计：本周的{strip}及与上周相比的趋势、工作槽位的{utilisation}、最近十二周的{activity}以及{achievements}。它不列出单个 Issue 或 Repo。",
  overviewPrimary:
    "磁贴最多通向一个筛选后的列表：失败的检查和队列打开筛选后的{issues}，工作槽位打开{sessions}，智能体限额打开{status}。自动驾驶的数字只计算开启了自动驾驶的 Repo。",
  overviewQuiet:
    "{streak}统计连续多少天结束时没有问你的问题等待超过一天；单独错过一天不会中断。{answerTime}是中位数。",

  waitingLead:
    "没有你就无法继续的一切都计入{needsYou}。问题和任务在{questions}中等待，失败的检查在{issues}中通过快速筛选{checks}查看。每一项都写明了原因。",
  waitingQuestion:
    "智能体或编排器在问你，例如需要你做决定或审批。此时该 Issue 带有 needs-human 标签。",
  waitingQuestionFix: "解决方法：打开这一行，选择或写下回答，然后{send}。之后工作会自动继续。",
  waitingOverdue: "这个问题有截止时间，而且已经过期。常常还有其他 Issue 在等同一个回答。",
  waitingOverdueFix:
    "解决方法：像普通问题一样回答。如果还无法决定，就在{questions}中稍后提醒；它稍后会再次出现。",
  waitingChecks: "某个拉取请求的检查失败了，例如测试或构建失败。这样它不会被合并。",
  waitingChecksFix:
    "解决方法：{failing}会在代码托管平台上打开该运行记录。在编排器模式下，调度器通常会自行重试。若三次尝试后 Issue 仍卡住，由你决定：修复故障、细化 Issue 或关闭它。",
  waitingResolver:
    "卡住的 Issue 交到你手上之前，{resolver} 会恰好尝试一次：一个 AI 代理，优先于新 Issue，在该 Issue 的工作树和分支上工作。它查找原因、修复并像 Worker 一样交付；之后 Issue 回到队列。如果不成功，它会向你提问，说明原因、尝试过什么并给出建议。只有你能完成的登录或授权会立即变成提问。关闭方式：调度器设置或每个 Repo 中的{setting}。",

  questionsLead:
    "这里列出开启自动驾驶的 Repo 中等你回答的事项，按 Repo 分组：先是问题，然后是任务。列表末尾的提示可显示其他 Repo 中等待的事项；设置中的开关可让它们一直显示。",
  questionsAnswer:
    "打开一个问题来回答。对于 Gitoodo 格式的问题，你只需选择一个选项；{recommendations}会采用智能体的建议。",
  questionsSnooze:
    "{snooze}可将问题隐藏一小时、到明天或一周。随后的提示可“撤销”；已推迟的问题在列表末尾的“已推迟”中。",
  questionsAi: "{aiPrompt}会把问题及其上下文复制为提示词，供你选择的 AI 使用。",
  questionsKeys: "帮助菜单中的{shortcuts}列出了所有快捷键。",
  questionsApprovalsHeading: "批准与受信任的作者",
  questionsApprovals:
    "没有写入权限的人提交的 Issue 和拉取请求会在{list}下等待，直到你做出决定。你自己的账户、你的 Worker 账户以及 Gitoodo 以前用来写入的 Worker 账户都会自动受信任，永远不必等待。",
  questionsFollowUps:
    "Worker 提议的后续 Issue 会直接进入队列。只有 Repo 要求时，它们才会在这里等待你的同意：在该 Repo 的{repoSettings}中的{workers}下开启或关闭{approve}；关闭后，正在等待的提议会继续进行。所有 Repo 的默认值在{settings} › {dispatcher}中设置。",
  questionsTrust:
    "在批准上点击{trust}，今后此人的所有内容都会直接通过，并被添加到{settings} › {dispatcher} › {authors}中；其正在等待的贡献无需回答即可继续。{undo}可以立即撤回；之后可在那里移除该登录名。",

  boardLead:
    "所有 Repo 集中在一处：每个未关闭的 Issue 及其状态、评分和正在处理它的智能体，分布在各个子页面中。搜索和筛选可按 Repo、状态或标签缩小范围。",
  boardNew:
    "在 Repo 视图中，{newIssue}可添加任务：你只需描述它，Gitoodo 会为它起一个简短的标题并把它变成就绪的 Issue，由自动驾驶处理。",
  boardSession: "{session}在终端中显示智能体正在运行的会话。",
  boardDiscuss: "{discuss}把 Issue 交给对话。",
  boardPause:
    "{pause}会停止一切：不开始新工作，也不合并。正在运行的智能体会把 Issue 交还到队列中。",

  chatLead:
    "对话是一个可访问 Gitoodo 任务账本的 AI 智能体。它根据你的描述起草 Issue、细化 Issue、报告进展、暂停 Repo。它不写代码，也不合并任何内容。",
  chatProposal:
    "当你明确要求时，它会直接向正在运行的会话发送指令。其他更改会以卡片形式提出，经你确认后才会执行。",
  chatCommandsHeading: "命令",
  chatTriggers:
    "输入 / 查看命令，# 查看 Issue 和拉取请求，@ 查看 Repo 和文件。在空输入框中输入 ? 可显示所有快捷方式。",

  reposLead:
    "侧边栏列出你账户中的 Repo，并在每个 Repo 下方显示其正在运行的会话及状态。点击即可打开 Repo 视图：上方是正在运行的会话，下方是按处理顺序排列的 Issue 和拉取请求。",
  reposGroups:
    "{newGroup}可将 Repo 整理到你自己的分组中。拖动或按 M 移动 Repo，Alt+方向键调整顺序，F2 重命名。不在任何分组中的 Repo 位于{ungrouped}下。",
  reposFilter:
    "{search}按名称查找 Repo。{filters}可按代码托管平台、账户、所有者和状态缩小范围，{sort}可更改顺序。",
  reposStates:
    "每个 Repo 只有一个开关：自动驾驶开启（Gitoodo 处理其 Issue）或暂停（不再启动新会话，进行中的会话照常完成；其问题折叠在“问我的”中的“来自未开启自动驾驶的 Repo”下）。可在侧边栏以及{settings}的{accounts}中切换。",
  reposSettings:
    "Gitoodo 在某个 Repo 中做什么，都在它的{repoSettings}里：点击 Repo 视图标题栏中的齿轮，或其所在行菜单中的{menu}。应用的{settings}只保留各处相同的内容以及新 Repo 的默认值。每项更改都会立即保存。",
  reposLegend: "每个 Issue 和 Repo 前都有一个表示状态的标记；Repo 显示其中最紧急的一个：",
  legendWaiting: "带问号的品红色圆圈：需要你，有问题或审批待处理。",
  legendWorking: "旋转的圆环：有 Worker 正在处理它。只有它会旋转。",
  legendBlocked: "带横杠的圆圈：在等待其他 Issue 或工作机，或卡住了。提示会说明原因。",
  legendFailing: "带感叹号的三角形：拉取请求的检查失败。",
  legendReview: "菱形：有一个打开的拉取请求。",
  legendClaimed: "带圆点的圆环：其他编排器的 Worker 占用了该 Issue。",
  legendReady: "虚线圆环：已就绪，有空位时就会启动。",
  legendDone: "对勾：Worker 刚刚完成；过一会儿会消失。",

  statusLead:
    "右上角的脉搏图标会打开{status}。顶部用一句话说明是否一切正常，措辞与标题栏相同；下方每个部分各占一行，显示其状态。某个部分出现问题时，该行会说明其含义，并提供唯一的修复步骤。",
  statusHint:
    "当某个部分确实需要你时（例如令牌已过期），带有相应操作的提示会出现在受影响的 Repo 和{allRepos}中，并且你会收到通知。",

  statusQuiet:
    "各行上方是整个系统的关键指标，例如最近 24 小时的错误数和无故障小时数。每一行显示该部分当前和最近在做什么，以及一条最近一天的时间条，每小时一个标记。它来自后台服务的记录和应用每次读取时看到的状态；空白标记表示该小时没有记录。",
  leftoversPlace:
    "残留，即 Gitoodo 无法自行保存的工作，位于{settings} › {storage}，与自动清理在一起。",
  labelsTitle: "状态标签与流程",
  labelsLead:
    "编排器通过代码托管平台上的标签来推进每个 Issue。每组标签只属于一个服务，也只有它会设置。",
  labelsReady: "可以开始处理。调度器会把它放入队列。",
  labelsBlocked: "在等待另一个未关闭的 Issue。那个 Issue 关闭后，它会重新变为就绪。",
  labelsClarify: "有自相矛盾之处，例如依赖关系或拉取请求的关联。一个智能体会尝试理清。",
  labelsProgress: "有智能体正在处理。",
  labelsReview: "拉取请求已打开，正在等待检查通过。",
  labelsHuman: "需要你：有问题或审批待处理。",
  labelsStalled: "尝试三次后仍然失败，正在等你决定。",
  labelsFlow:
    "常规路径：就绪、处理中、审查中、已合并。问题、依赖和故障会分出支路，解决后再回到主路径。",
  labelsPriority: "priority:p0 到 p3 决定顺序，p0 最先处理。在{settings}中映射你自己的标签名。",

  servicesTitle: "分类器、调度器和 Worker",
  servicesLead: "在编排器模式下，专门的服务在后台工作。即使关闭应用，它们也会继续运行。",
  servicesClassifier: "读取 Issue 和拉取请求，设置就绪状态和依赖关系，识别你的回答并规划版本发布。",
  servicesDispatcher:
    "把就绪的 Issue 分派给 Worker，关注限额和卡住的会话，并合并检查通过的拉取请求。",
  servicesTriage:
    "用最小的模型评估每个新 Issue：类型、优先级、规模和依赖。缺少信息时会提问。“关闭”表示没有任何 Repo 开启它。",
  servicesWorkers: "每个 Issue 一个编程智能体，在自己的工作副本中运行。它交付一个拉取请求后结束。",
  servicesKeychain:
    "你的代码托管平台令牌只保存在系统钥匙串中，从不写入文件。应用及其后台服务读取它们时不会询问，更新后也一样。仅当 macOS 仍然询问时（例如在 App Store 版与直接下载版之间切换后）：选择{grant}，然后选“始终允许”。",
  servicesSetup:
    "在{settings}的{automation}中设置这些服务。如果某个服务没有响应，{status}会显示出来。",

  mergeTitle: "合并控制",
  releasesTitle: "发布",
  mergeLead:
    "所有检查通过后，编排器就会合并拉取请求。在{settings}的{automation}中选择默认合并方式，或在 Repo 的{repoSettings}中为它单独选择；Repo 必须允许该方式。",
  mergeHold: "{hold}：拉取请求会等到你放行为止。",
  mergeVeto: "{veto}：它永远不会被自动合并，Issue 会等你处理。",
  mergeRelease: "{release}会取消上述任一状态。",
  mergeLimit: "已在代码托管平台上开启的自动合并只能在那里停止。",
  releaseLead:
    "发布是每个 Repo 的一个目标：发布前必须完成哪些 Issue。自动驾驶会优先处理它们，连同它们依赖的一切。在代码托管平台上，发布是一个以版本号为标题的里程碑；没有这样的里程碑时，由标签 release:next 收集下一次发布。",
  releasePlan:
    "Repo 上的{new}会创建一个发布并建议版本号。用 Issue 行或 Issue 中的旗标，可将 Issue 放入下一次发布、之后的某次发布或不放入任何发布。",
  releaseFocus:
    "在版本旁边选择自动驾驶处理什么：仅下一个版本（默认）、仅某个指定版本，或所有 Issue。版本所依赖的内容始终包含在内。",
  releaseManage:
    "发布的菜单可编辑版本号、日期和说明，也可关闭或移除发布。Repo 下的“已关闭 N 个”列出其已关闭的发布；“重新打开”可将其恢复。",
  releaseSettings:
    "在 Repo 的{settings}中选一次模板并按需调整：版本号如何递增、哪些规则分配或建议 Issue、完成时运行哪些步骤，以及发布会话要做什么。",
  releaseSession: "{session}会把版本号、Issue 和说明交给编码智能体或终端，用来准备发布。",
  releaseComplete:
    "{complete}会先显示计划：未完成的 Issue 去往何处，以及每个步骤，不可撤销的步骤会有标记。只有你确认后才会执行；失败的步骤可以重试或跳过。",
  releaseCommands:
    "命令步骤运行 Repo 自带的脚本（例如 scripts/release/ 下的脚本），在你的本地工作副本中运行，且不带令牌。",
  releaseDue: "截止日期是一个决策点：Gitoodo 会问你是发布、推迟还是延长。绝不会自动删减任何内容。",
  releaseOptional: "Repo 是否规划版本，在其详情页中设置。",
  releaseRights:
    "在写入任何内容之前，Gitoodo 会检查令牌是否具备这些步骤所需的权限（更改发布和 Issue、创建 Git 标签和发布）。缺少权限时，计划会指出并且不做任何更改。",

  settingsLead: "右上角的齿轮会打开设置。{search}可按关键词找到任何设置。",

  troubleTitle: "故障排除",
  troubleLead:
    "Gitoodo 会在问题发生的地方报告：标题栏下方的提示条或{status}中。{fix}会直接带你到相应的设置。",
  troubleToken: "创建一个新令牌，并在账户的“替换令牌 …”中粘贴。对话框会显示它需要哪些权限。",
  troubleKeychain: "选择{grant}。如果 macOS 询问，请选“始终允许”确认。",
  troubleNetwork: "检查网络、VPN 和代码托管平台地址。Gitoodo 会自行重试。",
  troubleRate: "代码托管平台正在限流。等几分钟，下一次同步会补上一切。",
  troubleAgent: "在终端中重新登录编程智能体。之后调度器会再次启动 Worker。",
  troubleService: "通常在状态中{restart}即可解决。否则请重启应用。",
  troubleMore: "如果都不管用：{log}会显示详细信息，通过{feedback}可以联系我们。",
  overviewAchievements:
    "{achievements}保持低调：{streak}、已读取各周中最好的一周和一天，以及已达到的合并里程碑。只显示已经达成的内容。",
  boardQuick:
    "列表上方的快速筛选一键显示重点：{held}、{checks}、{blocked}、{stalled}和{next}。每个都显示数量，只有找到内容时才出现；再点一次即取消。",
  boardDone:
    "每个 Repo 末尾有折叠的{done}分组：最近关闭的 Issue，最新的在前，附日期、托管平台记录时的“不计划”，以及关闭它的拉取请求。展开时才读取，{more}获取更早的。快速筛选{quick}显示本周完成的；开启{include}后，搜索和标签也包括已完成的。",
  mergeWhere:
    "在{issues}中拉取请求所在的行用{gate}暂停或否决它。快速筛选{held}把所有已暂停和已否决的拉取请求集中在一处，并附带放行按钮。",
  statusActivity:
    "编排器对代码托管平台的每一次写入，最新的在前：哪个 Issue 或拉取请求、写了什么、为什么，成功还是失败。只有打开时才加载。",
};

export const guideHi: Texts = {
  title: "सहायता केंद्र",
  close: "सहायता बंद करें",
  search: "सहायता में खोजें",
  empty: "“{query}” से कोई विषय मेल नहीं खाता।",
  topics: "विषय",
  allTopics: "सभी विषय",
  about: "{topic} पर सहायता",
  tourStart: "परिचय टूर शुरू करें",
  docsLink: "पूरा दस्तावेज़ीकरण",
  docsLinkHint: "इस विषय का ऑनलाइन दस्तावेज़ीकरण ब्राउज़र में खोलता है",

  introTitle: "Gitoodo क्या है?",
  introLead:
    "Gitoodo AI कोडिंग एजेंटों का ऑर्केस्ट्रेटर है। काम आपके फ़ोर्ज पर इश्यू में रहता है: आप उन्हें ख़ुद लिखते हैं, या चैट में अपना लक्ष्य बताकर उन्हें बनवा लेते हैं। Gitoodo उन्हें एजेंटों को सौंपता है, और वे पुल रिक्वेस्ट देते हैं।",
  introLedger:
    "फ़ोर्ज ही सच का एकमात्र स्रोत रहता है: लेबल, टिप्पणियाँ और पुल रिक्वेस्ट हमेशा दिखाते हैं कि कौन किस पर काम कर रहा है। आपको तभी दखल देना होता है जब कोई सवाल, मंज़ूरी या गड़बड़ी आपका इंतज़ार करे।",
  introStep1:
    "एक इश्यू बनता है: आप उसे खुद फ़ोर्ज पर या किसी रिपॉज़िटरी के व्यू में {newIssue} से लिखते हैं, या {chat} आपके लक्ष्य से उसका मसौदा बनाता है और आपकी मंज़ूरी के बाद बनाता है। कोई वर्कर अपने इश्यू से बाहर के काम के लिए फ़ॉलो-अप इश्यू भी सुझा सकता है; वह सीधे कतार में जाता है, जब तक कोई रिपॉज़िटरी आपकी मंज़ूरी न माँगे।",
  introStep2: "क्लासिफ़ायर उसे जाँचता है और तैयार के रूप में चिह्नित करता है।",
  introStep3:
    "डिस्पैचर एक एजेंट शुरू करता है। वह अपनी अलग कार्य-प्रति में काम करता है और एक पुल रिक्वेस्ट खोलता है।",
  introStep4: "सभी चेक हरे होते ही Gitoodo पुल रिक्वेस्ट को मर्ज करता है और इश्यू बंद कर देता है।",
  introDirectHeading: "ऑर्केस्ट्रेटर के बिना",
  introDirect:
    "ऑर्केस्ट्रेटर के बिना (डायरेक्ट मोड, स्टोर संस्करण भी) Gitoodo कोई एजेंट शुरू नहीं करता। {allRepos} आपकी सभी रिपॉज़िटरी और खातों के खुले इश्यू और पुल रिक्वेस्ट दिखाता है, {questions} वह जो आपके जवाब का इंतज़ार कर रहा है, गिनती और सूचनाओं के साथ। मोड {settings} में {automation} के अंतर्गत बदलें।",
  introLeadDirect:
    "Gitoodo आपकी सभी रिपॉज़िटरी और खातों का काम एक जगह दिखाता है और जब कुछ आपका इंतज़ार कर रहा हो, तो बताता है। काम आपके फ़ोर्ज पर इश्यू और पुल रिक्वेस्ट में रहता है।",
  dailyLeadDirect: "Gitoodo के साथ एक दिन में तीन छोटे चरण होते हैं:",
  daily3Direct:
    "{allRepos} में सभी रिपॉज़िटरी के खुले इश्यू और पुल रिक्वेस्ट देखें; खोज और फ़िल्टर उन्हें सीमित करते हैं।",
  overviewLeadDirect:
    "अवलोकन होम पेज है: ऐप इसी पर खुलता है, और नेविगेशन की पहली प्रविष्टि “अवलोकन” (या ऊपर का Gitoodo लोगो) से कभी भी यहाँ लौटा जा सकता है। यह केवल आँकड़े दिखाता है: चालू सप्ताह के {strip} पिछले सप्ताह की तुलना के साथ, पिछले बारह सप्ताह की {activity} और {achievements}। यह किसी एक इश्यू या रिपॉज़िटरी का नाम नहीं लेता।",
  overviewPrimaryDirect:
    "कोई टाइल अधिक से अधिक एक फ़िल्टर की गई सूची तक ले जाती है: विफल चेक {issues} को फ़िल्टर करके खोलते हैं।",
  questionsLeadDirect:
    "आपकी रिपॉज़िटरी में जो आपके जवाब का इंतज़ार कर रहा है, रिपॉज़िटरी के अनुसार समूहित: पहले सवाल, फिर काम।",
  boardLeadDirect:
    "सभी रिपॉज़िटरी एक जगह: खुले इश्यू और पुल रिक्वेस्ट अपनी स्थिति के साथ, उप-पेजों में बँटे हुए। खोज और फ़िल्टर इसे रिपॉज़िटरी, स्थितियों या लेबल तक सीमित करते हैं।",
  reposLeadDirect:
    "साइडबार आपके खातों की रिपॉज़िटरी दिखाता है। एक क्लिक रिपॉज़िटरी का व्यू उसके खुले इश्यू और पुल रिक्वेस्ट के साथ खोलता है।",
  settingsAutomationDirect:
    "मोड: यहाँ आप ऑर्केस्ट्रेटर चालू करते हैं, जो आपके इश्यू AI कोडिंग एजेंटों को सौंपता है।",

  dailyTitle: "Gitoodo के साथ कैसे काम करें",
  dailyLead: "Gitoodo के साथ एक दिन में चार छोटे चरण होते हैं:",
  daily1:
    "हेडर पर एक नज़र काफ़ी है: {ok}, या कितनी चीज़ों को आपकी ज़रूरत है। एक क्लिक आपको वहाँ ले जाता है।",
  daily2:
    "{questions} में एजेंटों के सवालों के जवाब दें। आपका जवाब इश्यू पर टिप्पणी बनकर जाता है, और काम आगे चलता है।",
  daily3:
    "किसी रिपॉज़िटरी के व्यू में {newIssue} से नया काम जोड़ें या {chat} में उसकी योजना बनाएँ। ऑटोपायलट तैयार इश्यू खुद उठा लेता है।",
  daily4:
    "साइडबार में हर रिपॉज़िटरी के नीचे उसके चल रहे सेशन हैं। रिपॉज़िटरी के व्यू में हर सेशन एक टाइल है; एक क्लिक उसे बड़ा करता है, और वहाँ आप टर्मिनल में क्लिक करके सीधे टाइप करते हैं या रोकते हैं।",
  dailyRest:
    "बाकी काम Gitoodo पृष्ठभूमि में करता है। ऐप को खुला रखना ज़रूरी नहीं; कुछ आपका इंतज़ार करे तो वह आपको बताता है।",

  overviewLead:
    "अवलोकन होम पेज है: ऐप इसी पर खुलता है, और नेविगेशन की पहली प्रविष्टि “अवलोकन” (या ऊपर का Gitoodo लोगो) से कभी भी यहाँ लौटा जा सकता है। यह केवल आँकड़े दिखाता है: चालू सप्ताह के {strip} पिछले सप्ताह की तुलना के साथ, वर्कर स्लॉट का {utilisation}, पिछले बारह सप्ताह की {activity} और {achievements}। यह किसी एक इश्यू या रिपॉज़िटरी का नाम नहीं लेता।",
  overviewPrimary:
    "कोई टाइल अधिकतम एक फ़िल्टर की गई सूची तक ले जाती है: विफल चेक और कतार फ़िल्टर के साथ {issues} खोलते हैं, वर्कर स्लॉट {sessions}, एजेंट सीमा {status}। ऑटोपायलट के आँकड़े केवल उन रिपॉज़िटरी को गिनते हैं जिनमें ऑटोपायलट चालू है।",
  overviewQuiet:
    "{streak} उन लगातार दिनों को गिनता है जिनके अंत में कोई सवाल एक दिन से ज़्यादा आपका इंतज़ार नहीं कर रहा था; एक अकेला छूटा दिन इसे नहीं तोड़ता। {answerTime} माध्यिका है।",

  waitingLead:
    "जो कुछ आपके बिना आगे नहीं बढ़ सकता, वह {needsYou} में गिना जाता है। सवाल और काम {questions} में प्रतीक्षा करते हैं, विफल चेक {issues} में त्वरित फ़िल्टर {checks} के साथ। हर प्रविष्टि अपना कारण बताती है।",
  waitingQuestion:
    "कोई एजेंट या ऑर्केस्ट्रेटर आपसे कुछ पूछ रहा है, जैसे कोई निर्णय या मंज़ूरी। तब इश्यू पर needs-human लेबल होता है।",
  waitingQuestionFix:
    "हल कैसे करें: पंक्ति खोलें, जवाब चुनें या लिखें और {send}। इसके बाद काम अपने आप आगे बढ़ता है।",
  waitingOverdue:
    "सवाल की एक समय-सीमा थी, और वह बीत चुकी है। अक्सर दूसरे इश्यू भी उसी जवाब का इंतज़ार करते हैं।",
  waitingOverdueFix:
    "हल कैसे करें: किसी भी सवाल की तरह जवाब दें। अभी तय नहीं कर सकते, तो उसे {questions} में बाद के लिए टालें; वह बाद में लौट आएगा।",
  waitingChecks:
    "किसी पुल रिक्वेस्ट के चेक विफल हैं, जैसे टेस्ट या बिल्ड विफल होने से। ऐसे में वह मर्ज नहीं होता।",
  waitingChecksFix:
    "हल कैसे करें: {failing} फ़ोर्ज पर रन खोलता है। ऑर्केस्ट्रेटर मोड में डिस्पैचर अक्सर ख़ुद फिर से कोशिश करता है। तीन कोशिशों के बाद भी इश्यू अटका रहे, तो आप तय करें: गड़बड़ी ठीक करें, इश्यू को स्पष्ट करें या बंद करें।",
  waitingResolver:
    "अटका इशू आप तक पहुँचने से पहले {resolver} उसे ठीक एक बार आज़माता है: नए इशू से पहले एक AI एजेंट, इशू के वर्कट्री और ब्रांच में। वह कारण ढूँढता है, उसे ठीक करता है और वर्कर की तरह डिलीवर करता है; फिर इशू कतार में लौट जाता है। काम न बने तो वह आपसे कारण, कोशिश और सिफ़ारिश के साथ एक सवाल पूछता है। ऐसा साइन-इन या एक्सेस जो सिर्फ़ आप दे सकते हैं, तुरंत सवाल बन जाता है। बंद करने के लिए: डिस्पैचर सेटिंग्स में या हर रिपॉज़िटरी में {setting}।",

  questionsLead:
    "ऑटोपायलट चालू वाली रिपॉज़िटरी में जो आपके जवाब का इंतज़ार कर रहा है, रिपॉज़िटरी के अनुसार समूहित: पहले सवाल, फिर काम। सूची के अंत का संकेत बाकी रिपॉज़िटरी का इंतज़ार दिखाता है; सेटिंग्स का एक स्विच उसे हमेशा दिखाता है।",
  questionsAnswer:
    "जवाब देने के लिए कोई सवाल खोलें। Gitoodo प्रारूप वाले सवालों में आप एक विकल्प चुनते हैं; {recommendations} एजेंट के सुझाव अपना लेता है।",
  questionsSnooze:
    "{snooze} किसी सवाल को एक घंटे, कल तक या एक हफ़्ते के लिए छिपा देता है। उसके बाद का संदेश “पूर्ववत करें” देता है; टाले गए सवाल सूची के अंत में “टाले गए” में मिलते हैं।",
  questionsAi:
    "{aiPrompt} सवाल और उसका संदर्भ आपकी पसंद के AI के लिए प्रॉम्प्ट के रूप में कॉपी करता है।",
  questionsKeys: "सहायता मेनू में {shortcuts} सभी कीबोर्ड शॉर्टकट दिखाता है।",
  questionsApprovalsHeading: "मंज़ूरियाँ और भरोसेमंद लेखक",
  questionsApprovals:
    "लिखने की अनुमति के बिना लोगों के इश्यू और पुल रिक्वेस्ट {list} में तब तक इंतज़ार करते हैं जब तक आप फ़ैसला न करें। आपका अपना खाता, आपका वर्कर खाता और वे वर्कर खाते जिनसे Gitoodo ने पहले लिखा था, अपने-आप भरोसेमंद हैं और कभी इंतज़ार नहीं करते।",
  questionsFollowUps:
    "वर्कर जो फ़ॉलो-अप इश्यू सुझाते हैं, वे सीधे कतार में जाते हैं। केवल जब कोई रिपॉज़िटरी माँगे, तब वे यहाँ आपकी हाँ का इंतज़ार करते हैं: उसकी {repoSettings} में {workers} के तहत आप {approve} चालू या बंद करते हैं; बंद करने पर इंतज़ार कर रहे सुझाव आगे बढ़ जाते हैं। सभी रिपॉज़िटरी का डिफ़ॉल्ट {settings} › {dispatcher} में है।",
  questionsTrust:
    "किसी मंज़ूरी पर {trust} उस व्यक्ति का सब कुछ अब से बिना पूछे आगे जाने देता है और उसे {settings} › {dispatcher} › {authors} में जोड़ता है; उसके इंतज़ार कर रहे योगदान बिना जवाब के आगे बढ़ते हैं। {undo} इसे तुरंत वापस लेता है; बाद में आप लॉगिन वहीं हटाते हैं।",

  boardLead:
    "सभी रिपॉज़िटरी एक जगह: हर खुला इश्यू अपनी स्थिति, स्कोर और उस पर काम कर रहे एजेंट के साथ, उप-पेजों में बँटा हुआ। खोज और फ़िल्टर इसे रिपॉज़िटरी, स्थितियों या लेबल तक सीमित करते हैं।",
  boardNew:
    "किसी रिपॉज़िटरी के दृश्य में {newIssue} एक काम जोड़ता है: आप उसका विवरण लिखते हैं, Gitoodo उसे एक छोटा शीर्षक देकर तैयार इश्यू बनाता है, और ऑटोपायलट उस पर काम करता है।",
  boardSession: "{session} किसी एजेंट का चल रहा सत्र टर्मिनल में दिखाता है।",
  boardDiscuss: "{discuss} किसी इश्यू को चैट को सौंपता है।",
  boardPause:
    "{pause} सब कुछ रोक देता है: न नया काम, न मर्ज। चल रहे एजेंट अपने इश्यू कतार में लौटा देते हैं।",

  chatLead:
    "चैट एक AI एजेंट है जिसकी पहुँच Gitoodo की कार्य-बही तक है। आप जो बताते हैं, उससे वह इश्यू का मसौदा बनाता और उन्हें स्पष्ट करता है, स्थिति बताता है और रिपॉज़िटरी रोकता है। वह कोड नहीं लिखता और कुछ भी मर्ज नहीं करता।",
  chatProposal:
    "आपके स्पष्ट अनुरोध पर वह चल रहे सत्रों को सीधे निर्देश भेजता है। अन्य बदलाव कार्ड के रूप में प्रस्तावित करता है और आपकी हामी के बाद ही लागू करता है।",
  chatCommandsHeading: "कमांड",
  chatTriggers:
    "कमांड के लिए / टाइप करें, इश्यू और पुल रिक्वेस्ट के लिए #, रिपॉज़िटरी और फ़ाइलों के लिए @। ख़ाली फ़ील्ड में ? सभी शॉर्टकट दिखाता है।",

  reposLead:
    "साइडबार आपके खातों की रिपॉज़िटरी दिखाता है और हर एक के नीचे उसके चल रहे सेशन उनकी स्थिति के साथ। एक क्लिक रिपॉज़िटरी का व्यू खोलता है: ऊपर चल रहे सेशन, नीचे काम के क्रम में इश्यू और पुल रिक्वेस्ट।",
  reposGroups:
    "{newGroup} से आप रिपॉज़िटरी को अपने समूहों में रखते हैं। किसी रिपॉज़िटरी को खिसकाने के लिए खींचें या M दबाएँ, क्रम बदलने के लिए Alt+तीर, नाम बदलने के लिए F2। जो किसी समूह में नहीं है, वह {ungrouped} में है।",
  reposFilter:
    "{search} नाम से रिपॉज़िटरी ढूँढता है। {filters} फ़ोर्ज, खाते, स्वामी और अवस्था के अनुसार सीमित करता है, {sort} क्रम बदलता है।",
  reposStates:
    "हर रिपॉज़िटरी का एक स्विच है: ऑटोपायलट चालू (Gitoodo उसके इश्यू पूरे करता है) या रुका हुआ (कोई नया सेशन शुरू नहीं होता, चल रहे सामान्य रूप से पूरे होते हैं; उसके सवाल “मुझसे पूछे गए” में “बिना ऑटोपायलट वाले रिपो से” के नीचे सिमटे रहते हैं)। इसे साइडबार में और {settings} में {accounts} के अंतर्गत बदलें।",
  reposSettings:
    "Gitoodo किसी रिपॉज़िटरी में क्या करता है, वह उसकी {repoSettings} में है: उसके व्यू के शीर्ष में गियर, या उसकी पंक्ति के मेनू में {menu}। ऐप की {settings} में बस वही रहता है जो हर जगह एक जैसा है, और नई रिपॉज़िटरी के डिफ़ॉल्ट। हर बदलाव तुरंत सहेजा जाता है।",
  reposLegend:
    "हर इश्यू और रिपॉज़िटरी के आगे उसकी स्थिति का निशान होता है; रिपॉज़िटरी सबसे ज़रूरी वाला दिखाती है:",
  legendWaiting: "प्रश्नचिह्न वाला मैजेंटा घेरा: आपकी ज़रूरत है, कोई सवाल या मंज़ूरी खुली है।",
  legendWorking: "घूमता छल्ला: कोई वर्कर अभी इस पर काम कर रहा है। सिर्फ़ यही घूमता है।",
  legendBlocked:
    "आड़ी रेखा वाला घेरा: किसी दूसरे इश्यू या वर्कर मशीन का इंतज़ार, या अटका हुआ। टूलटिप कारण बताता है।",
  legendFailing: "विस्मयादिबोधक वाला त्रिकोण: पुल रिक्वेस्ट के चेक विफल हैं।",
  legendReview: "हीरा: एक पुल रिक्वेस्ट खुला है।",
  legendClaimed: "बिंदु वाला छल्ला: किसी दूसरे ऑर्केस्ट्रेटर का वर्कर इस इश्यू को रखे हुए है।",
  legendReady: "डैश वाला छल्ला: तैयार, जगह खाली होते ही शुरू होगा।",
  legendDone: "टिक: कोई वर्कर अभी पूरा हुआ; कुछ देर बाद हट जाता है।",

  statusLead:
    "ऊपर दाईं ओर नब्ज़ वाला आइकन {status} खोलता है। सबसे ऊपर एक वाक्य हेडर वाले ही शब्दों में बताता है कि सब चल रहा है या नहीं; उसके नीचे हर हिस्से की एक पंक्ति उसकी स्थिति के साथ होती है। जिस हिस्से में समस्या हो, उसकी पंक्ति बताती है कि इसका मतलब क्या है और उसे ठीक करने वाला एक चरण देती है।",
  statusHint:
    "जब किसी हिस्से को सच में आपकी ज़रूरत हो, जैसे टोकन की अवधि ख़त्म होने पर, तो सही कार्रवाई वाला संकेत प्रभावित रिपॉज़िटरी पर और {allRepos} में दिखता है, और आपको सूचना मिलती है।",

  statusQuiet:
    "पंक्तियों के ऊपर पूरे सिस्टम के मुख्य आँकड़े हैं, जैसे पिछले 24 घंटों की त्रुटियाँ और बिना गड़बड़ी वाले घंटे। हर पंक्ति बताती है कि वह हिस्सा अभी क्या कर रहा है और आख़िरी बार क्या किया, और पिछले दिन के हर घंटे के लिए एक निशान वाली पट्टी दिखाती है। यह बैकग्राउंड सेवाओं के रिकॉर्ड और ऐप ने अपनी जाँचों में जो देखा, उससे बनती है; खाली निशान वे घंटे हैं जिनका कोई रिकॉर्ड नहीं।",
  leftoversPlace:
    "बचे हुए काम, यानी वह काम जिसे Gitoodo ख़ुद सुरक्षित नहीं कर सकता, {settings} › {storage} में अपने-आप सफ़ाई के पास मिलते हैं।",
  labelsTitle: "स्थिति लेबल और कार्य-प्रवाह",
  labelsLead:
    "ऑर्केस्ट्रेटर हर इश्यू को फ़ोर्ज पर लेबल के ज़रिए आगे बढ़ाता है। हर लेबल समूह ठीक एक सेवा का होता है, और वही उसे लगाती है।",
  labelsReady: "इस पर काम हो सकता है। डिस्पैचर इसे कतार में रखता है।",
  labelsBlocked:
    "किसी दूसरे खुले इश्यू का इंतज़ार कर रहा है। उसके बंद होते ही यह फिर से तैयार हो जाता है।",
  labelsClarify:
    "कुछ आपस में टकराता है, जैसे निर्भरताएँ या किसी पुल रिक्वेस्ट का संबंध। एक एजेंट इसे सुलझाने की कोशिश करता है।",
  labelsProgress: "एक एजेंट इस पर काम कर रहा है।",
  labelsReview: "पुल रिक्वेस्ट खुला है और हरे चेक का इंतज़ार कर रहा है।",
  labelsHuman: "आपकी ज़रूरत है: कोई सवाल या मंज़ूरी खुली है।",
  labelsStalled: "तीन कोशिशों के बाद भी विफल है और आपके निर्णय का इंतज़ार कर रहा है।",
  labelsFlow:
    "सामान्य रास्ता: तैयार, काम जारी, समीक्षा में, मर्ज। सवाल, निर्भरताएँ और गड़बड़ियाँ अलग राह लेती हैं और हल होते ही लौट आती हैं।",
  labelsPriority:
    "priority:p0 से p3 क्रम तय करता है, p0 सबसे पहले। अपने लेबल नाम {settings} में जोड़ें।",

  servicesTitle: "क्लासिफ़ायर, डिस्पैचर और वर्कर",
  servicesLead:
    "ऑर्केस्ट्रेटर मोड में अलग सेवाएँ पृष्ठभूमि में काम करती हैं। ऐप बंद होने पर भी वे चलती रहती हैं।",
  servicesClassifier:
    "इश्यू और पुल रिक्वेस्ट पढ़ता है, तैयारी और निर्भरताएँ तय करता है, आपके जवाब पहचानता है और रिलीज़ की योजना बनाता है।",
  servicesDispatcher:
    "तैयार इश्यू वर्करों को सौंपता है, सीमाओं और अटके सत्रों पर नज़र रखता है और हरे पुल रिक्वेस्ट मर्ज करता है।",
  servicesTriage:
    'हर नए इश्यू का सबसे छोटे मॉडल से आकलन: प्रकार, प्राथमिकता, आकार, निर्भरताएँ। कुछ कमी हो तो यह पूछता है। "बंद" का अर्थ है कि यह किसी भी रिपॉज़िटरी में चालू नहीं है।',
  servicesWorkers:
    "हर इश्यू के लिए एक कोडिंग एजेंट, अपनी अलग कार्य-प्रति में। वह एक पुल रिक्वेस्ट देता है और समाप्त हो जाता है।",
  servicesKeychain:
    "आपके फ़ोर्ज टोकन केवल सिस्टम कीचेन में रहते हैं, कभी फ़ाइलों में नहीं। ऐप और उसकी बैकग्राउंड सेवाएँ उन्हें बिना किसी सवाल के पढ़ती हैं, अपडेट के बाद भी। केवल अगर macOS फिर भी पूछे (जैसे App Store संस्करण और सीधे डाउनलोड के बीच बदलने के बाद): {grant} चुनें, फिर “हमेशा अनुमति दें”।",
  servicesSetup:
    "सेवाएँ {settings} में {automation} के अंतर्गत सेट करें। कोई जवाब न दे, तो {status} उसे दिखाता है।",

  mergeTitle: "मर्ज नियंत्रण",
  releasesTitle: "रिलीज़",
  mergeLead:
    "सभी चेक हरे होते ही ऑर्केस्ट्रेटर पुल रिक्वेस्ट मर्ज करता है। डिफ़ॉल्ट मर्ज शैली {settings} में {automation} के अंतर्गत चुनें, या किसी रिपॉज़िटरी की अपनी शैली उसकी {repoSettings} में; रिपॉज़िटरी को उसकी अनुमति देनी चाहिए।",
  mergeHold: "{hold}: पुल रिक्वेस्ट तब तक रुका रहता है जब तक आप उसे छोड़ न दें।",
  mergeVeto: "{veto}: वह कभी अपने आप मर्ज नहीं होता, और इश्यू आपका इंतज़ार करता है।",
  mergeRelease: "{release} दोनों में से किसी को भी हटा देता है।",
  mergeLimit: "फ़ोर्ज पर पहले से चालू ऑटो-मर्ज को केवल वहीं रोका जा सकता है।",
  releaseLead:
    "रिलीज़ हर रिपॉज़िटरी का एक लक्ष्य है: प्रकाशित करने से पहले कौन-से इश्यू पूरे होने चाहिए। ऑटोपायलट पहले उन्हीं पर काम करता है, और उन सब पर भी जिन पर वे निर्भर हैं। फ़ोर्ज पर रिलीज़ एक माइलस्टोन है जिसका शीर्षक एक संस्करण है; ऐसा माइलस्टोन न हो तो लेबल release:next अगली रिलीज़ को इकट्ठा करता है।",
  releasePlan:
    "रिपॉज़िटरी पर {new} एक रिलीज़ बनाता है और उसका संस्करण सुझाता है। इश्यू की पंक्ति या इश्यू में झंडे से आप इश्यू को अगली रिलीज़, बाद की किसी रिलीज़ में या किसी में नहीं रखते हैं।",
  releaseFocus:
    "रिलीज़ के पास चुनें कि ऑटोपायलट किस पर काम करे: केवल अगली रिलीज़ (डिफ़ॉल्ट), केवल एक चुनी हुई रिलीज़, या सभी इश्यू। किसी रिलीज़ को जो चाहिए, वह हमेशा उसमें शामिल रहता है।",
  releaseManage:
    "रिलीज़ का मेन्यू संस्करण, तारीख़ और विवरण बदलता है, उसे बंद करता है या हटाता है। रिपॉज़िटरी पर „N बंद“ के नीचे उसकी बंद रिलीज़ हैं; „फिर से खोलें“ किसी एक को वापस लाता है।",
  releaseSettings:
    "रिपॉज़िटरी की {settings} में एक बार टेम्पलेट चुनें और उसे ढालें: संस्करण कैसे बढ़ता है, कौन-से नियम इश्यू जोड़ते या सुझाते हैं, पूरा करते समय कौन-से चरण चलते हैं और रिलीज़ सत्र को क्या करना है।",
  releaseSession:
    "{session} किसी कोडिंग एजेंट या टर्मिनल को संस्करण, इश्यू और नोट्स देता है, ताकि रिलीज़ तैयार हो सके।",
  releaseComplete:
    "{complete} पहले योजना दिखाता है: खुले इश्यू कहाँ जाएँगे और हर चरण, जो वापस नहीं लिए जा सकते वे चिह्नित। आपकी पुष्टि के बाद ही यह चलता है; विफल चरण को दोबारा चलाया या छोड़ा जा सकता है।",
  releaseCommands:
    "कमांड चरण वे स्क्रिप्ट चलाते हैं जो आपकी रिपॉज़िटरी में हैं (जैसे scripts/release/ में), आपकी लोकल वर्किंग कॉपी में और बिना टोकन के।",
  releaseDue:
    "नियत तारीख़ एक निर्णय-बिंदु है: Gitoodo पूछता है कि आप रिलीज़ करें, आगे खिसकाएँ या अवधि बढ़ाएँ। कुछ भी अपने आप नहीं हटाया जाता।",
  releaseOptional:
    "कोई रिपॉज़िटरी रिलीज़ की योजना बनाए या नहीं, यह उसके विवरण पृष्ठ पर तय होता है।",
  releaseRights:
    "कुछ भी लिखने से पहले Gitoodo जाँचता है कि टोकन के पास चरणों के लिए ज़रूरी अधिकार हैं (रिलीज़ और इश्यू बदलना, टैग और रिलीज़ बनाना)। कोई अधिकार न हो तो योजना उसका नाम बताती है और कुछ नहीं बदलती।",

  settingsLead:
    "ऊपर दाईं ओर का गियर सेटिंग खोलता है। {search} किसी भी सेटिंग को कीवर्ड से ढूँढता है।",

  troubleTitle: "समस्या निवारण",
  troubleLead:
    "Gitoodo समस्याएँ वहीं बताता है जहाँ वे होती हैं: हेडर के नीचे एक पट्टी के रूप में या {status} में। {fix} सीधे सही सेटिंग पर ले जाता है।",
  troubleToken:
    "नया टोकन बनाएँ और उसे खाते पर “टोकन बदलें …” में चिपकाएँ। डायलॉग दिखाता है कि उसे कौन-सी अनुमतियाँ चाहिए।",
  troubleKeychain: "{grant} चुनें। अगर macOS पूछे, तो “हमेशा अनुमति दें” से पुष्टि करें।",
  troubleNetwork: "नेटवर्क, VPN और फ़ोर्ज का पता जाँचें। Gitoodo अपने आप फिर कोशिश करता है।",
  troubleRate: "फ़ोर्ज गति धीमी कर रहा है। कुछ मिनट रुकें; अगला सिंक सब पूरा कर लेगा।",
  troubleAgent:
    "टर्मिनल में कोडिंग एजेंट में फिर से साइन इन करें। फिर डिस्पैचर वर्कर दोबारा शुरू करता है।",
  troubleService: "स्थिति में {restart} से अक्सर काम बन जाता है। नहीं तो ऐप फिर से शुरू करें।",
  troubleMore: "कुछ काम न आए, तो {log} विवरण दिखाता है, और {feedback} से आप हम तक पहुँचते हैं।",
  overviewAchievements:
    "{achievements} शांत रहती हैं: {streak}, पढ़े गए सप्ताहों का सबसे अच्छा सप्ताह और दिन, और हासिल किया गया मर्ज पड़ाव। केवल वही दिखता है जो हासिल हुआ।",
  boardQuick:
    "सूची के ऊपर त्वरित फ़िल्टर एक क्लिक में ज़रूरी चीज़ें दिखाते हैं: {held}, {checks}, {blocked}, {stalled} और {next}। हर एक अपनी संख्या दिखाता है और तभी दिखता है जब कुछ मिलता है; दूसरा क्लिक उसे हटा देता है।",
  boardDone:
    "हर रिपॉज़िटरी के अंत में बंद समूह {done} है: हाल में बंद इश्यू, नए पहले, तारीख़, जहाँ फ़ोर्ज बताए वहाँ „योजना में नहीं“, और उन्हें बंद करने वाला पुल रिक्वेस्ट। खोलने पर ही पढ़े जाते हैं; {more} पुराने लाता है। त्वरित फ़िल्टर {quick} इस हफ़्ते पूरे हुए दिखाता है; {include} से खोज और लेबल पूरे हुए भी देखते हैं।",
  mergeWhere:
    "किसी पुल रिक्वेस्ट को {issues} में उसकी पंक्ति पर {gate} से रोकें या वीटो करें। त्वरित फ़िल्टर {held} सभी रोके गए और वीटो किए गए पुल रिक्वेस्ट एक जगह दिखाता है, छोड़ने के बटन के साथ।",
  statusActivity:
    "ऑर्केस्ट्रेटर का फ़ोर्ज पर हर लेखन, सबसे नया पहले: कौन-सा इश्यू या पुल रिक्वेस्ट, क्या लिखा गया और क्यों, सफल या विफल। यह तभी लोड होता है जब आप इसे खोलते हैं।",
};

export const guideEs: Texts = {
  title: "Centro de ayuda",
  close: "Cerrar la ayuda",
  search: "Buscar en la ayuda",
  empty: "Ningún tema coincide con «{query}».",
  topics: "Temas",
  allTopics: "Todos los temas",
  about: "Ayuda sobre {topic}",
  tourStart: "Iniciar el recorrido",
  docsLink: "Documentación completa",
  docsLinkHint: "Abre la documentación en línea de este tema en el navegador",

  introTitle: "¿Qué es Gitoodo?",
  introLead:
    "Gitoodo es un orquestador de agentes de programación con IA. El trabajo está en issues de tu forja: los escribes tú o describes tu objetivo en el chat y dejas que los cree. Gitoodo los reparte entre agentes y ellos entregan pull requests.",
  introLedger:
    "La forja sigue siendo la única fuente de verdad: etiquetas, comentarios y pull requests muestran siempre quién trabaja en qué. Solo intervienes cuando te espera una pregunta, una aprobación o un fallo.",
  introStep1:
    "Llega un issue: lo escribes tú en la forja o con {newIssue} en la vista de un repositorio, o el {chat} lo redacta a partir de tu objetivo y lo crea tras tu visto bueno. Un worker también puede proponer un issue de seguimiento para trabajo fuera del suyo; va directamente a la cola, salvo que un repositorio pida tu aprobación.",
  introStep2: "El clasificador lo revisa y lo marca como listo.",
  introStep3:
    "El dispatcher inicia un agente. Trabaja en su propia copia de trabajo y abre un pull request.",
  introStep4:
    "Cuando todos los checks están en verde, Gitoodo fusiona el pull request y cierra el issue.",
  introDirectHeading: "Sin el orquestador",
  introDirect:
    "Sin el orquestador (modo directo, también la versión de la tienda), Gitoodo no inicia agentes. {allRepos} muestra los issues y pull requests abiertos de todos tus repositorios y cuentas, y {questions}, lo que espera tu respuesta, con contador y notificaciones. Cambia el modo en {settings}, en {automation}.",
  introLeadDirect:
    "Gitoodo muestra el trabajo de todos tus repositorios y cuentas en un solo lugar y te avisa cuando algo te espera. El trabajo está en issues y pull requests de tu forja.",
  dailyLeadDirect: "Un día con Gitoodo tiene tres pasos cortos:",
  daily3Direct:
    "En {allRepos} ves los issues y pull requests abiertos de todos los repositorios; la búsqueda y los filtros los acotan.",
  overviewLeadDirect:
    "El resumen es la página de inicio: la app se abre en él y la primera entrada de la navegación, «Resumen», vuelve a él en cualquier momento (también el logotipo de Gitoodo de arriba). Solo muestra estadísticas: las {strip} de la semana en curso con la tendencia frente a la anterior, la {activity} de las últimas doce semanas y los {achievements}. No nombra ningún issue ni repositorio concreto.",
  overviewPrimaryDirect:
    "Un mosaico lleva como mucho a una lista filtrada: las comprobaciones fallidas abren {issues} filtrado.",
  questionsLeadDirect:
    "Lo que espera tu respuesta en tus repositorios, agrupado por repositorio: primero las preguntas, después las tareas.",
  boardLeadDirect:
    "Todos los repositorios en un solo lugar: issues y pull requests abiertos con su estado, repartidos en subpáginas. La búsqueda y los filtros lo acotan a repositorios, estados o etiquetas.",
  reposLeadDirect:
    "La barra lateral lista los repositorios de tus cuentas. Un clic abre la vista de un repositorio con sus issues y pull requests abiertos.",
  settingsAutomationDirect:
    "Modo: aquí activas el orquestador, que reparte tus issues entre agentes de programación con IA.",

  dailyTitle: "Cómo trabajar con Gitoodo",
  dailyLead: "Un día con Gitoodo tiene cuatro pasos cortos:",
  daily1:
    "Basta un vistazo a la cabecera: {ok}, o cuántas cosas te necesitan. Un clic te lleva allí.",
  daily2:
    "Responde en {questions} a las preguntas de los agentes. Tu respuesta llega al issue como comentario y el trabajo sigue.",
  daily3:
    "Añade trabajo nuevo con {newIssue} en la vista de un repositorio o planifícalo en el {chat}. El piloto automático recoge solo los issues listos.",
  daily4:
    "Bajo cada repositorio de la barra lateral están sus sesiones en curso. En la vista del repositorio cada una es un mosaico; un clic lo amplía, y ahí haces clic en el terminal para escribir directamente o pausas.",
  dailyRest:
    "Gitoodo hace el resto en segundo plano. La app no tiene que estar abierta; te avisa cuando algo te espera.",

  overviewLead:
    "El resumen es la página de inicio: la app se abre en él y la primera entrada de la navegación, «Resumen», vuelve a él en cualquier momento (también el logotipo de Gitoodo de arriba). Solo muestra estadísticas: las {strip} de la semana en curso con la tendencia frente a la anterior, la {utilisation} de las plazas de workers, la {activity} de las últimas doce semanas y los {achievements}. No nombra ningún issue ni repositorio concreto.",
  overviewPrimary:
    "Un mosaico lleva como mucho a una lista filtrada: los checks fallidos y la cola abren {issues} filtrado, las plazas de workers {sessions}, el límite del agente el {status}. Las cifras del piloto automático solo cuentan repositorios con el piloto automático activado.",
  overviewQuiet:
    "La {streak} cuenta los días seguidos que terminaron sin ninguna pregunta esperándote más de un día; un solo día perdido no la rompe. El {answerTime} es la mediana.",

  waitingLead:
    "Todo lo que no avanza sin ti cuenta para {needsYou}. Las preguntas y tareas esperan en {questions}, los checks fallidos en {issues} con el filtro rápido {checks}. Cada uno indica su motivo.",
  waitingQuestion:
    "Un agente o el orquestador te pregunta algo, como una decisión o una aprobación. El issue lleva entonces la etiqueta needs-human.",
  waitingQuestionFix:
    "Cómo resolverlo: abre la fila, elige o escribe una respuesta y pulsa {send}. Después el trabajo sigue solo.",
  waitingOverdue:
    "La pregunta tiene un plazo y ya ha vencido. A menudo otros issues esperan la misma respuesta.",
  waitingOverdueFix:
    "Cómo resolverlo: respóndela como cualquier pregunta. Si aún no puedes decidir, pospónla en {questions}; volverá más tarde.",
  waitingChecks:
    "Un pull request tiene checks fallidos, por ejemplo porque fallan las pruebas o la compilación. Así no se fusiona.",
  waitingChecksFix:
    "Cómo resolverlo: {failing} abre la ejecución en la forja. En modo orquestador, el dispatcher suele volver a intentarlo por su cuenta. Si el issue sigue atascado tras tres intentos, decides tú: corregir el fallo, precisar el issue o cerrarlo.",
  waitingResolver:
    "Antes de que un issue atascado llegue a ti, el {resolver} lo intenta exactamente una vez: un agente de IA, antes que los issues nuevos, en el worktree y la rama del issue. Busca la causa, la corrige y entrega como un worker; después el issue vuelve a la cola. Si no funciona, te hace una pregunta con la causa, lo que intentó y una recomendación. Un inicio de sesión o un acceso que solo tú puedes dar se convierte enseguida en pregunta. Para desactivarlo: {setting} en los ajustes del dispatcher o por repositorio.",

  questionsLead:
    "Lo que espera tu respuesta en los repositorios con el piloto automático activado, agrupado por repositorio: primero las preguntas, después las tareas. La nota al final de la lista muestra lo que espera en otros repositorios; un interruptor en los ajustes lo muestra siempre.",
  questionsAnswer:
    "Abre una pregunta para responderla. En las preguntas con formato Gitoodo eliges una opción; {recommendations} adopta las sugerencias del agente.",
  questionsSnooze:
    "{snooze} oculta una pregunta durante una hora, hasta mañana o una semana. El aviso que sigue ofrece «Deshacer»; las preguntas pospuestas están al final de la lista, en «Pospuestas».",
  questionsAi: "{aiPrompt} copia la pregunta y su contexto como prompt para la IA que prefieras.",
  questionsKeys: "{shortcuts}, en el menú de ayuda, muestra todos los atajos de teclado.",
  questionsApprovalsHeading: "Aprobaciones y autores de confianza",
  questionsApprovals:
    "Los issues y pull requests de personas sin permiso de escritura esperan en {list} hasta que decidas. Tu propia cuenta, tu cuenta de worker y las cuentas de worker con las que Gitoodo escribió antes son de confianza automáticamente y nunca esperan.",
  questionsFollowUps:
    "Los issues de seguimiento que proponen los workers van directamente a la cola. Solo cuando un repositorio lo pide esperan aquí tu sí: en sus {repoSettings}, en {workers}, activas o desactivas {approve}; al desactivarlo, las propuestas en espera siguen adelante. El valor predeterminado para todos los repositorios está en {settings} › {dispatcher}.",
  questionsTrust:
    "{trust} en una aprobación deja pasar a partir de ahora todo lo de esa persona y la añade en {settings} › {dispatcher} › {authors}; sus contribuciones en espera avanzan sin respuesta. {undo} lo revierte al instante; más tarde quitas el login allí.",

  boardLead:
    "Todos los repositorios en un solo lugar: cada issue abierto con su estado, su puntuación y el agente que trabaja en él, repartidos en subpáginas. La búsqueda y los filtros lo acotan a repositorios, estados o etiquetas.",
  boardNew:
    "En la vista de un repositorio, {newIssue} añade una tarea: tú la describes, Gitoodo le da un título breve y la convierte en un issue listo, y el piloto automático la trabaja.",
  boardSession: "{session} muestra en un terminal la sesión en curso de un agente.",
  boardDiscuss: "{discuss} pasa un issue al chat.",
  boardPause:
    "{pause} lo detiene todo: ni trabajo nuevo ni fusiones. Los agentes en marcha devuelven sus issues a la cola.",

  chatLead:
    "El chat es un agente de IA con acceso al registro de Gitoodo. Redacta issues a partir de lo que describes, los precisa, informa de cómo van las cosas y pausa repositorios. No escribe código ni fusiona nada.",
  chatProposal:
    "Cuando lo pides expresamente, envía instrucciones directamente a las sesiones en curso. Propone los demás cambios como tarjetas y los aplica solo después de tu OK.",
  chatCommandsHeading: "Comandos",
  chatTriggers:
    "Escribe / para comandos, # para issues y pull requests y @ para repositorios y archivos. Un ? en el campo vacío muestra todos los atajos.",

  reposLead:
    "La barra lateral lista los repositorios de tus cuentas y, bajo cada uno, sus sesiones en curso con su estado. Un clic abre la vista de un repositorio: arriba las sesiones en curso y debajo los issues y pull requests en orden de trabajo.",
  reposGroups:
    "{newGroup} ordena los repositorios en tus propios grupos. Arrastra o pulsa M para mover un repositorio, Alt+flecha para reordenar y F2 para renombrar. Lo que no está en ningún grupo aparece en {ungrouped}.",
  reposFilter:
    "{search} encuentra un repositorio por su nombre. {filters} filtra por forja, cuenta, propietario y estado, y {sort} cambia el orden.",
  reposStates:
    "Cada repositorio tiene un interruptor: piloto automático activado (Gitoodo resuelve sus issues) o en pausa (no empieza ninguna sesión nueva y las que están en curso terminan con normalidad; sus preguntas quedan plegadas en «Para mí», bajo «más de repos sin piloto automático»). Cámbialo en la barra lateral y en {settings}, en {accounts}.",
  reposSettings:
    "Lo que Gitoodo hace en un repositorio está en sus {repoSettings}: el engranaje en la cabecera de su vista, o {menu} en el menú de su fila. Los {settings} de la app guardan solo lo que es igual en todas partes y los valores predeterminados para repositorios nuevos. Cada cambio se guarda al instante.",
  reposLegend:
    "Cada issue y cada repositorio llevan una marca de su estado; el repositorio muestra el más urgente:",
  legendWaiting:
    "Círculo magenta con signo de interrogación: te necesita, hay una pregunta o aprobación abierta.",
  legendWorking: "Anillo que gira: un worker está trabajando en ello ahora. Solo esto gira.",
  legendBlocked:
    "Círculo con una barra: espera a otro issue o a un equipo de workers, o está atascado. La descripción emergente indica el motivo.",
  legendFailing:
    "Triángulo con signo de exclamación: fallan las comprobaciones de la pull request.",
  legendReview: "Rombo: hay una pull request abierta.",
  legendClaimed: "Anillo con un punto: un worker de otro orquestador tiene el issue.",
  legendReady: "Anillo discontinuo: listo, empieza en cuanto haya un hueco libre.",
  legendDone: "Marca de verificación: un worker acaba de terminar; desaparece al rato.",

  statusLead:
    "El icono del pulso, arriba a la derecha, abre {status}. Arriba, una frase dice si todo funciona, con las mismas palabras que el encabezado; debajo, cada parte tiene una línea con su estado. Si una parte tiene un problema, su línea dice qué significa y ofrece el único paso que lo soluciona.",
  statusHint:
    "Cuando una parte te necesita de verdad, por ejemplo porque caducó un token, el aviso con la acción adecuada aparece en el repositorio afectado y en {allRepos}, y recibes una notificación.",

  statusQuiet:
    "Sobre las líneas, unas cifras clave resumen todo el sistema, como los errores y las horas sin fallos de las últimas 24 horas. Cada línea muestra qué hace la parte ahora y qué hizo por última vez, y una franja con una marca por hora del último día. Sale de los registros de los servicios en segundo plano y de lo que la app vio en sus lecturas; las marcas vacías son horas sin registro.",
  leftoversPlace:
    "Los restos, el trabajo que Gitoodo no puede guardar por sí mismo, están en {settings} › {storage}, junto a la limpieza automática.",
  labelsTitle: "Etiquetas de estado y flujo de trabajo",
  labelsLead:
    "El orquestador guía cada issue mediante etiquetas en la forja. Cada grupo de etiquetas pertenece a un solo servicio y solo él lo pone.",
  labelsReady: "Se puede trabajar en él. El dispatcher lo pone en la cola.",
  labelsBlocked: "Espera a otro issue abierto. Cuando ese se cierra, vuelve a estar listo.",
  labelsClarify:
    "Algo se contradice, como las dependencias o el vínculo de un pull request. Un agente intenta aclararlo.",
  labelsProgress: "Un agente trabaja en él.",
  labelsReview: "El pull request está abierto y espera checks en verde.",
  labelsHuman: "Te necesita: hay una pregunta o una aprobación abierta.",
  labelsStalled: "Sigue fallando tras tres intentos y espera tu decisión.",
  labelsFlow:
    "El camino habitual: listo, en curso, en revisión, fusionado. Las preguntas, dependencias y fallos se desvían y vuelven en cuanto se resuelven.",
  labelsPriority:
    "priority:p0 a p3 fija el orden; p0 va primero. Asigna tus propios nombres de etiqueta en {settings}.",

  servicesTitle: "Clasificador, dispatcher y workers",
  servicesLead:
    "En modo orquestador trabajan servicios propios en segundo plano. Siguen funcionando aunque cierres la app.",
  servicesClassifier:
    "Lee issues y pull requests, fija disponibilidad y dependencias, detecta tus respuestas y planifica releases.",
  servicesDispatcher:
    "Reparte los issues listos entre workers, vigila límites y sesiones colgadas y fusiona los pull requests en verde.",
  servicesTriage:
    "Evalúa cada issue nuevo con el modelo más pequeño: tipo, prioridad, tamaño, dependencias. Si falta algo, pregunta. «Desactivado» significa que no está activado en ningún repositorio.",
  servicesWorkers:
    "Un agente de programación por issue, en su propia copia de trabajo. Entrega un pull request y termina.",
  servicesKeychain:
    "Tus tokens de la forja solo se guardan en el llavero del sistema, nunca en archivos. La app y sus servicios en segundo plano los leen sin preguntar, también tras las actualizaciones. Solo si macOS pregunta de todos modos (por ejemplo tras cambiar entre la versión de la App Store y la descarga directa): elige {grant} y luego «Permitir siempre».",
  servicesSetup:
    "Los servicios se configuran en {settings}, en {automation}. Si uno no responde, {status} lo muestra.",

  mergeTitle: "Control de fusiones",
  releasesTitle: "Versiones",
  mergeLead:
    "El orquestador fusiona un pull request en cuanto todos los checks están en verde. Elige el estilo de fusión predeterminado en {settings}, en {automation}, o uno propio en los {repoSettings} del repositorio; el repositorio debe permitirlo.",
  mergeHold: "{hold}: el pull request espera hasta que lo liberes.",
  mergeVeto: "{veto}: nunca se fusiona automáticamente y el issue te espera.",
  mergeRelease: "{release} anula cualquiera de los dos.",
  mergeLimit: "Una fusión automática ya activada en la forja solo se puede detener allí.",
  releaseLead:
    "Una versión es un objetivo por repositorio: qué issues deben estar terminados antes de publicar. El piloto automático trabaja primero en ellos, junto con todo aquello de lo que dependen. En la forja, una versión es un hito con un número de versión como título; sin él, la etiqueta release:next reúne la próxima versión.",
  releasePlan:
    "{new} en el repositorio crea una versión y sugiere su número. Con la bandera de una fila de issue o en el issue lo pones en la próxima versión, en una posterior o en ninguna.",
  releaseFocus:
    "Junto a la versión eliges en qué trabaja el piloto automático: solo en la próxima versión (por defecto), solo en una versión concreta o en todos los issues. Lo que necesita una versión siempre forma parte de ella.",
  releaseManage:
    "El menú de la versión edita su número, su fecha y su descripción, la cierra o la quita. En «N cerradas» del repositorio están sus versiones cerradas; «Reabrir» recupera una.",
  releaseSettings:
    "En {settings} del repositorio eliges una plantilla una vez y la ajustas: cómo avanza el número de versión, qué reglas asignan o sugieren issues, qué pasos se ejecutan al completar y qué debe hacer la sesión de versión.",
  releaseSession:
    "{session} da a un agente de programación o a una terminal el número de versión, los issues y las notas para preparar la versión.",
  releaseComplete:
    "{complete} muestra primero el plan: adónde van los issues abiertos y cada paso, con los irreversibles marcados. Solo tu confirmación lo ejecuta; un paso fallido se puede reintentar u omitir.",
  releaseCommands:
    "Los pasos de comando ejecutan scripts que trae tu repositorio (por ejemplo en scripts/release/), en tu copia de trabajo local y sin token.",
  releaseDue:
    "La fecha límite es un punto de decisión: Gitoodo pregunta si publicas, aplazas o amplías. Nunca se recorta nada automáticamente.",
  releaseOptional: "Si un repositorio planifica versiones se decide en su página de detalle.",
  releaseRights:
    "Antes de escribir nada, Gitoodo comprueba que el token tenga los permisos que necesitan los pasos (cambiar versiones e issues, crear tags y versiones). Si falta uno, el plan lo nombra y no cambia nada.",

  settingsLead:
    "El engranaje de arriba a la derecha abre los ajustes. {search} encuentra cualquier ajuste por palabra clave.",

  troubleTitle: "Solución de problemas",
  troubleLead:
    "Gitoodo informa de los problemas donde ocurren: como una barra bajo la cabecera o en {status}. {fix} lleva directamente al ajuste adecuado.",
  troubleToken:
    "Crea un token nuevo y pégalo en «Reemplazar token …» de la cuenta. El diálogo muestra qué permisos necesita.",
  troubleKeychain: "Elige {grant}. Si macOS pregunta, confirma con «Permitir siempre».",
  troubleNetwork:
    "Comprueba la red, la VPN y la dirección de la forja. Gitoodo lo vuelve a intentar solo.",
  troubleRate:
    "La forja está limitando las peticiones. Espera unos minutos; la próxima sincronización lo recupera todo.",
  troubleAgent:
    "Vuelve a iniciar sesión en el agente de programación desde un terminal. Después el dispatcher vuelve a iniciar workers.",
  troubleService: "{restart} en el estado suele bastar. Si no, reinicia la app.",
  troubleMore: "Si nada funciona: {log} muestra los detalles y con {feedback} nos escribes.",
  overviewAchievements:
    "Los {achievements} son discretos: la {streak}, la mejor semana y el mejor día de las semanas leídas y el hito de fusiones alcanzado. Solo aparece lo alcanzado.",
  boardQuick:
    "Los filtros rápidos sobre la lista muestran con un clic lo importante: {held}, {checks}, {blocked}, {stalled} y {next}. Cada uno indica su número y solo aparece si encuentra algo; un segundo clic lo quita.",
  boardDone:
    "Cada repositorio termina con el grupo {done}, plegado: los issues cerrados recientemente, los más nuevos primero, con su fecha, «no planificado» donde la forja lo registra y el pull request que los cerró. Se leen solo al desplegarlo; {more} trae los anteriores. El filtro rápido {quick} muestra los hechos esta semana; con {include}, la búsqueda y las etiquetas incluyen también los hechos.",
  mergeWhere:
    "Retén o veta un pull request en su fila de {issues} con {gate}. El filtro rápido {held} reúne en un solo lugar todos los pull requests retenidos o vetados, con el botón para liberarlos.",
  statusActivity:
    "Cada escritura del orquestador en la forja, la más reciente primero: qué issue o pull request, qué se escribió y por qué, correcta o fallida. Solo se carga al abrirla.",
};

export const guideAr: Texts = {
  title: "مركز المساعدة",
  close: "إغلاق المساعدة",
  search: "البحث في المساعدة",
  empty: "لا يوجد موضوع يطابق «{query}».",
  topics: "المواضيع",
  allTopics: "كل المواضيع",
  about: "مساعدة حول {topic}",
  tourStart: "بدء الجولة التعريفية",
  docsLink: "التوثيق الكامل",
  docsLinkHint: "يفتح التوثيق على الإنترنت لهذا الموضوع في المتصفح",

  introTitle: "ما هو Gitoodo؟",
  introLead:
    "Gitoodo منسّق لوكلاء البرمجة بالذكاء الاصطناعي. يُوصف العمل في مشكلات على منصتك: تكتبها بنفسك، أو تصف هدفك في المحادثة فتُنشأ لك. يوزّعها Gitoodo على الوكلاء، وهم يسلّمون طلبات سحب.",
  introLedger:
    "تبقى المنصة المصدر الوحيد للحقيقة: التسميات والتعليقات وطلبات السحب تُظهر دائمًا من يعمل على ماذا. لا تتدخل إلا حين ينتظرك سؤال أو موافقة أو عطل.",
  introStep1:
    "تنشأ مشكلة: تكتبها بنفسك في المنصة أو عبر {newIssue} في عرض أحد المستودعات، أو يصوغها {chat} من هدفك وينشئها بعد موافقتك. ويمكن للعامل أيضًا أن يقترح مشكلة متابعة لعمل خارج مشكلته؛ فتدخل قائمة الانتظار مباشرة ما لم يطلب المستودع موافقتك.",
  introStep2: "يفحصها المصنِّف ويضع عليها علامة الجاهزية.",
  introStep3: "يشغّل الموزِّع وكيلًا. يعمل الوكيل في نسخة عمل خاصة به ويفتح طلب سحب.",
  introStep4: "حين تنجح كل الفحوص، يدمج Gitoodo طلب السحب ويغلق المشكلة.",
  introDirectHeading: "بدون المنسّق",
  introDirect:
    "بدون المنسّق (الوضع المباشر، وكذلك نسخة المتجر) لا يشغّل Gitoodo أي وكلاء. يعرض {allRepos} المشكلات وطلبات السحب المفتوحة في كل مستودعاتك وحساباتك، ويعرض {questions} ما ينتظر إجابتك، مع عدّاد وإشعارات. بدّل الوضع في {settings} ضمن {automation}.",
  introLeadDirect:
    "يعرض Gitoodo عمل كل مستودعاتك وحساباتك في مكان واحد ويُنبّهك حين ينتظرك شيء. يُوصف العمل في مشكلات وطلبات سحب على منصتك.",
  dailyLeadDirect: "يومك مع Gitoodo ثلاث خطوات قصيرة:",
  daily3Direct:
    "في {allRepos} ترى المشكلات وطلبات السحب المفتوحة في كل المستودعات؛ ويضيّقها البحث والمرشّحات.",
  overviewLeadDirect:
    "النظرة العامة هي الصفحة الرئيسية: يفتح التطبيق عليها، وأول بند في التنقل، «نظرة عامة»، يعيدك إليها في أي وقت (وكذلك شعار Gitoodo في الأعلى). وهي تعرض الإحصاءات فقط: {strip} للأسبوع الجاري مع الاتجاه مقارنة بالأسبوع الماضي، و{activity} آخر اثني عشر أسبوعًا، و{achievements}. لا تذكر أي مشكلة أو مستودع بعينه.",
  overviewPrimaryDirect:
    "تقود البلاطة على الأكثر إلى قائمة مرشّحة: الفحوص الفاشلة تفتح {issues} مرشّحة.",
  questionsLeadDirect:
    "ما ينتظر إجابتك في مستودعاتك، مجمّعًا حسب المستودع: الأسئلة أولًا ثم المهام.",
  boardLeadDirect:
    "كل المستودعات في مكان واحد: المشكلات وطلبات السحب المفتوحة مع حالتها، موزّعة على صفحات فرعية. ويضيّق البحث والمرشّحات العرض إلى مستودعات أو حالات أو تسميات.",
  reposLeadDirect:
    "يسرد الشريط الجانبي مستودعات حساباتك. ونقرة تفتح عرض المستودع مع مشكلاته وطلبات السحب المفتوحة فيه.",
  settingsAutomationDirect:
    "الوضع: هنا تشغّل المنسّق الذي يوزّع مشكلاتك على وكلاء البرمجة بالذكاء الاصطناعي.",

  dailyTitle: "كيف تعمل مع Gitoodo",
  dailyLead: "يومك مع Gitoodo أربع خطوات قصيرة:",
  daily1: "تكفي نظرة إلى الشريط العلوي: {ok}، أو كم شيئًا يحتاج إليك. ونقرة تأخذك إليه.",
  daily2: "أجب في {questions} عن أسئلة الوكلاء. تصل إجابتك إلى المشكلة كتعليق، ويتابع العمل.",
  daily3:
    "أضف عملًا جديدًا عبر {newIssue} في عرض أحد المستودعات أو خطّط له في {chat}. ويتولى الطيار الآلي المشكلات الجاهزة بنفسه.",
  daily4:
    "تحت كل مستودع في الشريط الجانبي جلساته الجارية. وفي عرض المستودع تكون كل جلسة بلاطة؛ ونقرة تكبّرها، وهناك تنقر داخل الطرفيّة لتكتب فيها مباشرةً أو توقف مؤقتًا.",
  dailyRest:
    "يتولى Gitoodo الباقي في الخلفية. لا يلزم أن يبقى التطبيق مفتوحًا؛ فهو يُعلمك حين ينتظرك شيء.",

  overviewLead:
    "النظرة العامة هي الصفحة الرئيسية: يفتح التطبيق عليها، وأول بند في التنقل، «نظرة عامة»، يعيدك إليها في أي وقت (وكذلك شعار Gitoodo في الأعلى). وهي تعرض الإحصاءات فقط: {strip} للأسبوع الجاري مع الاتجاه مقارنة بالأسبوع الماضي، و{utilisation} خانات العمّال، و{activity} آخر اثني عشر أسبوعًا، و{achievements}. لا تذكر أي مشكلة أو مستودع بعينه.",
  overviewPrimary:
    "تقود البطاقة على الأكثر إلى قائمة مفلترة: الفحوص الفاشلة وقائمة الانتظار تفتح {issues} مفلترة، وخانات العمّال تفتح {sessions}، وحد الوكيل يفتح {status}. أرقام الطيار الآلي تحسب فقط المستودعات التي شُغّل فيها الطيار الآلي.",
  overviewQuiet:
    "تَعُدّ {streak} الأيام المتتالية التي انتهت دون سؤال ينتظرك أكثر من يوم؛ ولا يقطعها يوم واحد فائت. {answerTime} هو الوسيط.",

  waitingLead:
    "كل ما لا يتقدم من دونك يُحسب ضمن {needsYou}. تنتظر الأسئلة والمهام في {questions}، والفحوص الفاشلة في {issues} مع المرشح السريع {checks}. كل عنصر يذكر سببه.",
  waitingQuestion:
    "يسألك وكيل أو المنسّق عن شيء، كقرار أو موافقة. وتحمل المشكلة حينها التسمية needs-human.",
  waitingQuestionFix:
    "طريقة الحل: افتح الصف، واختر إجابة أو اكتبها، ثم {send}. بعدها يتابع العمل وحده.",
  waitingOverdue: "للسؤال موعد نهائي وقد انقضى. وكثيرًا ما تنتظر مشكلات أخرى الإجابة نفسها.",
  waitingOverdueFix:
    "طريقة الحل: أجب عنه كأي سؤال. وإن لم تستطع القرار بعد فأجّله في {questions}؛ وسيعود لاحقًا.",
  waitingChecks: "لطلب سحب فحوص فاشلة، مثلًا لأن الاختبارات أو البناء تفشل. ولن يُدمج هكذا.",
  waitingChecksFix:
    "طريقة الحل: يفتح {failing} التشغيل على المنصة. في وضع المنسّق يعيد الموزِّع المحاولة بنفسه غالبًا. وإن بقيت المشكلة عالقة بعد ثلاث محاولات فالقرار لك: أصلح العطل أو وضّح المشكلة أو أغلقها.",
  waitingResolver:
    "قبل أن تصل إليك مهمة عالقة، يحاول {resolver} حلها مرة واحدة فقط: وكيل ذكاء اصطناعي قبل المهام الجديدة، في شجرة العمل والفرع الخاصين بالمهمة. يبحث عن السبب ويصلحه ويسلّم مثل العامل؛ ثم تعود المهمة إلى الطابور. وإن لم ينجح، يطرح عليك سؤالًا بالسبب وما جرّبه وتوصية. أما تسجيل الدخول أو الصلاحية التي لا يمنحها سواك فتصبح سؤالًا فورًا. لإيقافه: {setting} في إعدادات الموزِّع أو لكل مستودع.",

  questionsLead:
    "ما ينتظر إجابتك في المستودعات التي يعمل فيها الطيار الآلي، مجمّعًا حسب المستودع: الأسئلة أولًا ثم المهام. وتُظهر الملاحظة في آخر القائمة ما ينتظر في المستودعات الأخرى؛ ومفتاح في الإعدادات يُظهره دائمًا.",
  questionsAnswer:
    "افتح سؤالًا للإجابة عنه. في أسئلة صيغة Gitoodo تختار خيارًا؛ ويعتمد {recommendations} اقتراحات الوكيل.",
  questionsSnooze:
    "يُخفي {snooze} سؤالًا لساعة أو حتى الغد أو لأسبوع. يتيح التنبيه بعدها «تراجع»، وتجد الأسئلة المؤجَّلة في آخر القائمة تحت «المؤجَّلة».",
  questionsAi: "ينسخ {aiPrompt} السؤال وسياقه كموجّه لأي ذكاء اصطناعي تختاره.",
  questionsKeys: "يعرض {shortcuts} في قائمة المساعدة كل اختصارات لوحة المفاتيح.",
  questionsApprovalsHeading: "الموافقات والمؤلفون الموثوقون",
  questionsApprovals:
    "تنتظر المسائل وطلبات السحب من أشخاص بلا صلاحية كتابة في {list} حتى تقرّر. حسابك وحساب العامل لديك وحسابات العمال التي كتب بها Gitoodo من قبل موثوقة تلقائيًا ولا تنتظر أبدًا.",
  questionsFollowUps:
    "تدخل مشكلات المتابعة التي يقترحها العمّال قائمة الانتظار مباشرة. ولا تنتظر موافقتك هنا إلا إذا طلب المستودع ذلك: في {repoSettings} الخاصة به ضمن {workers} تفعّل {approve} أو توقفه؛ وعند الإيقاف تمضي المقترحات المنتظرة. والافتراضي لكل المستودعات في {settings} › {dispatcher}.",
  questionsTrust:
    "يتيح {trust} في الموافقة مرور كل ما يأتي من هذا الشخص من الآن دون سؤال ويضيفه في {settings} › {dispatcher} › {authors}؛ وتمضي مساهماته المنتظرة دون إجابة. يُلغي {undo} ذلك فورًا، ولاحقًا تزيل اسم الدخول من هناك.",

  boardLead:
    "كل المستودعات في مكان واحد: كل مشكلة مفتوحة مع حالتها ونقاطها والوكيل الذي يعمل عليها، موزّعة على صفحات فرعية. ويضيّق البحث والمرشّحات العرض إلى مستودعات أو حالات أو تسميات.",
  boardNew:
    "في عرض المستودع، يضيف {newIssue} مهمة: تصفها أنت، ويمنحها Gitoodo عنوانًا قصيرًا ويحوّلها إلى مشكلة جاهزة، ويعمل عليها الطيار الآلي.",
  boardSession: "يعرض {session} جلسة وكيل جارية في طرفية.",
  boardDiscuss: "يسلّم {discuss} المشكلة إلى المحادثة.",
  boardPause:
    "يوقف {pause} كل شيء: لا عمل جديد ولا دمج. ويعيد الوكلاء العاملون مشكلاتهم إلى قائمة الانتظار.",

  chatLead:
    "المحادثة وكيل ذكاء اصطناعي يصل إلى سجلّ مهام Gitoodo. يصوغ المشكلات مما تصفه ويوضّحها، ويُخبرك بالحال، ويوقف المستودعات مؤقتًا. لا يكتب شيفرة ولا يدمج شيئًا.",
  chatProposal:
    "عندما تطلب ذلك صراحةً، يرسل التعليمات مباشرةً إلى الجلسات الجارية. ويقترح التغييرات الأخرى في بطاقات ولا يطبّقها إلا بعد موافقتك.",
  chatCommandsHeading: "الأوامر",
  chatTriggers:
    "اكتب / للأوامر، و# للمشكلات وطلبات السحب، و@ للمستودعات والملفات. والرمز ? في الحقل الفارغ يعرض كل الاختصارات.",

  reposLead:
    "يسرد الشريط الجانبي مستودعات حساباتك، وتحت كل مستودع جلساته الجارية مع حالتها. ونقرة تفتح عرض المستودع: في الأعلى الجلسات الجارية، وتحتها المشكلات وطلبات السحب بترتيب العمل.",
  reposGroups:
    "يرتّب {newGroup} المستودعات في مجموعاتك الخاصة. اسحب أو اضغط M لنقل مستودع، وAlt+سهم لإعادة الترتيب، وF2 لإعادة التسمية. وما ليس في مجموعة يظهر تحت {ungrouped}.",
  reposFilter:
    "يجد {search} المستودع باسمه. ويحصر {filters} حسب المنصة والحساب والمالك والحالة، ويغيّر {sort} الترتيب.",
  reposStates:
    "لكل مستودع مفتاح واحد: الطيار الآلي مفعّل (يعالج Gitoodo مشكلاته) أو متوقف مؤقتًا (لا تبدأ جلسة جديدة، والجلسات الجارية تنتهي كالمعتاد؛ وتبقى أسئلته مطويّة في «أسئلة لي» تحت «من مستودعات بلا طيار آلي»). بدّله في الشريط الجانبي وفي {settings} ضمن {accounts}.",
  reposSettings:
    "ما يفعله Gitoodo في مستودع ما موجود في {repoSettings} الخاصة به: الترس في رأس عرضه، أو {menu} في قائمة صفه. لا تحتفظ {settings} التطبيق إلا بما هو واحد في كل مكان وبالقيم الافتراضية للمستودعات الجديدة. يُحفظ كل تغيير فورًا.",
  reposLegend: "أمام كل مشكلة وكل مستودع علامة لحالته؛ ويعرض المستودع أكثرها إلحاحًا:",
  legendWaiting: "دائرة أرجوانية بعلامة استفهام: يحتاجك، سؤال أو موافقة مفتوحة.",
  legendWorking: "حلقة تدور: عامل يعمل عليها الآن. لا شيء غيرها يدور.",
  legendBlocked: "دائرة بخط أفقي: تنتظر مشكلة أخرى أو جهاز عمل، أو متعثّرة. يذكر التلميح السبب.",
  legendFailing: "مثلث بعلامة تعجّب: فحوص طلب السحب تفشل.",
  legendReview: "معيّن: طلب سحب مفتوح.",
  legendClaimed: "حلقة بنقطة: عامل منسّق آخر يحتفظ بالمشكلة.",
  legendReady: "حلقة متقطعة: جاهزة، تبدأ حين يتوفر مكان.",
  legendDone: "علامة صح: انتهى عامل للتو؛ تختفي بعد قليل.",

  statusLead:
    "تفتح أيقونة النبض أعلى الشاشة {status}. في الأعلى جملة واحدة تقول هل يعمل كل شيء، بالكلمات نفسها التي في الرأس؛ وتحتها سطر لكل جزء مع حالته. وإذا كان في جزء مشكلة، يقول سطره ماذا تعني ويعرض الخطوة الوحيدة التي تصلحها.",
  statusHint:
    "عندما يحتاج إليك جزء فعلًا، مثلًا لانتهاء صلاحية رمز، تظهر الملاحظة مع الإجراء المناسب عند المستودع المعني وفي {allRepos}، ويصلك إشعار.",

  statusQuiet:
    "فوق الأسطر أرقام رئيسية للنظام كله، مثل الأخطاء والساعات بلا أعطال خلال آخر 24 ساعة. يعرض كل سطر ما يفعله الجزء الآن وما فعله آخر مرة، وشريطًا فيه علامة لكل ساعة من اليوم الأخير. مصدره سجلات خدمات الخلفية وما رآه التطبيق عند قراءاته؛ العلامات الفارغة ساعات بلا تسجيل.",
  leftoversPlace:
    "البقايا، أي العمل الذي لا يستطيع Gitoodo حفظه بنفسه، تجدها في {settings} › {storage}، مع التنظيف التلقائي.",
  labelsTitle: "تسميات الحالة وسير العمل",
  labelsLead:
    "يقود المنسّق كل مشكلة عبر تسميات على المنصة. ولكل مجموعة تسميات خدمة واحدة تملكها، وهي وحدها تضعها.",
  labelsReady: "يمكن العمل عليها. ويضعها الموزِّع في قائمة الانتظار.",
  labelsBlocked: "تنتظر مشكلة مفتوحة أخرى. وحين تُغلق تلك تعود جاهزة.",
  labelsClarify: "ثمة تناقض، كالتبعيات أو ربط طلب سحب. ويحاول وكيل توضيحه.",
  labelsProgress: "يعمل عليها وكيل.",
  labelsReview: "طلب السحب مفتوح وينتظر نجاح الفحوص.",
  labelsHuman: "يحتاجك: سؤال أو موافقة مفتوحة.",
  labelsStalled: "ما زالت تفشل بعد ثلاث محاولات وتنتظر قرارك.",
  labelsFlow:
    "المسار المعتاد: جاهزة، قيد العمل، قيد المراجعة، مدموجة. وتتفرع الأسئلة والتبعيات والأعطال ثم تعود حين تُحل.",
  labelsPriority:
    "تحدد priority:p0 إلى p3 الترتيب، وتأتي p0 أولًا. اربط أسماء تسمياتك الخاصة في {settings}.",

  servicesTitle: "المصنِّف والموزِّع والعمّال",
  servicesLead: "في وضع المنسّق تعمل خدمات مخصّصة في الخلفية، وتستمر حتى عند إغلاق التطبيق.",
  servicesClassifier:
    "يقرأ المشكلات وطلبات السحب، ويحدد الجاهزية والتبعيات، ويتعرّف على إجاباتك، ويخطط للإصدارات.",
  servicesDispatcher:
    "يوزّع المشكلات الجاهزة على العمّال، ويراقب الحدود والجلسات العالقة، ويدمج طلبات السحب الناجحة.",
  servicesTriage:
    "يقيّم كل مشكلة جديدة بأصغر نموذج: النوع والأولوية والحجم والتبعيات. وإن نقص شيء يسأل. «متوقف» يعني أنه غير مفعّل في أي مستودع.",
  servicesWorkers: "وكيل برمجة لكل مشكلة، في نسخة عمل خاصة به. يسلّم طلب سحب ثم ينتهي.",
  servicesKeychain:
    "رموز منصتك محفوظة في سلسلة مفاتيح النظام فقط، ولا تُكتب في ملفات أبدًا. يقرؤها التطبيق وخدمات الخلفية دون أي سؤال، حتى بعد التحديثات. فقط إذا سأل macOS رغم ذلك (مثلًا بعد التبديل بين نسخة App Store والتنزيل المباشر): اختر {grant} ثم «السماح دائمًا».",
  servicesSetup:
    "تُضبط الخدمات في {settings} ضمن {automation}. وإن لم تستجب إحداها يُظهر ذلك {status}.",

  mergeTitle: "التحكم في الدمج",
  releasesTitle: "الإصدارات",
  mergeLead:
    "يدمج المنسّق طلب السحب حين تنجح كل الفحوص. اختر طريقة الدمج الافتراضية في {settings} ضمن {automation}، أو طريقة خاصة بالمستودع في {repoSettings}؛ ويجب أن يسمح بها المستودع.",
  mergeHold: "{hold}: ينتظر طلب السحب حتى تُطلقه.",
  mergeVeto: "{veto}: لا يُدمج تلقائيًا أبدًا، وتنتظرك المشكلة.",
  mergeRelease: "يُلغي {release} أيًّا منهما.",
  mergeLimit: "الدمج التلقائي المفعّل مسبقًا على المنصة لا يمكن إيقافه إلا هناك.",
  releaseLead:
    "الإصدار هدف واحد لكل مستودع: ما المشكلات التي يجب أن تكتمل قبل أن تنشر. يعمل الطيار الآلي عليها أولًا، ومعها كل ما تعتمد عليه. وعلى المنصة يكون الإصدار معلمًا عنوانه رقم إصدار؛ وإن لم يوجد، تجمع التسمية release:next الإصدار التالي.",
  releasePlan:
    "ينشئ {new} في المستودع إصدارًا ويقترح رقمه. وبالراية في صف المشكلة أو داخل المشكلة تضعها في الإصدار التالي أو في إصدار لاحق أو لا تضعها في أي إصدار.",
  releaseFocus:
    "بجانب الإصدار تختار ما يعمل عليه الطيار الآلي: الإصدار التالي فقط (الافتراضي)، أو إصدار محدد فقط، أو كل المشكلات. ما يحتاجه الإصدار يبقى دائمًا جزءًا منه.",
  releaseManage:
    "تعدّل قائمة الإصدار رقمه وتاريخه ووصفه، أو تغلقه أو تزيله. وتحت «N مغلق» في المستودع تجد إصداراته المغلقة؛ و«إعادة الفتح» تعيد أحدها.",
  releaseSettings:
    "في {settings} الخاصة بالمستودع تختار قالبًا مرة واحدة وتعدّله: كيف يتقدم رقم الإصدار، وأي القواعد تُسند المشكلات أو تقترحها، وأي الخطوات تعمل عند الإكمال، وما الذي يجب أن تفعله جلسة الإصدار.",
  releaseSession:
    "تعطي {session} وكيل برمجة أو طرفية رقم الإصدار والمشكلات والملاحظات لتجهيز الإصدار.",
  releaseComplete:
    "يعرض {complete} الخطة أولًا: أين تذهب المشكلات المفتوحة وكل خطوة، مع تمييز الخطوات التي لا يمكن التراجع عنها. ولا يُنفَّذ شيء إلا بعد تأكيدك؛ ويمكن إعادة الخطوة الفاشلة أو تخطيها.",
  releaseCommands:
    "تشغّل خطوات الأوامر سكربتات يوفّرها مستودعك (مثلًا ضمن scripts/release/)، في نسختك المحلية من دون أي رمز وصول.",
  releaseDue:
    "تاريخ الاستحقاق نقطة قرار: يسألك Gitoodo هل تُصدر أو تؤجّل أو تمدّد. ولا يُحذف شيء تلقائيًا أبدًا.",
  releaseOptional: "تحدد في صفحة تفاصيل المستودع هل يخطط للإصدارات.",
  releaseRights:
    "قبل كتابة أي شيء يتحقق Gitoodo من أن للرمز الصلاحيات التي تحتاجها الخطوات (تغيير الإصدارات والمشكلات، وإنشاء الوسوم والإصدارات). إن نقصت صلاحية سمّاها الخطة ولم تغيّر شيئًا.",

  settingsLead: "يفتح الترس أعلى الشاشة الإعدادات. ويجد {search} أي إعداد بكلمة مفتاحية.",

  troubleTitle: "استكشاف الأخطاء",
  troubleLead:
    "يُبلغ Gitoodo عن المشكلات حيث تقع: كشريط تحت الترويسة أو في {status}. وينقلك {fix} مباشرة إلى الإعداد المناسب.",
  troubleToken:
    "أنشئ رمزًا جديدًا والصقه في «استبدال الرمز …» على الحساب. ويُظهر مربع الحوار الصلاحيات التي يحتاجها.",
  troubleKeychain: "اختر {grant}. وإذا سأل macOS فأكّد بـ«السماح دائمًا».",
  troubleNetwork: "تحقق من الشبكة وVPN وعنوان المنصة. ويعيد Gitoodo المحاولة وحده.",
  troubleRate: "المنصة تُبطئ الطلبات. انتظر بضع دقائق؛ وستستدرك المزامنة التالية كل شيء.",
  troubleAgent: "سجّل الدخول مجددًا إلى وكيل البرمجة في طرفية. بعدها يعود الموزِّع لتشغيل العمّال.",
  troubleService: "غالبًا يكفي {restart} من الحالة. وإلا فأعد تشغيل التطبيق.",
  troubleMore: "إن لم ينفع شيء: يعرض {log} التفاصيل، ويوصلك {feedback} إلينا.",
  overviewAchievements:
    "تبقى {achievements} هادئة: {streak}، وأفضل أسبوع ويوم في الأسابيع المقروءة، ومَعلم الدمج الذي تحقق. لا يظهر إلا ما تحقق.",
  boardQuick:
    "تعرض المرشحات السريعة فوق القائمة المهم بنقرة واحدة: {held} و{checks} و{blocked} و{stalled} و{next}. يذكر كل منها عدده ولا يظهر إلا إذا وجد شيئًا؛ والنقرة الثانية تلغيه.",
  boardDone:
    "ينتهي كل مستودع بمجموعة {done} مطوية: المشكلات المغلقة مؤخرًا، الأحدث أولًا، مع التاريخ و«غير مخطط لها» حيث تسجّل منصة الاستضافة ذلك، وطلب السحب الذي أغلقها. لا تُقرأ إلا عند فتحها؛ ويجلب {more} الأقدم. يعرض المرشح السريع {quick} ما أُنجز هذا الأسبوع؛ ومع {include} يشمل البحث والتسميات المنجزة أيضًا.",
  mergeWhere:
    "أوقف طلب سحب أو اعترض عليه في صفه ضمن {issues} عبر {gate}. يجمع المرشح السريع {held} كل طلبات السحب الموقوفة والمعترض عليها في مكان واحد، مع زر الإفراج عنها.",
  statusActivity:
    "كل كتابة للمنسّق على المنصة، الأحدث أولًا: أي مشكلة أو طلب سحب، وماذا كُتب ولماذا، ناجحة أو فاشلة. لا تُحمَّل إلا عند فتحها.",
};
