import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Usage statistics (on by default, can be switched off): the onboarding choice and the settings
 * switch (docs/privacy.md).
 */
export const usage = defineMessages({
  de: {
    row: "Nutzungsstatistik",
    synonyms: "Telemetrie Nutzungsdaten Datenschutz Analyse Statistik Daten senden anonym Tracking",
    switchLabel: "Hilf mit, Gitoodo besser zu machen",
    switchHint:
      "Standardmäßig an. Sendet anonyme Nutzungszahlen (welche Schritte, Ansichten und Funktionen genutzt werden, App-Version, System, Sprache) ohne Cookies an unseren eigenen Server in der EU. Nie Repo-Namen, Inhalte oder Tokens. Abschalten beendet das Senden sofort.",
    changeLater:
      "Du kannst die Statistik hier ausschalten oder jederzeit später unter Einstellungen → Allgemein.",
    detailsSummary: "Was gemessen wird und was nie",
    measuredTitle: "Gemessen wird:",
    measuredSteps: "welche Einrichtungsschritte du siehst, überspringst oder abschließt",
    measuredFeatures: "welche Ansichten und Funktionen genutzt werden und wie oft",
    measuredMilestones: "erste Meilensteine, etwa die erste beantwortete Frage",
    measuredContext:
      "App-Version, Variante, Betriebssystem, Sprache, Modus, Forge-Typen und gerundete Anzahlen von Konten und Repos",
    neverTitle: "Nie gemessen wird:",
    neverContent: "Inhalte von Issues, Pull Requests, Kommentaren, Antworten oder Chats",
    neverNames: "Namen von Repos, Konten, Labels oder Personen",
    neverTokens: "Tokens, Passwörter oder Schlüssel",
    neverHosts: "Adressen deiner eigenen Server",
    detailsHow:
      "Eine zufällige Installations-ID verbindet die Zahlen. Sie entsteht erst, wenn die Einrichtung mit eingeschalteter Statistik abgeschlossen oder die Statistik eingeschaltet wird, und wird beim Abschalten gelöscht, ebenso alles noch nicht Gesendete. IP-Adressen werden auf dem Server anonymisiert.",
    saveFailed: "Die Einstellung ließ sich nicht speichern.",
  },
  en: {
    row: "Usage statistics",
    synonyms: "telemetry usage data privacy analytics statistics data sharing anonymous tracking",
    switchLabel: "Help make Gitoodo better",
    switchHint:
      "On by default. Sends anonymous usage numbers (which steps, views and features are used, app version, system, language) without cookies to our own server in the EU. Never repo names, contents or tokens. Switching off stops sending at once.",
    changeLater:
      "You can switch the statistics off here, or any time later under Settings → General.",
    detailsSummary: "What is measured and what never is",
    measuredTitle: "Measured:",
    measuredSteps: "which setup steps you see, skip or complete",
    measuredFeatures: "which views and features are used, and how often",
    measuredMilestones: "first milestones, such as the first answered question",
    measuredContext:
      "app version, variant, operating system, language, mode, forge types and rounded counts of accounts and repos",
    neverTitle: "Never measured:",
    neverContent: "contents of issues, pull requests, comments, answers or chats",
    neverNames: "names of repos, accounts, labels or people",
    neverTokens: "tokens, passwords or keys",
    neverHosts: "addresses of your own servers",
    detailsHow:
      "A random install ID links the numbers. It is only created when you finish setup with the statistics on or switch them on, and it is deleted when you switch them off, together with anything not yet sent. IP addresses are anonymised on the server.",
    saveFailed: "The setting could not be saved.",
  },
});

type Texts = Translation["usage"];

export const usageEs: Texts = {
  row: "Estadísticas de uso",
  synonyms:
    "telemetría datos de uso privacidad analítica estadísticas compartir datos anónimo seguimiento",
  switchLabel: "Ayuda a mejorar Gitoodo",
  switchHint:
    "Activado de forma predeterminada. Envía cifras de uso anónimas (qué pasos, vistas y funciones se usan, versión de la app, sistema, idioma) sin cookies a nuestro propio servidor en la UE. Nunca nombres de repos, contenidos ni tokens. Al desactivarlo, el envío se detiene en el acto.",
  changeLater:
    "Puedes desactivar las estadísticas aquí o más adelante, cuando quieras, en Ajustes → General.",
  detailsSummary: "Qué se mide y qué nunca",
  measuredTitle: "Se mide:",
  measuredSteps: "qué pasos de la configuración ves, omites o completas",
  measuredFeatures: "qué vistas y funciones se usan y con qué frecuencia",
  measuredMilestones: "primeros hitos, como la primera pregunta respondida",
  measuredContext:
    "versión de la app, variante, sistema operativo, idioma, modo, tipos de forja y cantidades redondeadas de cuentas y repos",
  neverTitle: "Nunca se mide:",
  neverContent: "contenidos de issues, pull requests, comentarios, respuestas o chats",
  neverNames: "nombres de repos, cuentas, etiquetas o personas",
  neverTokens: "tokens, contraseñas ni claves",
  neverHosts: "direcciones de tus propios servidores",
  detailsHow:
    "Un ID de instalación aleatorio une las cifras. Solo se crea al terminar la configuración con las estadísticas activadas o al activarlas, y se borra al desactivarlas, junto con lo que aún no se haya enviado. Las direcciones IP se anonimizan en el servidor.",
  saveFailed: "No se pudo guardar el ajuste.",
};

export const usageAr: Texts = {
  row: "إحصاءات الاستخدام",
  synonyms:
    "القياس عن بعد بيانات الاستخدام الخصوصية التحليلات الإحصاءات مشاركة البيانات مجهول التتبع",
  switchLabel: "ساعد في تحسين Gitoodo",
  switchHint:
    "مفعّل افتراضيًا. يرسل أرقام استخدام مجهولة (أي الخطوات والعروض والميزات تُستخدم، وإصدار التطبيق، والنظام، واللغة) دون ملفات تعريف الارتباط إلى خادمنا الخاص في الاتحاد الأوروبي. لا أسماء مستودعات ولا محتوى ولا رموز وصول أبدًا. الإيقاف يوقف الإرسال فورًا.",
  changeLater: "يمكنك إيقاف الإحصاءات هنا، أو لاحقًا في أي وقت من الإعدادات ← عام.",
  detailsSummary: "ما الذي يُقاس وما الذي لا يُقاس أبدًا",
  measuredTitle: "يُقاس:",
  measuredSteps: "خطوات الإعداد التي تراها أو تتخطاها أو تكملها",
  measuredFeatures: "العروض والميزات المستخدمة وعدد مرات استخدامها",
  measuredMilestones: "أولى المحطات، مثل أول سؤال تمت الإجابة عنه",
  measuredContext:
    "إصدار التطبيق ونوعه ونظام التشغيل واللغة والوضع وأنواع المنصات وأعداد تقريبية للحسابات والمستودعات",
  neverTitle: "لا يُقاس أبدًا:",
  neverContent: "محتوى المشكلات وطلبات السحب والتعليقات والإجابات والمحادثات",
  neverNames: "أسماء المستودعات والحسابات والتسميات والأشخاص",
  neverTokens: "رموز الوصول وكلمات المرور والمفاتيح",
  neverHosts: "عناوين خوادمك الخاصة",
  detailsHow:
    "معرّف تثبيت عشوائي يربط الأرقام. لا يُنشأ إلا عند إنهاء الإعداد والإحصاءات مفعّلة أو عند تفعيلها، ويُحذف عند إيقافها مع كل ما لم يُرسل بعد. تُخفى هوية عناوين IP على الخادم.",
  saveFailed: "تعذر حفظ الإعداد.",
};

export const usageHi: Texts = {
  row: "उपयोग आँकड़े",
  synonyms: "टेलीमेट्री उपयोग डेटा गोपनीयता एनालिटिक्स आँकड़े डेटा साझा गुमनाम ट्रैकिंग",
  switchLabel: "Gitoodo को बेहतर बनाने में मदद करें",
  switchHint:
    "डिफ़ॉल्ट रूप से चालू। बिना कुकीज़ के गुमनाम उपयोग संख्याएँ (कौन-से चरण, व्यू और फ़ीचर इस्तेमाल होते हैं, ऐप संस्करण, सिस्टम, भाषा) EU में हमारे अपने सर्वर पर भेजता है। रिपो के नाम, सामग्री या टोकन कभी नहीं। बंद करने पर भेजना तुरंत रुक जाता है।",
  changeLater: "आप आँकड़े यहीं बंद कर सकते हैं, या बाद में कभी भी सेटिंग्स → सामान्य में।",
  detailsSummary: "क्या मापा जाता है और क्या कभी नहीं",
  measuredTitle: "मापा जाता है:",
  measuredSteps: "सेटअप के कौन-से चरण आप देखते, छोड़ते या पूरे करते हैं",
  measuredFeatures: "कौन-से व्यू और फ़ीचर इस्तेमाल होते हैं और कितनी बार",
  measuredMilestones: "पहले पड़ाव, जैसे पहला उत्तर दिया गया प्रश्न",
  measuredContext:
    "ऐप संस्करण, वेरिएंट, ऑपरेटिंग सिस्टम, भाषा, मोड, फ़ोर्ज के प्रकार और खातों व रिपो की अनुमानित संख्या",
  neverTitle: "कभी नहीं मापा जाता:",
  neverContent: "इश्यू, पुल रिक्वेस्ट, टिप्पणियों, उत्तरों या चैट की सामग्री",
  neverNames: "रिपो, खातों, लेबल या लोगों के नाम",
  neverTokens: "टोकन, पासवर्ड या कुंजियाँ",
  neverHosts: "आपके अपने सर्वरों के पते",
  detailsHow:
    "एक यादृच्छिक इंस्टॉल ID संख्याओं को जोड़ती है। यह केवल तब बनती है जब आप आँकड़े चालू रखकर सेटअप पूरा करते हैं या उन्हें चालू करते हैं, और बंद करने पर हटा दी जाती है, साथ ही वह सब भी जो अभी भेजा नहीं गया। IP पते सर्वर पर गुमनाम किए जाते हैं।",
  saveFailed: "सेटिंग सहेजी नहीं जा सकी।",
};

export const usageZhHans: Texts = {
  row: "使用统计",
  synonyms: "遥测 使用数据 隐私 分析 统计 数据共享 匿名 跟踪",
  switchLabel: "帮助改进 Gitoodo",
  switchHint:
    "默认开启。不使用 Cookie，将匿名使用数据（使用了哪些步骤、视图和功能，应用版本、系统、语言）发送到我们自己位于欧盟的服务器。绝不包含 Repo 名称、内容或令牌。关闭后立即停止发送。",
  changeLater: "你可以在这里关闭统计，也可以之后随时在“设置 → 通用”中关闭。",
  detailsSummary: "会统计什么，绝不统计什么",
  measuredTitle: "会统计：",
  measuredSteps: "你查看、跳过或完成了哪些设置步骤",
  measuredFeatures: "使用了哪些视图和功能，以及使用频率",
  measuredMilestones: "首个里程碑，例如第一次回答问题",
  measuredContext: "应用版本、变体、操作系统、语言、模式、平台类型，以及账户和 Repo 的大致数量",
  neverTitle: "绝不统计：",
  neverContent: "Issue、拉取请求、评论、回答或聊天的内容",
  neverNames: "Repo、账户、标签或人员的名称",
  neverTokens: "令牌、密码或密钥",
  neverHosts: "你自己服务器的地址",
  detailsHow:
    "一个随机安装 ID 将数据关联起来。它只在你开启统计完成设置或开启统计时创建，关闭时即被删除，尚未发送的数据也一并删除。IP 地址在服务器上匿名化。",
  saveFailed: "无法保存该设置。",
};
