import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/** "Token ersetzen …": the compact dialog that swaps a stored account's token in place. */
export const replaceToken = defineMessages({
  de: {
    action: "Token ersetzen …",
    accountAction: "Token von {account} ersetzen …",
    title: "Token ersetzen",
    account: "{login} auf {host}",
    fieldLabel: "Neues Token",
    fieldHint: "Das bisherige Token bleibt gespeichert, bis Gitoodo das neue geprüft hat.",
    show: "Anzeigen",
    hide: "Verbergen",
    showLabel: "Token im Klartext anzeigen",
    create: "Token auf {host} erstellen",
    scopes: "Benötigte Berechtigungen",
    scopesText: "Setze beim Erstellen auf {forge} diese Rechte:",
    cancel: "Abbrechen",
    save: "Speichern",
    saving: "Wird geprüft …",
    saveAnyway: "Trotzdem speichern",
    done: "Fertig",
    otherUser:
      "Dieses Token gehört zu {login}, das Konto aber zu {expected}. Füge ein Token von {expected} ein; das bisherige bleibt gespeichert.",
    refused:
      "Diesem Token fehlen Rechte, ohne die Gitoodo nicht synchronisieren kann. Das bisherige bleibt gespeichert. Erstelle ein Token mit den markierten Rechten.",
    missing:
      "Das Token funktioniert, aber ihm fehlen Rechte zum Antworten oder Arbeiten (markiert). Speicherst du es trotzdem, bleiben diese Funktionen aus, bis ein Token sie erlaubt.",
    savedTitle: "Gespeichert",
    savedText:
      "Gitoodo nutzt ab jetzt das neue Token, auch in den Hintergrunddiensten. Das alte kannst du auf der Forge widerrufen.",
    savedMissing: "Die fehlenden Rechte bleiben am Konto markiert.",
  },
  en: {
    action: "Replace token …",
    accountAction: "Replace the token of {account} …",
    title: "Replace token",
    account: "{login} on {host}",
    fieldLabel: "New token",
    fieldHint: "The current token stays stored until Gitoodo has checked the new one.",
    show: "Show",
    hide: "Hide",
    showLabel: "Show the token in plain text",
    create: "Create token on {host}",
    scopes: "Required permissions",
    scopesText: "When you create it on {forge}, set these permissions:",
    cancel: "Cancel",
    save: "Save",
    saving: "Checking …",
    saveAnyway: "Save anyway",
    done: "Done",
    otherUser:
      "This token belongs to {login}, but the account is {expected}. Paste a token of {expected}; the current one stays stored.",
    refused:
      "This token lacks permissions Gitoodo cannot sync without. The current one stays stored. Create a token with the marked permissions.",
    missing:
      "The token works but lacks permissions for answering or working (marked). If you save it anyway, those features stay off until a token allows them.",
    savedTitle: "Saved",
    savedText:
      "Gitoodo uses the new token from now on, background services included. You can revoke the old one on the forge.",
    savedMissing: "The missing permissions stay marked on the account.",
  },
});

type Texts = Translation["replaceToken"];

export const replaceTokenZhHans: Texts = {
  action: "替换令牌 …",
  accountAction: "替换 {account} 的令牌 …",
  title: "替换令牌",
  account: "{host} 上的 {login}",
  fieldLabel: "新令牌",
  fieldHint: "在 Gitoodo 检查完新令牌之前，当前令牌会一直保存。",
  show: "显示",
  hide: "隐藏",
  showLabel: "以明文显示令牌",
  create: "在 {host} 上创建令牌",
  scopes: "所需权限",
  scopesText: "在 {forge} 上创建时，请设置以下权限：",
  cancel: "取消",
  save: "保存",
  saving: "正在检查 …",
  saveAnyway: "仍然保存",
  done: "完成",
  otherUser:
    "此令牌属于 {login}，但该账户是 {expected}。请粘贴 {expected} 的令牌；当前令牌保持保存。",
  refused: "此令牌缺少 Gitoodo 同步所必需的权限。当前令牌保持保存。请创建一个具有标记权限的令牌。",
  missing:
    "此令牌可用，但缺少回答或工作所需的权限（已标记）。如果仍然保存，这些功能会保持关闭，直到有令牌允许它们。",
  savedTitle: "已保存",
  savedText: "Gitoodo 从现在起使用新令牌，后台服务也一样。你可以在代码托管平台上撤销旧令牌。",
  savedMissing: "缺少的权限仍会在账户上标出。",
};

export const replaceTokenHi: Texts = {
  action: "टोकन बदलें …",
  accountAction: "{account} का टोकन बदलें …",
  title: "टोकन बदलें",
  account: "{host} पर {login}",
  fieldLabel: "नया टोकन",
  fieldHint: "जब तक Gitoodo नए टोकन की जाँच नहीं कर लेता, मौजूदा टोकन सहेजा रहता है।",
  show: "दिखाएँ",
  hide: "छिपाएँ",
  showLabel: "टोकन को सादे पाठ में दिखाएँ",
  create: "{host} पर टोकन बनाएँ",
  scopes: "आवश्यक अनुमतियाँ",
  scopesText: "{forge} पर बनाते समय ये अनुमतियाँ चुनें:",
  cancel: "रद्द करें",
  save: "सहेजें",
  saving: "जाँच हो रही है …",
  saveAnyway: "फिर भी सहेजें",
  done: "हो गया",
  otherUser:
    "यह टोकन {login} का है, लेकिन खाता {expected} का है। {expected} का टोकन चिपकाएँ; मौजूदा टोकन सहेजा रहता है।",
  refused:
    "इस टोकन में वे अनुमतियाँ नहीं हैं जिनके बिना Gitoodo सिंक नहीं कर सकता। मौजूदा टोकन सहेजा रहता है। चिह्नित अनुमतियों वाला टोकन बनाएँ।",
  missing:
    "टोकन काम करता है, पर इसमें उत्तर देने या काम करने की अनुमतियाँ नहीं हैं (चिह्नित)। फिर भी सहेजने पर ये सुविधाएँ तब तक बंद रहेंगी जब तक कोई टोकन इन्हें अनुमति न दे।",
  savedTitle: "सहेजा गया",
  savedText:
    "Gitoodo अब से नया टोकन इस्तेमाल करता है, बैकग्राउंड सेवाओं में भी। पुराना टोकन आप फ़ोर्ज पर रद्द कर सकते हैं।",
  savedMissing: "छूटी अनुमतियाँ खाते पर चिह्नित रहती हैं।",
};

export const replaceTokenEs: Texts = {
  action: "Reemplazar token …",
  accountAction: "Reemplazar el token de {account} …",
  title: "Reemplazar token",
  account: "{login} en {host}",
  fieldLabel: "Token nuevo",
  fieldHint: "El token actual sigue guardado hasta que Gitoodo haya comprobado el nuevo.",
  show: "Mostrar",
  hide: "Ocultar",
  showLabel: "Mostrar el token en texto claro",
  create: "Crear token en {host}",
  scopes: "Permisos necesarios",
  scopesText: "Al crearlo en {forge}, marca estos permisos:",
  cancel: "Cancelar",
  save: "Guardar",
  saving: "Comprobando …",
  saveAnyway: "Guardar de todos modos",
  done: "Listo",
  otherUser:
    "Este token pertenece a {login}, pero la cuenta es de {expected}. Pega un token de {expected}; el actual sigue guardado.",
  refused:
    "A este token le faltan permisos sin los que Gitoodo no puede sincronizar. El actual sigue guardado. Crea un token con los permisos marcados.",
  missing:
    "El token funciona, pero le faltan permisos para responder o trabajar (marcados). Si lo guardas de todos modos, esas funciones quedan desactivadas hasta que un token las permita.",
  savedTitle: "Guardado",
  savedText:
    "Gitoodo usa el token nuevo a partir de ahora, también en los servicios en segundo plano. Puedes revocar el anterior en la forja.",
  savedMissing: "Los permisos que faltan siguen marcados en la cuenta.",
};

export const replaceTokenAr: Texts = {
  action: "استبدال الرمز …",
  accountAction: "استبدال رمز {account} …",
  title: "استبدال الرمز",
  account: "{login} على {host}",
  fieldLabel: "الرمز الجديد",
  fieldHint: "يبقى الرمز الحالي محفوظًا حتى يتحقق Gitoodo من الرمز الجديد.",
  show: "إظهار",
  hide: "إخفاء",
  showLabel: "إظهار الرمز كنص واضح",
  create: "إنشاء رمز على {host}",
  scopes: "الصلاحيات المطلوبة",
  scopesText: "عند إنشائه على {forge} اختر هذه الصلاحيات:",
  cancel: "إلغاء",
  save: "حفظ",
  saving: "جارٍ التحقق …",
  saveAnyway: "حفظ على أي حال",
  done: "تم",
  otherUser:
    "هذا الرمز يخص {login}، لكن الحساب هو {expected}. الصق رمزًا يخص {expected}؛ يبقى الرمز الحالي محفوظًا.",
  refused:
    "تنقص هذا الرمز صلاحيات لا يستطيع Gitoodo المزامنة بدونها. يبقى الرمز الحالي محفوظًا. أنشئ رمزًا بالصلاحيات المحددة.",
  missing:
    "الرمز يعمل، لكن تنقصه صلاحيات الرد أو العمل (محددة). إذا حفظته على أي حال، تبقى هذه الميزات متوقفة حتى يسمح بها رمز.",
  savedTitle: "تم الحفظ",
  savedText:
    "يستخدم Gitoodo الرمز الجديد من الآن، وكذلك خدمات الخلفية. يمكنك إلغاء الرمز القديم على المنصة.",
  savedMissing: "تبقى الصلاحيات الناقصة محددة على الحساب.",
};
