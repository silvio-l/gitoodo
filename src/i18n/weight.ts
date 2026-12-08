import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Repository worker-slot precedence ("Vorrang", #2359, #2364): sidebar indicators, repository
 * and group context menus, and the "Verteilung" subpage of "Alle Repos".
 */
export const weight = defineMessages({
  de: {
    title: "Vorrang",
    high: "Hoch",
    normal: "Normal",
    low: "Niedrig",
    mixed: "Gemischt",
    menuSectionMixed: "Vorrang · Gemischt",
    menuGroupHint: {
      one: "Setzt einmalig für {count} Repository in dieser Gruppe",
      other: "Setzt einmalig für alle {count} Repositories in dieser Gruppe",
    },
    menuGroupEmpty: "Keine Repositories in dieser Gruppe",
    tipHigh: "Vorrang Hoch: doppelter Anteil an Worker-Plätzen, beim Reihum-Start zuerst.",
    tipLow:
      "Vorrang Niedrig: halber Anteil an Worker-Plätzen; mindestens 1 Platz bei bereiter Arbeit.",
    rowLabelHigh: "Vorrang: Hoch",
    rowLabelLow: "Vorrang: Niedrig",
    announcedRepo: "Vorrang für {name}: {level}",
    announcedGroup: {
      one: "Vorrang für {name} ({count} Repository): {level}",
      other: "Vorrang für {name} ({count} Repositories): {level}",
    },
    saveFailed: "Vorrang für {name} konnte nicht gespeichert werden.",
    pageTitle: "Verteilung",
    pageHint:
      "Wie sich die verfügbaren Worker-Plätze nach Vorrang auf eingeschaltete Repositories verteilen",
    listLabel: "Verteilung der Worker-Plätze",
    activeRepos: {
      one: "{count} aktives Repository",
      other: "{count} aktive Repositories",
    },
    availableSlots: {
      one: "{count} verfügbarer Platz",
      other: "{count} verfügbare Plätze",
    },
    legend:
      "Bei bereiter oder laufender Arbeit gilt: Hoch zählt doppelt, Normal einfach und Niedrig halb.",
    fallbackNote: "Vorschau anhand des eingestellten Platzlimits (Dispatcher gerade nicht aktiv).",
    sharePreview: {
      one: "~{share} von {total} Platz",
      other: "~{share} von {total} Plätzen",
    },
    noSlots: "Derzeit kein freier Platz verfügbar",
    switchLabel: "Vorrang für {repo}",
    empty:
      "Kein Repository hat den Autopiloten eingeschaltet. Schalte den Autopiloten in der Seitenleiste ein, um Plätze zu verteilen.",
    guideHelp:
      "Hier stellst du den Vorrang für alle Repositories mit eingeschaltetem Autopiloten ein: Hoch gibt den doppelten Anteil, Normal verteilt gleichmäßig, Niedrig den halben Anteil (mindestens ein Platz bei bereiter Arbeit). Die Vorschau aktualisiert sich sofort, und jede Änderung wird unmittelbar ohne Speichern-Knopf übernommen.",
  },
  en: {
    title: "Precedence",
    high: "High",
    normal: "Normal",
    low: "Low",
    mixed: "Mixed",
    menuSectionMixed: "Precedence · Mixed",
    menuGroupHint: {
      one: "Sets once for {count} repository in this group",
      other: "Sets once for all {count} repositories in this group",
    },
    menuGroupEmpty: "No repositories in this group",
    tipHigh: "High precedence: double share of worker slots, starts first in round-robin.",
    tipLow: "Low precedence: half share of worker slots; keeps at least 1 slot when work is ready.",
    rowLabelHigh: "Precedence: High",
    rowLabelLow: "Precedence: Low",
    announcedRepo: "Precedence for {name}: {level}",
    announcedGroup: {
      one: "Precedence for {name} ({count} repository): {level}",
      other: "Precedence for {name} ({count} repositories): {level}",
    },
    saveFailed: "Could not save precedence for {name}.",
    pageTitle: "Distribution",
    pageHint: "How available worker slots are shared across active repositories by precedence",
    listLabel: "Worker-slot distribution",
    activeRepos: {
      one: "{count} active repository",
      other: "{count} active repositories",
    },
    availableSlots: {
      one: "{count} available slot",
      other: "{count} available slots",
    },
    legend:
      "For ready or running work, High counts double, Normal counts once and Low counts half.",
    fallbackNote: "Preview based on the configured slot limit (dispatcher is not running).",
    sharePreview: {
      one: "~{share} of {total} slot",
      other: "~{share} of {total} slots",
    },
    noSlots: "No worker slot available right now",
    switchLabel: "Precedence for {repo}",
    empty:
      "No repository has the autopilot switched on. Switch the autopilot on in the sidebar to share worker slots.",
    guideHelp:
      "Here you set the precedence for every repository with the autopilot switched on: High gives a double share, Normal shares evenly, and Low gives a half share (at least one slot while work is ready). The preview updates immediately and every change is saved right away without a save button.",
  },
});

type Texts = Translation["weight"];

export const weightZhHans: Texts = {
  title: "优先级别",
  high: "高",
  normal: "常规",
  low: "低",
  mixed: "混合",
  menuSectionMixed: "优先级别 · 混合",
  menuGroupHint: {
    other: "一次性应用到此分组中的全部 {count} 个 Repo",
  },
  menuGroupEmpty: "此分组中没有 Repo",
  tipHigh: "高优先级别：双倍 Worker 位置份额，轮转启动时优先。",
  tipLow: "低优先级别：一半 Worker 位置份额；有就绪任务时仍至少保留 1 个位置。",
  rowLabelHigh: "优先级别：高",
  rowLabelLow: "优先级别：低",
  announcedRepo: "{name} 的优先级别：{level}",
  announcedGroup: {
    other: "{name}（{count} 个 Repo）的优先级别：{level}",
  },
  saveFailed: "无法保存 {name} 的优先级别。",
  pageTitle: "分配",
  pageHint: "可用 Worker 位置如何按优先级别分配给已开启自动驾驶的 Repo",
  listLabel: "Worker 位置分配",
  activeRepos: {
    other: "{count} 个已开启的 Repo",
  },
  availableSlots: {
    other: "{count} 个可用位置",
  },
  legend: "有就绪或运行中的任务时，高按双倍计算，常规按一倍计算，低按一半计算。",
  fallbackNote: "按已配置的位置上限预览（Dispatcher 当前未运行）。",
  sharePreview: {
    other: "约 {share} / {total} 个位置",
  },
  noSlots: "当前没有可用的 Worker 位置",
  switchLabel: "{repo} 的优先级别",
  empty: "当前没有 Repo 开启自动驾驶。请在侧边栏开启自动驾驶以分配 Worker 位置。",
  guideHelp:
    "在此可以为所有开启自动驾驶的 Repo 设置优先级别：高获得双倍份额，常规均匀分配，低获得一半份额（有就绪任务时至少保留一个位置）。预览会即时更新，每次更改都会立即保存，无需保存按钮。",
};

export const weightHi: Texts = {
  title: "वरीयता",
  high: "उच्च",
  normal: "सामान्य",
  low: "निम्न",
  mixed: "मिश्रित",
  menuSectionMixed: "वरीयता · मिश्रित",
  menuGroupHint: {
    one: "इस समूह की {count} रिपॉज़िटरी पर एक बार लागू होगा",
    other: "इस समूह की सभी {count} रिपॉज़िटरी पर एक बार लागू होगा",
  },
  menuGroupEmpty: "इस समूह में कोई रिपॉज़िटरी नहीं है",
  tipHigh: "उच्च वरीयता: वर्कर स्लॉट का दोगुना हिस्सा, बारी-बारी शुरुआत में पहले।",
  tipLow: "निम्न वरीयता: वर्कर स्लॉट का आधा हिस्सा; काम तैयार होने पर कम से कम 1 स्लॉट।",
  rowLabelHigh: "वरीयता: उच्च",
  rowLabelLow: "वरीयता: निम्न",
  announcedRepo: "{name} के लिए वरीयता: {level}",
  announcedGroup: {
    one: "{name} ({count} रिपॉज़िटरी) के लिए वरीयता: {level}",
    other: "{name} ({count} रिपॉज़िटरी) के लिए वरीयता: {level}",
  },
  saveFailed: "{name} के लिए वरीयता सहेजी नहीं जा सकी।",
  pageTitle: "वितरण",
  pageHint: "वरीयता के अनुसार सक्रिय रिपॉज़िटरी में उपलब्ध वर्कर स्लॉट कैसे बँटते हैं",
  listLabel: "वर्कर स्लॉट वितरण",
  activeRepos: {
    one: "{count} सक्रिय रिपॉज़िटरी",
    other: "{count} सक्रिय रिपॉज़िटरी",
  },
  availableSlots: {
    one: "{count} उपलब्ध स्लॉट",
    other: "{count} उपलब्ध स्लॉट",
  },
  legend: "तैयार या चल रहे काम के लिए उच्च का भार दोगुना, सामान्य का एक और निम्न का आधा होता है।",
  fallbackNote: "निर्धारित स्लॉट सीमा के आधार पर पूर्वावलोकन (डिस्पैचर अभी बंद है)।",
  sharePreview: {
    one: "~{share} / {total} स्लॉट",
    other: "~{share} / {total} स्लॉट",
  },
  noSlots: "अभी कोई वर्कर स्लॉट उपलब्ध नहीं है",
  switchLabel: "{repo} के लिए वरीयता",
  empty:
    "किसी रिपॉज़िटरी में ऑटोपायलट चालू नहीं है। स्लॉट बाँटने के लिए साइडबार में ऑटोपायलट चालू करें।",
  guideHelp:
    "यहाँ आप ऑटोपायलट चालू वाली सभी रिपॉज़िटरी के लिए वरीयता तय करते हैं: उच्च दोगुना हिस्सा देता है, सामान्य बराबर बाँटता है और निम्न आधा हिस्सा देता है (काम तैयार होने पर कम से कम एक स्लॉट)। पूर्वावलोकन तुरंत बदलता है और हर बदलाव बिना सहेजें बटन के तुरंत लागू होता है।",
};

export const weightEs: Texts = {
  title: "Preferencia",
  high: "Alta",
  normal: "Normal",
  low: "Baja",
  mixed: "Mixta",
  menuSectionMixed: "Preferencia · Mixta",
  menuGroupHint: {
    one: "Se aplica una vez a {count} repositorio de este grupo",
    many: "Se aplica una vez a los {count} repositorios de este grupo",
    other: "Se aplica una vez a los {count} repositorios de este grupo",
  },
  menuGroupEmpty: "No hay repositorios en este grupo",
  tipHigh: "Preferencia alta: el doble de huecos de worker y empieza primero en el turno rotativo.",
  tipLow:
    "Preferencia baja: la mitad de huecos de worker; mantiene al menos 1 hueco si hay trabajo listo.",
  rowLabelHigh: "Preferencia: Alta",
  rowLabelLow: "Preferencia: Baja",
  announcedRepo: "Preferencia para {name}: {level}",
  announcedGroup: {
    one: "Preferencia para {name} ({count} repositorio): {level}",
    many: "Preferencia para {name} ({count} repositorios): {level}",
    other: "Preferencia para {name} ({count} repositorios): {level}",
  },
  saveFailed: "No se pudo guardar la preferencia de {name}.",
  pageTitle: "Distribución",
  pageHint:
    "Cómo se reparten los huecos de worker disponibles entre los repositorios activos según su preferencia",
  listLabel: "Distribución de huecos de worker",
  activeRepos: {
    one: "{count} repositorio activo",
    many: "{count} repositorios activos",
    other: "{count} repositorios activos",
  },
  availableSlots: {
    one: "{count} hueco disponible",
    many: "{count} huecos disponibles",
    other: "{count} huecos disponibles",
  },
  legend:
    "Para el trabajo listo o en curso, Alta cuenta el doble, Normal cuenta uno y Baja cuenta la mitad.",
  fallbackNote: "Vista previa según el límite configurado (el dispatcher no está activo ahora).",
  sharePreview: {
    one: "~{share} de {total} hueco",
    many: "~{share} de {total} huecos",
    other: "~{share} de {total} huecos",
  },
  noSlots: "No hay ningún hueco de worker disponible ahora",
  switchLabel: "Preferencia para {repo}",
  empty:
    "Ningún repositorio tiene el autopiloto activado. Activa el autopiloto en la barra lateral para repartir huecos.",
  guideHelp:
    "Aquí ajustas la preferencia de todos los repositorios con autopiloto activado: Alta da el doble de huecos, Normal reparte por igual y Baja da la mitad (al menos un hueco mientras haya trabajo listo). La vista previa se actualiza al instante y cada cambio se guarda sin botón de guardar.",
};

export const weightAr: Texts = {
  title: "الأسبقية",
  high: "مرتفعة",
  normal: "عادية",
  low: "منخفضة",
  mixed: "مختلطة",
  menuSectionMixed: "الأسبقية · مختلطة",
  menuGroupHint: {
    zero: "لا توجد مستودعات في هذه المجموعة",
    one: "تُطبّق مرة واحدة على مستودع واحد في هذه المجموعة",
    two: "تُطبّق مرة واحدة على مستودعين في هذه المجموعة",
    few: "تُطبّق مرة واحدة على جميع المستودعات ({count}) في هذه المجموعة",
    many: "تُطبّق مرة واحدة على جميع المستودعات ({count}) في هذه المجموعة",
    other: "تُطبّق مرة واحدة على جميع المستودعات ({count}) في هذه المجموعة",
  },
  menuGroupEmpty: "لا توجد مستودعات في هذه المجموعة",
  tipHigh: "أسبقية مرتفعة: ضعف الحصة من أماكن العمال، ويبدأ أولًا في التناوب.",
  tipLow: "أسبقية منخفضة: نصف الحصة من أماكن العمال؛ يحتفظ بمكان واحد على الأقل عند جاهزية العمل.",
  rowLabelHigh: "الأسبقية: مرتفعة",
  rowLabelLow: "الأسبقية: منخفضة",
  announcedRepo: "الأسبقية لـ {name}: {level}",
  announcedGroup: {
    zero: "الأسبقية لـ {name}: {level}",
    one: "الأسبقية لـ {name} (مستودع واحد): {level}",
    two: "الأسبقية لـ {name} (مستودعان): {level}",
    few: "الأسبقية لـ {name} ({count} مستودعات): {level}",
    many: "الأسبقية لـ {name} ({count} مستودعًا): {level}",
    other: "الأسبقية لـ {name} ({count} مستودع): {level}",
  },
  saveFailed: "تعذر حفظ الأسبقية لـ {name}.",
  pageTitle: "التوزيع",
  pageHint: "كيف تتوزع أماكن العمال المتاحة على المستودعات المفعّلة بحسب الأسبقية",
  listLabel: "توزيع أماكن العمال",
  activeRepos: {
    zero: "لا توجد مستودعات مفعّلة",
    one: "مستودع مفعّل واحد",
    two: "مستودعان مفعّلان",
    few: "{count} مستودعات مفعّلة",
    many: "{count} مستودعًا مفعّلًا",
    other: "{count} مستودع مفعّل",
  },
  availableSlots: {
    zero: "لا توجد أماكن متاحة",
    one: "مكان متاح واحد",
    two: "مكانان متاحان",
    few: "{count} أماكن متاحة",
    many: "{count} مكانًا متاحًا",
    other: "{count} مكان متاح",
  },
  legend:
    "عند وجود عمل جاهز أو جارٍ، تُحسب الأسبقية المرتفعة بوزن مضاعف، والعادية بوزن واحد، والمنخفضة بنصف وزن.",
  fallbackNote: "معاينة وفق الحد المضبوط للأماكن (الموزّع غير نشط حاليًا).",
  sharePreview: {
    zero: "~{share} من {total} مكان",
    one: "~{share} من مكان واحد ({total})",
    two: "~{share} من مكانين ({total})",
    few: "~{share} من {total} أماكن",
    many: "~{share} من {total} مكانًا",
    other: "~{share} من {total} مكان",
  },
  noSlots: "لا يتوفر أي مكان عامل حاليًا",
  switchLabel: "الأسبقية لـ {repo}",
  empty:
    "لا يوجد أي مستودع مفعّل فيه الطيار الآلي. فعّل الطيار الآلي من الشريط الجانبي لتوزيع الأماكن.",
  guideHelp:
    "هنا تضبط الأسبقية لكل مستودع مفعّل فيه الطيار الآلي: المرتفعة تمنح ضعف الحصة، والعادية توزّع بالتساوي، والمنخفضة تمنح نصف الحصة (مكان واحد على الأقل عند جاهزية العمل). تتحدث المعاينة فورًا ويُحفظ كل تغيير مباشرة دون زر حفظ.",
};
