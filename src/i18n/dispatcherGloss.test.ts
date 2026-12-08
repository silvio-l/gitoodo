// #1120: the onboarding's setup step is where a new user first meets the dispatcher. Its text
// says what the dispatcher does at that first mention, and the setup list glosses the classifier
// and the dispatcher by what each one does, not both as "(background service)".
import { describe, expect, it } from "vitest";

import { LANGS } from "./define";
import { tables } from "./index";

/** The dispatcher's name per language, as the setup list names it. */
function dispatcherName(label: string): string {
  return label.replace(/\s*[(（].*$/, "").trim();
}

describe("the dispatcher is explained at first mention (#1120)", () => {
  it.each(LANGS)("%s explains the dispatcher in the setup text", (language) => {
    const t = tables[language].onboarding;
    const name = dispatcherName(t.setupDispatcher);
    const at = t.setupText.toLowerCase().indexOf(name.toLowerCase());
    expect(at, `${language}: setupText names the dispatcher "${name}"`).toBeGreaterThanOrEqual(0);
    const after = t.setupText.slice(at + name.length).trimStart();
    expect(after, `${language}: a gloss follows the dispatcher`).toMatch(/^[(（]/);
  });

  it.each(LANGS)("%s glosses classifier and dispatcher differently", (language) => {
    const t = tables[language].onboarding;
    const gloss = (label: string) => label.replace(/^[^(（]*/, "");
    expect(gloss(t.setupService)).not.toBe("");
    expect(gloss(t.setupService)).not.toBe(gloss(t.setupDispatcher));
  });
});
