import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/** The global emergency stop ("Alles anhalten"), its banner and bulk activation. */
export const halt = defineMessages({
  de: {
    stop: "Alles anhalten",
    resume: "Fortsetzen",
    stopHint: "Startet nichts Neues, stoppt laufende Worker und schreibt nichts ins Forge",
    resumeHint: "Jedes Repo arbeitet wieder so wie vor dem Anhalten",
    stateHalted: "Angehalten",
    bannerTitle: "Gitoodo ist angehalten",
    bannerText:
      "Kein Worker läuft, nichts wird geschrieben. Fortsetzen stellt die Repos her, wie sie waren.",
    failed: "Ließ sich nicht umschalten: {message}",
    bulkTitle: "{count} Repos einschalten?",
    bulkText: "Höchstens {max} Worker laufen gleichzeitig, die übrigen Aufgaben warten.",
    bulkConfirm: "Einschalten",
    bulkCancel: "Abbrechen",
  },
  en: {
    stop: "Stop all",
    resume: "Resume",
    stopHint: "Starts nothing new, stops running workers and writes nothing to the forge",
    resumeHint: "Each repo works again as it did before the stop",
    stateHalted: "Stopped",
    bannerTitle: "Gitoodo is stopped",
    bannerText: "No worker runs, nothing is written. Resume brings back each repo as it was.",
    failed: "Could not switch: {message}",
    bulkTitle: "Switch on {count} repos?",
    bulkText: "At most {max} workers run at once; the other issues wait.",
    bulkConfirm: "Switch on",
    bulkCancel: "Cancel",
  },
});

type Texts = Translation["halt"];

export const haltZhHans: Texts = {
  stop: "全部停止",
  resume: "继续",
  stopHint: "不启动新任务，停止正在运行的 Worker，不向代码托管平台写入",
  resumeHint: "每个 Repo 恢复到停止前的工作方式",
  stateHalted: "已停止",
  bannerTitle: "Gitoodo 已停止",
  bannerText: "没有 Worker 运行，也不写入任何内容。继续后各 Repo 恢复原状。",
  failed: "无法切换：{message}",
  bulkTitle: "启用 {count} 个 Repo？",
  bulkText: "最多同时运行 {max} 个 Worker，其余 Issue 等待。",
  bulkConfirm: "启用",
  bulkCancel: "取消",
};

export const haltHi: Texts = {
  stop: "सब रोकें",
  resume: "फिर शुरू करें",
  stopHint: "कुछ नया शुरू नहीं करता, चल रहे वर्कर रोकता है और फ़ोर्ज पर कुछ नहीं लिखता",
  resumeHint: "हर रिपॉज़िटरी रोकने से पहले की तरह फिर काम करती है",
  stateHalted: "रुका है",
  bannerTitle: "Gitoodo रुका है",
  bannerText:
    "कोई वर्कर नहीं चलता, कुछ नहीं लिखा जाता। फिर शुरू करने पर रिपॉज़िटरी पहले जैसी हो जाती हैं।",
  failed: "बदला नहीं जा सका: {message}",
  bulkTitle: "{count} रिपॉज़िटरी चालू करें?",
  bulkText: "एक साथ अधिकतम {max} वर्कर चलते हैं; बाकी इश्यू इंतज़ार करते हैं।",
  bulkConfirm: "चालू करें",
  bulkCancel: "रद्द करें",
};

export const haltEs: Texts = {
  stop: "Detener todo",
  resume: "Reanudar",
  stopHint: "No inicia nada nuevo, detiene los workers en marcha y no escribe en la forja",
  resumeHint: "Cada repositorio vuelve a trabajar como antes de detenerlo",
  stateHalted: "Detenido",
  bannerTitle: "Gitoodo está detenido",
  bannerText:
    "No se ejecuta ningún worker ni se escribe nada. Al reanudar, cada repositorio vuelve a estar como estaba.",
  failed: "No se pudo cambiar: {message}",
  bulkTitle: "¿Activar {count} repositorios?",
  bulkText: "Como máximo {max} workers a la vez; los demás issues esperan.",
  bulkConfirm: "Activar",
  bulkCancel: "Cancelar",
};

export const haltAr: Texts = {
  stop: "إيقاف الكل",
  resume: "استئناف",
  stopHint: "لا يبدأ شيئًا جديدًا، ويوقف العمال الجارين، ولا يكتب شيئًا في منصة الاستضافة",
  resumeHint: "يعمل كل مستودع من جديد كما كان قبل الإيقاف",
  stateHalted: "متوقف",
  bannerTitle: "Gitoodo متوقف",
  bannerText: "لا يعمل أي عامل ولا يُكتب شيء. عند الاستئناف تعود المستودعات كما كانت.",
  failed: "تعذّر التبديل: {message}",
  bulkTitle: "تشغيل المستودعات ({count})؟",
  bulkText: "يعمل {max} عمال على الأكثر في الوقت نفسه، وتنتظر بقية المشكلات.",
  bulkConfirm: "تشغيل",
  bulkCancel: "إلغاء",
};
