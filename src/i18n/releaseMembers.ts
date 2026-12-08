import type { Translation } from "./catalogue";
import { defineMessages } from "./define";

/**
 * Release membership (#1530): the release chip on an issue row, "Release ändern …", the
 * dependencies that join with an issue (#1824) and the few that stay outside the release (another
 * repo, taken out by hand), shown under their member and left out of the counts.
 */
export const releaseMembers = defineMessages({
  de: {
    chipFor: "{item} ist im Release {title}. Release öffnen",
    chipHint: "Im Release {title} – öffnen",
    change: "Release ändern …",
    changeFor: "Release ändern: {item}",
    pulledOf: "gehört zu #{number} · nicht im Release",
    pulledLoose: "mitgezogen · nicht im Release",
    outside: "+{count} nicht im Release",
    taken: {
      one: "{count} Issue ist jetzt im Release {title}.",
      other: "{count} Issues sind jetzt im Release {title}.",
    },
    foreignOf: "gehört zu #{number} · anderes Repo ({repo}) · nicht im Release",
    joining: {
      one: "+ {count} Abhängigkeit (Teilaufgabe oder Blocker) kommt mit",
      other: "+ {count} Abhängigkeiten (Teilaufgaben und Blocker) kommen mit",
    },
    lateFor: "wartet auf #{number} aus {release}",
    lateNone: "wartet auf #{number} (in keinem Release)",
    bring: "In dieses Release holen",
    following: {
      one: "+ {count} Issue, das darauf wartet, geht mit: {list}",
      other: "+ {count} Issues, die darauf warten, gehen mit: {list}",
    },
    waitedFor: "Im Release wartet {list} darauf und kann ohne dieses Issue nicht fertig werden.",
    countsHint:
      "Gezählt werden alle Issues im Release, ihre Teilaufgaben und Blocker eingeschlossen.",
  },
  en: {
    chipFor: "{item} is in release {title}. Open the release",
    chipHint: "In release {title} – open",
    change: "Change release …",
    changeFor: "Change release: {item}",
    pulledOf: "belongs to #{number} · not in the release",
    pulledLoose: "pulled in · not in the release",
    outside: "+{count} not in the release",
    taken: {
      one: "{count} issue is now in release {title}.",
      other: "{count} issues are now in release {title}.",
    },
    foreignOf: "belongs to #{number} · other repo ({repo}) · not in the release",
    joining: {
      one: "+ {count} dependency (sub-task or blocker) comes along",
      other: "+ {count} dependencies (sub-tasks and blockers) come along",
    },
    lateFor: "Waiting for #{number} from {release}",
    lateNone: "Waiting for #{number} (in no release)",
    bring: "Bring into this release",
    following: {
      one: "+ {count} issue waiting for it goes along: {list}",
      other: "+ {count} issues waiting for it go along: {list}",
    },
    waitedFor: "In the release, {list} waits for it and cannot be done without this issue.",
    countsHint: "All issues in the release count, their sub-tasks and blockers included.",
  },
});

type Texts = Translation["releaseMembers"];

export const releaseMembersZhHans: Texts = {
  chipFor: "{item} 属于版本 {title}。打开该版本",
  chipHint: "属于版本 {title}——打开",
  change: "更改版本 …",
  changeFor: "更改版本：{item}",
  pulledOf: "属于 #{number} · 不在版本中",
  pulledLoose: "被带入 · 不在版本中",
  outside: "+{count} 不在版本中",
  taken: { other: "{count} 个 Issue 现已在版本 {title} 中。" },
  foreignOf: "属于 #{number} · 其他 Repo（{repo}） · 不在版本中",
  joining: { other: "+ {count} 个依赖（子任务和阻塞项）随之加入" },
  lateFor: "等待 {release} 中的 #{number}",
  lateNone: "等待 #{number}（不在任何版本中）",
  bring: "移入此版本",
  following: { other: "+ {count} 个等待它的 Issue 随之移动：{list}" },
  waitedFor: "版本中的 {list} 在等待它，没有这个 Issue 就无法完成。",
  countsHint: "统计版本中的所有 Issue，包括其子任务和阻塞项。",
};

export const releaseMembersHi: Texts = {
  chipFor: "{item} रिलीज़ {title} में है। रिलीज़ खोलें",
  chipHint: "रिलीज़ {title} में – खोलें",
  change: "रिलीज़ बदलें …",
  changeFor: "रिलीज़ बदलें: {item}",
  pulledOf: "#{number} का हिस्सा · रिलीज़ में नहीं",
  pulledLoose: "साथ खींचा गया · रिलीज़ में नहीं",
  outside: "+{count} रिलीज़ में नहीं",
  taken: {
    one: "{count} इश्यू अब रिलीज़ {title} में है।",
    other: "{count} इश्यू अब रिलीज़ {title} में हैं।",
  },
  foreignOf: "#{number} का हिस्सा · दूसरी रिपॉज़िटरी ({repo}) · रिलीज़ में नहीं",
  joining: {
    one: "+ {count} निर्भरता (उप-कार्य या अवरोधक) साथ आती है",
    other: "+ {count} निर्भरताएँ (उप-कार्य और अवरोधक) साथ आती हैं",
  },
  lateFor: "{release} की #{number} की प्रतीक्षा है",
  lateNone: "#{number} की प्रतीक्षा है (किसी रिलीज़ में नहीं)",
  bring: "इस रिलीज़ में लाएँ",
  following: {
    one: "+ {count} इश्यू जो इसका इंतज़ार करता है, साथ जाता है: {list}",
    other: "+ {count} इश्यू जो इसका इंतज़ार करते हैं, साथ जाते हैं: {list}",
  },
  waitedFor: "रिलीज़ में {list} इसका इंतज़ार करता है और इस इश्यू के बिना पूरा नहीं हो सकता।",
  countsHint: "रिलीज़ के सभी इश्यू गिने जाते हैं, उनके उप-कार्य और अवरोधक भी।",
};

export const releaseMembersEs: Texts = {
  chipFor: "{item} está en la versión {title}. Abrir la versión",
  chipHint: "En la versión {title}: abrir",
  change: "Cambiar versión …",
  changeFor: "Cambiar versión: {item}",
  pulledOf: "pertenece a #{number} · no está en la versión",
  pulledLoose: "arrastrado · no está en la versión",
  outside: "+{count} fuera de la versión",
  taken: {
    one: "{count} issue está ahora en la versión {title}.",
    many: "{count} issues están ahora en la versión {title}.",
    other: "{count} issues están ahora en la versión {title}.",
  },
  foreignOf: "pertenece a #{number} · otro repositorio ({repo}) · no está en la versión",
  joining: {
    one: "+ {count} dependencia (subtarea o bloqueo) se añade también",
    many: "+ {count} dependencias (subtareas y bloqueos) se añaden también",
    other: "+ {count} dependencias (subtareas y bloqueos) se añaden también",
  },
  lateFor: "Espera a #{number} de {release}",
  lateNone: "Espera a #{number} (sin versión)",
  bring: "Traer a esta versión",
  following: {
    one: "+ {count} issue que espera por él lo acompaña: {list}",
    many: "+ {count} issues que esperan por él lo acompañan: {list}",
    other: "+ {count} issues que esperan por él lo acompañan: {list}",
  },
  waitedFor: "En la versión, {list} espera por él y no puede terminarse sin este issue.",
  countsHint: "Cuentan todos los issues de la versión, incluidas sus subtareas y bloqueos.",
};

export const releaseMembersAr: Texts = {
  chipFor: "{item} ضمن الإصدار {title}. افتح الإصدار",
  chipHint: "ضمن الإصدار {title} – افتح",
  change: "تغيير الإصدار …",
  changeFor: "تغيير الإصدار: {item}",
  pulledOf: "يتبع #{number} · ليس ضمن الإصدار",
  pulledLoose: "مسحوب معه · ليس ضمن الإصدار",
  outside: "+{count} خارج الإصدار",
  taken: {
    zero: "لم تُضف أي مشكلة إلى الإصدار {title}.",
    one: "أصبحت مشكلة واحدة ضمن الإصدار {title}.",
    two: "أصبحت مشكلتان ضمن الإصدار {title}.",
    few: "أصبحت {count} مشكلات ضمن الإصدار {title}.",
    many: "أصبحت {count} مشكلة ضمن الإصدار {title}.",
    other: "أصبحت {count} مشكلة ضمن الإصدار {title}.",
  },
  foreignOf: "يتبع #{number} · مستودع آخر ({repo}) · ليس ضمن الإصدار",
  joining: {
    zero: "لا تنضم أي تبعية",
    one: "+ تبعية واحدة (مهمة فرعية أو عائق) تنضم معه",
    two: "+ تبعيتان (مهمة فرعية أو عائق) تنضمان معه",
    few: "+ {count} تبعيات (مهام فرعية وعوائق) تنضم معه",
    many: "+ {count} تبعية (مهام فرعية وعوائق) تنضم معه",
    other: "+ {count} تبعية (مهام فرعية وعوائق) تنضم معه",
  },
  lateFor: "ينتظر #{number} من {release}",
  lateNone: "ينتظر #{number} (ليس في أي إصدار)",
  bring: "نقل إلى هذا الإصدار",
  following: {
    zero: "لا تنتقل أي مشكلة معه",
    one: "+ مشكلة واحدة تنتظره تنتقل معه: {list}",
    two: "+ مشكلتان تنتظرانه تنتقلان معه: {list}",
    few: "+ {count} مشكلات تنتظره تنتقل معه: {list}",
    many: "+ {count} مشكلة تنتظره تنتقل معه: {list}",
    other: "+ {count} مشكلة تنتظره تنتقل معه: {list}",
  },
  waitedFor: "في الإصدار، {list} ينتظره ولا يمكن إنجازه دون هذه المشكلة.",
  countsHint: "تُحسب كل مشكلات الإصدار، بما فيها مهامها الفرعية وعوائقها.",
};
