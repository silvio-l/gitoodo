import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/** A view that failed while drawing: what replaces it instead of an empty window. */
export const crash = defineMessages({
  de: {
    title: "Diese Ansicht ließ sich nicht anzeigen",
    body: "Gitoodo arbeitet im Hintergrund weiter. Der Fehler steht im Protokoll.",
    reload: "Neu laden",
  },
  en: {
    title: "This view could not be shown",
    body: "Gitoodo keeps working in the background. The error is in the log.",
    reload: "Reload",
  },
});

type Texts = Translation["crash"];

export const crashZhHans: Texts = {
  title: "无法显示此视图",
  body: "Gitoodo 会在后台继续工作。错误已记录在日志中。",
  reload: "重新加载",
};

export const crashHi: Texts = {
  title: "यह दृश्य दिखाया नहीं जा सका",
  body: "Gitoodo पृष्ठभूमि में काम करता रहता है। त्रुटि लॉग में दर्ज है।",
  reload: "फिर से लोड करें",
};

export const crashEs: Texts = {
  title: "No se pudo mostrar esta vista",
  body: "Gitoodo sigue trabajando en segundo plano. El error está en el registro.",
  reload: "Recargar",
};

export const crashAr: Texts = {
  title: "تعذّر عرض هذا القسم",
  body: "يواصل Gitoodo العمل في الخلفية. الخطأ مسجّل في السجل.",
  reload: "إعادة التحميل",
};
