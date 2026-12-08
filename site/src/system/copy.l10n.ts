// Translations of the system graphic copy (#748); English, the checked source, is in copy.ts.
// Kept apart so the English spell check (_typos.toml) can skip them, as with site/src/copy/*.ts.

import type { SystemCopy } from "./copy";

export const de: SystemCopy = {
  title: "Vom Issue bis zum Merge. Du greifst nur ein, wenn es dich braucht.",
  intro:
    "Gitoodo liest deine Forge, gibt bereite Issues an Coding-Agenten auf diesem oder weiteren Rechnern und mergt, sobald die Checks durch sind, die dein Repo verlangt. Du gibst Ziel und Architektur vor, entscheidest bei Rückfragen und kannst jederzeit anhalten.",
  role: "Du programmierst nicht mehr jede Zeile – du steuerst: Richtung, Architektur, Abnahme.",
  you: "Du",
  proofs: [
    "Jede Änderung kommt als Pull Request und wird erst nach den Checks gemergt, die dein Repo verlangt, in deinem Merge-Stil. Verlangt es Reviews, wartet Gitoodo auf sie; Änderungswünsche vertrauter Reviewer gehen zurück an den Worker.",
    "Agenten fragen im Issue nach, statt zu raten; die Frage wartet auf dich.",
    "Alles oder einzelne Repos jederzeit pausieren, jeden Pull Request anhalten oder per Veto stoppen.",
  ],
  figure: "Ablauf eines Issues durch Gitoodo",
  stations: {
    idea: {
      label: "Idee",
      explain: "Aus einer Idee wird ein Issue: in der Gitoodo-App oder direkt in deiner Forge.",
    },
    forge: {
      label: "Forge",
      explain:
        "GitHub, Forgejo, Gitea oder GitLab: Issues, Kommentare, Pull Requests und Checks liegen hier.",
    },
    triage: {
      label: "Triage",
      explain:
        "Liest jedes neue Issue einmal mit dem kleinsten Modell deines Agenten: Typ, Priorität, Größe, Duplikate und Abhängigkeiten. Setzt nur Labels, die keine Person gesetzt hat, und fragt im Issue nur nach einer Entscheidung, die bei dir liegt, oder bei einem wahrscheinlichen Duplikat.",
    },
    classifier: {
      label: "Klassifizierer",
      explain:
        "Prüft Autor und Inhalt und setzt `ready`; sonst fragt er zuerst nach Freigabe oder Klärung und setzt `needs-human`.",
    },
    dispatcher: {
      label: "Dispatcher",
      explain:
        "Reiht bereite Issues ein, die des nächsten Releases zuerst, sonst nach Priorität und Alter, und startet für jedes einen Worker auf dem passendsten Rechner mit freiem Platz: einem, der seinen Worktree schon hat, sonst dem am wenigsten ausgelasteten. Sind alle Plätze belegt, wartet das Issue. Ein Issue der Größe S bekommt einen Worker mit dem kleineren Modell.",
    },
    local: {
      kind: "Worker",
      label: "Dieser Rechner",
      explain:
        "Jeder Worker ist ein Coding-Agent in eigenem Worktree und Branch. Er startet für ein Issue und endet, wenn er den Pull Request übergibt oder eine Frage stellt.",
    },
    remote: {
      kind: "Worker",
      label: "Remote-Rechner",
      explain:
        "Weitere Rechner, auf denen der Dispatcher Worker per SSH startet. Dein Forge-Token bleibt auf diesem Rechner: Er pusht ihre Arbeit und öffnet den Pull Request.",
    },
    human: {
      label: "Gitoodo",
      explain:
        "Die Gitoodo-App: Aus deinen Ideen werden Issues in der Forge, und die Frage eines Agenten kommt hier als Karte an. Deine Antwort geht ans Issue.",
    },
    pr: {
      label: "Pull Request",
      explain:
        "Der Worker öffnet ihn mit `Closes #N` und endet; sein Platz ist frei für das nächste Issue.",
    },
    checks: {
      label: "Checks",
      explain:
        "Gemergt wird erst, wenn die verlangten Checks durch sind; ein Repo ganz ohne CI nach kurzer Wartezeit. Rote Checks starten den Worker im selben Branch neu; nach standardmäßig drei Neustarts oder sofort bei einem Merge-Konflikt ist das Issue `stalled` und geht an den Resolver.",
    },
    resolver: {
      label: "Resolver",
      explain:
        "Ist ein Issue `stalled`, gibt der Dispatcher es sofort an den Resolver: einen KI-Lauf, der vor der Warteschlange den nächsten freien Platz nimmt, bevorzugt auf dem Rechner, auf dem das Issue hängen blieb, im Worktree herausfindet, warum, und es behebt – oder dich fragt. Ein Versuch pro Hänger, nie eine Schleife.",
    },
    merge: {
      label: "Merge",
      explain:
        "In deinem Merge-Stil, festgelegt auf den geprüften Commit. Danach schließt das Issue und der Worktree wird aufgeräumt.",
    },
  },
  steps: [
    "Aus einer Idee wird ein Issue: in der Gitoodo-App oder direkt in deiner Forge (GitHub, Forgejo, Gitea oder GitLab).",
    "Die Triage liest jedes neue Issue einmal mit dem kleinsten Modell: Sie setzt Typ, Priorität und Größe, wo keine Person es getan hat, vermerkt Abhängigkeiten und fragt im Issue nur nach, wenn eine Entscheidung fehlt, die bei dir liegt, oder es sehr wahrscheinlich ein Duplikat ist.",
    "Der Klassifizierer prüft Autor und Inhalt und setzt `ready`, sonst fragt er zuerst nach Freigabe oder Klärung und setzt `needs-human`.",
    "Der Dispatcher reiht bereite Issues ein, die des nächsten Releases zuerst, sonst nach Priorität und Alter, wählt den passendsten Rechner mit freiem Platz (einen, der den Worktree des Issues hat, sonst den am wenigsten ausgelasteten) und markiert das Issue `in-progress`. Sind alle Plätze belegt, wartet das Issue in der Warteschlange. Ein Issue der Größe S bekommt einen Worker mit dem kleineren Modell.",
    "Er startet einen Worker für das Issue: einen Coding-Agenten in eigenem Worktree und Branch, auf diesem Rechner oder auf einem Remote-Rechner per SSH.",
    "Braucht der Agent eine Entscheidung, fragt er im Issue, und sein Worker endet; der Platz wird frei. Das Issue wartet mit `needs-human`, die Frage erreicht dich als Karte in der Gitoodo-App.",
    "Deine Antwort geht ans Issue. Der Klassifizierer erkennt sie und setzt wieder `ready`; ein neuer Worker macht mit deiner Antwort im Auftrag weiter.",
    "Der Worker öffnet den Pull Request mit `Closes #N` und endet; auf seinem Platz startet das nächste bereite Issue.",
    "Der Dispatcher wartet auf die Checks. Rote Checks starten den Worker im selben Branch neu; nach standardmäßig drei Neustarts (auch Hänger und Läufe ohne Pull Request zählen) oder sofort bei einem Merge-Konflikt ist das Issue `stalled` und geht an den Resolver.",
    "Ein `stalled`-Issue geht sofort an den Resolver: einen KI-Lauf, der vor der Warteschlange den nächsten freien Platz nimmt, bevorzugt auf dem Rechner, auf dem das Issue hängen blieb, im Worktree und Branch des Issues arbeitet und die Ursache behebt. Gelöst ist das Issue wieder `ready`, und der nächste Worker macht in seinem Branch weiter: Pull Request, Checks, Merge; sonst fragt dich der Resolver. Ein Versuch pro Hänger, nie eine Schleife.",
    "Sind die verlangten Checks durch, mergt er in deinem Merge-Stil, schließt das Issue und räumt den Worktree auf.",
  ],
  states: {
    idea: "Neue Idee",
    filed: "Gitoodo legt das Issue an",
    opened: "Issue eröffnet",
    triage: "Triage: das kleinste Modell liest das Issue",
    "triaged-s": "Triage: Priorität P1, Größe S",
    "triaged-m": "Triage: Priorität P2, Größe M",
    ready: "Klassifiziert: ready",
    queued: "Nach Priorität eingereiht",
    full: "Alle Worker-Plätze belegt: wartet auf einen freien",
    assigned: "Zugewiesen: in-progress",
    spawned: "Worker gestartet, eigener Worktree",
    small: "Größe S: Worker startet mit dem kleineren Modell",
    working: "Agent arbeitet im eigenen Worktree",
    asked: "Frage gestellt: needs-human",
    parked: "Worker endet, Platz frei; Frage an dich",
    waiting: "Wartet auf deine Antwort",
    answered: "Beantwortet: zurück zum Klassifizierer",
    pr: "Pull Request offen, Worker endet",
    checks: "Checks laufen",
    failed: "Checks rot: Worker startet neu, bis zu dreimal",
    restart: "Worker startet im selben Branch neu",
    stalled: "Nach den Neustarts noch rot: stalled",
    resolver: "An den Resolver: als Erster dran für den nächsten freien Platz",
    solving: "Resolver sucht die Ursache und behebt sie im Worktree des Issues",
    resolved: "Resolver hat es gelöst: wieder ready",
    resumed: "Nächster Worker macht im Branch weiter und aktualisiert den Pull Request",
    merged: "Gemergt, Issue zu, Worktree entfernt",
  },
  pause: "Animation anhalten",
  play: "Animation abspielen",
  stepsLabel: "Die Schritte im Einzelnen",
};
export const es: SystemCopy = {
  title: "Del issue al merge. Solo intervienes cuando hace falta.",
  intro:
    "Gitoodo lee tu forja, entrega los issues listos a agentes de programación en este equipo o en otros, y hace el merge cuando pasan los checks que exige tu repositorio. Tú marcas los objetivos y la arquitectura, decides cuando un agente pregunta y puedes detenerlo en cualquier momento.",
  role: "Ya no escribes cada línea: diriges el rumbo, la arquitectura y la aprobación final.",
  you: "Tú",
  proofs: [
    "Cada cambio llega como pull request y solo se fusiona cuando pasan los checks que exige tu repositorio, con tu estilo de merge. Si exige revisiones, Gitoodo las espera; los cambios que piden revisores de confianza vuelven al worker.",
    "Los agentes preguntan en el issue en lugar de adivinar; la pregunta te espera.",
    "Pausa todo o un solo repositorio cuando quieras; retén o veta cualquier pull request.",
  ],
  figure: "Cómo recorre un issue Gitoodo",
  stations: {
    idea: {
      label: "Idea",
      explain: "Una idea se convierte en issue: en la app de Gitoodo o directamente en tu forja.",
    },
    forge: {
      label: "Forja",
      explain:
        "GitHub, Forgejo, Gitea o GitLab: aquí están los issues, comentarios, pull requests y checks.",
    },
    triage: {
      label: "Triaje",
      explain:
        "Lee cada issue nuevo una vez con el modelo más pequeño de tu agente: tipo, prioridad, tamaño, duplicados y dependencias. Solo pone las etiquetas que ninguna persona puso y solo pregunta en el issue por una decisión que te corresponde a ti o por un probable duplicado.",
    },
    classifier: {
      label: "Clasificador",
      explain:
        "Revisa autor y contenido y pone `ready`; si no, primero pide aprobación o aclaración y pone `needs-human`.",
    },
    dispatcher: {
      label: "Dispatcher",
      explain:
        "Pone en cola los issues listos, primero los de la próxima versión y si no por prioridad y antigüedad, e inicia un worker para cada uno en el equipo más adecuado con hueco libre: uno que ya tenga su worktree o, si no, el menos cargado. Si todos los huecos están ocupados, el issue espera. El worker de un issue de tamaño S usa el modelo más pequeño.",
    },
    local: {
      kind: "Workers",
      label: "Este equipo",
      explain:
        "Cada worker es un agente de programación en su propio worktree y rama. Se inicia para un issue y termina al entregar la pull request o al hacer una pregunta.",
    },
    remote: {
      kind: "Workers",
      label: "Equipo remoto",
      explain:
        "Otros equipos donde el dispatcher inicia workers por SSH. Tu token de la forja se queda en este equipo, que sube su trabajo y abre la pull request.",
    },
    human: {
      label: "Gitoodo",
      explain:
        "La app de Gitoodo: tus ideas se convierten en issues en la forja y la pregunta de un agente llega aquí como tarjeta. Tu respuesta va al issue.",
    },
    pr: {
      label: "Pull request",
      explain:
        "El worker la abre con `Closes #N` y termina; su hueco queda libre para el siguiente issue.",
    },
    checks: {
      label: "Checks",
      explain:
        "No se hace merge hasta que pasan los checks obligatorios; un repositorio sin CI, tras una breve espera. Si fallan, el worker se reinicia en la misma rama; tras tres reinicios por defecto, o de inmediato ante un conflicto de merge, el issue queda `stalled` y pasa al Resolver.",
    },
    resolver: {
      label: "Resolver",
      explain:
        "Cuando un issue queda `stalled`, el dispatcher se lo pasa al instante al Resolver: una ejecución de IA que toma el siguiente hueco libre antes que la cola, preferiblemente en el equipo donde se atascó el issue, averigua en su worktree por qué y lo arregla, o te pregunta. Un intento por atasco, nunca un bucle.",
    },
    merge: {
      label: "Merge",
      explain:
        "Con tu estilo de merge, fijado al commit revisado. Después el issue se cierra y el worktree se limpia.",
    },
  },
  steps: [
    "Una idea se convierte en issue: en la app de Gitoodo o directamente en tu forja (GitHub, Forgejo, Gitea o GitLab).",
    "El triaje lee cada issue nuevo una vez con el modelo más pequeño: fija tipo, prioridad y tamaño donde ninguna persona lo hizo, anota las dependencias y solo pregunta en el issue cuando falta una decisión que te corresponde a ti o cuando muy probablemente es un duplicado.",
    "El clasificador revisa autor y contenido y pone `ready`; si no, primero pide aprobación o aclaración y pone `needs-human`.",
    "El dispatcher pone en cola los issues listos, primero los de la próxima versión y si no por prioridad y antigüedad, elige el equipo más adecuado con hueco libre (uno que tenga el worktree del issue o, si no, el menos cargado) y marca el issue `in-progress`. Si todos los huecos están ocupados, el issue espera en la cola. El worker de un issue de tamaño S usa el modelo más pequeño.",
    "Inicia un worker para el issue: un agente de programación en su propio worktree y rama, en este equipo o en un equipo remoto por SSH.",
    "Si el agente necesita una decisión, pregunta en el issue y su worker termina, lo que libera el hueco. El issue espera con `needs-human` y la pregunta te llega como tarjeta en la app de Gitoodo.",
    "Tu respuesta va al issue. El clasificador la detecta y vuelve a poner `ready`; un worker nuevo continúa con tu respuesta en su encargo.",
    "El worker abre la pull request con `Closes #N` y termina; en su hueco empieza el siguiente issue listo.",
    "El dispatcher espera los checks. Si fallan, el worker se reinicia en la misma rama; tras tres reinicios por defecto (también cuentan los cuelgues y las ejecuciones sin pull request), o de inmediato ante un conflicto de merge, el issue queda `stalled` y pasa al Resolver.",
    "Un issue `stalled` pasa al instante al Resolver: una ejecución de IA que toma el siguiente hueco libre antes que la cola, preferiblemente en el equipo donde se atascó el issue, trabaja en el worktree y la rama del issue y corrige la causa. Resuelto, el issue vuelve a estar `ready` y el siguiente worker continúa en su rama: pull request, checks, merge; si no, el Resolver te pregunta. Un intento por atasco, nunca un bucle.",
    "Cuando pasan los checks obligatorios, hace el merge con tu estilo, cierra el issue y limpia el worktree.",
  ],
  states: {
    idea: "Nueva idea",
    filed: "Gitoodo abre el issue",
    opened: "Issue abierto",
    triage: "Triaje: el modelo más pequeño lee el issue",
    "triaged-s": "Triaje: prioridad P1, tamaño S",
    "triaged-m": "Triaje: prioridad P2, tamaño M",
    ready: "Clasificado: ready",
    queued: "En la cola por prioridad",
    full: "Todos los huecos ocupados: espera uno libre",
    assigned: "Asignado: in-progress",
    spawned: "Worker iniciado en su worktree",
    small: "Tamaño S: el worker arranca con el modelo más pequeño",
    working: "El agente trabaja en su worktree",
    asked: "Pregunta hecha: needs-human",
    parked: "El worker termina, hueco libre; pregunta para ti",
    waiting: "Espera tu respuesta",
    answered: "Respondido: vuelve al clasificador",
    pr: "Pull request abierta, el worker termina",
    checks: "Checks en curso",
    failed: "Checks en rojo: el worker se reinicia, hasta 3 veces",
    restart: "El worker se reinicia en la misma rama",
    stalled: "Sigue fallando tras los reinicios: stalled",
    resolver: "Al Resolver: primero en la fila para el siguiente hueco libre",
    solving: "El Resolver busca la causa y la corrige en el worktree del issue",
    resolved: "Resuelto por el Resolver: de nuevo ready",
    resumed: "El siguiente worker continúa en su rama y actualiza la pull request",
    merged: "Merge hecho, issue cerrado, worktree eliminado",
  },
  pause: "Pausar animación",
  play: "Reproducir animación",
  stepsLabel: "Los pasos en detalle",
};

export const hi: SystemCopy = {
  title: "Issue से merge तक। आपकी ज़रूरत हो, तभी आप दख़ल देते हैं।",
  intro:
    "Gitoodo आपकी फ़ोर्ज पढ़ता है, तैयार issues इस कंप्यूटर या दूसरे कंप्यूटरों पर कोडिंग एजेंटों को देता है, और रिपॉज़िटरी के ज़रूरी checks पास होते ही merge करता है। लक्ष्य और आर्किटेक्चर आप तय करते हैं, सवाल आने पर फ़ैसला आप करते हैं, और आप कभी भी रोक सकते हैं।",
  role: "अब हर लाइन आप नहीं लिखते, आप दिशा देते हैं: लक्ष्य, आर्किटेक्चर और अंतिम मंज़ूरी।",
  you: "आप",
  proofs: [
    "हर बदलाव pull request बनकर आता है और रिपॉज़िटरी के ज़रूरी checks पास होने पर ही आपकी merge शैली में merge होता है। reviews ज़रूरी हों, तो Gitoodo उनका इंतज़ार करता है; भरोसेमंद reviewers के बदलाव के अनुरोध वापस worker के पास जाते हैं।",
    "एजेंट अंदाज़ा लगाने के बजाय issue पर पूछते हैं; सवाल आपका इंतज़ार करता है।",
    "सब कुछ या किसी एक repo को कभी भी रोकें, किसी भी pull request को होल्ड या वीटो करें।",
  ],
  figure: "Gitoodo में एक issue का सफ़र",
  stations: {
    idea: {
      label: "आइडिया",
      explain: "आइडिया issue बनता है: Gitoodo ऐप में या सीधे आपकी फ़ोर्ज में।",
    },
    forge: {
      label: "फ़ोर्ज",
      explain:
        "GitHub, Forgejo, Gitea या GitLab: issues, टिप्पणियाँ, pull requests और checks यहीं रहते हैं।",
    },
    triage: {
      label: "ट्राइएज",
      explain:
        "हर नए issue को आपके एजेंट के सबसे छोटे मॉडल से एक बार पढ़ता है: प्रकार, प्राथमिकता, आकार, डुप्लिकेट और निर्भरताएँ। सिर्फ़ वही labels लगाता है जो किसी व्यक्ति ने नहीं लगाए, और issue पर सिर्फ़ तब पूछता है जब कोई फ़ैसला आपका हो या issue संभवतः डुप्लिकेट हो।",
    },
    classifier: {
      label: "क्लासिफ़ायर",
      explain:
        "लेखक और सामग्री जाँचकर `ready` लगाता है; वरना पहले मंज़ूरी या स्पष्टीकरण माँगता है और `needs-human` लगाता है।",
    },
    dispatcher: {
      label: "डिस्पैचर",
      explain:
        "तैयार issues को कतार में लगाता है, अगली रिलीज़ वाले पहले, बाकी प्राथमिकता और उम्र से, और हर एक के लिए खाली जगह वाले सबसे उपयुक्त कंप्यूटर पर एक worker शुरू करता है: जिसके पास उसका worktree पहले से हो, वरना सबसे कम व्यस्त। सारी जगहें भरी हों, तो issue इंतज़ार करता है। आकार S वाले issue का worker छोटे मॉडल पर चलता है।",
    },
    local: {
      kind: "वर्कर",
      label: "यह कंप्यूटर",
      explain:
        "हर worker अपने worktree और branch में चलता एक कोडिंग एजेंट है। वह एक issue के लिए शुरू होता है और pull request सौंपने या सवाल पूछने पर ख़त्म होता है।",
    },
    remote: {
      kind: "वर्कर",
      label: "रिमोट कंप्यूटर",
      explain:
        "दूसरे कंप्यूटर, जहाँ डिस्पैचर SSH से workers शुरू करता है। आपका फ़ोर्ज token इसी कंप्यूटर पर रहता है: यही उनका काम push करता है और pull request खोलता है।",
    },
    human: {
      label: "Gitoodo",
      explain:
        "Gitoodo ऐप: आपके आइडिया फ़ोर्ज में issues बनते हैं, और एजेंट का सवाल यहाँ कार्ड बनकर आता है। आपका जवाब issue पर जाता है।",
    },
    pr: {
      label: "Pull request",
      explain:
        "Worker इसे `Closes #N` के साथ खोलता है और ख़त्म होता है; उसकी जगह अगले issue के लिए खाली हो जाती है।",
    },
    checks: {
      label: "Checks",
      explain:
        "ज़रूरी checks पास होने से पहले कुछ merge नहीं होता; बिना CI वाली रिपॉज़िटरी थोड़े इंतज़ार के बाद merge होती है। विफल checks पर worker उसी branch में फिर शुरू होता है; डिफ़ॉल्ट रूप से तीन रीस्टार्ट के बाद, या merge conflict होते ही, issue `stalled` होकर Resolver के पास जाता है।",
    },
    resolver: {
      label: "Resolver",
      explain:
        "कोई issue `stalled` हो, तो डिस्पैचर उसे तुरंत Resolver को देता है: एक AI रन, जो कतार से पहले अगली खाली जगह लेता है, प्राथमिकता से उसी कंप्यूटर पर जहाँ issue अटका था, उसके worktree में पता लगाता है कि क्यों, और उसे ठीक करता है, या आपसे पूछता है। हर अटकाव पर एक ही कोशिश, कभी लूप नहीं।",
    },
    merge: {
      label: "Merge",
      explain:
        "आपकी merge शैली में, जाँचे गए commit पर तय। फिर issue बंद होता है और worktree साफ़ होता है।",
    },
  },
  steps: [
    "आइडिया issue बनता है: Gitoodo ऐप में या सीधे आपकी फ़ोर्ज में (GitHub, Forgejo, Gitea या GitLab)।",
    "ट्राइएज हर नए issue को सबसे छोटे मॉडल से एक बार पढ़ता है: जहाँ किसी व्यक्ति ने नहीं लगाए, वहाँ प्रकार, प्राथमिकता और आकार लगाता है, निर्भरताएँ दर्ज करता है, और issue पर सिर्फ़ तब पूछता है जब आपका कोई फ़ैसला बाकी हो या वह लगभग तय डुप्लिकेट हो।",
    "क्लासिफ़ायर लेखक और सामग्री जाँचकर `ready` लगाता है; वरना पहले मंज़ूरी या स्पष्टीकरण माँगता है और `needs-human` लगाता है।",
    "डिस्पैचर तैयार issues को कतार में लगाता है, अगली रिलीज़ वाले पहले, बाकी प्राथमिकता और उम्र से, खाली जगह वाला सबसे उपयुक्त कंप्यूटर चुनता है (जिसके पास issue का worktree हो, वरना सबसे कम व्यस्त) और issue पर `in-progress` लगाता है। सारी जगहें भरी हों, तो issue कतार में इंतज़ार करता है। आकार S वाले issue का worker छोटे मॉडल पर चलता है।",
    "वह issue के लिए एक worker शुरू करता है: अपने worktree और branch में एक कोडिंग एजेंट, इस कंप्यूटर पर या SSH से किसी रिमोट कंप्यूटर पर।",
    "एजेंट को फ़ैसला चाहिए हो, तो वह issue पर पूछता है और उसका worker ख़त्म होता है, जिससे जगह खाली होती है। Issue `needs-human` के साथ रुकता है और सवाल Gitoodo ऐप में कार्ड बनकर आप तक पहुँचता है।",
    "आपका जवाब issue पर जाता है। क्लासिफ़ायर उसे पहचानकर फिर `ready` लगाता है; एक नया worker आपके जवाब को अपने ब्रीफ़ में लेकर आगे बढ़ता है।",
    "Worker `Closes #N` के साथ pull request खोलता है और ख़त्म होता है; उसकी जगह पर अगला तैयार issue शुरू होता है।",
    "डिस्पैचर checks का इंतज़ार करता है। विफल checks पर worker उसी branch में फिर शुरू होता है; डिफ़ॉल्ट रूप से तीन रीस्टार्ट के बाद (अटके रन और बिना pull request वाले रन भी गिने जाते हैं), या merge conflict होते ही, issue `stalled` होकर Resolver के पास जाता है।",
    "`stalled` issue तुरंत Resolver के पास जाता है: एक AI रन, जो कतार से पहले अगली खाली जगह लेता है, प्राथमिकता से उसी कंप्यूटर पर जहाँ issue अटका था, issue के worktree और branch में काम करता है और कारण ठीक करता है। हल होने पर issue फिर `ready` होता है और अगला worker उसकी branch में आगे बढ़ता है: pull request, checks, merge; वरना Resolver आपसे पूछता है। हर अटकाव पर एक ही कोशिश, कभी लूप नहीं।",
    "ज़रूरी checks पास होते ही वह आपकी merge शैली में merge करता है, issue बंद करता है और worktree साफ़ करता है।",
  ],
  states: {
    idea: "नया आइडिया",
    filed: "Gitoodo issue खोलता है",
    opened: "Issue खुला",
    triage: "ट्राइएज: सबसे छोटा मॉडल issue पढ़ता है",
    "triaged-s": "ट्राइएज: प्राथमिकता P1, आकार S",
    "triaged-m": "ट्राइएज: प्राथमिकता P2, आकार M",
    ready: "वर्गीकृत: ready",
    queued: "प्राथमिकता से कतार में",
    full: "सारी worker जगहें भरी: खाली जगह का इंतज़ार",
    assigned: "सौंपा गया: in-progress",
    spawned: "Worker अपने worktree में शुरू",
    small: "आकार S: worker छोटे मॉडल से शुरू होता है",
    working: "एजेंट अपने worktree में काम पर",
    asked: "सवाल पूछा: needs-human",
    parked: "Worker ख़त्म, जगह खाली; सवाल आपको",
    waiting: "आपके जवाब का इंतज़ार",
    answered: "जवाब मिला: वापस क्लासिफ़ायर को",
    pr: "Pull request खुली, worker ख़त्म",
    checks: "Checks चल रहे हैं",
    failed: "Checks विफल: worker फिर शुरू, 3 बार तक",
    restart: "Worker उसी branch में फिर शुरू",
    stalled: "रीस्टार्ट के बाद भी विफल: stalled",
    resolver: "Resolver के पास: अगली खाली जगह पर पहला हक़",
    solving: "Resolver issue के worktree में कारण ढूँढकर ठीक करता है",
    resolved: "Resolver ने हल किया: फिर ready",
    resumed: "अगला worker branch में आगे बढ़ता है और pull request अपडेट करता है",
    merged: "Merge हुआ, issue बंद, worktree हटाया",
  },
  pause: "एनिमेशन रोकें",
  play: "एनिमेशन चलाएँ",
  stepsLabel: "चरण विस्तार से",
};

export const ar: SystemCopy = {
  title: "من المسألة إلى الدمج. لا تتدخّل إلا حين يلزم الأمر.",
  intro:
    "يقرأ Gitoodo منصّتك، ويسلّم المسائل الجاهزة لوكلاء البرمجة على هذا الجهاز أو على أجهزة أخرى، ويدمج حين تنجح الفحوص التي يشترطها مستودعك. أنت تحدّد الأهداف والبنية، وتقرّر حين يسأل وكيل، ويمكنك الإيقاف في أي وقت.",
  role: "لم تعد تكتب كل سطر بنفسك، بل توجّه: الاتجاه والبنية والاعتماد النهائي.",
  you: "أنت",
  proofs: [
    "يصل كل تغيير طلبَ دمج، ولا يُدمج إلا بعد نجاح الفحوص التي يشترطها مستودعك وبأسلوب الدمج الذي اخترته. وإذا اشترط مراجعات انتظرها Gitoodo، وتعود طلبات التغيير من المراجعين الموثوقين إلى العامل.",
    "يسأل الوكلاء في المسألة بدل التخمين، ويبقى السؤال بانتظارك.",
    "أوقف كل شيء أو مستودعًا واحدًا متى شئت، وعلّق أي طلب دمج أو ارفضه.",
  ],
  figure: "مسار مسألة عبر Gitoodo",
  stations: {
    idea: {
      label: "فكرة",
      explain: "تصبح الفكرة مسألة: في تطبيق Gitoodo أو مباشرة في منصّتك.",
    },
    forge: {
      label: "المنصّة",
      explain: "GitHub أو Forgejo أو Gitea أو GitLab: هنا المسائل والتعليقات وطلبات الدمج والفحوص.",
    },
    triage: {
      label: "الفرز",
      explain:
        "يقرأ كل مسألة جديدة مرة واحدة بأصغر نموذج لدى وكيلك: النوع والأولوية والحجم والتكرار والاعتماديات. لا يضع إلا الوسوم التي لم يضعها أحد، ولا يسأل في المسألة إلا عن قرار يعود إليك أو عن تكرار مرجّح.",
    },
    classifier: {
      label: "المصنِّف",
      explain:
        "يتحقق من الكاتب والمحتوى ويضع `ready`، وإلا طلب أولًا الموافقة أو التوضيح ووضع `needs-human`.",
    },
    dispatcher: {
      label: "المُوزِّع",
      explain:
        "يرتّب المسائل الجاهزة في قائمة الانتظار، مسائل الإصدار التالي أولًا، وإلا حسب الأولوية والعمر، ويشغّل لكل منها عاملًا على أنسب جهاز فيه مكان شاغر: جهاز لديه شجرة عملها، وإلا الأقل انشغالًا. وإذا امتلأت كل الأماكن تنتظر المسألة. وعامل المسألة ذات الحجم S يعمل بالنموذج الأصغر.",
    },
    local: {
      kind: "العمّال",
      label: "هذا الجهاز",
      explain:
        "كل عامل وكيلُ برمجة في شجرة عمل (worktree) وفرع خاصّين به. يبدأ لمسألة واحدة وينتهي حين يسلّم طلب الدمج أو يطرح سؤالًا.",
    },
    remote: {
      kind: "العمّال",
      label: "جهاز بعيد",
      explain:
        "أجهزة أخرى يشغّل عليها المُوزِّع العمّال عبر SSH. يبقى رمز منصّتك على هذا الجهاز، فهو الذي يدفع عملهم ويفتح طلب الدمج.",
    },
    human: {
      label: "Gitoodo",
      explain:
        "تطبيق Gitoodo: تتحوّل أفكارك إلى مسائل في المنصّة، ويصلك سؤال الوكيل هنا بطاقةً. وجوابك يذهب إلى المسألة.",
    },
    pr: {
      label: "طلب الدمج",
      explain: "يفتحه العامل مع `Closes #N` ثم ينتهي، فيصبح مكانه شاغرًا للمسألة التالية.",
    },
    checks: {
      label: "الفحوص",
      explain:
        "لا دمج قبل نجاح الفحوص الإلزامية، والمستودع بلا CI يُدمج بعد انتظار قصير. وإذا فشلت أُعيد تشغيل العامل على الفرع نفسه، وبعد ثلاث إعادات افتراضيًا، أو فورًا عند تعارض في الدمج، تصبح المسألة `stalled` وتذهب إلى المُصلِح.",
    },
    resolver: {
      label: "المُصلِح",
      explain:
        "إذا صارت المسألة `stalled` سلّمها المُوزِّع فورًا إلى المُصلِح: تشغيل بالذكاء الاصطناعي يأخذ المكان الشاغر التالي قبل قائمة الانتظار، ويفضّل الجهاز الذي تعثّرت عليه المسألة، ويكتشف في شجرة عملها سبب التعثّر ويصلحه، أو يسألك. محاولة واحدة لكل تعثّر، بلا حلقة أبدًا.",
    },
    merge: {
      label: "الدمج",
      explain:
        "بأسلوب الدمج الذي اخترته، مثبّتًا على الالتزام المفحوص. ثم تُغلق المسألة وتُنظَّف شجرة العمل.",
    },
  },
  steps: [
    "تصبح الفكرة مسألة: في تطبيق Gitoodo أو مباشرة في منصّتك (GitHub أو Forgejo أو Gitea أو GitLab).",
    "يقرأ الفرز كل مسألة جديدة مرة واحدة بأصغر نموذج: يحدّد النوع والأولوية والحجم حيث لم يحدّدها أحد، ويسجّل الاعتماديات، ولا يسأل في المسألة إلا إذا نقص قرار يعود إليك أو كانت على الأرجح مكرّرة.",
    "يتحقق المصنِّف من الكاتب والمحتوى ويضع `ready`، وإلا طلب أولًا الموافقة أو التوضيح ووضع `needs-human`.",
    "يرتّب المُوزِّع المسائل الجاهزة في قائمة الانتظار، مسائل الإصدار التالي أولًا، وإلا حسب الأولوية والعمر، ويختار أنسب جهاز فيه مكان شاغر (جهازًا لديه شجرة عمل المسألة، وإلا الأقل انشغالًا)، ويضع على المسألة `in-progress`. وإذا امتلأت كل الأماكن تنتظر المسألة في قائمة الانتظار. وعامل المسألة ذات الحجم S يعمل بالنموذج الأصغر.",
    "يشغّل عاملًا للمسألة: وكيل برمجة في شجرة عمل وفرع خاصّين به، على هذا الجهاز أو على جهاز بعيد عبر SSH.",
    "إذا احتاج الوكيل إلى قرار سأل في المسألة وانتهى عامله، فيصبح مكانه شاغرًا. تنتظر المسألة مع `needs-human`، ويصلك السؤال بطاقةً في تطبيق Gitoodo.",
    "يذهب جوابك إلى المسألة. يلاحظه المصنِّف ويضع `ready` من جديد، ويكمل عامل جديد وجوابك ضمن تكليفه.",
    "يفتح العامل طلب الدمج مع `Closes #N` ثم ينتهي، وتبدأ في مكانه المسألة الجاهزة التالية.",
    "ينتظر المُوزِّع الفحوص. وإذا فشلت أُعيد تشغيل العامل على الفرع نفسه، وبعد ثلاث إعادات افتراضيًا (وتُحتسب أيضًا حالات التعليق والتشغيلات التي لم تفتح طلب دمج)، أو فورًا عند تعارض في الدمج، تصبح المسألة `stalled` وتذهب إلى المُصلِح.",
    "تذهب المسألة `stalled` فورًا إلى المُصلِح: تشغيل بالذكاء الاصطناعي يأخذ المكان الشاغر التالي قبل قائمة الانتظار، ويفضّل الجهاز الذي تعثّرت عليه المسألة، ويعمل في شجرة عملها وفرعها ويصلح السبب. فإذا حُلّت عادت المسألة `ready` وتابع العامل التالي على فرعها: طلب الدمج والفحوص والدمج، وإلا سألك المُصلِح. محاولة واحدة لكل تعثّر، بلا حلقة أبدًا.",
    "حين تنجح الفحوص المطلوبة يدمج بأسلوب الدمج الذي اخترته، ويغلق المسألة، وينظّف شجرة العمل.",
  ],
  states: {
    idea: "فكرة جديدة",
    filed: "يفتح Gitoodo المسألة",
    opened: "فُتحت المسألة",
    triage: "الفرز: أصغر نموذج يقرأ المسألة",
    "triaged-s": "الفرز: الأولوية P1، الحجم S",
    "triaged-m": "الفرز: الأولوية P2، الحجم M",
    ready: "صُنّفت: ready",
    queued: "في قائمة الانتظار حسب الأولوية",
    full: "كل أماكن العمّال مشغولة: تنتظر مكانًا شاغرًا",
    assigned: "أُسندت: in-progress",
    spawned: "بدأ العامل في شجرة عمله",
    small: "الحجم S: يبدأ العامل بالنموذج الأصغر",
    working: "الوكيل يعمل في شجرة عمله",
    asked: "سؤال مطروح: needs-human",
    parked: "انتهى العامل وشغر مكانه، والسؤال إليك",
    waiting: "بانتظار جوابك",
    answered: "أُجيب: يعود إلى المصنِّف",
    pr: "طلب الدمج مفتوح، وانتهى العامل",
    checks: "الفحوص جارية",
    failed: "فشلت الفحوص: يُعاد تشغيل العامل حتى 3 مرات",
    restart: "يُعاد تشغيل العامل على الفرع نفسه",
    stalled: "ما زالت تفشل بعد إعادة التشغيل: stalled",
    resolver: "إلى المُصلِح: له الأولوية في المكان الشاغر التالي",
    solving: "المُصلِح يبحث عن السبب ويصلحه في شجرة عمل المسألة",
    resolved: "حلّها المُصلِح: ready من جديد",
    resumed: "يتابع العامل التالي على فرعها ويحدّث طلب الدمج",
    merged: "دُمجت وأُغلقت المسألة وحُذفت شجرة العمل",
  },
  pause: "إيقاف الحركة مؤقتًا",
  play: "تشغيل الحركة",
  stepsLabel: "الخطوات بالتفصيل",
};

export const zhHans: SystemCopy = {
  title: "从 issue 到合并。只在需要你时，你才出手。",
  intro:
    "Gitoodo 读取你的代码托管平台，把就绪的 issue 交给本机或其他计算机上的编程智能体，仓库要求的检查通过后再合并。目标和架构由你来定，智能体提问时由你决定，你随时都可以叫停。",
  role: "你不再逐行写代码，而是掌舵：定方向、定架构、做验收。",
  you: "你",
  proofs: [
    "每项改动都以拉取请求提交，仓库要求的检查通过后才按你的合并方式合并；如要求评审，Gitoodo 会等待评审；受信任评审者提出的修改请求会退回给 worker。",
    "智能体在 issue 上提问，而不是瞎猜；问题会等你回答。",
    "随时暂停全部或单个仓库，可暂缓或否决任何拉取请求。",
  ],
  figure: "一个 issue 在 Gitoodo 中的流程",
  stations: {
    idea: {
      label: "想法",
      explain: "想法变成 issue：通过 Gitoodo 应用，或直接在你的代码托管平台上创建。",
    },
    forge: {
      label: "托管平台",
      explain: "GitHub、Forgejo、Gitea 或 GitLab：issue、评论、拉取请求和检查都在这里。",
    },
    triage: {
      label: "分诊",
      explain:
        "用你的智能体最小的模型把每个新 issue 读一遍：类型、优先级、规模、重复和依赖。只设置没人设置过的标签，只在需要由你做决定或很可能重复时才在 issue 上提问。",
    },
    classifier: {
      label: "分类器",
      explain: "检查作者和内容后设置 `ready`；否则先请求批准或澄清，并设置 `needs-human`。",
    },
    dispatcher: {
      label: "调度器",
      explain:
        "为就绪的 issue 排队，下一个版本的优先，其余按优先级和时长，并在最合适且有空位的计算机上为每个 issue 启动一个 worker：优先选已有其 worktree 的计算机，否则选负载最低的。所有空位都被占用时，issue 会等待。规模为 S 的 issue，其 worker 使用较小的模型。",
    },
    local: {
      kind: "Worker",
      label: "本机",
      explain:
        "每个 worker 都是在独立 worktree 和分支中运行的编程智能体。它为一个 issue 启动，在提交拉取请求或提出问题后结束。",
    },
    remote: {
      kind: "Worker",
      label: "远程计算机",
      explain:
        "调度器通过 SSH 在其他计算机上启动 worker。你的托管平台令牌只留在本机：由本机推送它们的工作并打开拉取请求。",
    },
    human: {
      label: "Gitoodo",
      explain:
        "Gitoodo 应用：你的想法在托管平台上变成 issue，智能体的问题也会以卡片形式送到这里。你的回答会写到 issue。",
    },
    pr: {
      label: "拉取请求",
      explain: "worker 用 `Closes #N` 打开它后结束；它的空位留给下一个 issue。",
    },
    checks: {
      label: "检查",
      explain:
        "必需的检查通过前不会合并；没有 CI 的仓库会在短暂等待后合并。检查失败时，worker 会在同一分支上重新启动；默认重启三次后，issue 标为 `stalled` 并交给 Resolver，遇到合并冲突则立即如此。",
    },
    resolver: {
      label: "Resolver",
      explain:
        "issue 变为 `stalled` 时，调度器会立即把它交给 Resolver：一次 AI 运行，它先于队列占用下一个空位，优先在该 issue 卡住的那台计算机上，在其 worktree 中找出卡住的原因并修复，或者向你提问。每次卡住只尝试一次，绝不循环。",
    },
    merge: {
      label: "合并",
      explain: "按你的合并方式，锁定在已检查的提交上。随后关闭 issue 并清理 worktree。",
    },
  },
  steps: [
    "想法变成 issue：通过 Gitoodo 应用，或直接在你的代码托管平台上创建（GitHub、Forgejo、Gitea 或 GitLab）。",
    "分诊用最小的模型把每个新 issue 读一遍：在没人设置的地方设定类型、优先级和规模，记录依赖，只在缺少需要由你做的决定或很可能重复时才在 issue 上提问。",
    "分类器检查作者和内容后设置 `ready`；否则先请求批准或澄清，并设置 `needs-human`。",
    "调度器为就绪的 issue 排队，下一个版本的优先，其余按优先级和时长，选择最合适且有空位的计算机（已有该 issue 的 worktree 的计算机，否则选负载最低的），并把 issue 标为 `in-progress`。所有空位都被占用时，issue 在队列中等待。规模为 S 的 issue，其 worker 使用较小的模型。",
    "它为该 issue 启动一个 worker：在独立 worktree 和分支中运行的编程智能体，在本机或通过 SSH 在远程计算机上。",
    "智能体需要决定时，会在 issue 上提问，它的 worker 随即结束并释放空位。issue 以 `needs-human` 等待，问题以卡片形式出现在 Gitoodo 应用中。",
    "你的回答写到 issue。分类器识别后重新设置 `ready`；新的 worker 带着你的回答继续工作。",
    "worker 用 `Closes #N` 打开拉取请求后结束；下一个就绪的 issue 在它的空位上启动。",
    "调度器等待检查结果。检查失败时，worker 会在同一分支上重新启动；默认重启三次后（卡住的运行和没有产出拉取请求的运行也计入），issue 标为 `stalled` 并交给 Resolver，遇到合并冲突则立即如此。",
    "`stalled` 的 issue 会立即交给 Resolver：一次 AI 运行，它先于队列占用下一个空位，优先在该 issue 卡住的那台计算机上，在该 issue 的 worktree 和分支中工作并修复原因。解决后，issue 重新变为 `ready`，下一个 worker 在其分支上继续：拉取请求、检查、合并；否则 Resolver 会向你提问。每次卡住只尝试一次，绝不循环。",
    "必需的检查通过后，按你的合并方式合并，关闭 issue 并清理 worktree。",
  ],
  states: {
    idea: "新想法",
    filed: "Gitoodo 创建 issue",
    opened: "issue 已创建",
    triage: "分诊：最小的模型正在阅读 issue",
    "triaged-s": "分诊：优先级 P1，规模 S",
    "triaged-m": "分诊：优先级 P2，规模 M",
    ready: "已分类：ready",
    queued: "按优先级排队",
    full: "所有 worker 空位已占满：等待空位",
    assigned: "已分配：in-progress",
    spawned: "worker 已在独立 worktree 中启动",
    small: "规模 S：worker 用较小的模型启动",
    working: "智能体在独立 worktree 中工作",
    asked: "已提问：needs-human",
    parked: "worker 结束，空位释放；问题发给你",
    waiting: "等待你的回答",
    answered: "已回答：回到分类器",
    pr: "拉取请求已打开，worker 结束",
    checks: "检查进行中",
    failed: "检查失败：worker 重新启动，最多 3 次",
    restart: "worker 在同一分支上重新启动",
    stalled: "重启后仍然失败：stalled",
    resolver: "交给 Resolver：优先获得下一个空位",
    solving: "Resolver 在该 issue 的 worktree 中查找原因并修复",
    resolved: "Resolver 已解决：重新 ready",
    resumed: "下一个 worker 在其分支上继续并更新拉取请求",
    merged: "已合并，issue 已关闭，worktree 已删除",
  },
  pause: "暂停动画",
  play: "播放动画",
  stepsLabel: "详细步骤",
};
