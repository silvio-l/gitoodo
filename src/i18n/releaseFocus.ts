import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * The autopilot's release focus (#1442): which release of a repository it starts new workers
 * on, chosen beside the release and in the repository's settings, and what the queue says
 * about the issues that wait outside it.
 */
export const releaseFocus = defineMessages({
  de: {
    label: "Autopilot arbeitet an",
    labelShort: "Autopilot:",
    labelFor: "Autopilot arbeitet an: {repo}",
    hint: "Neue Worker startet der Autopilot nur für diese Auswahl und alles, worauf sie wartet. Laufende Arbeit, Triage und Reviews laufen weiter.",
    next: "Nächstes Release",
    nextNamed: "Nächstes Release ({title})",
    only: "Nur {title}",
    gone: "{title} (abgeschlossen)",
    all: "Alle Issues",
    unknown: "Releases gerade nicht lesbar – der Autopilot startet hier vorerst nichts Neues.",
    fallback:
      "Das gewählte Release ist schon abgeschlossen oder veröffentlicht – der Autopilot arbeitet am nächsten ({title}).",
    fallbackNone:
      "Das gewählte Release ist schon abgeschlossen oder veröffentlicht, und es steht kein weiteres an.",
    noRelease: "Kein Release offen – der Autopilot nimmt alle Issues.",
    held: "In {title} kann gerade nichts starten – der Autopilot startet außerhalb des Release nichts, bis dort wieder etwas bereit ist.",
    heldOverflow:
      "In {title} kann gerade nichts starten – der Autopilot nimmt solange bereite Issues ohne Release, nie eines aus einem anderen Release.",
    queueHeld:
      "{title}: nichts startbar – der Autopilot hält an, bis ein Issue des Release bereit ist",
    queueHeldOverflow:
      "{title}: nichts startbar – der Autopilot nimmt solange bereite Issues ohne Release (erlaubt in den Release-Einstellungen)",
    heldTitle: "{title}: nichts startbar",
    heldStops: "Der Autopilot hält an, bis ein Issue des Release bereit ist.",
    heldOverflows:
      "Der Autopilot nimmt solange bereite Issues ohne Release (erlaubt in den Release-Einstellungen).",
    heldCause: "Woran es hängt",
    urgentTitle: {
      one: "1 dringendes Issue wartet ohne Release",
      other: "{count} dringende Issues warten ohne Release",
    },
    urgentInclude: "In {title} aufnehmen",
    urgentStart: "Ohne Release starten",
    heldAdmitted:
      "Nur die ohne Release freigegebenen Issues starten, sonst nichts außerhalb des Release.",
    rootHolds: { one: "hält 1 weiteres auf", other: "hält {count} weitere auf" },
    rootMore: { one: "+1 weiteres", other: "+{count} weitere" },
    rootOutside: "wartet auf {list} außerhalb des Release",
    rootCycle: "wartet im Kreis auf {list}",
    overflow: "Wenn im Release nichts startbar ist: mit bereiten Issues ohne Release weitermachen",
    overflowHint:
      "Sonst hält der Autopilot an, bis im Release wieder ein Issue bereit ist; Issues eines anderen Release nimmt er nie.",
    overflowOn:
      "{repo}: Ist im Release nichts startbar, nimmt der Autopilot bereite Issues ohne Release.",
    overflowOff: "{repo}: Ist im Release nichts startbar, hält der Autopilot an.",
    doneNext: "{title} ist fertig – schließe das Release ab, dann geht es mit {next} weiter",
    doneAll: "{title} ist fertig – schließe das Release ab, dann geht es mit allen Issues weiter",
    takeAll: "Alle Issues nehmen",
    takeAllFor: "Alle Issues nehmen: {repo}",
    tagOutside: "außerhalb des Fokus",
    tagOutsideHint:
      "{number} gehört nicht zu {title}, woran der Autopilot arbeitet. Der Worker läuft noch zu Ende, startet danach nicht neu; das Issue wartet, bis der Fokus es aufnimmt.",
    blocked: "hängt an {list}",
    shortAll: "alle Issues",
    shortNext: "nächstes Release",
    queueOne: {
      one: "Nur {title} – {count} anderes Issue wartet",
      other: "Nur {title} – {count} andere Issues warten",
    },
    queueRepos: {
      one: "Release-Fokus – {count} anderes Issue wartet",
      other: "Release-Fokus in {repos} Repos – {count} andere Issues warten",
    },
    queueTip: "Der Autopilot startet nur Issues des gewählten Releases. Ändern unter Release.",
    saved: "{repo}: Autopilot – {what}.",
    failed: "Auswahl nicht gespeichert. Prüfe die Verbindung und versuche es noch einmal.",
  },
  en: {
    label: "Autopilot works on",
    labelShort: "Autopilot:",
    labelFor: "Autopilot works on: {repo}",
    hint: "The autopilot starts new workers only for this choice and everything it waits for. Running work, triage and reviews carry on.",
    next: "Next release",
    nextNamed: "Next release ({title})",
    only: "Only {title}",
    gone: "{title} (closed)",
    all: "All issues",
    unknown: "Releases can't be read right now – the autopilot starts nothing new here for now.",
    fallback:
      "The chosen release is already closed or published – the autopilot works on the next one ({title}).",
    fallbackNone:
      "The chosen release is already closed or published, and no other one is coming up.",
    noRelease: "No release open – the autopilot takes all issues.",
    held: "Nothing in {title} can start right now – the autopilot starts nothing outside the release until something in it is ready again.",
    heldOverflow:
      "Nothing in {title} can start right now – meanwhile the autopilot takes ready issues in no release, never one of another release.",
    queueHeld:
      "{title}: nothing can start – the autopilot stops until an issue of the release is ready",
    queueHeldOverflow:
      "{title}: nothing can start – meanwhile the autopilot takes ready issues in no release (allowed in the release settings)",
    heldTitle: "{title}: nothing can start",
    heldStops: "The autopilot stops until an issue of the release is ready.",
    heldOverflows:
      "Meanwhile the autopilot takes ready issues in no release (allowed in the release settings).",
    heldCause: "What holds it up",
    urgentTitle: {
      one: "1 urgent issue waits without a release",
      other: "{count} urgent issues wait without a release",
    },
    urgentInclude: "Add to {title}",
    urgentStart: "Start without a release",
    heldAdmitted:
      "Only the issues you let start without a release start, nothing else outside the release.",
    rootHolds: { one: "holds up 1 more", other: "holds up {count} more" },
    rootMore: { one: "+1 more", other: "+{count} more" },
    rootOutside: "waits on {list} outside the release",
    rootCycle: "waits in a circle on {list}",
    overflow: "When nothing in the release can start: go on with ready issues in no release",
    overflowHint:
      "Otherwise the autopilot stops until an issue of the release is ready; it never takes issues of another release.",
    overflowOn:
      "{repo}: when nothing in the release can start, the autopilot takes ready issues in no release.",
    overflowOff: "{repo}: when nothing in the release can start, the autopilot stops.",
    doneNext: "{title} is done – close the release, then work goes on with {next}",
    doneAll: "{title} is done – close the release, then work goes on with all issues",
    takeAll: "Take all issues",
    takeAllFor: "Take all issues: {repo}",
    tagOutside: "outside the focus",
    tagOutsideHint:
      "{number} is not part of {title}, which the autopilot works on. The worker runs to its end and does not start again; the issue waits until the focus takes it in.",
    blocked: "held up by {list}",
    shortAll: "all issues",
    shortNext: "the next release",
    queueOne: {
      one: "Only {title} – {count} other issue waits",
      other: "Only {title} – {count} other issues wait",
    },
    queueRepos: {
      one: "Release focus – {count} other issue waits",
      other: "Release focus in {repos} repos – {count} other issues wait",
    },
    queueTip: "The autopilot starts only issues of the chosen release. Change it under Release.",
    saved: "{repo}: autopilot – {what}.",
    failed: "Choice not saved. Check the connection and try again.",
  },
});

type Texts = Translation["releaseFocus"];

export const releaseFocusZhHans: Texts = {
  label: "自动驾驶处理",
  labelShort: "自动驾驶：",
  labelFor: "自动驾驶处理：{repo}",
  hint: "自动驾驶只为此选择及其依赖的内容启动新的 Worker。正在进行的工作、分诊和评审照常继续。",
  next: "下一个版本",
  nextNamed: "下一个版本（{title}）",
  only: "仅 {title}",
  gone: "{title}（已关闭）",
  all: "所有 Issue",
  unknown: "暂时无法读取版本——自动驾驶目前不会在这里启动新工作。",
  fallback: "所选版本已关闭或已发布——自动驾驶改为处理下一个版本（{title}）。",
  fallbackNone: "所选版本已关闭或已发布，且没有后续版本。",
  noRelease: "没有打开的版本——自动驾驶处理所有 Issue。",
  held: "{title} 中目前没有可启动的 Issue——在该版本中有 Issue 就绪之前，自动驾驶不会启动版本之外的任何 Issue。",
  heldOverflow:
    "{title} 中目前没有可启动的 Issue——在此期间，自动驾驶处理不属于任何版本的就绪 Issue，但绝不处理其他版本的 Issue。",
  queueHeld: "{title}：没有可启动的 Issue——自动驾驶会暂停，直到该版本中有 Issue 就绪",
  queueHeldOverflow:
    "{title}：没有可启动的 Issue——在此期间，自动驾驶处理不属于任何版本的就绪 Issue（已在发布设置中允许）",
  heldTitle: "{title}：没有可启动的 Issue",
  heldStops: "自动驾驶会暂停，直到该版本中有 Issue 就绪。",
  heldOverflows: "在此期间，自动驾驶处理不属于任何版本的就绪 Issue（已在发布设置中允许）。",
  heldCause: "卡在哪里",
  urgentTitle: { other: "{count} 个紧急 Issue 未归入版本，正在等待" },
  urgentInclude: "加入 {title}",
  urgentStart: "不归入版本直接启动",
  heldAdmitted: "版本之外只启动你放行的 Issue，其他都不启动。",
  rootHolds: { other: "阻挡另外 {count} 个" },
  rootMore: { other: "另有 {count} 个" },
  rootOutside: "等待版本之外的 {list}",
  rootCycle: "与 {list} 互相等待",
  overflow: "版本中没有可启动的 Issue 时：继续处理不属于任何版本的就绪 Issue",
  overflowHint: "否则自动驾驶会暂停，直到该版本中有 Issue 就绪；它绝不处理其他版本的 Issue。",
  overflowOn: "{repo}：版本中没有可启动的 Issue 时，自动驾驶处理不属于任何版本的就绪 Issue。",
  overflowOff: "{repo}：版本中没有可启动的 Issue 时，自动驾驶会暂停。",
  doneNext: "{title} 已完成——关闭该版本后，将继续处理 {next}",
  doneAll: "{title} 已完成——关闭该版本后，将继续处理所有 Issue",
  takeAll: "处理所有 Issue",
  takeAllFor: "处理所有 Issue：{repo}",
  tagOutside: "聚焦之外",
  tagOutsideHint:
    "{number} 不属于自动驾驶正在处理的 {title}。该 Worker 会运行到结束，之后不会重新启动；该 Issue 会等到聚焦将其纳入。",
  blocked: "卡在 {list}",
  shortAll: "所有 Issue",
  shortNext: "下一个版本",
  queueOne: { other: "仅 {title}——另有 {count} 个 Issue 在等待" },
  queueRepos: { other: "{repos} 个 Repo 启用版本聚焦——另有 {count} 个 Issue 在等待" },
  queueTip: "自动驾驶只启动所选版本的 Issue。可在“版本”中更改。",
  saved: "{repo}：自动驾驶 – {what}。",
  failed: "选择未保存。请检查连接后重试。",
};

export const releaseFocusHi: Texts = {
  label: "ऑटोपायलट इस पर काम करता है",
  labelShort: "ऑटोपायलट:",
  labelFor: "ऑटोपायलट इस पर काम करता है: {repo}",
  hint: "ऑटोपायलट नए वर्कर केवल इस चुनाव और उन सब के लिए शुरू करता है जिन पर यह निर्भर है। चल रहा काम, ट्राइएज और समीक्षा जारी रहते हैं।",
  next: "अगली रिलीज़",
  nextNamed: "अगली रिलीज़ ({title})",
  only: "केवल {title}",
  gone: "{title} (बंद)",
  all: "सभी इश्यू",
  unknown: "रिलीज़ अभी पढ़ी नहीं जा सकतीं – ऑटोपायलट फ़िलहाल यहाँ कुछ नया शुरू नहीं करता।",
  fallback:
    "चुनी गई रिलीज़ बंद या प्रकाशित हो चुकी है – ऑटोपायलट अगली रिलीज़ ({title}) पर काम करता है।",
  fallbackNone: "चुनी गई रिलीज़ बंद या प्रकाशित हो चुकी है, और आगे कोई रिलीज़ नहीं है।",
  noRelease: "कोई रिलीज़ खुली नहीं – ऑटोपायलट सभी इश्यू लेता है।",
  held: "{title} में अभी कुछ भी शुरू नहीं हो सकता – जब तक इसमें कुछ फिर से तैयार न हो, ऑटोपायलट रिलीज़ के बाहर कुछ शुरू नहीं करता।",
  heldOverflow:
    "{title} में अभी कुछ भी शुरू नहीं हो सकता – तब तक ऑटोपायलट बिना रिलीज़ वाले तैयार इश्यू लेता है, किसी दूसरी रिलीज़ का इश्यू कभी नहीं।",
  queueHeld:
    "{title}: कुछ भी शुरू नहीं हो सकता – रिलीज़ का कोई इश्यू तैयार होने तक ऑटोपायलट रुका रहता है",
  queueHeldOverflow:
    "{title}: कुछ भी शुरू नहीं हो सकता – तब तक ऑटोपायलट बिना रिलीज़ वाले तैयार इश्यू लेता है (रिलीज़ सेटिंग्स में अनुमति है)",
  heldTitle: "{title}: कुछ भी शुरू नहीं हो सकता",
  heldStops: "रिलीज़ का कोई इश्यू तैयार होने तक ऑटोपायलट रुका रहता है।",
  heldOverflows:
    "तब तक ऑटोपायलट बिना रिलीज़ वाले तैयार इश्यू लेता है (रिलीज़ सेटिंग्स में अनुमति है)।",
  heldCause: "किस वजह से रुका है",
  urgentTitle: {
    one: "1 ज़रूरी इश्यू बिना रिलीज़ के प्रतीक्षा में है",
    other: "{count} ज़रूरी इश्यू बिना रिलीज़ के प्रतीक्षा में हैं",
  },
  urgentInclude: "{title} में जोड़ें",
  urgentStart: "बिना रिलीज़ के शुरू करें",
  heldAdmitted: "रिलीज़ के बाहर केवल वही इश्यू शुरू होते हैं जिन्हें आपने अनुमति दी है।",
  rootHolds: { one: "1 और को रोके हुए", other: "{count} और को रोके हुए" },
  rootMore: { one: "+1 और", other: "+{count} और" },
  rootOutside: "रिलीज़ के बाहर {list} की प्रतीक्षा में",
  rootCycle: "{list} के साथ एक-दूसरे की प्रतीक्षा में",
  overflow: "जब रिलीज़ में कुछ भी शुरू न हो सके: बिना रिलीज़ वाले तैयार इश्यू के साथ आगे बढ़ें",
  overflowHint:
    "वरना रिलीज़ का कोई इश्यू तैयार होने तक ऑटोपायलट रुका रहता है; किसी दूसरी रिलीज़ के इश्यू वह कभी नहीं लेता।",
  overflowOn:
    "{repo}: रिलीज़ में कुछ भी शुरू न हो सके तो ऑटोपायलट बिना रिलीज़ वाले तैयार इश्यू लेता है।",
  overflowOff: "{repo}: रिलीज़ में कुछ भी शुरू न हो सके तो ऑटोपायलट रुक जाता है।",
  doneNext: "{title} पूरी हो गई – रिलीज़ बंद करें, फिर काम {next} के साथ आगे बढ़ेगा",
  doneAll: "{title} पूरी हो गई – रिलीज़ बंद करें, फिर काम सभी इश्यू के साथ आगे बढ़ेगा",
  takeAll: "सभी इश्यू लें",
  takeAllFor: "सभी इश्यू लें: {repo}",
  tagOutside: "फ़ोकस से बाहर",
  tagOutsideHint:
    "{number} {title} का हिस्सा नहीं है, जिस पर ऑटोपायलट काम करता है। वर्कर अंत तक चलता है, उसके बाद दोबारा शुरू नहीं होता; इश्यू तब तक रुका रहता है जब तक फ़ोकस उसे शामिल न करे।",
  blocked: "{list} पर अटका",
  shortAll: "सभी इश्यू",
  shortNext: "अगली रिलीज़",
  queueOne: {
    one: "केवल {title} – {count} अन्य इश्यू प्रतीक्षा में है",
    other: "केवल {title} – {count} अन्य इश्यू प्रतीक्षा में हैं",
  },
  queueRepos: {
    one: "रिलीज़ फ़ोकस – {count} अन्य इश्यू प्रतीक्षा में है",
    other: "{repos} रिपॉज़िटरी में रिलीज़ फ़ोकस – {count} अन्य इश्यू प्रतीक्षा में हैं",
  },
  queueTip: "ऑटोपायलट केवल चुनी गई रिलीज़ के इश्यू शुरू करता है। इसे रिलीज़ में बदलें।",
  saved: "{repo}: ऑटोपायलट – {what}।",
  failed: "चुनाव सहेजा नहीं गया। कनेक्शन जाँचें और फिर से कोशिश करें।",
};

export const releaseFocusEs: Texts = {
  label: "El piloto automático trabaja en",
  labelShort: "Piloto automático:",
  labelFor: "El piloto automático trabaja en: {repo}",
  hint: "El piloto automático solo inicia workers nuevos para esta selección y todo lo que espera. El trabajo en curso, la clasificación y las revisiones continúan.",
  next: "Próxima versión",
  nextNamed: "Próxima versión ({title})",
  only: "Solo {title}",
  gone: "{title} (cerrada)",
  all: "Todos los issues",
  unknown:
    "Ahora no se pueden leer las versiones: por ahora el piloto automático no inicia nada nuevo aquí.",
  fallback:
    "La versión elegida ya está cerrada o publicada: el piloto automático trabaja en la siguiente ({title}).",
  fallbackNone: "La versión elegida ya está cerrada o publicada y no hay otra prevista.",
  noRelease: "No hay ninguna versión abierta: el piloto automático toma todos los issues.",
  held: "Ahora no puede empezar nada de {title}: el piloto automático no inicia nada fuera de la versión hasta que algo de ella vuelva a estar listo.",
  heldOverflow:
    "Ahora no puede empezar nada de {title}: mientras tanto, el piloto automático toma issues listos sin versión, nunca uno de otra versión.",
  queueHeld:
    "{title}: no puede empezar nada; el piloto automático se detiene hasta que un issue de la versión esté listo",
  queueHeldOverflow:
    "{title}: no puede empezar nada; mientras tanto, el piloto automático toma issues listos sin versión (permitido en los ajustes de versión)",
  heldTitle: "{title}: no puede empezar nada",
  heldStops: "El piloto automático se detiene hasta que un issue de la versión esté listo.",
  heldOverflows:
    "Mientras tanto, el piloto automático toma issues listos sin versión (permitido en los ajustes de versión).",
  heldCause: "Qué lo frena",
  urgentTitle: {
    one: "1 issue urgente espera sin versión",
    many: "{count} issues urgentes esperan sin versión",
    other: "{count} issues urgentes esperan sin versión",
  },
  urgentInclude: "Añadir a {title}",
  urgentStart: "Iniciar sin versión",
  heldAdmitted: "Fuera de la versión solo empiezan los issues que has autorizado.",
  rootHolds: { one: "frena 1 más", many: "frena {count} más", other: "frena {count} más" },
  rootMore: { one: "+1 más", many: "+{count} más", other: "+{count} más" },
  rootOutside: "espera a {list}, fuera de la versión",
  rootCycle: "espera en círculo a {list}",
  overflow: "Si en la versión no puede empezar nada: seguir con issues listos sin versión",
  overflowHint:
    "Si no, el piloto automático se detiene hasta que un issue de la versión esté listo; nunca toma issues de otra versión.",
  overflowOn:
    "{repo}: si en la versión no puede empezar nada, el piloto automático toma issues listos sin versión.",
  overflowOff: "{repo}: si en la versión no puede empezar nada, el piloto automático se detiene.",
  doneNext: "{title} está terminada: cierra la versión y se seguirá con {next}",
  doneAll: "{title} está terminada: cierra la versión y se seguirá con todos los issues",
  takeAll: "Tomar todos los issues",
  takeAllFor: "Tomar todos los issues: {repo}",
  tagOutside: "fuera del enfoque",
  tagOutsideHint:
    "{number} no forma parte de {title}, en la que trabaja el piloto automático. El worker sigue hasta terminar y después no vuelve a empezar; el issue espera hasta que el enfoque lo incluya.",
  blocked: "lo frenan {list}",
  shortAll: "todos los issues",
  shortNext: "la próxima versión",
  queueOne: {
    one: "Solo {title}: espera {count} issue más",
    many: "Solo {title}: esperan {count} issues más",
    other: "Solo {title}: esperan {count} issues más",
  },
  queueRepos: {
    one: "Enfoque de versión: espera {count} issue más",
    many: "Enfoque de versión en {repos} repos: esperan {count} issues más",
    other: "Enfoque de versión en {repos} repos: esperan {count} issues más",
  },
  queueTip: "El piloto automático solo inicia issues de la versión elegida. Cámbialo en Versión.",
  saved: "{repo}: piloto automático – {what}.",
  failed: "No se guardó la selección. Comprueba la conexión y vuelve a intentarlo.",
};

export const releaseFocusAr: Texts = {
  label: "يعمل الطيار الآلي على",
  labelShort: "الطيار الآلي:",
  labelFor: "يعمل الطيار الآلي على: {repo}",
  hint: "لا يبدأ الطيار الآلي عمّالًا جددًا إلا لهذا الاختيار ولكل ما ينتظره. يستمر العمل الجاري والفرز والمراجعات.",
  next: "الإصدار التالي",
  nextNamed: "الإصدار التالي ({title})",
  only: "{title} فقط",
  gone: "{title} (مغلق)",
  all: "كل المشكلات",
  unknown: "تتعذر قراءة الإصدارات الآن – لن يبدأ الطيار الآلي شيئًا جديدًا هنا حاليًا.",
  fallback:
    "الإصدار المختار مغلق أو منشور بالفعل – يعمل الطيار الآلي على الإصدار التالي ({title}).",
  fallbackNone: "الإصدار المختار مغلق أو منشور بالفعل، ولا يوجد إصدار قادم آخر.",
  noRelease: "لا يوجد إصدار مفتوح – يأخذ الطيار الآلي كل المشكلات.",
  held: "لا شيء في {title} يمكن أن يبدأ الآن – لا يبدأ الطيار الآلي شيئًا خارج الإصدار حتى يصبح فيه شيء جاهزًا من جديد.",
  heldOverflow:
    "لا شيء في {title} يمكن أن يبدأ الآن – في الأثناء يأخذ الطيار الآلي المشكلات الجاهزة بلا إصدار، ولا يأخذ أبدًا مشكلة من إصدار آخر.",
  queueHeld: "{title}: لا شيء يمكن أن يبدأ – يتوقف الطيار الآلي حتى تصبح مشكلة من الإصدار جاهزة",
  queueHeldOverflow:
    "{title}: لا شيء يمكن أن يبدأ – في الأثناء يأخذ الطيار الآلي المشكلات الجاهزة بلا إصدار (مسموح في إعدادات الإصدار)",
  heldTitle: "{title}: لا شيء يمكن أن يبدأ",
  heldStops: "يتوقف الطيار الآلي حتى تصبح مشكلة من الإصدار جاهزة.",
  heldOverflows:
    "في الأثناء يأخذ الطيار الآلي المشكلات الجاهزة بلا إصدار (مسموح في إعدادات الإصدار).",
  heldCause: "ما الذي يعطّله",
  urgentTitle: {
    zero: "لا مشكلات عاجلة بلا إصدار",
    one: "مشكلة عاجلة واحدة تنتظر بلا إصدار",
    two: "مشكلتان عاجلتان تنتظران بلا إصدار",
    few: "{count} مشكلات عاجلة تنتظر بلا إصدار",
    many: "{count} مشكلة عاجلة تنتظر بلا إصدار",
    other: "{count} مشكلة عاجلة تنتظر بلا إصدار",
  },
  urgentInclude: "إضافة إلى {title}",
  urgentStart: "البدء بلا إصدار",
  heldAdmitted: "خارج الإصدار لا تبدأ إلا المشكلات التي سمحت بها.",
  rootHolds: {
    zero: "لا يعطّل غيره",
    one: "يعطّل مشكلة أخرى",
    two: "يعطّل مشكلتين أخريين",
    few: "يعطّل {count} مشكلات أخرى",
    many: "يعطّل {count} مشكلة أخرى",
    other: "يعطّل {count} مشكلة أخرى",
  },
  rootMore: {
    zero: "+0",
    one: "+1 أخرى",
    two: "+2 أخريان",
    few: "+{count} أخرى",
    many: "+{count} أخرى",
    other: "+{count} أخرى",
  },
  rootOutside: "ينتظر {list} خارج الإصدار",
  rootCycle: "ينتظر {list} في حلقة",
  overflow: "عندما لا يمكن أن يبدأ شيء في الإصدار: المتابعة بالمشكلات الجاهزة بلا إصدار",
  overflowHint:
    "وإلا يتوقف الطيار الآلي حتى تصبح مشكلة من الإصدار جاهزة؛ ولا يأخذ أبدًا مشكلات إصدار آخر.",
  overflowOn:
    "{repo}: عندما لا يمكن أن يبدأ شيء في الإصدار، يأخذ الطيار الآلي المشكلات الجاهزة بلا إصدار.",
  overflowOff: "{repo}: عندما لا يمكن أن يبدأ شيء في الإصدار، يتوقف الطيار الآلي.",
  doneNext: "اكتمل {title} – أغلق الإصدار، ثم يستمر العمل مع {next}",
  doneAll: "اكتمل {title} – أغلق الإصدار، ثم يستمر العمل مع كل المشكلات",
  takeAll: "أخذ كل المشكلات",
  takeAllFor: "أخذ كل المشكلات: {repo}",
  tagOutside: "خارج التركيز",
  tagOutsideHint:
    "{number} ليس جزءًا من {title} الذي يعمل عليه الطيار الآلي. يستمر العامل حتى ينتهي، ولا يبدأ من جديد بعد ذلك؛ وتنتظر المشكلة حتى يشملها التركيز.",
  blocked: "يعطّله {list}",
  shortAll: "كل المشكلات",
  shortNext: "الإصدار التالي",
  queueOne: {
    zero: "{title} فقط – لا تنتظر أي مشكلة أخرى",
    one: "{title} فقط – تنتظر مشكلة أخرى واحدة",
    two: "{title} فقط – تنتظر مشكلتان أخريان",
    few: "{title} فقط – تنتظر {count} مشكلات أخرى",
    many: "{title} فقط – تنتظر {count} مشكلة أخرى",
    other: "{title} فقط – تنتظر {count} مشكلة أخرى",
  },
  queueRepos: {
    zero: "تركيز الإصدار – لا تنتظر أي مشكلة أخرى",
    one: "تركيز الإصدار – تنتظر مشكلة أخرى واحدة",
    two: "تركيز الإصدار في {repos} مستودعات – تنتظر مشكلتان أخريان",
    few: "تركيز الإصدار في {repos} مستودعات – تنتظر {count} مشكلات أخرى",
    many: "تركيز الإصدار في {repos} مستودعات – تنتظر {count} مشكلة أخرى",
    other: "تركيز الإصدار في {repos} مستودعات – تنتظر {count} مشكلة أخرى",
  },
  queueTip: "لا يبدأ الطيار الآلي إلا مشكلات الإصدار المختار. غيّر ذلك من الإصدار.",
  saved: "{repo}: الطيار الآلي – {what}.",
  failed: "لم يُحفظ الاختيار. تحقق من الاتصال وحاول مرة أخرى.",
};
