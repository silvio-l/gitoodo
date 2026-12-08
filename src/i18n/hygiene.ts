import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Repo hygiene (#771): the cleanup state in the status window, the leftovers with unsaved work
 * on the board, and the disk guard; its settings are on the storage page.
 */
export const hygiene = defineMessages({
  de: {
    clean: "Aufgeräumt",
    leftovers: { one: "{count} Rest", other: "{count} Reste" },
    intro:
      "Ungesicherte Arbeit beendeter Worker und verwaister Ordner sichert Gitoodo nach einer Stunde selbst als Sicherungs-Branch und räumt danach auf. Hier bleibt nur, was darauf wartet oder sich nicht sichern lässt, jeweils mit dem Grund.",
    boardTitle: "Reste",
    holdsOrphan: "Verwaister Ordner ohne Git-Verknüpfung",
    holdsOrphanFiles: {
      one: "Enthält {count} Datei, die nirgends gesichert ist",
      other: "Enthält {count} Dateien, die nirgends gesichert sind",
    },
    holdsCommits: {
      one: "{count} ungesicherter Commit",
      other: "{count} ungesicherte Commits",
    },
    holdsDirty: "nicht committete Änderungen",
    holdsUnsaved: "Ungesicherte Arbeit",
    branch: "Branch {branch}",
    onHost: "auf {host}",
    reported: "gemeldet {age}",
    backupAt: "Wird um {time} gesichert",
    backupNext: "Wird mit der nächsten Runde gesichert",
    autoLine: {
      one: "{count} Rest wird bis {time} automatisch gesichert",
      other: "{count} Reste werden bis {time} automatisch gesichert",
    },
    autoLineNext: {
      one: "{count} Rest wird mit der nächsten Runde automatisch gesichert",
      other: "{count} Reste werden mit der nächsten Runde automatisch gesichert",
    },
    decideIntro:
      "Diese Reste kann Gitoodo nicht selbst sichern. Entscheide, was damit geschieht; der Grund steht jeweils dabei.",
    blockedNotGit:
      "Kann nicht gesichert werden: kein Git-Ordner. Übernimm, was du daraus brauchst, und verwirf ihn dann.",
    blockedUnreadable:
      "Kann nicht gesichert werden: Inhalt nicht lesbar. Prüfe die Zugriffsrechte des Ordners oder verwirf ihn.",
    blockedRepoUnknown:
      "Kann nicht gesichert werden: Das Repository ist nicht mehr in Gitoodo. Füge es wieder hinzu oder verwirf den Rest.",
    blockedNoBranch:
      "Kann nicht gesichert werden: kein Branch. Sichere die Arbeit selbst oder verwirf sie.",
    blockedFailed:
      "Sichern ist gescheitert, Gitoodo versucht es bei jeder Runde neu. Prüfe den Zugang zum Repository oder verwirf den Rest.",
    discard: "Verwerfen",
    discardLabel: "{name} verwerfen",
    backup: "Als Sicherungs-Branch pushen und entfernen",
    backupNow: "Jetzt sichern",
    backupLabel: "{name} als Sicherungs-Branch pushen und entfernen",
    confirmDiscard: "{name} endgültig verwerfen? Die ungesicherte Arbeit geht verloren.",
    confirmDiscardAction: "Endgültig verwerfen",
    cancel: "Abbrechen",
    queued: "Beauftragt – der Dispatcher erledigt es in wenigen Sekunden.",
    failed: "Konnte nicht beauftragt werden: {message}",
    cleanUp: "Jetzt aufräumen",
    cleanUpQueued: "Aufräumrunde beauftragt.",
    diskLow: "Wenig Speicherplatz",
    diskLowWorkers: "Neue Worker warten, weil wenig Speicherplatz frei ist.",
    diskCleaningWorkers:
      "Neue Worker warten, bis die automatische Aufräumung genug Platz geschaffen hat.",
  },
  en: {
    clean: "Cleaned up",
    leftovers: { one: "{count} leftover", other: "{count} leftovers" },
    intro:
      "Gitoodo saves the unsaved work of finished workers and orphaned folders as a backup branch after an hour and then cleans up. Only what waits for that or cannot be saved stays here, each with its reason.",
    boardTitle: "Leftovers",
    holdsOrphan: "Orphaned folder without a git link",
    holdsOrphanFiles: {
      one: "Holds {count} file that is saved nowhere",
      other: "Holds {count} files that are saved nowhere",
    },
    holdsCommits: {
      one: "{count} unsaved commit",
      other: "{count} unsaved commits",
    },
    holdsDirty: "uncommitted changes",
    holdsUnsaved: "Unsaved work",
    branch: "Branch {branch}",
    onHost: "on {host}",
    reported: "reported {age}",
    backupAt: "Backup at {time}",
    backupNext: "Backup in the next round",
    autoLine: {
      one: "{count} leftover is saved automatically by {time}",
      other: "{count} leftovers are saved automatically by {time}",
    },
    autoLineNext: {
      one: "{count} leftover is saved automatically in the next round",
      other: "{count} leftovers are saved automatically in the next round",
    },
    decideIntro:
      "Gitoodo cannot save these leftovers by itself. Decide what happens to them; each says why.",
    blockedNotGit:
      "Cannot be saved: not a git folder. Take what you need from it, then discard it.",
    blockedUnreadable:
      "Cannot be saved: its contents cannot be read. Check the folder's permissions or discard it.",
    blockedRepoUnknown:
      "Cannot be saved: the repository is no longer in Gitoodo. Add it again or discard the leftover.",
    blockedNoBranch: "Cannot be saved: no branch. Save the work yourself or discard it.",
    blockedFailed:
      "Saving failed; Gitoodo tries again every round. Check access to the repository or discard the leftover.",
    discard: "Discard",
    discardLabel: "Discard {name}",
    backup: "Push as backup branch and remove",
    backupNow: "Back up now",
    backupLabel: "Push as backup branch and remove: {name}",
    confirmDiscard: "Discard {name} for good? The unsaved work will be lost.",
    confirmDiscardAction: "Discard for good",
    cancel: "Cancel",
    queued: "Requested – the dispatcher does it within a few seconds.",
    failed: "Could not be requested: {message}",
    cleanUp: "Clean up now",
    cleanUpQueued: "Cleanup round requested.",
    diskLow: "Low disk space",
    diskLowWorkers: "New workers wait because disk space is low.",
    diskCleaningWorkers: "New workers wait until the automatic cleanup has made enough room.",
  },
});

type Texts = Translation["hygiene"];

export const hygieneZhHans: Texts = {
  clean: "已清理",
  leftovers: { other: "{count} 个残留" },
  intro:
    "已结束的 Worker 和孤立文件夹中未保存的工作，Gitoodo 会在一小时后自动保存为备份分支，然后清理。这里只留下等待保存或无法保存的内容，并注明原因。",
  boardTitle: "残留",
  holdsOrphan: "没有 Git 关联的孤立文件夹",
  holdsOrphanFiles: { other: "包含 {count} 个未在任何地方保存的文件" },
  holdsCommits: { other: "{count} 个未保存的提交" },
  holdsDirty: "未提交的更改",
  holdsUnsaved: "未保存的工作",
  branch: "分支 {branch}",
  onHost: "在 {host} 上",
  reported: "报告于{age}",
  backupAt: "将于 {time} 保存",
  backupNext: "将在下一轮保存",
  autoLine: { other: "{count} 个残留将在 {time} 前自动保存" },
  autoLineNext: { other: "{count} 个残留将在下一轮自动保存" },
  decideIntro: "Gitoodo 无法自行保存这些残留。请决定如何处理，每项都注明了原因。",
  blockedNotGit: "无法保存：不是 Git 文件夹。取出你需要的内容，然后丢弃它。",
  blockedUnreadable: "无法保存：无法读取其内容。请检查文件夹的访问权限或丢弃它。",
  blockedRepoUnknown: "无法保存：该 Repo 已不在 Gitoodo 中。请重新添加或丢弃此残留。",
  blockedNoBranch: "无法保存：没有分支。请自行保存这些工作或丢弃它们。",
  blockedFailed: "保存失败，Gitoodo 会在每一轮重试。请检查对 Repo 的访问权限或丢弃此残留。",
  discard: "丢弃",
  discardLabel: "丢弃 {name}",
  backup: "推送为备份分支并移除",
  backupNow: "立即备份",
  backupLabel: "将 {name} 推送为备份分支并移除",
  confirmDiscard: "永久丢弃 {name}？未保存的工作将会丢失。",
  confirmDiscardAction: "永久丢弃",
  cancel: "取消",
  queued: "已提交 – 调度器会在几秒内完成。",
  failed: "无法提交：{message}",
  cleanUp: "立即清理",
  cleanUpQueued: "已请求清理。",
  diskLow: "磁盘空间不足",
  diskLowWorkers: "磁盘空间不足，新的 Worker 在等待。",
  diskCleaningWorkers: "新的 Worker 在等待，直到自动清理腾出足够空间。",
};

export const hygieneHi: Texts = {
  clean: "साफ़ है",
  leftovers: { one: "{count} बचा हुआ काम", other: "{count} बचे हुए काम" },
  intro:
    "समाप्त वर्करों और अनाथ फ़ोल्डरों का बिना सहेजा काम Gitoodo एक घंटे बाद खुद बैकअप ब्रांच के रूप में सहेजता है और फिर सफ़ाई करता है। यहाँ सिर्फ़ वही रहता है जो इसकी प्रतीक्षा में है या सहेजा नहीं जा सकता, हर एक के कारण के साथ।",
  boardTitle: "बचे हुए काम",
  holdsOrphan: "बिना Git लिंक वाला अनाथ फ़ोल्डर",
  holdsOrphanFiles: {
    one: "इसमें {count} फ़ाइल है जो कहीं सहेजी नहीं गई",
    other: "इसमें {count} फ़ाइलें हैं जो कहीं सहेजी नहीं गईं",
  },
  holdsCommits: {
    one: "{count} बिना सहेजा कमिट",
    other: "{count} बिना सहेजे कमिट",
  },
  holdsDirty: "बिना कमिट किए बदलाव",
  holdsUnsaved: "बिना सहेजा काम",
  branch: "ब्रांच {branch}",
  onHost: "{host} पर",
  reported: "{age} बताया गया",
  backupAt: "{time} पर सहेजा जाएगा",
  backupNext: "अगले दौर में सहेजा जाएगा",
  autoLine: {
    one: "{count} बचा हुआ काम {time} तक अपने आप सहेजा जाएगा",
    other: "{count} बचे हुए काम {time} तक अपने आप सहेजे जाएँगे",
  },
  autoLineNext: {
    one: "{count} बचा हुआ काम अगले दौर में अपने आप सहेजा जाएगा",
    other: "{count} बचे हुए काम अगले दौर में अपने आप सहेजे जाएँगे",
  },
  decideIntro:
    "Gitoodo इन बचे हुए कामों को खुद नहीं सहेज सकता। तय करें कि इनका क्या करना है; हर एक के साथ कारण लिखा है।",
  blockedNotGit:
    "सहेजा नहीं जा सकता: Git फ़ोल्डर नहीं है। इसमें से जो चाहिए ले लें, फिर इसे छोड़ दें।",
  blockedUnreadable:
    "सहेजा नहीं जा सकता: सामग्री पढ़ी नहीं जा सकती। फ़ोल्डर की अनुमतियाँ जाँचें या इसे छोड़ दें।",
  blockedRepoUnknown:
    "सहेजा नहीं जा सकता: रिपॉज़िटरी अब Gitoodo में नहीं है। इसे फिर से जोड़ें या बचा हुआ काम छोड़ दें।",
  blockedNoBranch: "सहेजा नहीं जा सकता: कोई ब्रांच नहीं। काम खुद सहेजें या उसे छोड़ दें।",
  blockedFailed:
    "सहेजना विफल रहा, Gitoodo हर दौर में फिर कोशिश करता है। रिपॉज़िटरी तक पहुँच जाँचें या बचा हुआ काम छोड़ दें।",
  discard: "छोड़ें",
  discardLabel: "{name} छोड़ें",
  backup: "बैकअप ब्रांच के रूप में पुश करें और हटाएँ",
  backupNow: "अभी सहेजें",
  backupLabel: "{name} को बैकअप ब्रांच के रूप में पुश करें और हटाएँ",
  confirmDiscard: "{name} को हमेशा के लिए छोड़ें? बिना सहेजा काम खो जाएगा।",
  confirmDiscardAction: "हमेशा के लिए छोड़ें",
  cancel: "रद्द करें",
  queued: "अनुरोध भेजा गया – डिस्पैचर कुछ सेकंड में इसे कर देगा।",
  failed: "अनुरोध नहीं भेजा जा सका: {message}",
  cleanUp: "अभी साफ़ करें",
  cleanUpQueued: "सफ़ाई का अनुरोध भेजा गया।",
  diskLow: "डिस्क में कम जगह",
  diskLowWorkers: "डिस्क में कम जगह होने से नए वर्कर इंतज़ार कर रहे हैं।",
  diskCleaningWorkers: "अपने-आप सफ़ाई से पर्याप्त जगह बनने तक नए वर्कर इंतज़ार कर रहे हैं।",
};

export const hygieneEs: Texts = {
  clean: "Limpio",
  leftovers: {
    one: "{count} resto",
    many: "{count} restos",
    other: "{count} restos",
  },
  intro:
    "Gitoodo guarda el trabajo sin guardar de workers terminados y carpetas huérfanas como rama de respaldo al cabo de una hora y después limpia. Aquí solo queda lo que espera a eso o no se puede guardar, cada uno con su motivo.",
  boardTitle: "Restos",
  holdsOrphan: "Carpeta huérfana sin vínculo git",
  holdsOrphanFiles: {
    one: "Contiene {count} archivo que no está guardado en ningún sitio",
    many: "Contiene {count} archivos que no están guardados en ningún sitio",
    other: "Contiene {count} archivos que no están guardados en ningún sitio",
  },
  holdsCommits: {
    one: "{count} commit sin guardar",
    many: "{count} commits sin guardar",
    other: "{count} commits sin guardar",
  },
  holdsDirty: "cambios sin confirmar",
  holdsUnsaved: "Trabajo sin guardar",
  branch: "Rama {branch}",
  onHost: "en {host}",
  reported: "notificado {age}",
  backupAt: "Se guarda a las {time}",
  backupNext: "Se guarda en la próxima ronda",
  autoLine: {
    one: "{count} resto se guarda automáticamente antes de las {time}",
    many: "{count} restos se guardan automáticamente antes de las {time}",
    other: "{count} restos se guardan automáticamente antes de las {time}",
  },
  autoLineNext: {
    one: "{count} resto se guarda automáticamente en la próxima ronda",
    many: "{count} restos se guardan automáticamente en la próxima ronda",
    other: "{count} restos se guardan automáticamente en la próxima ronda",
  },
  decideIntro:
    "Gitoodo no puede guardar estos restos por sí solo. Decide qué hacer con ellos; cada uno indica el motivo.",
  blockedNotGit:
    "No se puede guardar: no es una carpeta git. Toma lo que necesites y luego descártala.",
  blockedUnreadable:
    "No se puede guardar: no se puede leer su contenido. Revisa los permisos de la carpeta o descártala.",
  blockedRepoUnknown:
    "No se puede guardar: el repositorio ya no está en Gitoodo. Vuelve a añadirlo o descarta el resto.",
  blockedNoBranch: "No se puede guardar: no hay rama. Guarda el trabajo tú o descártalo.",
  blockedFailed:
    "No se pudo guardar; Gitoodo lo reintenta en cada ronda. Revisa el acceso al repositorio o descarta el resto.",
  discard: "Descartar",
  discardLabel: "Descartar {name}",
  backup: "Subir como rama de respaldo y quitar",
  backupNow: "Guardar ahora",
  backupLabel: "Subir como rama de respaldo y quitar: {name}",
  confirmDiscard: "¿Descartar {name} para siempre? El trabajo sin guardar se perderá.",
  confirmDiscardAction: "Descartar para siempre",
  cancel: "Cancelar",
  queued: "Solicitado: el dispatcher lo hace en unos segundos.",
  failed: "No se pudo solicitar: {message}",
  cleanUp: "Limpiar ahora",
  cleanUpQueued: "Ronda de limpieza solicitada.",
  diskLow: "Poco espacio en disco",
  diskLowWorkers: "Los workers nuevos esperan porque queda poco espacio en disco.",
  diskCleaningWorkers:
    "Los workers nuevos esperan hasta que la limpieza automática haga sitio suficiente.",
};

export const hygieneAr: Texts = {
  clean: "تم التنظيف",
  leftovers: {
    zero: "لا بقايا",
    one: "بقية واحدة",
    two: "بقيتان",
    few: "{count} بقايا",
    many: "{count} بقية",
    other: "{count} بقية",
  },
  intro:
    "يحفظ Gitoodo العمل غير المحفوظ للعمّال المنتهين والمجلدات اليتيمة كفرع احتياطي بعد ساعة، ثم ينظّف. لا يبقى هنا إلا ما ينتظر ذلك أو لا يمكن حفظه، مع سببه.",
  boardTitle: "البقايا",
  holdsOrphan: "مجلد يتيم بلا ربط git",
  holdsOrphanFiles: {
    zero: "لا يحتوي ملفات غير محفوظة",
    one: "يحتوي ملفًا واحدًا غير محفوظ في أي مكان",
    two: "يحتوي ملفين غير محفوظين في أي مكان",
    few: "يحتوي {count} ملفات غير محفوظة في أي مكان",
    many: "يحتوي {count} ملفًا غير محفوظ في أي مكان",
    other: "يحتوي {count} ملف غير محفوظ في أي مكان",
  },
  holdsCommits: {
    zero: "لا إيداعات غير محفوظة",
    one: "إيداع واحد غير محفوظ",
    two: "إيداعان غير محفوظين",
    few: "{count} إيداعات غير محفوظة",
    many: "{count} إيداعًا غير محفوظ",
    other: "{count} إيداع غير محفوظ",
  },
  holdsDirty: "تغييرات غير مودعة",
  holdsUnsaved: "عمل غير محفوظ",
  branch: "الفرع {branch}",
  onHost: "على {host}",
  reported: "أُبلغ عنه {age}",
  backupAt: "يُحفظ عند {time}",
  backupNext: "يُحفظ في الجولة التالية",
  autoLine: {
    zero: "لا بقايا تُحفظ تلقائيًا قبل {time}",
    one: "بقية واحدة تُحفظ تلقائيًا قبل {time}",
    two: "بقيتان تُحفظان تلقائيًا قبل {time}",
    few: "{count} بقايا تُحفظ تلقائيًا قبل {time}",
    many: "{count} بقية تُحفظ تلقائيًا قبل {time}",
    other: "{count} بقية تُحفظ تلقائيًا قبل {time}",
  },
  autoLineNext: {
    zero: "لا بقايا تُحفظ تلقائيًا في الجولة التالية",
    one: "بقية واحدة تُحفظ تلقائيًا في الجولة التالية",
    two: "بقيتان تُحفظان تلقائيًا في الجولة التالية",
    few: "{count} بقايا تُحفظ تلقائيًا في الجولة التالية",
    many: "{count} بقية تُحفظ تلقائيًا في الجولة التالية",
    other: "{count} بقية تُحفظ تلقائيًا في الجولة التالية",
  },
  decideIntro: "لا يستطيع Gitoodo حفظ هذه البقايا بنفسه. قرّر ما يحدث لها؛ كلٌّ منها يذكر السبب.",
  blockedNotGit: "لا يمكن حفظه: ليس مجلد git. خذ منه ما تحتاجه ثم تجاهله.",
  blockedUnreadable: "لا يمكن حفظه: تعذّرت قراءة محتواه. تحقّق من أذونات المجلد أو تجاهله.",
  blockedRepoUnknown: "لا يمكن حفظه: المستودع لم يعد في Gitoodo. أضفه من جديد أو تجاهل البقايا.",
  blockedNoBranch: "لا يمكن حفظه: لا يوجد فرع. احفظ العمل بنفسك أو تجاهله.",
  blockedFailed:
    "فشل الحفظ، ويعيد Gitoodo المحاولة في كل جولة. تحقّق من الوصول إلى المستودع أو تجاهل البقايا.",
  discard: "تجاهل",
  discardLabel: "تجاهل {name}",
  backup: "دفع كفرع احتياطي ثم إزالة",
  backupNow: "احفظ الآن",
  backupLabel: "دفع كفرع احتياطي ثم إزالة: {name}",
  confirmDiscard: "تجاهل {name} نهائيًا؟ سيضيع العمل غير المحفوظ.",
  confirmDiscardAction: "تجاهل نهائيًا",
  cancel: "إلغاء",
  queued: "تم الطلب – سينفّذه المُرسِل خلال ثوانٍ.",
  failed: "تعذّر الطلب: {message}",
  cleanUp: "نظّف الآن",
  cleanUpQueued: "طُلبت جولة تنظيف.",
  diskLow: "مساحة القرص منخفضة",
  diskLowWorkers: "ينتظر العمّال الجدد لأن مساحة القرص منخفضة.",
  diskCleaningWorkers: "ينتظر العمّال الجدد حتى يُفسح التنظيف التلقائي مساحة كافية.",
};
