import { defineMessages, type Shape } from "./define";

/**
 * "Remember?" cards in "Fragen an mich" (#2236): what a worker proposed for the memory, with its
 * kind, scope, origin and token cost, and the decisions Remember, Remove (with undo) and Edit,
 * then remember, one by one or for the ticked entries.
 */
export const memoryInbox = defineMessages({
  de: {
    title: "Merken?",
    origin: "Vorschlag des Workers zu Issue #{number} in {repo}",
    originNone: "Vorschlag eines Workers",
    openIssue: "Issue #{number} öffnen",
    remember: "Merken",
    rememberOf: "Merken: {text}",
    remove: "Entfernen",
    removeOf: "Entfernen: {text}",
    edit: "Bearbeiten",
    editOf: "Bearbeiten: {text}",
    textLabel: "Text des Eintrags",
    save: "Ändern und merken",
    cancel: "Abbrechen",
    remembered: "Gemerkt. Worker bekommen den Eintrag ab dem nächsten Lauf.",
    local: "Bleibt auf diesem Gerät; es entsteht kein Issue.",
    openMemory: "Alle Einträge",
  },
  en: {
    title: "Remember?",
    origin: "Proposed by the worker on issue #{number} in {repo}",
    originNone: "Proposed by a worker",
    openIssue: "Open issue #{number}",
    remember: "Remember",
    rememberOf: "Remember: {text}",
    remove: "Remove",
    removeOf: "Remove: {text}",
    edit: "Edit",
    editOf: "Edit: {text}",
    textLabel: "Text of the entry",
    save: "Change and remember",
    cancel: "Cancel",
    remembered: "Remembered. Workers get the entry from their next run.",
    local: "Stays on this device; no issue is created.",
    openMemory: "All entries",
  },
});

type Texts = Shape<typeof memoryInbox.de>;

export const memoryInboxEs: Texts = {
  title: "¿Recordar?",
  origin: "Propuesto por el worker en la issue #{number} de {repo}",
  originNone: "Propuesto por un worker",
  openIssue: "Abrir la issue #{number}",
  remember: "Recordar",
  rememberOf: "Recordar: {text}",
  remove: "Quitar",
  removeOf: "Quitar: {text}",
  edit: "Editar",
  editOf: "Editar: {text}",
  textLabel: "Texto de la entrada",
  save: "Cambiar y recordar",
  cancel: "Cancelar",
  remembered: "Recordado. Los workers reciben la entrada desde su próxima ejecución.",
  local: "Se queda en este dispositivo; no se crea ninguna issue.",
  openMemory: "Todas las entradas",
};

export const memoryInboxHi: Texts = {
  title: "याद रखें?",
  origin: "{repo} के इश्यू #{number} पर वर्कर का प्रस्ताव",
  originNone: "किसी वर्कर का प्रस्ताव",
  openIssue: "इश्यू #{number} खोलें",
  remember: "याद रखें",
  rememberOf: "याद रखें: {text}",
  remove: "हटाएँ",
  removeOf: "हटाएँ: {text}",
  edit: "संपादित करें",
  editOf: "संपादित करें: {text}",
  textLabel: "प्रविष्टि का पाठ",
  save: "बदलें और याद रखें",
  cancel: "रद्द करें",
  remembered: "याद रखा गया। वर्कर अगले रन से यह प्रविष्टि पाएँगे।",
  local: "इसी डिवाइस पर रहता है; कोई इश्यू नहीं बनता।",
  openMemory: "सभी प्रविष्टियाँ",
};

export const memoryInboxZhHans: Texts = {
  title: "记住吗？",
  origin: "{repo} 中 Issue #{number} 的 Worker 提议",
  originNone: "某个 Worker 的提议",
  openIssue: "打开 Issue #{number}",
  remember: "记住",
  rememberOf: "记住：{text}",
  remove: "移除",
  removeOf: "移除：{text}",
  edit: "编辑",
  editOf: "编辑：{text}",
  textLabel: "条目文本",
  save: "修改并记住",
  cancel: "取消",
  remembered: "已记住。Worker 从下一次运行起会收到此条目。",
  local: "只保存在此设备上；不会创建 Issue。",
  openMemory: "所有条目",
};

export const memoryInboxAr: Texts = {
  title: "تذكُّر؟",
  origin: "اقتراح من العامل على المشكلة #{number} في {repo}",
  originNone: "اقتراح من أحد العاملين",
  openIssue: "فتح المشكلة #{number}",
  remember: "تذكُّر",
  rememberOf: "تذكُّر: {text}",
  remove: "إزالة",
  removeOf: "إزالة: {text}",
  edit: "تعديل",
  editOf: "تعديل: {text}",
  textLabel: "نص الإدخال",
  save: "تعديل وتذكُّر",
  cancel: "إلغاء",
  remembered: "تم التذكُّر. يحصل العاملون على الإدخال بدءًا من تشغيلهم التالي.",
  local: "يبقى على هذا الجهاز؛ لا تُنشأ أي مشكلة.",
  openMemory: "كل الإدخالات",
};
