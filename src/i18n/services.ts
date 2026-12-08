import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/** Background services run from the app (#529): state, controls, keychain explanation, login. */
export const services = defineMessages({
  de: {
    stateRunning: "Läuft",
    stateStopped: "Gestoppt",
    stateFailing: "Fehler",
    stateOutdated: "Veraltet",
    stateNotInstalled: "Nicht eingerichtet",
    start: "Starten",
    stop: "Stoppen",
    restart: "Neu starten",
    loginAction: "Bei Claude anmelden",
    loginOpened: "Ein Terminalfenster mit der Claude-Anmeldung wurde geöffnet.",
    keychainTitle: "Zugriff auf den Schlüsselbund erlauben",
    keychainBody:
      "Die Hintergrunddienste brauchen den Token von {account}, um ohne die App zu arbeiten. Gitoodo richtet den Zugriff jetzt ein, normalerweise ohne Rückfrage. Nur falls macOS nachfragt: Wähle „Immer erlauben“, damit die Frage nicht wiederkommt. Danach starten die Dienste automatisch neu.",
    keychainDevNote:
      "Dies ist ein Entwicklungs-Build (nur ad hoc signiert): macOS fragt nach jedem neuen Build erneut.",
    keychainContinue: "Weiter",
    keychainCancel: "Abbrechen",
  },
  en: {
    stateRunning: "Running",
    stateStopped: "Stopped",
    stateFailing: "Failing",
    stateOutdated: "Outdated",
    stateNotInstalled: "Not set up",
    start: "Start",
    stop: "Stop",
    restart: "Restart",
    loginAction: "Sign in to Claude",
    loginOpened: "A terminal window with the Claude sign-in was opened.",
    keychainTitle: "Allow keychain access",
    keychainBody:
      "The background services need the token of {account} to work without the app. Gitoodo sets up the access now, usually without a question. Only if macOS asks: choose “Always Allow” so the question does not return. The services then restart automatically.",
    keychainDevNote:
      "This is a development build (ad-hoc signed only): macOS asks again after every new build.",
    keychainContinue: "Continue",
    keychainCancel: "Cancel",
  },
});

type Texts = Translation["services"];

export const servicesZhHans: Texts = {
  stateRunning: "运行中",
  stateStopped: "已停止",
  stateFailing: "出错",
  stateOutdated: "已过期",
  stateNotInstalled: "未设置",
  start: "启动",
  stop: "停止",
  restart: "重启",
  loginAction: "登录 Claude",
  loginOpened: "已打开显示 Claude 登录的终端窗口。",
  keychainTitle: "允许访问钥匙串",
  keychainBody:
    "后台服务需要 {account} 的令牌，才能在应用之外工作。Gitoodo 现在设置访问权限，通常不会弹出询问。仅当 macOS 询问时：请选择“始终允许”，以免再次询问。之后服务会自动重启。",
  keychainDevNote: "这是开发版本（仅临时签名）：每次新构建后 macOS 都会再次询问。",
  keychainContinue: "继续",
  keychainCancel: "取消",
};

export const servicesHi: Texts = {
  stateRunning: "चल रहा है",
  stateStopped: "रुका हुआ",
  stateFailing: "त्रुटि",
  stateOutdated: "पुराना",
  stateNotInstalled: "सेट अप नहीं",
  start: "शुरू करें",
  stop: "रोकें",
  restart: "फिर शुरू करें",
  loginAction: "Claude में साइन इन करें",
  loginOpened: "Claude साइन-इन के साथ एक टर्मिनल विंडो खोली गई।",
  keychainTitle: "कीचेन एक्सेस की अनुमति दें",
  keychainBody:
    "बैकग्राउंड सेवाओं को ऐप के बिना काम करने के लिए {account} का टोकन चाहिए। Gitoodo अब एक्सेस सेट करता है, आम तौर पर बिना किसी सवाल के। केवल अगर macOS पूछे: “हमेशा अनुमति दें” चुनें, ताकि सवाल दोबारा न आए। इसके बाद सेवाएँ अपने आप फिर शुरू होंगी।",
  keychainDevNote:
    "यह डेवलपमेंट बिल्ड है (केवल ad-hoc साइन): हर नए बिल्ड के बाद macOS फिर पूछता है।",
  keychainContinue: "आगे बढ़ें",
  keychainCancel: "रद्द करें",
};

export const servicesEs: Texts = {
  stateRunning: "En marcha",
  stateStopped: "Detenido",
  stateFailing: "Con error",
  stateOutdated: "Obsoleto",
  stateNotInstalled: "Sin configurar",
  start: "Iniciar",
  stop: "Detener",
  restart: "Reiniciar",
  loginAction: "Iniciar sesión en Claude",
  loginOpened: "Se abrió una ventana de terminal con el inicio de sesión de Claude.",
  keychainTitle: "Permitir el acceso al llavero",
  keychainBody:
    "Los servicios en segundo plano necesitan el token de {account} para funcionar sin la app. Gitoodo configura el acceso ahora, normalmente sin preguntar. Solo si macOS pregunta: elige «Permitir siempre» para que la pregunta no vuelva. Después los servicios se reinician solos.",
  keychainDevNote:
    "Esta es una compilación de desarrollo (solo firma ad hoc): macOS vuelve a preguntar tras cada compilación nueva.",
  keychainContinue: "Continuar",
  keychainCancel: "Cancelar",
};

export const servicesAr: Texts = {
  stateRunning: "قيد التشغيل",
  stateStopped: "متوقف",
  stateFailing: "خطأ",
  stateOutdated: "قديم",
  stateNotInstalled: "غير مُعدّ",
  start: "تشغيل",
  stop: "إيقاف",
  restart: "إعادة التشغيل",
  loginAction: "تسجيل الدخول إلى Claude",
  loginOpened: "تم فتح نافذة طرفية بها تسجيل الدخول إلى Claude.",
  keychainTitle: "السماح بالوصول إلى سلسلة المفاتيح",
  keychainBody:
    "تحتاج خدمات الخلفية إلى رمز {account} لتعمل دون التطبيق. يُعدّ Gitoodo الوصول الآن، وعادةً دون أي سؤال. فقط إذا سأل macOS: اختر «السماح دائمًا» حتى لا يتكرر السؤال. بعد ذلك تُعاد الخدمات تلقائيًا.",
  keychainDevNote: "هذا إصدار تطوير (موقّع ad-hoc فقط): يسأل macOS من جديد بعد كل إصدار جديد.",
  keychainContinue: "متابعة",
  keychainCancel: "إلغاء",
};
