import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/** Introduction tour after the onboarding (src/views/tour): one short text per step. */
export const tour = defineMessages({
  de: {
    label: "Einstiegstour",
    progress: "Schritt {step} von {total}",
    start: "Los geht’s",
    next: "Weiter",
    back: "Zurück",
    skip: "Überspringen",
    done: "Fertig",
    welcomeTitle: "Willkommen bei Gitoodo",
    welcomeText:
      "Gitoodo verteilt deine Issues an KI-Coding-Agenten und meldet sich, wenn es dich braucht. Ein kurzer Rundgang zeigt dir, wo was liegt.",
    questionsText:
      "Hier beantwortest du die Fragen der Agenten. Mit deiner Antwort geht ihre Arbeit weiter.",
    homeText:
      "Der Überblick zeigt in Zahlen, wie die Arbeit läuft. Dieser Eintrag (oder das Logo oben) bringt dich jederzeit hierher; eine Zahl führt zu ihrer Liste.",
    boardText:
      "Alle Repositories an einem Ort: oben die laufenden Sitzungen und die Warteschlange, dazu offene Arbeit und Release als eigene Seiten.",
    chatText: "Sag dem Orchestrator in eigenen Worten, was er tun soll. Ein / zeigt seine Befehle.",
    reposText:
      "Deine Repositories, darunter ihre laufenden Sitzungen. Ein Klick öffnet die Ansicht mit den Sitzungen als Kacheln; der Schalter daneben setzt den Autopiloten an oder pausiert ihn.",
    statusText:
      "Hier siehst du nur nach, wie es den Diensten geht. Braucht dich etwas, meldet es sich am betroffenen Repository und mit einer Benachrichtigung.",
    settingsText:
      "Konten, Repositories, Agenten und Merge-Stil. Die Suche findet jede Einstellung.",
    dailyTitle: "Dein Tag mit Gitoodo",
    dailyText:
      "Ein Blick in die Kopfzeile sagt, ob alles läuft. Fragen beantworten, neue Arbeit im Repository oder im Chat anlegen, bei Bedarf eine Sitzung übernehmen. Alles Weitere erklärt das Hilfe-Center hinter diesem Knopf.",
    welcomeTextDirect:
      "Gitoodo zeigt dir die Arbeit all deiner Repositorys an einem Ort und meldet sich, wenn etwas auf dich wartet. Ein kurzer Rundgang zeigt dir, wo was liegt.",
    boardTextDirect:
      "Alle Repositories an einem Ort: was dich braucht und was sich bewegt, dazu offene Arbeit und Pull Requests als eigene Seiten.",
    reposTextDirect:
      "Deine Repositories, in Gruppen geordnet. Ein Klick öffnet die Ansicht eines Repositorys mit seinen offenen Issues und Pull Requests.",
    dailyTextDirect:
      "Ein Blick in die Kopfzeile sagt, ob alles läuft. Fragen beantworten und in der Übersicht aller Repositories sehen, was offen ist. Alles Weitere erklärt das Hilfe-Center hinter diesem Knopf.",
  },
  en: {
    label: "Introduction tour",
    progress: "Step {step} of {total}",
    start: "Let’s go",
    next: "Next",
    back: "Back",
    skip: "Skip",
    done: "Done",
    welcomeTitle: "Welcome to Gitoodo",
    welcomeText:
      "Gitoodo hands your issues to AI coding agents and speaks up when it needs you. A short tour shows you where everything is.",
    questionsText: "Answer the agents' questions here. Your answer lets their work carry on.",
    homeText:
      "The overview shows in figures how the work is going. This entry (or the logo at the top) brings you back here at any time; a figure leads to its list.",
    boardText:
      "Every repository in one place: the running sessions and the queue, plus open work and the release as pages of their own.",
    chatText: "Tell the orchestrator in your own words what to do. A / shows its commands.",
    reposText:
      "Your repositories with their running sessions underneath. A click opens the view with the sessions as tiles; the switch beside it turns the autopilot on or pauses it.",
    statusText:
      "Here you only look at how the services are doing. When something needs you, it shows at the affected repository and with a notification.",
    settingsText: "Accounts, repositories, agents and merge style. The search finds any setting.",
    dailyTitle: "Your day with Gitoodo",
    dailyText:
      "A glance at the header says whether everything runs. Answer questions, add new work in a repository or in the chat, take over a session when needed. The help center behind this button explains the rest.",
    welcomeTextDirect:
      "Gitoodo shows you the work of all your repositories in one place and speaks up when something waits for you. A short tour shows you where everything is.",
    boardTextDirect:
      "Every repository in one place: what needs you and what moves, plus open work and pull requests as pages of their own.",
    reposTextDirect:
      "Your repositories, sorted into groups. A click opens a repository's view with its open issues and pull requests.",
    dailyTextDirect:
      "A glance at the header says whether everything runs. Answer questions and see what is open across all repositories. The help center behind this button explains the rest.",
  },
});

type Texts = Translation["tour"];

export const tourZhHans: Texts = {
  label: "入门导览",
  progress: "第 {step} 步，共 {total} 步",
  start: "开始吧",
  next: "下一步",
  back: "上一步",
  skip: "跳过",
  done: "完成",
  welcomeTitle: "欢迎使用 Gitoodo",
  welcomeText:
    "Gitoodo 把你的 Issue 分派给 AI 编程智能体，需要你时会主动告诉你。简短的导览带你认识各个位置。",
  questionsText: "在这里回答智能体的问题。你一回答，它们的工作就能继续。",
  homeText:
    "概览用数字展示工作进展。随时点击此项（或顶部的标志）即可回到这里；点击某个数字会打开对应的列表。",
  boardText: "所有 Repo 集中在一处：正在运行的会话和队列，另有待办工作和发布各自成页。",
  chatText: "用你自己的话告诉编排器要做什么。输入 / 可查看它的命令。",
  reposText:
    "你的 Repo，下方是它们正在运行的会话。点击即可打开以磁贴显示会话的视图；旁边的开关可开启或暂停自动驾驶。",
  statusText:
    "这里只用于查看各服务的状况。有事项需要你时，它会出现在受影响的 Repo 上，并发送通知。",
  settingsText: "账户、Repo、智能体和合并方式。搜索能找到任何设置。",
  dailyTitle: "你使用 Gitoodo 的一天",
  dailyText:
    "看一眼标题栏就知道一切是否正常。回答问题，在 Repo 或对话中添加新工作，必要时接管会话。其余内容都在这个按钮后面的帮助中心里。",
  welcomeTextDirect:
    "Gitoodo 把你所有 Repo 的工作集中在一处，有事项等你时会主动告诉你。简短的导览带你认识各个位置。",
  boardTextDirect:
    "所有 Repo 集中在一处：需要你处理的事项和最新进展，另有待办工作和拉取请求各自成页。",
  reposTextDirect:
    "你的 Repo，按分组排列。点击即可打开 Repo 视图，其中显示它未关闭的 Issue 和拉取请求。",
  dailyTextDirect:
    "看一眼标题栏就知道一切是否正常。回答问题，并在所有 Repo 的总览中查看未完成的事项。其余内容都在这个按钮后面的帮助中心里。",
};

export const tourHi: Texts = {
  label: "परिचय टूर",
  progress: "चरण {step} / {total}",
  start: "चलिए शुरू करें",
  next: "आगे",
  back: "पीछे",
  skip: "छोड़ें",
  done: "हो गया",
  welcomeTitle: "Gitoodo में आपका स्वागत है",
  welcomeText:
    "Gitoodo आपके इश्यू को AI कोडिंग एजेंटों में बाँटता है और ज़रूरत पड़ने पर आपको बताता है। एक छोटा टूर दिखाता है कि क्या कहाँ है।",
  questionsText: "यहाँ एजेंटों के सवालों के जवाब दें। आपके जवाब से उनका काम आगे बढ़ता है।",
  homeText:
    "अवलोकन आँकड़ों में दिखाता है कि काम कैसा चल रहा है। इस प्रविष्टि (या ऊपर के लोगो) पर क्लिक करके आप कभी भी यहाँ लौट सकते हैं; कोई आँकड़ा अपनी सूची खोलता है।",
  boardText:
    "सभी रिपो एक जगह: चल रहे सत्र और कतार, साथ में खुला काम और रिलीज़ अपने-अपने पृष्ठों पर।",
  chatText: "ऑर्केस्ट्रेटर को अपने शब्दों में बताएँ कि क्या करना है। / उसके कमांड दिखाता है।",
  reposText:
    "आपकी रिपॉज़िटरी, उनके नीचे उनके चल रहे सेशन। एक क्लिक सेशन को टाइलों के रूप में दिखाने वाला व्यू खोलता है; बगल का स्विच ऑटोपायलट चालू करता है या रोकता है।",
  statusText:
    "यहाँ आप केवल देखते हैं कि सेवाएँ कैसी चल रही हैं। किसी चीज़ को आपकी ज़रूरत हो, तो वह प्रभावित रिपॉज़िटरी पर और एक सूचना के साथ दिखती है।",
  settingsText: "खाते, रिपॉज़िटरी, एजेंट और मर्ज शैली। खोज हर सेटिंग ढूँढ लेती है।",
  dailyTitle: "Gitoodo के साथ आपका दिन",
  dailyText:
    "हेडर पर एक नज़र बताती है कि सब चल रहा है या नहीं। सवालों के जवाब दें, रिपॉज़िटरी या चैट में नया काम जोड़ें, ज़रूरत हो तो सेशन का नियंत्रण लें। बाकी सब इस बटन के पीछे सहायता केंद्र में है।",
  welcomeTextDirect:
    "Gitoodo आपकी सभी रिपॉज़िटरी का काम एक जगह दिखाता है और जब कुछ आपका इंतज़ार कर रहा हो, तो बताता है। एक छोटा टूर दिखाता है कि क्या कहाँ है।",
  boardTextDirect:
    "सभी रिपो एक जगह: जिसे आपकी ज़रूरत है और जो आगे बढ़ रहा है, साथ में खुला काम और पुल रिक्वेस्ट अपने-अपने पृष्ठों पर।",
  reposTextDirect:
    "आपकी रिपॉज़िटरी, समूहों में क्रमबद्ध। एक क्लिक रिपॉज़िटरी का व्यू उसके खुले इश्यू और पुल रिक्वेस्ट के साथ खोलता है।",
  dailyTextDirect:
    "हेडर पर एक नज़र बताती है कि सब चल रहा है या नहीं। सवालों के जवाब दें और सभी रिपॉज़िटरी के अवलोकन में देखें कि क्या खुला है। बाकी सब इस बटन के पीछे सहायता केंद्र में है।",
};

export const tourEs: Texts = {
  label: "Recorrido de introducción",
  progress: "Paso {step} de {total}",
  start: "Empezar",
  next: "Siguiente",
  back: "Atrás",
  skip: "Omitir",
  done: "Listo",
  welcomeTitle: "Te damos la bienvenida a Gitoodo",
  welcomeText:
    "Gitoodo reparte tus issues entre agentes de programación con IA y te avisa cuando te necesita. Un recorrido corto te muestra dónde está cada cosa.",
  questionsText:
    "Aquí respondes a las preguntas de los agentes. Con tu respuesta, su trabajo sigue.",
  homeText:
    "El resumen muestra en cifras cómo va el trabajo. Esta entrada (o el logotipo de arriba) te trae aquí en cualquier momento; una cifra lleva a su lista.",
  boardText:
    "Todos los repositorios en un lugar: las sesiones en marcha y la cola, más el trabajo abierto y la versión en páginas propias.",
  chatText: "Dile al orquestador con tus palabras qué debe hacer. Una / muestra sus comandos.",
  reposText:
    "Tus repositorios, con sus sesiones en curso debajo. Un clic abre la vista con las sesiones como mosaicos; el interruptor de al lado activa o pausa el piloto automático.",
  statusText:
    "Aquí solo ves cómo están los servicios. Cuando algo te necesita, aparece en el repositorio afectado y con una notificación.",
  settingsText:
    "Cuentas, repositorios, agentes y estilo de fusión. La búsqueda encuentra cualquier ajuste.",
  dailyTitle: "Tu día con Gitoodo",
  dailyText:
    "Un vistazo a la cabecera te dice si todo funciona. Responde preguntas, añade trabajo en un repositorio o en el chat y toma el control de una sesión cuando haga falta. El centro de ayuda tras este botón explica el resto.",
  welcomeTextDirect:
    "Gitoodo te muestra el trabajo de todos tus repositorios en un solo lugar y te avisa cuando algo te espera. Un recorrido corto te muestra dónde está cada cosa.",
  boardTextDirect:
    "Todos los repositorios en un lugar: lo que te necesita y lo que se mueve, más el trabajo abierto y los pull requests en páginas propias.",
  reposTextDirect:
    "Tus repositorios, ordenados en grupos. Un clic abre la vista de un repositorio con sus issues y pull requests abiertos.",
  dailyTextDirect:
    "Un vistazo a la cabecera te dice si todo funciona. Responde preguntas y mira lo que está abierto en todos los repositorios. El centro de ayuda tras este botón explica el resto.",
};

export const tourAr: Texts = {
  label: "جولة تعريفية",
  progress: "الخطوة {step} من {total}",
  start: "لنبدأ",
  next: "التالي",
  back: "رجوع",
  skip: "تخطٍّ",
  done: "تم",
  welcomeTitle: "مرحبًا بك في Gitoodo",
  welcomeText:
    "يوزّع Gitoodo مشكلاتك على وكلاء برمجة بالذكاء الاصطناعي ويُنبّهك حين يحتاج إليك. جولة قصيرة تريك مكان كل شيء.",
  questionsText: "هنا تجيب عن أسئلة الوكلاء. بإجابتك يتابعون عملهم.",
  homeText:
    "تعرض النظرة العامة بالأرقام كيف يسير العمل. هذا البند (أو الشعار في الأعلى) يعيدك إلى هنا في أي وقت، ونقرة على رقم تفتح قائمته.",
  boardText:
    "كل المستودعات في مكان واحد: الجلسات الجارية وقائمة الانتظار، ومعها العمل المفتوح والإصدار في صفحات خاصة بها.",
  chatText: "أخبر المنسّق بكلماتك بما يفعله. الرمز / يعرض أوامره.",
  reposText:
    "مستودعاتك وتحتها جلساتها الجارية. ونقرة تفتح العرض الذي يُظهر الجلسات كبلاطات؛ والمفتاح بجانبه يشغّل الطيار الآلي أو يوقفه مؤقتًا.",
  statusText: "هنا ترى فقط حال الخدمات. وعندما يحتاج إليك شيء يظهر عند المستودع المعني ومع إشعار.",
  settingsText: "الحسابات والمستودعات والوكلاء وطريقة الدمج. البحث يجد أي إعداد.",
  dailyTitle: "يومك مع Gitoodo",
  dailyText:
    "نظرة إلى الشريط العلوي تخبرك هل كل شيء يعمل. أجب عن الأسئلة، وأضف عملًا جديدًا في مستودع أو في المحادثة، وتولَّ جلسة عند الحاجة. ويشرح مركز المساعدة خلف هذا الزر الباقي.",
  welcomeTextDirect:
    "يعرض لك Gitoodo عمل كل مستودعاتك في مكان واحد ويُنبّهك حين ينتظرك شيء. جولة قصيرة تريك مكان كل شيء.",
  boardTextDirect:
    "كل المستودعات في مكان واحد: ما يحتاج إليك وما يتحرّك، ومعه العمل المفتوح وطلبات السحب في صفحات خاصة بها.",
  reposTextDirect:
    "مستودعاتك مرتّبة في مجموعات. ونقرة تفتح عرض المستودع مع مشكلاته وطلبات السحب المفتوحة فيه.",
  dailyTextDirect:
    "نظرة إلى الشريط العلوي تخبرك هل كل شيء يعمل. أجب عن الأسئلة وانظر ما هو مفتوح في كل المستودعات. ويشرح مركز المساعدة خلف هذا الزر الباقي.",
};
