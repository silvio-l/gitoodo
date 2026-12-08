// Texts of the docs frame (#745): navigation, search, version badge, notes. The page contents come
// from the app's own texts (help topics, settings) or from the Markdown sources; these strings only
// frame them. German is the source, the other languages follow it.

import type { Lang } from "../../../src/i18n/define";
import type { GuidePage } from "./guides";

/** The groups of the developer docs, in navigation order (English names, the developer docs' language). */
export const DEV_GROUPS = [
  "Start here",
  "Interfaces",
  "Orchestrator",
  "App internals",
  "Privacy and data",
] as const;

export type DevGroup = (typeof DEV_GROUPS)[number];

export interface DocsCopy {
  readonly title: string;
  readonly description: string;
  readonly lead: string;
  readonly users: string;
  readonly usersLead: string;
  readonly devs: string;
  readonly devsLead: string;
  readonly groups: {
    readonly start: string;
    readonly guides: string;
    readonly daily: string;
    readonly orchestrator: string;
    readonly reference: string;
  };
  /** Titles of the pages written for the docs (the help topic pages use the app's titles). */
  readonly pages: {
    readonly gettingStarted: string;
    readonly faq: string;
    readonly privacy: string;
  };
  /**
   * Short names of the guides in the navigation and the pager; the page's own title (its `# `
   * heading) names the search intent in full.
   */
  readonly guides: Readonly<Record<GuidePage, string>>;
  readonly navLabel: string;
  readonly skip: string;
  readonly menu: string;
  readonly onThisPage: string;
  readonly search: string;
  readonly searchPlaceholder: string;
  /** `{query}` is the search text. */
  readonly searchEmpty: string;
  readonly searchCount: string;
  readonly searchHint: string;
  readonly previous: string;
  readonly next: string;
  readonly edit: string;
  readonly version: string;
  /** Tooltip of the badge of an unreleased build; `{release}` the last release or package version. */
  readonly versionDev: string;
  readonly versionRelease: string;
  /** Tooltip of the badge on the pre-launch site, before any release. */
  readonly versionPrelaunch: string;
  /** Pre-launch site: note under the install heading of "Getting started". */
  readonly prelaunchInstall: string;
  /** `{language}` is the page language's own name. */
  readonly fallback: string;
  readonly devEnglish: string;
  /** Note on a page whose own text is translated but parts of it are English; `{language}` as above. */
  readonly fallbackPartial: string;
  /** The developer docs' single link in the navigation of the user pages. */
  readonly devsNav: string;
  /** Names of the developer docs' groups. */
  readonly devGroups: Readonly<Record<DevGroup, string>>;
  readonly language: string;
  readonly copy: string;
  readonly copied: string;
  readonly inApp: string;
  /** `{path}` is the menu path to the help center. */
  readonly sameAsApp: string;
  /** `{title}` is the page title. */
  readonly shotAlt: string;
  readonly website: string;
  readonly allSettings: string;
  readonly advanced: string;
  readonly settingsPath: string;
  /** Where one repository's settings open (#926). */
  readonly repoSettingsPath: string;
  readonly home: string;
}

const de: DocsCopy = {
  title: "Dokumentation",
  description:
    "Dokumentation von Gitoodo, dem Orchestrator für KI-Coding-Agenten auf Forgejo, Gitea und GitHub: Einstieg, Alltag, Einstellungen und Entwicklerdoku.",
  lead: "Gitoodo verteilt deine Issues an Coding-Agenten und führt ihre Pull Requests zusammen. Hier steht, wie du es einrichtest, täglich nutzt und erweiterst.",
  users: "Für Nutzer",
  usersLead:
    "Einrichten, der Orchestrator mit dem Repository als Arbeitsplatz zuerst, dann „Fragen an mich“ ohne Orchestrator, und jede Ansicht der App.",
  devs: "Für Entwickler",
  devsLead:
    "Architektur, Fragenformat, Kommandozeile und Dispatcher, Forge-APIs, Bauen und Release.",
  groups: {
    start: "Loslegen",
    guides: "Anleitungen",
    daily: "Alltag",
    orchestrator: "Orchestrator",
    reference: "Nachschlagen und Hilfe",
  },
  pages: { gettingStarted: "Erste Schritte", faq: "Häufige Fragen", privacy: "Datenschutz" },
  guides: {
    "self-hosted-forges": "Forgejo und Gitea",
    "github-issues-to-pull-requests": "GitHub-Issues abarbeiten",
    "safe-auto-merge": "Sicheres Auto-Merge",
    "parallel-coding-agents": "Mehrere Agenten parallel",
    "switch-from-another-agent-app": "Umstieg von einer anderen App",
  },
  navLabel: "Dokumentation",
  skip: "Zum Inhalt springen",
  menu: "Seiten",
  onThisPage: "Auf dieser Seite",
  search: "Doku durchsuchen",
  searchPlaceholder: "Suchen …",
  searchEmpty: "Keine Seite passt zu „{query}“.",
  searchCount: "Treffer: {count}",
  searchHint: "Pfeiltasten wählen, Eingabe öffnet, Escape schließt.",
  previous: "Zurück",
  next: "Weiter",
  edit: "Auf GitHub bearbeiten",
  version: "Doku-Version",
  versionDev: "Noch nicht veröffentlichter Stand aus dem Entwicklungszweig, nach {release}",
  versionRelease: "Doku zum Release {release}",
  versionPrelaunch: "Vorabstand: Gitoodo ist noch nicht veröffentlicht",
  prelaunchInstall:
    "Gitoodo ist noch nicht veröffentlicht. Diese Befehle funktionieren ab dem ersten Release.",
  fallback: "Diese Seite gibt es noch nicht auf {language}. Du liest die englische Fassung.",
  devEnglish: "Die Entwicklerdoku gibt es nur auf Englisch.",
  fallbackPartial: "Teile dieser Seite gibt es noch nicht auf {language}; sie stehen auf Englisch.",
  devsNav: "Entwickler-Doku (Englisch) →",
  devGroups: {
    "Start here": "Einstieg",
    Interfaces: "Schnittstellen",
    Orchestrator: "Orchestrator",
    "App internals": "App-Interna",
    "Privacy and data": "Datenschutz und Daten",
  },
  language: "Sprache",
  copy: "Kopieren",
  copied: "Kopiert",
  inApp: "In der App",
  sameAsApp: "Derselbe Text steht in der App unter {path}.",
  shotAlt: "Bildschirmfoto der App: {title}",
  website: "Website",
  allSettings: "Alle Einstellungen",
  advanced: "Erweitert",
  settingsPath: "Einstellungen → {group}",
  repoSettingsPath:
    "Repository → Zahnrad im Kopf der Repository-Ansicht, oder „Einstellungen“ im Menü seiner Zeile in der Seitenleiste. Die Einstellungssuche findet die Abschnitte jedes Repositorys. Jede Änderung wird sofort gespeichert.",
  home: "Übersicht",
};

const en: DocsCopy = {
  title: "Documentation",
  description:
    "Documentation of Gitoodo, the orchestrator for AI coding agents on Forgejo, Gitea and GitHub: getting started, daily use, settings and developer docs.",
  lead: "Gitoodo hands your issues to coding agents and merges their pull requests. This is how you set it up, use it every day and extend it.",
  users: "For users",
  usersLead:
    "Setup, the orchestrator with the repository as your workplace first, then “Asked of me” without the orchestrator, and every view of the app.",
  devs: "For developers",
  devsLead:
    "Architecture, question format, command line and dispatcher, forge APIs, building and releasing.",
  groups: {
    start: "Get started",
    guides: "Guides",
    daily: "Daily use",
    orchestrator: "Orchestrator",
    reference: "Reference and help",
  },
  pages: { gettingStarted: "Getting started", faq: "FAQ", privacy: "Privacy" },
  guides: {
    "self-hosted-forges": "Forgejo and Gitea",
    "github-issues-to-pull-requests": "GitHub issues to pull requests",
    "safe-auto-merge": "Safe auto-merge",
    "parallel-coding-agents": "Parallel coding agents",
    "switch-from-another-agent-app": "Coming from another agent app",
  },
  navLabel: "Documentation",
  skip: "Skip to content",
  menu: "Pages",
  onThisPage: "On this page",
  search: "Search the docs",
  searchPlaceholder: "Search …",
  searchEmpty: "No page matches “{query}”.",
  searchCount: "Results: {count}",
  searchHint: "Arrow keys choose, Enter opens, Escape closes.",
  previous: "Previous",
  next: "Next",
  edit: "Edit on GitHub",
  version: "Docs version",
  versionDev: "Unreleased state of the development branch, after {release}",
  versionRelease: "Docs of release {release}",
  versionPrelaunch: "Pre-release: Gitoodo has not been released yet",
  prelaunchInstall: "Gitoodo is not released yet. These commands work from the first release on.",
  fallback: "This page is not available in {language} yet. You are reading the English version.",
  devEnglish: "The developer docs are in English only.",
  fallbackPartial:
    "Parts of this page are not available in {language} yet and are shown in English.",
  devsNav: "Developer docs →",
  devGroups: {
    "Start here": "Start here",
    Interfaces: "Interfaces",
    Orchestrator: "Orchestrator",
    "App internals": "App internals",
    "Privacy and data": "Privacy and data",
  },
  language: "Language",
  copy: "Copy",
  copied: "Copied",
  inApp: "In the app",
  sameAsApp: "The same text is in the app under {path}.",
  shotAlt: "Screenshot of the app: {title}",
  website: "Website",
  allSettings: "All settings",
  advanced: "Advanced",
  settingsPath: "Settings → {group}",
  repoSettingsPath:
    'Repository → gear in the repository view header, or "Settings" in the menu of its sidebar row. The settings search finds the sections of every repository. Every change saves at once.',
  home: "Overview",
};

const es: DocsCopy = {
  title: "Documentación",
  description:
    "Documentación de Gitoodo, el orquestador de agentes de programación con IA en Forgejo, Gitea y GitHub: primeros pasos, uso diario, ajustes y documentación para desarrolladores.",
  lead: "Gitoodo reparte tus issues entre agentes de programación y fusiona sus pull requests. Aquí se explica cómo configurarlo, usarlo a diario y ampliarlo.",
  users: "Para usuarios",
  usersLead:
    "Configuración, primero el orquestador con el repositorio como lugar de trabajo, después «Para mí» sin orquestador, y cada vista de la app.",
  devs: "Para desarrolladores",
  devsLead:
    "Arquitectura, formato de preguntas, línea de comandos y dispatcher, API de las forjas, compilación y publicación.",
  groups: {
    start: "Empezar",
    guides: "Guías",
    daily: "Uso diario",
    orchestrator: "Orquestador",
    reference: "Consulta y ayuda",
  },
  pages: { gettingStarted: "Primeros pasos", faq: "Preguntas frecuentes", privacy: "Privacidad" },
  guides: {
    "self-hosted-forges": "Forgejo y Gitea",
    "github-issues-to-pull-requests": "De issues de GitHub a pull requests",
    "safe-auto-merge": "Fusión automática segura",
    "parallel-coding-agents": "Agentes en paralelo",
    "switch-from-another-agent-app": "Si vienes de otra app de agentes",
  },
  navLabel: "Documentación",
  skip: "Saltar al contenido",
  menu: "Páginas",
  onThisPage: "En esta página",
  search: "Buscar en la documentación",
  searchPlaceholder: "Buscar …",
  searchEmpty: "Ninguna página coincide con «{query}».",
  searchCount: "Resultados: {count}",
  searchHint: "Las flechas eligen, Intro abre, Escape cierra.",
  previous: "Anterior",
  next: "Siguiente",
  edit: "Editar en GitHub",
  version: "Versión de la documentación",
  versionDev: "Estado no publicado de la rama de desarrollo, posterior a {release}",
  versionRelease: "Documentación de la versión {release}",
  versionPrelaunch: "Versión previa: Gitoodo aún no se ha publicado",
  prelaunchInstall:
    "Gitoodo aún no se ha publicado. Estos comandos funcionarán a partir de la primera versión.",
  fallback: "Esta página aún no está disponible en {language}. Estás leyendo la versión en inglés.",
  devEnglish: "La documentación para desarrolladores solo está en inglés.",
  fallbackPartial:
    "Partes de esta página aún no están disponibles en {language} y se muestran en inglés.",
  devsNav: "Documentación para desarrolladores (en inglés) →",
  devGroups: {
    "Start here": "Empieza aquí",
    Interfaces: "Interfaces",
    Orchestrator: "Orquestador",
    "App internals": "Funcionamiento interno de la app",
    "Privacy and data": "Privacidad y datos",
  },
  language: "Idioma",
  copy: "Copiar",
  copied: "Copiado",
  inApp: "En la app",
  sameAsApp: "El mismo texto está en la app, en {path}.",
  shotAlt: "Captura de la app: {title}",
  website: "Sitio web",
  allSettings: "Todos los ajustes",
  advanced: "Avanzado",
  settingsPath: "Ajustes → {group}",
  repoSettingsPath:
    "Repositorio → engranaje en la cabecera de la vista del repositorio, o «Ajustes» en el menú de su fila en la barra lateral. La búsqueda de ajustes encuentra las secciones de cada repositorio. Cada cambio se guarda al instante.",
  home: "Inicio",
};

const hi: DocsCopy = {
  title: "दस्तावेज़ीकरण",
  description:
    "Gitoodo का दस्तावेज़ीकरण, Forgejo, Gitea और GitHub पर AI कोडिंग एजेंटों का ऑर्केस्ट्रेटर: शुरुआत, रोज़ का काम, सेटिंग्स और डेवलपर दस्तावेज़।",
  lead: "Gitoodo आपके issues कोडिंग एजेंटों को सौंपता है और उनके pull requests मर्ज करता है। यहाँ लिखा है कि इसे कैसे सेट करें, रोज़ कैसे इस्तेमाल करें और कैसे आगे बढ़ाएँ।",
  users: "उपयोगकर्ताओं के लिए",
  usersLead:
    "सेटअप, पहले ऑर्केस्ट्रेटर जिसमें रिपॉज़िटरी आपका कार्यस्थल है, फिर ऑर्केस्ट्रेटर के बिना “मुझसे पूछे गए”, और ऐप का हर व्यू।",
  devs: "डेवलपर्स के लिए",
  devsLead: "आर्किटेक्चर, प्रश्न फ़ॉर्मेट, कमांड लाइन और डिस्पैचर, फ़ोर्ज API, बिल्ड और रिलीज़।",
  groups: {
    start: "शुरुआत",
    guides: "गाइड",
    daily: "रोज़ का काम",
    orchestrator: "ऑर्केस्ट्रेटर",
    reference: "संदर्भ और सहायता",
  },
  pages: { gettingStarted: "पहले क़दम", faq: "अक्सर पूछे जाने वाले प्रश्न", privacy: "गोपनीयता" },
  guides: {
    "self-hosted-forges": "Forgejo और Gitea",
    "github-issues-to-pull-requests": "GitHub इश्यू से पुल रिक्वेस्ट",
    "safe-auto-merge": "सुरक्षित ऑटो-मर्ज",
    "parallel-coding-agents": "समानांतर कोडिंग एजेंट",
    "switch-from-another-agent-app": "किसी दूसरे एजेंट ऐप से आना",
  },
  navLabel: "दस्तावेज़ीकरण",
  skip: "सामग्री पर जाएँ",
  menu: "पेज",
  onThisPage: "इस पेज पर",
  search: "दस्तावेज़ों में खोजें",
  searchPlaceholder: "खोजें …",
  searchEmpty: "“{query}” से कोई पेज मेल नहीं खाता।",
  searchCount: "परिणाम: {count}",
  searchHint: "तीर कुंजियाँ चुनती हैं, Enter खोलता है, Escape बंद करता है।",
  previous: "पिछला",
  next: "अगला",
  edit: "GitHub पर संपादित करें",
  version: "दस्तावेज़ संस्करण",
  versionDev: "डेवलपमेंट ब्रांच की अप्रकाशित स्थिति, {release} के बाद",
  versionRelease: "रिलीज़ {release} के दस्तावेज़",
  versionPrelaunch: "प्री-रिलीज़: Gitoodo अभी रिलीज़ नहीं हुआ है",
  prelaunchInstall: "Gitoodo अभी रिलीज़ नहीं हुआ है। ये कमांड पहली रिलीज़ से काम करेंगे।",
  fallback: "यह पेज अभी {language} में उपलब्ध नहीं है। आप अंग्रेज़ी संस्करण पढ़ रहे हैं।",
  devEnglish: "डेवलपर दस्तावेज़ केवल अंग्रेज़ी में हैं।",
  fallbackPartial:
    "इस पेज के कुछ हिस्से अभी {language} में उपलब्ध नहीं हैं और अंग्रेज़ी में दिखाए गए हैं।",
  devsNav: "डेवलपर दस्तावेज़ (अंग्रेज़ी में) →",
  devGroups: {
    "Start here": "यहाँ से शुरू करें",
    Interfaces: "इंटरफ़ेस",
    Orchestrator: "ऑर्केस्ट्रेटर",
    "App internals": "ऐप की आंतरिक संरचना",
    "Privacy and data": "गोपनीयता और डेटा",
  },
  language: "भाषा",
  copy: "कॉपी करें",
  copied: "कॉपी हो गया",
  inApp: "ऐप में",
  sameAsApp: "यही पाठ ऐप में {path} में है।",
  shotAlt: "ऐप का स्क्रीनशॉट: {title}",
  website: "वेबसाइट",
  allSettings: "सभी सेटिंग्स",
  advanced: "उन्नत",
  settingsPath: "सेटिंग्स → {group}",
  repoSettingsPath:
    "रिपॉज़िटरी → रिपॉज़िटरी व्यू के शीर्ष में गियर, या साइडबार में उसकी पंक्ति के मेनू में „सेटिंग्स“। सेटिंग्स खोज हर रिपॉज़िटरी के अनुभाग ढूँढती है। हर बदलाव तुरंत सहेजा जाता है।",
  home: "अवलोकन",
};

const ar: DocsCopy = {
  title: "التوثيق",
  description:
    "توثيق Gitoodo، منسّق وكلاء البرمجة بالذكاء الاصطناعي على Forgejo وGitea وGitHub: البدء والاستخدام اليومي والإعدادات وتوثيق المطورين.",
  lead: "يوزّع Gitoodo مهامك (issues) على وكلاء البرمجة ويدمج طلبات السحب التي يقدّمونها. هنا تجد كيف تُعدّه وتستخدمه يوميًا وتوسّعه.",
  users: "للمستخدمين",
  usersLead:
    "الإعداد، المنسّق أولًا مع المستودع مكانًا لعملك، ثم «أسئلة لي» بدون المنسّق، وكل عرض في التطبيق.",
  devs: "للمطورين",
  devsLead: "البنية، صيغة الأسئلة، سطر الأوامر والموزّع، واجهات برمجة المنصات، البناء والإصدار.",
  groups: {
    start: "البدء",
    guides: "أدلة",
    daily: "الاستخدام اليومي",
    orchestrator: "المنسّق",
    reference: "المرجع والمساعدة",
  },
  pages: { gettingStarted: "الخطوات الأولى", faq: "الأسئلة الشائعة", privacy: "الخصوصية" },
  guides: {
    "self-hosted-forges": "Forgejo وGitea",
    "github-issues-to-pull-requests": "من مشكلات GitHub إلى طلبات الدمج",
    "safe-auto-merge": "الدمج التلقائي الآمن",
    "parallel-coding-agents": "وكلاء برمجة بالتوازي",
    "switch-from-another-agent-app": "الانتقال من تطبيق وكلاء آخر",
  },
  navLabel: "التوثيق",
  skip: "انتقل إلى المحتوى",
  menu: "الصفحات",
  onThisPage: "في هذه الصفحة",
  search: "ابحث في التوثيق",
  searchPlaceholder: "ابحث …",
  searchEmpty: "لا توجد صفحة تطابق «{query}».",
  searchCount: "النتائج: {count}",
  searchHint: "الأسهم للاختيار، Enter للفتح، Escape للإغلاق.",
  previous: "السابق",
  next: "التالي",
  edit: "حرّر على GitHub",
  version: "إصدار التوثيق",
  versionDev: "حالة غير منشورة من فرع التطوير، بعد {release}",
  versionRelease: "توثيق الإصدار {release}",
  versionPrelaunch: "إصدار مسبق: لم يُطرح Gitoodo بعد",
  prelaunchInstall: "لم يُطرح Gitoodo بعد. ستعمل هذه الأوامر بدءًا من الإصدار الأول.",
  fallback: "هذه الصفحة غير متاحة بعد باللغة {language}. أنت تقرأ النسخة الإنجليزية.",
  devEnglish: "توثيق المطورين متاح بالإنجليزية فقط.",
  fallbackPartial: "بعض أجزاء هذه الصفحة غير متاحة بعد باللغة {language} وتظهر بالإنجليزية.",
  devsNav: "توثيق المطورين (بالإنجليزية) ←",
  devGroups: {
    "Start here": "ابدأ هنا",
    Interfaces: "الواجهات",
    Orchestrator: "المنسّق",
    "App internals": "البنية الداخلية للتطبيق",
    "Privacy and data": "الخصوصية والبيانات",
  },
  language: "اللغة",
  copy: "نسخ",
  copied: "تم النسخ",
  inApp: "في التطبيق",
  sameAsApp: "النص نفسه موجود في التطبيق ضمن {path}.",
  shotAlt: "لقطة شاشة من التطبيق: {title}",
  website: "الموقع",
  allSettings: "كل الإعدادات",
  advanced: "متقدم",
  settingsPath: "الإعدادات ← {group}",
  repoSettingsPath:
    "المستودع ← الترس في رأس عرض المستودع، أو «الإعدادات» في قائمة صفه في الشريط الجانبي. يجد بحث الإعدادات أقسام كل مستودع. يُحفظ كل تغيير فورًا.",
  home: "نظرة عامة",
};

const zhHans: DocsCopy = {
  title: "文档",
  description:
    "Gitoodo 文档：面向 Forgejo、Gitea 和 GitHub 的 AI 编程代理编排器，包括入门、日常使用、设置和开发者文档。",
  lead: "Gitoodo 把你的议题分配给编程代理，并合并它们的拉取请求。这里介绍如何设置、日常使用和扩展它。",
  users: "面向用户",
  usersLead:
    "设置，先讲以仓库为工作场所的编排器，再讲没有编排器时的“问我的”，以及应用中的每个视图。",
  devs: "面向开发者",
  devsLead: "架构、问题格式、命令行与调度器、代码托管平台 API、构建与发布。",
  groups: {
    start: "开始使用",
    guides: "指南",
    daily: "日常使用",
    orchestrator: "编排器",
    reference: "参考与帮助",
  },
  pages: { gettingStarted: "入门", faq: "常见问题", privacy: "隐私" },
  guides: {
    "self-hosted-forges": "Forgejo 与 Gitea",
    "github-issues-to-pull-requests": "从 GitHub 议题到拉取请求",
    "safe-auto-merge": "安全的自动合并",
    "parallel-coding-agents": "并行运行编程智能体",
    "switch-from-another-agent-app": "从其他智能体应用迁移",
  },
  navLabel: "文档",
  skip: "跳到内容",
  menu: "页面",
  onThisPage: "本页内容",
  search: "搜索文档",
  searchPlaceholder: "搜索 …",
  searchEmpty: "没有与“{query}”匹配的页面。",
  searchCount: "结果：{count}",
  searchHint: "方向键选择，回车打开，Esc 关闭。",
  previous: "上一页",
  next: "下一页",
  edit: "在 GitHub 上编辑",
  version: "文档版本",
  versionDev: "开发分支中尚未发布的状态，晚于 {release}",
  versionRelease: "版本 {release} 的文档",
  versionPrelaunch: "预发布：Gitoodo 尚未发布",
  prelaunchInstall: "Gitoodo 尚未发布。这些命令自首个版本发布起可用。",
  fallback: "此页面尚无{language}版本。你正在阅读英文版。",
  devEnglish: "开发者文档仅提供英文版。",
  fallbackPartial: "此页面的部分内容尚无{language}版本，以英文显示。",
  devsNav: "开发者文档（英文）→",
  devGroups: {
    "Start here": "从这里开始",
    Interfaces: "接口",
    Orchestrator: "编排器",
    "App internals": "应用内部",
    "Privacy and data": "隐私与数据",
  },
  language: "语言",
  copy: "复制",
  copied: "已复制",
  inApp: "在应用中",
  sameAsApp: "应用中“{path}”里有相同的文字。",
  shotAlt: "应用截图：{title}",
  website: "网站",
  allSettings: "全部设置",
  advanced: "高级",
  settingsPath: "设置 → {group}",
  repoSettingsPath:
    "仓库 → 仓库视图标题栏中的齿轮，或侧边栏中该仓库所在行菜单里的“设置”。设置搜索可找到每个仓库的各个部分。每项更改都会立即保存。",
  home: "概览",
};

export const DOCS_COPY: Readonly<Record<Lang, DocsCopy>> = {
  de,
  en,
  es,
  hi,
  ar,
  "zh-Hans": zhHans,
};

/** Fills `{name}` placeholders. */
export function fill(text: string, vars: Readonly<Record<string, string>>): string {
  return text.replace(/\{(\w+)\}/g, (all, name: string) => vars[name] ?? all);
}
