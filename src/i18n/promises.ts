import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * The repository's promises (#2349): the list in the repository settings (section "Merging")
 * with how each stands on the branch pull requests are opened against, and the card of a merge they hold.
 */
export const promises = defineMessages({
  de: {
    loading: "Zusagen werden gelesen …",
    loadFailed: "Die Zusagen ließen sich nicht von der Forge lesen.",
    retry: "Erneut versuchen",
    label: "Zusagen",
    stateNone: "Keine",
    stateStale: { one: "{count} veraltet", other: "{count} veraltet" },
    stateCurrent: "Alle aktuell",
    hintNone:
      "Das Repository hält keine Zusagen fest. Kritische Regeln stehen in {path} auf {branch}: je Zusage ein Satz, eine Prüfung und die Pfade, die sie abdeckt.",
    hintActive:
      "Gitoodo liest die Zusagen aus {path} auf {branch}, dem Branch, gegen den die Pull Requests gehen. Worker führen die Prüfung aus, wenn ihre Änderung die Pfade berührt.",
    hold: "Ein Pull-Request mit einer nicht gelaufenen oder roten Zusage wird nicht gemergt.",
    allow: "Das Ergebnis steht im Pull-Request; der Merge wartet nicht darauf (merge: allow).",
    check: "Prüfung",
    noCheck: "Keine Prüfung angegeben",
    paths: "Pfade",
    current: "Aktuell",
    stale: "Veraltet",
    unchecked: "Noch nie geprüft",
    greenAt: "Zuletzt grün auf {commit} (PR #{pull})",
    changedSince: "Seitdem geändert: {files}",
    changedUnknown: "Ob sich die Pfade seitdem geändert haben, ließ sich nicht vergleichen.",
    problem: "Hinweis zur Datei: {value}",
  },
  en: {
    loading: "Reading the promises …",
    loadFailed: "The promises could not be read from the forge.",
    retry: "Try again",
    label: "Promises",
    stateNone: "None",
    stateStale: { one: "{count} stale", other: "{count} stale" },
    stateCurrent: "All current",
    hintNone:
      "This repository keeps no promises. Critical rules go into {path} on {branch}: per promise one sentence, a check and the paths it covers.",
    hintActive:
      "Gitoodo reads the promises from {path} on {branch}, the branch pull requests are opened against. Workers run a promise's check when their change touches its paths.",
    hold: "A pull request with a promise that was not checked or failed is not merged.",
    allow: "The result stands in the pull request; the merge does not wait for it (merge: allow).",
    check: "Check",
    noCheck: "No check named",
    paths: "Paths",
    current: "Current",
    stale: "Stale",
    unchecked: "Never checked",
    greenAt: "Last green on {commit} (PR #{pull})",
    changedSince: "Changed since: {files}",
    changedUnknown: "Whether its paths changed since could not be compared.",
    problem: "Note on the file: {value}",
  },
});

type Texts = Translation["promises"];

export const promisesEs: Texts = {
  loading: "Leyendo los compromisos …",
  loadFailed: "No se pudieron leer los compromisos desde la forja.",
  retry: "Reintentar",
  label: "Compromisos",
  stateNone: "Ninguno",
  stateStale: {
    one: "{count} desactualizado",
    many: "{count} desactualizados",
    other: "{count} desactualizados",
  },
  stateCurrent: "Todos al día",
  hintNone:
    "Este repositorio no registra compromisos. Las reglas críticas van en {path} en {branch}: por compromiso una frase, una comprobación y las rutas que cubre.",
  hintActive:
    "Gitoodo lee los compromisos de {path} en {branch}, la rama a la que van los pull requests. Los workers ejecutan la comprobación cuando su cambio toca esas rutas.",
  hold: "Una pull request con un compromiso no comprobado o fallido no se fusiona.",
  allow: "El resultado figura en la pull request; la fusión no lo espera (merge: allow).",
  check: "Comprobación",
  noCheck: "Sin comprobación",
  paths: "Rutas",
  current: "Al día",
  stale: "Desactualizado",
  unchecked: "Nunca comprobado",
  greenAt: "Último verde en {commit} (PR #{pull})",
  changedSince: "Cambiado desde entonces: {files}",
  changedUnknown: "No se pudo comparar si sus rutas cambiaron desde entonces.",
  problem: "Nota sobre el archivo: {value}",
};

export const promisesAr: Texts = {
  loading: "تُقرأ التعهدات …",
  loadFailed: "تعذّرت قراءة التعهدات من المنصة.",
  retry: "إعادة المحاولة",
  label: "التعهدات",
  stateNone: "لا شيء",
  stateStale: {
    zero: "{count} قديم",
    one: "{count} قديم",
    two: "{count} قديمان",
    few: "{count} قديمة",
    many: "{count} قديمًا",
    other: "{count} قديم",
  },
  stateCurrent: "كلها محدّثة",
  hintNone:
    "لا يحتفظ هذا المستودع بتعهدات. القواعد الحرجة تُكتب في {path} على {branch}: لكل تعهد جملة وفحص والمسارات التي يغطيها.",
  hintActive:
    "يقرأ Gitoodo التعهدات من {path} على {branch}، الفرع الذي تُفتح عليه طلبات السحب. يشغّل العمّال فحص التعهد عندما يمسّ تغييرهم مساراته.",
  hold: "طلب السحب الذي فيه تعهد لم يُفحص أو فشل لا يُدمج.",
  allow: "تظهر النتيجة في طلب السحب، والدمج لا ينتظرها (merge: allow).",
  check: "الفحص",
  noCheck: "لم يُذكر فحص",
  paths: "المسارات",
  current: "محدّث",
  stale: "قديم",
  unchecked: "لم يُفحص قط",
  greenAt: "آخر نجاح على {commit} (طلب السحب #{pull})",
  changedSince: "تغيّر منذ ذلك: {files}",
  changedUnknown: "تعذّرت المقارنة لمعرفة هل تغيّرت مساراته منذ ذلك.",
  problem: "ملاحظة على الملف: {value}",
};

export const promisesHi: Texts = {
  loading: "वादे पढ़े जा रहे हैं …",
  loadFailed: "फ़ोर्ज से वादे नहीं पढ़े जा सके।",
  retry: "फिर से कोशिश करें",
  label: "वादे",
  stateNone: "कोई नहीं",
  stateStale: { one: "{count} पुराना", other: "{count} पुराने" },
  stateCurrent: "सभी ताज़ा",
  hintNone:
    "यह रिपॉज़िटरी कोई वादा दर्ज नहीं करती। अहम नियम {branch} पर {path} में लिखे जाते हैं: हर वादे के लिए एक वाक्य, एक जाँच और वे पाथ जिन्हें वह ढकता है।",
  hintActive:
    "Gitoodo वादे {branch} पर {path} से पढ़ता है, उस ब्रांच से जिस पर पुल रिक्वेस्ट खुलते हैं। जब वर्कर का बदलाव किसी वादे के पाथ छूता है, तो वह उसकी जाँच चलाता है।",
  hold: "जिस पुल रिक्वेस्ट में कोई वादा जाँचा नहीं गया या विफल हुआ, वह मर्ज नहीं होता।",
  allow: "नतीजा पुल रिक्वेस्ट में दिखता है; मर्ज उसका इंतज़ार नहीं करता (merge: allow)।",
  check: "जाँच",
  noCheck: "कोई जाँच नहीं दी गई",
  paths: "पाथ",
  current: "ताज़ा",
  stale: "पुराना",
  unchecked: "कभी नहीं जाँचा गया",
  greenAt: "आख़िरी बार {commit} पर सफल (PR #{pull})",
  changedSince: "तब से बदला: {files}",
  changedUnknown: "तब से इसके पाथ बदले या नहीं, इसकी तुलना नहीं हो सकी।",
  problem: "फ़ाइल पर टिप्पणी: {value}",
};

export const promisesZhHans: Texts = {
  loading: "正在读取承诺 …",
  loadFailed: "无法从代码托管平台读取承诺。",
  retry: "重试",
  label: "承诺",
  stateNone: "无",
  stateStale: { other: "{count} 项已过时" },
  stateCurrent: "全部最新",
  hintNone:
    "此 Repo 没有记录承诺。关键规则写在 {branch} 上的 {path} 中：每项承诺一句话、一个检查以及它覆盖的路径。",
  hintActive:
    "Gitoodo 从 {branch}（拉取请求的目标分支）上的 {path} 读取承诺。当 Worker 的更改涉及承诺的路径时，会运行它的检查。",
  hold: "含有未检查或检查失败的承诺的拉取请求不会被合并。",
  allow: "结果写在拉取请求中；合并不等待它（merge: allow）。",
  check: "检查",
  noCheck: "未指定检查",
  paths: "路径",
  current: "最新",
  stale: "已过时",
  unchecked: "从未检查",
  greenAt: "最近一次在 {commit} 上通过（PR #{pull}）",
  changedSince: "此后更改：{files}",
  changedUnknown: "无法比较其路径此后是否有更改。",
  problem: "关于文件的提示：{value}",
};
