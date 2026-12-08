// Language matching shared by the app (./index) and the landing page (site/): regional variants
// map to their language, Traditional Chinese and everything unsupported fall back to English.

import { LANGS, type Lang } from "./define";

/**
 * Maps one BCP 47 tag to a supported language: "es-MX" → "es", "zh-CN"/"zh-SG"/"zh-Hans" →
 * "zh-Hans". Traditional Chinese (Hant, TW, HK, MO) is not supported and gives null.
 */
export function matchLang(tag: string): Lang | null {
  const parts = tag.trim().toLowerCase().split(/[-_]/);
  const base = parts[0] ?? "";
  if (base === "zh") {
    const traditional = parts.some((p) => p === "hant" || p === "tw" || p === "hk" || p === "mo");
    return traditional ? null : "zh-Hans";
  }
  return LANGS.find((l) => l === base) ?? null;
}

/** First supported language among the system preferences, otherwise English. */
export function detectLang(languages: readonly string[]): Lang {
  for (const tag of languages) {
    const match = matchLang(tag);
    if (match !== null) return match;
  }
  return "en";
}
