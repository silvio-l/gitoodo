import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/** The start (#940): what still loads, and what is shown from earlier meanwhile. */
export const startup = defineMessages({
  de: {
    loading: {
      one: "Lade {loaded} von {count} Repository …",
      other: "Lade {loaded} von {count} Repositories …",
    },
    loadingSome: "Lade Repositories …",
    loadingHint:
      "Gitoodo fragt jedes Konto und Repository ab. „Abgeglichen“ steht hier, sobald alle geantwortet haben.",
    earlier: "Stand von {time}",
    earlierHint:
      "Gezeigt wird der Stand von {time}. Jedes Repository wird aktualisiert, sobald es geantwortet hat.",
    repoPending: "wird geladen",
    repoEarlier: "Stand von vorhin",
    releasesEarlierHint:
      "Gezeigt werden die Releases von {time}. Sie werden aktualisiert, sobald Gitoodo sie neu gelesen hat.",
    stepAccounts: "Lese deine Konten …",
    stepList: "Lese die Repository-Liste von {account} …",
    stepQuestions: "Lese Fragen in {repo} …",
    stepIssues: "Lese Issues und Pull Requests von {repo} …",
    stepRepos: "Lese Issues und Pull Requests …",
    stepCollect: "Stelle deine Fragen zusammen …",
    andMore: {
      one: "{repo} und 1 weiterem",
      other: "{repo} und {count} weiteren",
    },
    slow: "{repo} antwortet langsam …",
    failedRepo: "{repo} ließ sich nicht lesen. Die anderen werden weiter geladen.",
    failedAccount: "{account} antwortet nicht. Die anderen werden weiter geladen.",
  },
  en: {
    loading: {
      one: "Loading {loaded} of {count} repository …",
      other: "Loading {loaded} of {count} repositories …",
    },
    loadingSome: "Loading repositories …",
    loadingHint:
      "Gitoodo asks every account and repository. “Synced” shows here once all of them have answered.",
    earlier: "As of {time}",
    earlierHint: "Showing the state of {time}. Each repository updates as soon as it has answered.",
    repoPending: "loading",
    repoEarlier: "from earlier",
    releasesEarlierHint:
      "Showing the releases of {time}. They update as soon as Gitoodo has read them again.",
    stepAccounts: "Reading your accounts …",
    stepList: "Reading the repository list of {account} …",
    stepQuestions: "Reading questions in {repo} …",
    stepIssues: "Reading issues and pull requests of {repo} …",
    stepRepos: "Reading issues and pull requests …",
    stepCollect: "Putting your questions together …",
    andMore: {
      one: "{repo} and 1 more",
      other: "{repo} and {count} more",
    },
    slow: "{repo} is answering slowly …",
    failedRepo: "{repo} could not be read. Loading goes on with the others.",
    failedAccount: "{account} does not answer. Loading goes on with the others.",
  },
});

type Texts = Translation["startup"];

export const startupZhHans: Texts = {
  loading: { other: "正在加载 {loaded}/{count} 个 Repo…" },
  loadingSome: "正在加载 Repo…",
  loadingHint: "Gitoodo 会查询每个账户和 Repo。全部响应后，这里才会显示“已同步”。",
  earlier: "{time} 的状态",
  earlierHint: "显示的是 {time} 的状态。每个 Repo 响应后会立即更新。",
  repoPending: "加载中",
  repoEarlier: "之前的状态",
  releasesEarlierHint: "显示的是 {time} 的版本发布。Gitoodo 重新读取后会立即更新。",
  stepAccounts: "正在读取你的账户…",
  stepList: "正在读取 {account} 的 Repo 列表…",
  stepQuestions: "正在读取 {repo} 中的问题…",
  stepIssues: "正在读取 {repo} 的 Issue 和拉取请求…",
  stepRepos: "正在读取 Issue 和拉取请求…",
  stepCollect: "正在整理你的问题…",
  andMore: { other: "{repo} 及另外 {count} 个" },
  slow: "{repo} 响应缓慢…",
  failedRepo: "无法读取 {repo}。其余 Repo 继续加载。",
  failedAccount: "{account} 没有响应。其余继续加载。",
};

export const startupHi: Texts = {
  loading: {
    one: "{count} में से {loaded} रिपॉज़िटरी लोड हो रही है …",
    other: "{count} में से {loaded} रिपॉज़िटरी लोड हो रही हैं …",
  },
  loadingSome: "रिपॉज़िटरी लोड हो रही हैं …",
  loadingHint:
    "Gitoodo हर खाते और रिपॉज़िटरी से पूछता है। सबके जवाब देने के बाद ही यहाँ “सिंक हुआ” दिखता है।",
  earlier: "{time} की स्थिति",
  earlierHint: "{time} की स्थिति दिख रही है। हर रिपॉज़िटरी जवाब मिलते ही अपडेट होती है।",
  repoPending: "लोड हो रही है",
  repoEarlier: "पहले की स्थिति",
  releasesEarlierHint: "{time} की रिलीज़ दिख रही हैं। Gitoodo के दोबारा पढ़ते ही ये अपडेट होंगी।",
  stepAccounts: "आपके खाते पढ़े जा रहे हैं …",
  stepList: "{account} की रिपॉज़िटरी सूची पढ़ी जा रही है …",
  stepQuestions: "{repo} में सवाल पढ़े जा रहे हैं …",
  stepIssues: "{repo} के इश्यू और पुल रिक्वेस्ट पढ़े जा रहे हैं …",
  stepRepos: "इश्यू और पुल रिक्वेस्ट पढ़े जा रहे हैं …",
  stepCollect: "आपके सवाल जोड़े जा रहे हैं …",
  andMore: {
    one: "{repo} और 1 अन्य",
    other: "{repo} और {count} अन्य",
  },
  slow: "{repo} धीरे जवाब दे रही है …",
  failedRepo: "{repo} पढ़ी नहीं जा सकी। बाकी लोड होती रहेंगी।",
  failedAccount: "{account} जवाब नहीं दे रहा। बाकी लोड होते रहेंगे।",
};

export const startupEs: Texts = {
  loading: {
    one: "Cargando {loaded} de {count} repositorio …",
    many: "Cargando {loaded} de {count} repositorios …",
    other: "Cargando {loaded} de {count} repositorios …",
  },
  loadingSome: "Cargando repositorios …",
  loadingHint:
    "Gitoodo consulta cada cuenta y repositorio. «Sincronizado» aparece aquí cuando todos han respondido.",
  earlier: "Estado de {time}",
  earlierHint: "Se muestra el estado de {time}. Cada repositorio se actualiza en cuanto responde.",
  repoPending: "cargando",
  repoEarlier: "estado anterior",
  releasesEarlierHint:
    "Se muestran las versiones de {time}. Se actualizan en cuanto Gitoodo las vuelve a leer.",
  stepAccounts: "Leyendo tus cuentas …",
  stepList: "Leyendo la lista de repositorios de {account} …",
  stepQuestions: "Leyendo preguntas en {repo} …",
  stepIssues: "Leyendo issues y pull requests de {repo} …",
  stepRepos: "Leyendo issues y pull requests …",
  stepCollect: "Reuniendo tus preguntas …",
  andMore: {
    one: "{repo} y 1 más",
    many: "{repo} y {count} más",
    other: "{repo} y {count} más",
  },
  slow: "{repo} responde despacio …",
  failedRepo: "No se pudo leer {repo}. La carga sigue con los demás.",
  failedAccount: "{account} no responde. La carga sigue con los demás.",
};

export const startupAr: Texts = {
  loading: {
    zero: "جارٍ تحميل {loaded} من {count} مستودع …",
    one: "جارٍ تحميل {loaded} من مستودع واحد …",
    two: "جارٍ تحميل {loaded} من مستودعين …",
    few: "جارٍ تحميل {loaded} من {count} مستودعات …",
    many: "جارٍ تحميل {loaded} من {count} مستودعًا …",
    other: "جارٍ تحميل {loaded} من {count} مستودع …",
  },
  loadingSome: "جارٍ تحميل المستودعات …",
  loadingHint: "يستعلم Gitoodo عن كل حساب ومستودع. تظهر «تمت المزامنة» هنا بعد أن يجيب الجميع.",
  earlier: "الحالة في {time}",
  earlierHint: "تُعرض حالة {time}. يُحدَّث كل مستودع فور أن يجيب.",
  repoPending: "جارٍ التحميل",
  repoEarlier: "الحالة السابقة",
  releasesEarlierHint: "تُعرض الإصدارات كما كانت في {time}. تُحدَّث فور أن يقرأها Gitoodo من جديد.",
  stepAccounts: "جارٍ قراءة حساباتك …",
  stepList: "جارٍ قراءة قائمة مستودعات {account} …",
  stepQuestions: "جارٍ قراءة الأسئلة في {repo} …",
  stepIssues: "جارٍ قراءة المشكلات وطلبات السحب في {repo} …",
  stepRepos: "جارٍ قراءة المشكلات وطلبات السحب …",
  stepCollect: "جارٍ جمع أسئلتك …",
  andMore: {
    zero: "{repo}",
    one: "{repo} ومستودع آخر",
    two: "{repo} ومستودعين آخرين",
    few: "{repo} و{count} مستودعات أخرى",
    many: "{repo} و{count} مستودعًا آخر",
    other: "{repo} و{count} مستودع آخر",
  },
  slow: "يستجيب {repo} ببطء …",
  failedRepo: "تعذّرت قراءة {repo}. يستمر التحميل مع البقية.",
  failedAccount: "لا يستجيب {account}. يستمر التحميل مع البقية.",
};
