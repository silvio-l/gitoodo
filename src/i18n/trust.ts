import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Trusting an author where an approval shows up (#916): the action on an approval card, its undo,
 * the link to the trusted authors in the settings and the earlier worker accounts trusted
 * automatically.
 */
export const trust = defineMessages({
  de: {
    action: "Diesem Autor vertrauen",
    actionOf: "{author} vertrauen: Beiträge von {author} laufen künftig ohne Freigabe",
    done: "{author} ist jetzt vertrauenswürdig; die Beiträge laufen ohne Freigabe weiter.",
    already: "{author} ist schon vertrauenswürdig.",
    failed: "{author} ließ sich nicht hinzufügen. In den Einstellungen erneut versuchen.",
    undoFailed: "Rückgängig ging nicht. {author} in den Einstellungen entfernen.",
    undone: "{author} ist nicht mehr vertrauenswürdig.",
    manage: "Vertrauenswürdige Autoren",
    autoEarlier: "früheres Worker-Konto",
  },
  en: {
    action: "Trust this author",
    actionOf: "Trust {author}: contributions by {author} go ahead without approval from now on",
    done: "{author} is now trusted; the contributions go ahead without approval.",
    already: "{author} is already trusted.",
    failed: "{author} could not be added. Try again in the settings.",
    undoFailed: "Undo did not work. Remove {author} in the settings.",
    undone: "{author} is no longer trusted.",
    manage: "Trusted authors",
    autoEarlier: "earlier worker account",
  },
});

type Texts = Translation["trust"];

export const trustZhHans: Texts = {
  action: "信任此作者",
  actionOf: "信任 {author}：今后 {author} 的贡献无需批准即可继续",
  done: "{author} 现已受信任；其贡献无需批准即可继续。",
  already: "{author} 已受信任。",
  failed: "无法添加 {author}。请在设置中重试。",
  undoFailed: "撤销失败。请在设置中移除 {author}。",
  undone: "{author} 不再受信任。",
  manage: "受信任的作者",
  autoEarlier: "以前的 Worker 账户",
};

export const trustHi: Texts = {
  action: "इस लेखक पर भरोसा करें",
  actionOf: "{author} पर भरोसा करें: अब से {author} के योगदान बिना मंज़ूरी के आगे बढ़ेंगे",
  done: "{author} अब भरोसेमंद है; योगदान बिना मंज़ूरी के आगे बढ़ते हैं।",
  already: "{author} पहले से भरोसेमंद है।",
  failed: "{author} को जोड़ा नहीं जा सका। सेटिंग्स में फिर से कोशिश करें।",
  undoFailed: "पूर्ववत नहीं हो सका। सेटिंग्स में {author} को हटाएँ।",
  undone: "{author} अब भरोसेमंद नहीं है।",
  manage: "भरोसेमंद लेखक",
  autoEarlier: "पिछला वर्कर खाता",
};

export const trustEs: Texts = {
  action: "Confiar en este autor",
  actionOf:
    "Confiar en {author}: las contribuciones de {author} avanzan sin aprobación a partir de ahora",
  done: "{author} ya es de confianza; las contribuciones avanzan sin aprobación.",
  already: "{author} ya es de confianza.",
  failed: "No se pudo añadir a {author}. Vuelve a intentarlo en los ajustes.",
  undoFailed: "No se pudo deshacer. Quita a {author} en los ajustes.",
  undone: "{author} ya no es de confianza.",
  manage: "Autores de confianza",
  autoEarlier: "cuenta de worker anterior",
};

export const trustAr: Texts = {
  action: "الوثوق بهذا المؤلف",
  actionOf: "الوثوق بـ {author}: تمضي مساهمات {author} من الآن دون موافقة",
  done: "أصبح {author} موثوقًا؛ تمضي المساهمات دون موافقة.",
  already: "{author} موثوق بالفعل.",
  failed: "تعذّرت إضافة {author}. أعد المحاولة في الإعدادات.",
  undoFailed: "تعذّر التراجع. أزل {author} في الإعدادات.",
  undone: "لم يعد {author} موثوقًا.",
  manage: "المؤلفون الموثوقون",
  autoEarlier: "حساب عامل سابق",
};
