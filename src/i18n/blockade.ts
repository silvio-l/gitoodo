import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * A repository whose autopilot is on but where no ready issue can start (#2531): the notice on
 * the repository's page and card, with the most frequent reason and the one fix. No plural
 * texts: the counts stand beside the words, so every language reads the same shape.
 */
export const blockade = defineMessages({
  de: {
    title: "Autopilot an, aber nichts kann starten",
    summary: "Häufigster Grund ({count} von {total} bereiten Issues): {reason}",
    noPlatform: "Sie warten auf eine Maschine mit dem passenden System (Label host: bzw. os:).",
    unknownHost: "Ihr Label host: nennt eine Maschine, die es hier nicht gibt.",
    osMismatch: "Ihre Labels host: und os: passen nicht zusammen.",
    testMachine: "Ihr Label host: nennt einen Testrechner; dort arbeiten nie KI-Agenten.",
    loginExpired: "Die Anmeldung des Agenten ist abgelaufen.",
    toolMissing: "Auf den passenden Maschinen fehlt ein benötigtes Programm.",
    offline: "Die passende Worker-Maschine antwortet nicht.",
    agentMissing: "Auf den passenden Maschinen ist kein Coding-Agent eingerichtet.",
    removeLabels: "Labels jetzt entfernen",
    removeLabelsHint:
      "Entfernt host: und os: von diesen Issues; sie laufen dann auf jeder passenden Maschine.",
    openHosts: "Worker-Maschinen öffnen",
    renewLogin: "Anmeldung erneuern",
    failed: "Das hat nicht geklappt. Versuche es noch einmal.",
  },
  en: {
    title: "Autopilot is on, but nothing can start",
    summary: "Most common reason ({count} of {total} ready issues): {reason}",
    noPlatform: "They wait for a machine with the matching system (label host: or os:).",
    unknownHost: "Their host: label names a machine that does not exist here.",
    osMismatch: "Their host: and os: labels contradict each other.",
    testMachine: "Their host: label names a test machine, where AI agents never work.",
    loginExpired: "The agent's sign-in has expired.",
    toolMissing: "The matching machines lack a program they need.",
    offline: "The matching worker machine does not answer.",
    agentMissing: "No coding agent is set up on the matching machines.",
    removeLabels: "Remove labels now",
    removeLabelsHint:
      "Removes host: and os: from these issues; they then run on any matching machine.",
    openHosts: "Open worker machines",
    renewLogin: "Sign in again",
    failed: "That did not work. Try again.",
  },
});

type Texts = Translation["blockade"];

export const blockadeZhHans: Texts = {
  title: "自动驾驶已开启，但没有任何任务能启动",
  summary: "最常见的原因（{total} 个就绪 Issue 中的 {count} 个）：{reason}",
  noPlatform: "它们在等待系统匹配的机器（标签 host: 或 os:）。",
  unknownHost: "它们的 host: 标签指向一台这里不存在的机器。",
  osMismatch: "它们的 host: 与 os: 标签相互矛盾。",
  testMachine: "它们的 host: 标签指向一台测试机，AI 代理从不在上面工作。",
  loginExpired: "智能体的登录已过期。",
  toolMissing: "匹配的机器缺少所需的程序。",
  offline: "匹配的工作机没有响应。",
  agentMissing: "匹配的机器上没有设置编码智能体。",
  removeLabels: "立即移除标签",
  removeLabelsHint: "从这些 Issue 移除 host: 和 os:，之后它们可在任何匹配的机器上运行。",
  openHosts: "打开工作机设置",
  renewLogin: "重新登录",
  failed: "操作未成功，请重试。",
};

export const blockadeHi: Texts = {
  title: "ऑटोपायलट चालू है, पर कुछ भी शुरू नहीं हो सकता",
  summary: "सबसे आम कारण ({total} तैयार इश्यू में से {count}): {reason}",
  noPlatform: "वे सही सिस्टम वाली मशीन का इंतज़ार कर रहे हैं (लेबल host: या os:)।",
  unknownHost: "उनका host: लेबल ऐसी मशीन बताता है जो यहाँ मौजूद नहीं है।",
  osMismatch: "उनके host: और os: लेबल आपस में मेल नहीं खाते।",
  testMachine: "उनका host: लेबल एक टेस्ट मशीन बताता है, जहाँ AI एजेंट कभी काम नहीं करते।",
  loginExpired: "एजेंट का साइन-इन समाप्त हो गया है।",
  toolMissing: "मेल खाती मशीनों पर ज़रूरी प्रोग्राम नहीं है।",
  offline: "मेल खाती वर्कर मशीन जवाब नहीं दे रही।",
  agentMissing: "मेल खाती मशीनों पर कोई कोडिंग एजेंट सेट नहीं है।",
  removeLabels: "लेबल अभी हटाएँ",
  removeLabelsHint: "इन इश्यू से host: और os: हटाता है; फिर वे किसी भी मेल खाती मशीन पर चलते हैं।",
  openHosts: "वर्कर मशीनें खोलें",
  renewLogin: "फिर से साइन इन करें",
  failed: "यह नहीं हो पाया। फिर कोशिश करें।",
};

export const blockadeEs: Texts = {
  title: "El piloto automático está activado, pero nada puede empezar",
  summary: "Motivo más frecuente ({count} de {total} issues listos): {reason}",
  noPlatform: "Esperan una máquina con el sistema adecuado (etiqueta host: u os:).",
  unknownHost: "Su etiqueta host: nombra una máquina que no existe aquí.",
  osMismatch: "Sus etiquetas host: y os: se contradicen.",
  testMachine: "Su etiqueta host: nombra un equipo de pruebas, donde nunca trabajan agentes de IA.",
  loginExpired: "El inicio de sesión del agente ha caducado.",
  toolMissing: "A las máquinas adecuadas les falta un programa necesario.",
  offline: "La máquina de trabajo adecuada no responde.",
  agentMissing: "No hay ningún agente de código configurado en las máquinas adecuadas.",
  removeLabels: "Quitar etiquetas ahora",
  removeLabelsHint:
    "Quita host: y os: de estos issues; después se ejecutan en cualquier máquina adecuada.",
  openHosts: "Abrir máquinas de trabajo",
  renewLogin: "Volver a iniciar sesión",
  failed: "No ha funcionado. Inténtalo de nuevo.",
};

export const blockadeAr: Texts = {
  title: "الطيار الآلي مُفعَّل، لكن لا شيء يمكنه البدء",
  summary: "السبب الأكثر شيوعًا ({count} من {total} مهمة جاهزة): {reason}",
  noPlatform: "تنتظر جهازًا بالنظام المناسب (الوسم host: أو os:).",
  unknownHost: "الوسم host: فيها يسمّي جهازًا غير موجود هنا.",
  osMismatch: "الوسمان host: وos: فيها متناقضان.",
  testMachine: "يسمّي وسمها host: جهاز اختبار لا تعمل عليه وكلاء الذكاء الاصطناعي أبدًا.",
  loginExpired: "انتهت صلاحية تسجيل دخول الوكيل.",
  toolMissing: "تفتقر الأجهزة المناسبة إلى برنامج لازم.",
  offline: "جهاز العمل المناسب لا يستجيب.",
  agentMissing: "لم يُعدّ أي وكيل برمجة على الأجهزة المناسبة.",
  removeLabels: "إزالة الوسوم الآن",
  removeLabelsHint: "يزيل host: وos: من هذه المهام، فتعمل بعدها على أي جهاز مناسب.",
  openHosts: "فتح أجهزة العمل",
  renewLogin: "تسجيل الدخول من جديد",
  failed: "لم تنجح العملية. حاول مرة أخرى.",
};
