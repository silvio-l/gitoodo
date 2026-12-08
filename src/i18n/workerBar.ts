import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * The status bar's worker count: how many workers of the autopilot run over all machines and
 * how many places are free, with the machines in its tooltip.
 */
export const workerBar = defineMessages({
  de: {
    lead: "Worker: {running} von {places}",
    free: { one: "{count} frei", other: "{count} frei" },
    full: "alle belegt",
    idle: "Worker: keiner aktiv",
    noPlace: "Worker: kein Platz frei",
    paused: "Worker: pausiert",
    halted: "Worker: angehalten",
    windDown: { one: "{count} läuft aus", other: "{count} laufen aus" },
    offline: "Worker: –",
    machine: "{name} {running}/{places}",
    machinePaused: "{name} {running}/{places}, nimmt keine neuen",
    machineOffline: "{name} nicht erreichbar",
    capped: "Höchstens {max} Worker gleichzeitig",
    pausedHint:
      "In keinem Repo ist der Autopilot an: Es startet kein neuer Worker, laufende arbeiten zu Ende.",
    hostWaits: {
      one: "{count} Issue wartet auf einen passenden Rechner",
      other: "{count} Issues warten auf einen passenden Rechner",
    },
    open: "Ein Klick öffnet die Sitzungen.",
  },
  en: {
    lead: "Workers: {running} of {places}",
    free: { one: "{count} free", other: "{count} free" },
    full: "all taken",
    idle: "Workers: none active",
    noPlace: "Workers: no free place",
    paused: "Workers: paused",
    halted: "Workers: stopped",
    windDown: { one: "{count} finishing", other: "{count} finishing" },
    offline: "Workers: –",
    machine: "{name} {running}/{places}",
    machinePaused: "{name} {running}/{places}, takes no new ones",
    machineOffline: "{name} unreachable",
    capped: "At most {max} workers at once",
    pausedHint:
      "No repo has its autopilot on: no new worker starts, running ones finish their work.",
    hostWaits: {
      one: "{count} issue waits for a matching machine",
      other: "{count} issues wait for a matching machine",
    },
    open: "A click opens the sessions.",
  },
});

type Texts = Translation["workerBar"];

export const workerBarZhHans: Texts = {
  lead: "Worker：{running}/{places} 个",
  free: { other: "{count} 个空闲" },
  full: "全部占用",
  idle: "Worker：无活动",
  noPlace: "Worker：无空闲位置",
  paused: "Worker：已暂停",
  halted: "Worker：已停止",
  windDown: { other: "{count} 个正在收尾" },
  offline: "Worker：–",
  machine: "{name} {running}/{places}",
  machinePaused: "{name} {running}/{places}，不接新的",
  machineOffline: "{name} 无法连接",
  capped: "最多同时 {max} 个 Worker",
  pausedHint: "没有任何 Repo 开启自动驾驶：不会启动新的 Worker，正在运行的会做完手上的工作。",
  hostWaits: { other: "{count} 个 Issue 在等待合适的工作机" },
  open: "点击打开会话。",
};

export const workerBarHi: Texts = {
  lead: "वर्कर: {places} में से {running}",
  free: { one: "{count} खाली", other: "{count} खाली" },
  full: "सब भरे",
  idle: "वर्कर: कोई सक्रिय नहीं",
  noPlace: "वर्कर: कोई जगह खाली नहीं",
  paused: "वर्कर: रुके हुए",
  halted: "वर्कर: बंद",
  windDown: { one: "{count} काम पूरा कर रहा है", other: "{count} काम पूरा कर रहे हैं" },
  offline: "वर्कर: –",
  machine: "{name} {running}/{places}",
  machinePaused: "{name} {running}/{places}, नए नहीं लेती",
  machineOffline: "{name} पहुँच से बाहर",
  capped: "एक साथ अधिकतम {max} वर्कर",
  pausedHint:
    "किसी भी रिपो में ऑटोपायलट चालू नहीं है: कोई नया वर्कर शुरू नहीं होता, चल रहे वर्कर अपना काम पूरा करते हैं।",
  hostWaits: {
    one: "{count} इश्यू सही मशीन का इंतज़ार कर रहा है",
    other: "{count} इश्यू सही मशीन का इंतज़ार कर रहे हैं",
  },
  open: "क्लिक करने पर सत्र खुलते हैं।",
};

export const workerBarEs: Texts = {
  lead: "Workers: {running} de {places}",
  free: { one: "{count} libre", many: "{count} libres", other: "{count} libres" },
  full: "todos ocupados",
  idle: "Workers: ninguno activo",
  noPlace: "Workers: ningún hueco libre",
  paused: "Workers: en pausa",
  halted: "Workers: detenidos",
  windDown: { one: "{count} terminando", many: "{count} terminando", other: "{count} terminando" },
  offline: "Workers: –",
  machine: "{name} {running}/{places}",
  machinePaused: "{name} {running}/{places}, no acepta nuevos",
  machineOffline: "{name} inaccesible",
  capped: "Como máximo {max} workers a la vez",
  pausedHint:
    "Ningún repo tiene el piloto automático activado: no se inicia ningún worker nuevo y los que están en marcha terminan su trabajo.",
  hostWaits: {
    one: "{count} issue espera un equipo adecuado",
    many: "{count} issues esperan un equipo adecuado",
    other: "{count} issues esperan un equipo adecuado",
  },
  open: "Un clic abre las sesiones.",
};

export const workerBarAr: Texts = {
  lead: "العمّال: {running} من {places}",
  free: {
    zero: "لا مكان شاغر",
    one: "مكان واحد شاغر",
    two: "مكانان شاغران",
    few: "{count} أماكن شاغرة",
    many: "{count} مكانًا شاغرًا",
    other: "{count} مكان شاغر",
  },
  full: "كلها مشغولة",
  idle: "العمّال: لا أحد نشط",
  noPlace: "العمّال: لا مكان شاغر",
  paused: "العمّال: متوقفون مؤقتًا",
  halted: "العمّال: متوقفون",
  windDown: {
    zero: "لا أحد يُنهي عمله",
    one: "عامل واحد يُنهي عمله",
    two: "عاملان يُنهيان عملهما",
    few: "{count} عمّال يُنهون عملهم",
    many: "{count} عاملًا يُنهون عملهم",
    other: "{count} عامل يُنهون عملهم",
  },
  offline: "العمّال: –",
  machine: "{name} {running}/{places}",
  machinePaused: "{name} {running}/{places}، لا يقبل عمّالًا جددًا",
  machineOffline: "{name} غير متاح",
  capped: "{max} عمّال على الأكثر في وقت واحد",
  pausedHint:
    "لا يوجد مستودع مُفعَّل فيه الطيار الآلي: لا يبدأ أي عامل جديد، والعمّال الجارون يُنهون عملهم.",
  hostWaits: {
    zero: "لا مشكلات تنتظر جهازًا مناسبًا",
    one: "مشكلة واحدة تنتظر جهازًا مناسبًا",
    two: "مشكلتان تنتظران جهازًا مناسبًا",
    few: "{count} مشكلات تنتظر جهازًا مناسبًا",
    many: "{count} مشكلةً تنتظر جهازًا مناسبًا",
    other: "{count} مشكلة تنتظر جهازًا مناسبًا",
  },
  open: "النقر يفتح الجلسات.",
};
