// Direct mode skips the work-repo choice and has no workers: its texts must not promise either (#1373).
import { describe, expect, it } from "vitest";
import { LANGS, tFor, type Lang } from "../../i18n";
import { notifyTextKeys, reposTextKey } from "./modeTexts";

/** How each language names a worker or announces the next choice in the orchestrator texts. */
const ORCHESTRATOR_ONLY: Readonly<Record<Lang, readonly RegExp[]>> = {
  de: [/worker/i, /gleich danach/i],
  en: [/worker/i, /right after/i],
  "zh-Hans": [/worker/i, /接下来再选/],
  hi: [/वर्कर/, /ठीक बाद/],
  es: [/worker/i, /justo después/i],
  ar: [/عامل/, /العمّال/, /بعد ذلك مباشرة/],
};

function directTexts(language: Lang): string[] {
  const notify = notifyTextKeys("direct");
  return [reposTextKey("direct", 1), notify.text, notify.panel].map((key) => tFor(language, key));
}

describe("onboarding texts in direct mode", () => {
  it.each(LANGS)("announce no work-repo step and name no worker (%s)", (language) => {
    for (const text of directTexts(language)) {
      for (const word of ORCHESTRATOR_ONLY[language]) expect(text).not.toMatch(word);
    }
  });

  it.each(LANGS)("the orchestrator texts still do (%s), so the check has teeth", (language) => {
    const notify = notifyTextKeys("orchestrator");
    const texts = [reposTextKey("orchestrator", 1), notify.text, notify.panel].map((key) =>
      tFor(language, key),
    );
    for (const text of texts) {
      expect(ORCHESTRATOR_ONLY[language].some((word) => word.test(text))).toBe(true);
    }
  });

  it("keeps the no-account text in both modes", () => {
    expect(reposTextKey("direct", 0)).toBe("onboarding.reposNone");
    expect(reposTextKey("orchestrator", 0)).toBe("onboarding.reposNone");
  });
});
