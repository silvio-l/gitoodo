// The native app's permission texts on iOS (#1894): the system shows NSCameraUsageDescription and
// NSLocalNetworkUsageDescription from `<lang>.lproj/InfoPlist.strings` in the phone's language.
// They must say what src/i18n/mobile.ts says (`cameraUsage`, `localNetworkUsage`) in every
// language. The same goes for the words of a push (#1898): `push-texts/<lang>.lproj/
// Localizable.strings`, which the relay's alert names (`loc-key`) and the notification extension
// uses, and Android's `values-<lang>/push_strings.xml` for the push service (PushService.kt).
// GITOODO_WRITE_PERMISSION_TEXTS=1 writes the files from the texts.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import { LANGS, type Lang } from "./define";
import { mobile, mobileAr, mobileEs, mobileHi, mobileZhHans } from "./mobile";

const app = fileURLToPath(
  new URL("../../src-mobile/gen/apple/gitoodo-mobile_iOS", import.meta.url),
);
const pushTexts = fileURLToPath(new URL("../../src-mobile/gen/apple/push-texts", import.meta.url));
const androidRes = fileURLToPath(
  new URL("../../src-mobile/gen/android/app/src/main/res", import.meta.url),
);
const project = fileURLToPath(new URL("../../src-mobile/gen/apple/project.yml", import.meta.url));

const TABLES = {
  de: mobile.de,
  en: mobile.en,
  "zh-Hans": mobileZhHans,
  hi: mobileHi,
  es: mobileEs,
  ar: mobileAr,
} satisfies Record<Lang, unknown>;

const quote = (text: string) => `"${text.replaceAll("\\", "\\\\").replaceAll('"', '\\"')}"`;

function strings(lang: Lang): string {
  const texts = TABLES[lang];
  return [
    "/* Generated from src/i18n/mobile.ts by src/i18n/mobilePermissions.test.ts. */",
    `NSCameraUsageDescription = ${quote(texts.cameraUsage)};`,
    `NSLocalNetworkUsageDescription = ${quote(texts.localNetworkUsage)};`,
    "",
  ].join("\n");
}

const file = (lang: Lang) => `${app}/${lang}.lproj/InfoPlist.strings`;

function pushStrings(lang: Lang): string {
  const texts = TABLES[lang];
  return [
    "/* Generated from src/i18n/mobile.ts by src/i18n/mobilePermissions.test.ts. */",
    `GITOODO_PUSH_TITLE = "Gitoodo";`,
    `GITOODO_PUSH_QUESTION = ${quote(texts.notifyQuestion)};`,
    `GITOODO_PUSH_APPROVAL = ${quote(texts.notifyApproval)};`,
    `GITOODO_PUSH_MANY = ${quote(texts.notifyMany.replace("{count}", "%ld"))};`,
    "",
  ].join("\n");
}

const pushFile = (lang: Lang) => `${pushTexts}/${lang}.lproj/Localizable.strings`;

const ANDROID_FOLDERS: Record<Lang, string> = {
  de: "values-de",
  en: "values",
  "zh-Hans": "values-b+zh+Hans",
  hi: "values-hi",
  es: "values-es",
  ar: "values-ar",
};

const xml = (text: string) =>
  text
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll("'", "\\'")
    .replaceAll('"', '\\"');

function androidStrings(lang: Lang): string {
  const texts = TABLES[lang];
  const line = (name: string, text: string) => `    <string name="${name}">${xml(text)}</string>`;
  return [
    '<?xml version="1.0" encoding="utf-8"?>',
    "<!-- Generated from src/i18n/mobile.ts by src/i18n/mobilePermissions.test.ts: the push service's words (PushService.kt). -->",
    "<resources>",
    line("push_channel", texts.notifyChannel),
    line("push_channel_hint", texts.notifyChannelHint),
    line("push_question", texts.notifyQuestion),
    line("push_approval", texts.notifyApproval),
    line("push_many", texts.notifyMany.replace("{count}", "%1$d")),
    "</resources>",
    "",
  ].join("\n");
}

const androidFile = (lang: Lang) => `${androidRes}/${ANDROID_FOLDERS[lang]}/push_strings.xml`;

if (process.env["GITOODO_WRITE_PERMISSION_TEXTS"] === "1") {
  for (const lang of LANGS) {
    mkdirSync(`${app}/${lang}.lproj`, { recursive: true });
    writeFileSync(file(lang), strings(lang));
    mkdirSync(`${pushTexts}/${lang}.lproj`, { recursive: true });
    writeFileSync(pushFile(lang), pushStrings(lang));
    writeFileSync(androidFile(lang), androidStrings(lang));
  }
}

describe("native app permission texts", () => {
  it.each([...LANGS])("%s.lproj says what the texts say", (lang) => {
    expect(existsSync(file(lang))).toBe(true);
    expect(readFileSync(file(lang), "utf8")).toBe(strings(lang));
  });

  it.each([...LANGS])("%s push texts say what the texts say", (lang) => {
    expect(readFileSync(pushFile(lang), "utf8")).toBe(pushStrings(lang));
    expect(readFileSync(androidFile(lang), "utf8")).toBe(androidStrings(lang));
  });

  it("names every language and the English texts in the project", () => {
    const yml = readFileSync(project, "utf8");
    expect(yml).toContain(`CFBundleLocalizations: [${LANGS.join(", ")}]`);
    expect(yml).toContain(`NSCameraUsageDescription: ${mobile.en.cameraUsage}`);
    expect(yml).toContain(`NSLocalNetworkUsageDescription: ${mobile.en.localNetworkUsage}`);
  });
});
