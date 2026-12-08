import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Loop metrics on the status page (#702) and the weekly review (#707). Computed on the device
 * from the user's forge data; the texts say so and never promise more.
 */
export const review = defineMessages({
  de: {
    metricsTitle: "Kennzahlen",
    answerTime: "Antwortzeit (Median)",
    answered: "Beantwortete Fragen",
    none: "keine",

    title: "Deine Woche mit Gitoodo",
    intro: "Die Woche vom {from} bis {to}, auf diesem Gerät berechnet.",
    merged: "Gemergte Pull Requests",
    closed: "Geschlossene Issues",
    close: "Schließen",
    inOverview: "Im Überblick ansehen",
    switchOff: "Wochenrückblick ausschalten",
    switchOffFailed: "Das hat nicht geklappt. In den Einstellungen lässt er sich ausschalten.",
    askText:
      "Wenn dir Gitoodo diese Woche Arbeit abgenommen hat, kannst du die Entwicklung freiwillig unterstützen. Das schaltet nichts frei.",
    askTextFree:
      "Wenn dir Gitoodo diese Woche Arbeit abgenommen hat, hilft ein Stern oder eine Empfehlung, damit mehr Menschen es finden.",

    setting: "Wochenrückblick",
    settingHint:
      "Einmal pro Woche eine kurze Rückschau: beantwortete Fragen, Antwortzeit, Merges. Nur lokal berechnet.",
  },
  en: {
    metricsTitle: "Metrics",
    answerTime: "Answer time (median)",
    answered: "Questions answered",
    none: "none",

    title: "Your week with Gitoodo",
    intro: "The week of {from} to {to}, computed on this device.",
    merged: "Pull requests merged",
    closed: "Issues closed",
    close: "Close",
    inOverview: "View in Overview",
    switchOff: "Turn off the weekly review",
    switchOffFailed: "That did not work. You can turn it off in the settings.",
    askText:
      "If Gitoodo saved you work this week, you can support its development voluntarily. It unlocks nothing.",
    askTextFree:
      "If Gitoodo saved you work this week, a star or a recommendation helps more people find it.",

    setting: "Weekly review",
    settingHint:
      "A short look back once a week: questions answered, answer time, merges. Computed locally only.",
  },
});

type Texts = Translation["review"];

export const reviewZhHans: Texts = {
  metricsTitle: "指标",
  answerTime: "回答时间（中位数）",
  answered: "已回答的问题",
  none: "无",

  title: "你与 Gitoodo 的这一周",
  intro: "{from} 至 {to} 这一周，在本设备上计算。",
  merged: "已合并的拉取请求",
  closed: "已关闭的 Issue",
  close: "关闭",
  inOverview: "在概览中查看",
  switchOff: "关闭每周回顾",
  switchOffFailed: "操作未成功。你可以在设置中关闭它。",
  askText: "如果 Gitoodo 这周为你节省了工作，你可以自愿支持它的开发。这不会解锁任何功能。",
  askTextFree: "如果 Gitoodo 这周为你节省了工作，一颗星或一次推荐能帮助更多人找到它。",

  setting: "每周回顾",
  settingHint: "每周一次简短回顾：已回答的问题、回答时间、合并。仅在本地计算。",
};

export const reviewHi: Texts = {
  metricsTitle: "आँकड़े",
  answerTime: "उत्तर समय (माध्यिका)",
  answered: "उत्तर दिए गए प्रश्न",
  none: "कोई नहीं",

  title: "Gitoodo के साथ आपका सप्ताह",
  intro: "{from} से {to} तक का सप्ताह, इस डिवाइस पर गणना किया गया।",
  merged: "मर्ज किए गए पुल अनुरोध",
  closed: "बंद किए गए इश्यू",
  close: "बंद करें",
  inOverview: "अवलोकन में देखें",
  switchOff: "साप्ताहिक समीक्षा बंद करें",
  switchOffFailed: "यह नहीं हो सका। आप इसे सेटिंग्स में बंद कर सकते हैं।",
  askText:
    "अगर Gitoodo ने इस सप्ताह आपका काम आसान किया, तो आप स्वेच्छा से इसके विकास का समर्थन कर सकते हैं। इससे कुछ भी अनलॉक नहीं होता।",
  askTextFree:
    "अगर Gitoodo ने इस सप्ताह आपका काम आसान किया, तो एक स्टार या एक सिफ़ारिश ज़्यादा लोगों को इसे खोजने में मदद करती है।",

  setting: "साप्ताहिक समीक्षा",
  settingHint:
    "सप्ताह में एक बार छोटी समीक्षा: उत्तर दिए गए प्रश्न, उत्तर समय, मर्ज। केवल स्थानीय रूप से गणना।",
};

export const reviewEs: Texts = {
  metricsTitle: "Indicadores",
  answerTime: "Tiempo de respuesta (mediana)",
  answered: "Preguntas respondidas",
  none: "ninguna",

  title: "Tu semana con Gitoodo",
  intro: "La semana del {from} al {to}, calculada en este dispositivo.",
  merged: "Pull requests fusionadas",
  closed: "Issues cerrados",
  close: "Cerrar",
  inOverview: "Ver en «Resumen»",
  switchOff: "Desactivar el resumen semanal",
  switchOffFailed: "No funcionó. Puedes desactivarlo en los ajustes.",
  askText:
    "Si Gitoodo te ahorró trabajo esta semana, puedes apoyar su desarrollo de forma voluntaria. No desbloquea nada.",
  askTextFree:
    "Si Gitoodo te ahorró trabajo esta semana, una estrella o una recomendación ayuda a que más personas lo encuentren.",

  setting: "Resumen semanal",
  settingHint:
    "Un breve repaso una vez por semana: preguntas respondidas, tiempo de respuesta, fusiones. Solo se calcula en local.",
};

export const reviewAr: Texts = {
  metricsTitle: "المؤشرات",
  answerTime: "زمن الإجابة (الوسيط)",
  answered: "الأسئلة المُجاب عنها",
  none: "لا شيء",

  title: "أسبوعك مع Gitoodo",
  intro: "الأسبوع من {from} إلى {to}، محسوب على هذا الجهاز.",
  merged: "طلبات السحب المدمجة",
  closed: "القضايا المغلقة",
  close: "إغلاق",
  inOverview: "عرض في «نظرة عامة»",
  switchOff: "إيقاف المراجعة الأسبوعية",
  switchOffFailed: "لم ينجح ذلك. يمكنك إيقافها من الإعدادات.",
  askText: "إذا وفّر عليك Gitoodo عملًا هذا الأسبوع، يمكنك دعم تطويره طوعًا. لا يفتح ذلك أي ميزة.",
  askTextFree:
    "إذا وفّر عليك Gitoodo عملًا هذا الأسبوع، فإن نجمة أو توصية تساعد مزيدًا من الناس على إيجاده.",

  setting: "المراجعة الأسبوعية",
  settingHint:
    "مراجعة قصيرة مرة في الأسبوع: الأسئلة المُجاب عنها، زمن الإجابة، الدمج. تُحسب محليًا فقط.",
};
