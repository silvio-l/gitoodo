import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/** The in-app update of the direct macOS build (#1569): About, the switch and the notice. */
export const selfUpdate = defineMessages({
  de: {
    now: "Jetzt aktualisieren",
    preparing: "Version {version} wird geladen und geprüft …",
    installing: "Version {version} wird installiert, Gitoodo startet neu …",
    ready:
      "Version {version} ist geladen und geprüft. Gitoodo startet neu, sobald das Fenster geschlossen ist.",
    restart: "Jetzt neu starten",
    auto: "Automatisch aktualisieren",
    autoHint:
      "Lädt neue Versionen selbst, prüft Signatur und Prüfsumme und startet neu, sobald das Fenster geschlossen ist. Worker machen danach weiter.",
    noticeTitle: "Gitoodo aktualisiert sich selbst",
    noticeText:
      "Gibt es eine neue Version, lädt Gitoodo sie im Hintergrund, prüft Signatur und Prüfsumme wie das Installationsskript und startet neu, sobald das Fenster geschlossen ist. Abschalten kannst du das jederzeit unter Einstellungen → Über Gitoodo.",
    noticeOk: "Verstanden",
    noticeOff: "Nicht automatisch",
    readyTitle: "Gitoodo {version} ist bereit",
    location:
      "Diese Kopie kann sich nicht selbst ersetzen (etwa aus einem Disk-Image gestartet oder ihr Ordner ist schreibgeschützt). Lade die neue Version herunter.",
    noPackage: "Für diesen Mac liegt kein neueres Paket vor.",
    offline: "Keine Verbindung. Versuche es später noch einmal. Nichts wurde geändert.",
    download: "Der Download ist fehlgeschlagen. Nichts wurde geändert.",
    checksum:
      "Das Paket passt nicht zu seiner Prüfsumme und wurde verworfen. Nichts wurde geändert.",
    archive: "Das Paket enthält keine Gitoodo-App und wurde verworfen. Nichts wurde geändert.",
    signature:
      "Das Paket ist nicht vom Gitoodo-Team signiert und wurde verworfen. Nichts wurde geändert.",
    gatekeeper: "macOS lehnt das Paket ab (nicht beglaubigt). Es wurde verworfen.",
    version: "Das Paket hat nicht die erwartete Version und wurde verworfen.",
    install: "Die neue Version ließ sich nicht an ihren Platz kopieren. Die bisherige bleibt.",
  },
  en: {
    now: "Update now",
    preparing: "Downloading and checking version {version} …",
    installing: "Installing version {version}, Gitoodo restarts …",
    ready:
      "Version {version} is downloaded and checked. Gitoodo restarts as soon as the window is closed.",
    restart: "Restart now",
    auto: "Update automatically",
    autoHint:
      "Downloads new versions itself, checks signature and checksum and restarts as soon as the window is closed. Workers carry on afterwards.",
    noticeTitle: "Gitoodo updates itself",
    noticeText:
      "When there is a new version, Gitoodo downloads it in the background, checks signature and checksum like the install script and restarts as soon as the window is closed. You can switch this off at any time under Settings → About Gitoodo.",
    noticeOk: "Got it",
    noticeOff: "Not automatically",
    readyTitle: "Gitoodo {version} is ready",
    location:
      "This copy cannot replace itself (started from a disk image, say, or its folder is read-only). Download the new version.",
    noPackage: "There is no newer package for this Mac.",
    offline: "No connection. Please try again later. Nothing was changed.",
    download: "The download failed. Nothing was changed.",
    checksum: "The package does not match its checksum and was discarded. Nothing was changed.",
    archive: "The package holds no Gitoodo app and was discarded. Nothing was changed.",
    signature:
      "The package is not signed by the Gitoodo team and was discarded. Nothing was changed.",
    gatekeeper: "macOS refuses the package (not notarized). It was discarded.",
    version: "The package does not have the expected version and was discarded.",
    install: "The new version could not be copied into place. The current one stays.",
  },
});

type Texts = Translation["selfUpdate"];

export const selfUpdateZhHans: Texts = {
  now: "立即更新",
  preparing: "正在下载并检查版本 {version} …",
  installing: "正在安装版本 {version}，Gitoodo 将重新启动 …",
  ready: "版本 {version} 已下载并检查。窗口关闭后 Gitoodo 会重新启动。",
  restart: "立即重新启动",
  auto: "自动更新",
  autoHint: "自动下载新版本，检查签名和校验和，并在窗口关闭后重新启动。Worker 随后继续运行。",
  noticeTitle: "Gitoodo 会自动更新",
  noticeText:
    "有新版本时，Gitoodo 会在后台下载，像安装脚本一样检查签名和校验和，并在窗口关闭后重新启动。你可以随时在“设置 → 关于 Gitoodo”中关闭此功能。",
  noticeOk: "知道了",
  noticeOff: "不自动更新",
  readyTitle: "Gitoodo {version} 已就绪",
  location: "此副本无法替换自身（例如从磁盘映像启动，或其文件夹为只读）。请下载新版本。",
  noPackage: "没有适用于此 Mac 的更新软件包。",
  offline: "没有网络连接。请稍后再试。未做任何更改。",
  download: "下载失败。未做任何更改。",
  checksum: "软件包与其校验和不符，已被丢弃。未做任何更改。",
  archive: "软件包中没有 Gitoodo 应用，已被丢弃。未做任何更改。",
  signature: "软件包不是由 Gitoodo 团队签名的，已被丢弃。未做任何更改。",
  gatekeeper: "macOS 拒绝了该软件包（未经公证）。已被丢弃。",
  version: "软件包的版本与预期不符，已被丢弃。",
  install: "无法将新版本复制到位。当前版本保持不变。",
};

export const selfUpdateHi: Texts = {
  now: "अभी अपडेट करें",
  preparing: "संस्करण {version} डाउनलोड और जाँचा जा रहा है …",
  installing: "संस्करण {version} इंस्टॉल हो रहा है, Gitoodo फिर से शुरू होगा …",
  ready:
    "संस्करण {version} डाउनलोड और जाँचा जा चुका है। विंडो बंद होते ही Gitoodo फिर से शुरू होगा।",
  restart: "अभी फिर से शुरू करें",
  auto: "अपने आप अपडेट करें",
  autoHint:
    "नए संस्करण खुद डाउनलोड करता है, हस्ताक्षर और चेकसम जाँचता है और विंडो बंद होते ही फिर से शुरू होता है। वर्कर उसके बाद काम जारी रखते हैं।",
  noticeTitle: "Gitoodo खुद को अपडेट करता है",
  noticeText:
    "नया संस्करण आने पर Gitoodo उसे पृष्ठभूमि में डाउनलोड करता है, इंस्टॉल स्क्रिप्ट की तरह हस्ताक्षर और चेकसम जाँचता है और विंडो बंद होते ही फिर से शुरू होता है। इसे कभी भी सेटिंग्स → “Gitoodo के बारे में” में बंद किया जा सकता है।",
  noticeOk: "समझ गया",
  noticeOff: "अपने आप नहीं",
  readyTitle: "Gitoodo {version} तैयार है",
  location:
    "यह प्रति खुद को नहीं बदल सकती (जैसे डिस्क इमेज से शुरू हुई है या उसका फ़ोल्डर केवल-पठन है)। नया संस्करण डाउनलोड करें।",
  noPackage: "इस Mac के लिए कोई नया पैकेज नहीं है।",
  offline: "कोई कनेक्शन नहीं। बाद में फिर प्रयास करें। कुछ नहीं बदला गया।",
  download: "डाउनलोड विफल रहा। कुछ नहीं बदला गया।",
  checksum: "पैकेज अपने चेकसम से मेल नहीं खाता और हटा दिया गया। कुछ नहीं बदला गया।",
  archive: "पैकेज में कोई Gitoodo ऐप नहीं है और हटा दिया गया। कुछ नहीं बदला गया।",
  signature: "पैकेज Gitoodo टीम द्वारा हस्ताक्षरित नहीं है और हटा दिया गया। कुछ नहीं बदला गया।",
  gatekeeper: "macOS ने पैकेज अस्वीकार कर दिया (नोटराइज़ नहीं)। उसे हटा दिया गया।",
  version: "पैकेज का संस्करण अपेक्षित नहीं है और उसे हटा दिया गया।",
  install: "नया संस्करण अपनी जगह कॉपी नहीं हो सका। मौजूदा संस्करण बना रहता है।",
};

export const selfUpdateEs: Texts = {
  now: "Actualizar ahora",
  preparing: "Descargando y comprobando la versión {version} …",
  installing: "Instalando la versión {version}, Gitoodo se reinicia …",
  ready:
    "La versión {version} está descargada y comprobada. Gitoodo se reinicia en cuanto se cierre la ventana.",
  restart: "Reiniciar ahora",
  auto: "Actualizar automáticamente",
  autoHint:
    "Descarga las versiones nuevas por sí mismo, comprueba la firma y la suma de verificación y se reinicia en cuanto se cierra la ventana. Los workers continúan después.",
  noticeTitle: "Gitoodo se actualiza solo",
  noticeText:
    "Cuando hay una versión nueva, Gitoodo la descarga en segundo plano, comprueba la firma y la suma de verificación como el script de instalación y se reinicia en cuanto se cierra la ventana. Puedes desactivarlo en cualquier momento en Ajustes → Acerca de Gitoodo.",
  noticeOk: "Entendido",
  noticeOff: "No automáticamente",
  readyTitle: "Gitoodo {version} está listo",
  location:
    "Esta copia no puede reemplazarse a sí misma (por ejemplo, se inició desde una imagen de disco o su carpeta es de solo lectura). Descarga la versión nueva.",
  noPackage: "No hay un paquete más reciente para este Mac.",
  offline: "Sin conexión. Inténtalo de nuevo más tarde. No se cambió nada.",
  download: "La descarga falló. No se cambió nada.",
  checksum: "El paquete no coincide con su suma de verificación y se descartó. No se cambió nada.",
  archive: "El paquete no contiene la app Gitoodo y se descartó. No se cambió nada.",
  signature:
    "El paquete no está firmado por el equipo de Gitoodo y se descartó. No se cambió nada.",
  gatekeeper: "macOS rechaza el paquete (no notarizado). Se descartó.",
  version: "El paquete no tiene la versión esperada y se descartó.",
  install: "La versión nueva no se pudo copiar a su sitio. La actual se mantiene.",
};

export const selfUpdateAr: Texts = {
  now: "التحديث الآن",
  preparing: "جارٍ تنزيل الإصدار {version} والتحقق منه …",
  installing: "جارٍ تثبيت الإصدار {version}، وسيُعاد تشغيل Gitoodo …",
  ready: "تم تنزيل الإصدار {version} والتحقق منه. سيُعاد تشغيل Gitoodo فور إغلاق النافذة.",
  restart: "إعادة التشغيل الآن",
  auto: "التحديث تلقائيًا",
  autoHint:
    "ينزّل الإصدارات الجديدة بنفسه، ويتحقق من التوقيع والمجموع الاختباري، ويُعاد تشغيله فور إغلاق النافذة. يتابع العمال عملهم بعد ذلك.",
  noticeTitle: "Gitoodo يحدّث نفسه",
  noticeText:
    "عند صدور إصدار جديد، ينزّله Gitoodo في الخلفية، ويتحقق من التوقيع والمجموع الاختباري كما يفعل نص التثبيت، ويُعاد تشغيله فور إغلاق النافذة. يمكنك إيقاف ذلك في أي وقت من الإعدادات ← حول Gitoodo.",
  noticeOk: "فهمت",
  noticeOff: "ليس تلقائيًا",
  readyTitle: "Gitoodo {version} جاهز",
  location:
    "لا تستطيع هذه النسخة استبدال نفسها (مثلًا بدأت من صورة قرص أو مجلدها للقراءة فقط). نزّل الإصدار الجديد.",
  noPackage: "لا توجد حزمة أحدث لهذا الـ Mac.",
  offline: "لا يوجد اتصال. حاول مرة أخرى لاحقًا. لم يتغير شيء.",
  download: "فشل التنزيل. لم يتغير شيء.",
  checksum: "لا تطابق الحزمة مجموعها الاختباري وتم تجاهلها. لم يتغير شيء.",
  archive: "لا تحتوي الحزمة على تطبيق Gitoodo وتم تجاهلها. لم يتغير شيء.",
  signature: "الحزمة غير موقّعة من فريق Gitoodo وتم تجاهلها. لم يتغير شيء.",
  gatekeeper: "يرفض macOS الحزمة (غير موثّقة). تم تجاهلها.",
  version: "ليس للحزمة الإصدار المتوقع وتم تجاهلها.",
  install: "تعذّر نسخ الإصدار الجديد إلى مكانه. يبقى الإصدار الحالي.",
};
