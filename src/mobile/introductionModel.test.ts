import { describe, expect, it } from "vitest";

import { rememberIntroduction, shouldShowIntroduction } from "./introductionModel";

function installation() {
  const saved = new Map<string, string>();
  return {
    localStorage: {
      getItem: (key: string) => saved.get(key) ?? null,
      setItem: (key: string, value: string) => {
        saved.set(key, value);
      },
    },
  };
}

describe("phone introduction", () => {
  it("opens automatically only on the first native launch", () => {
    const phone = installation();
    expect(shouldShowIntroduction(false, false, false, phone)).toBe(false);
    expect(shouldShowIntroduction(true, false, false, phone)).toBe(true);
    rememberIntroduction(phone);
    expect(shouldShowIntroduction(true, false, false, phone)).toBe(false);
  });

  it("does not open again after updating or unpairing", () => {
    const phone = installation();
    rememberIntroduction(phone);
    expect(shouldShowIntroduction(true, true, false, phone)).toBe(false);
    expect(shouldShowIntroduction(true, false, false, phone)).toBe(false);
  });

  it("recognises existing users on the update that introduces the guide", () => {
    const pairedPhone = installation();
    expect(shouldShowIntroduction(true, true, false, pairedPhone)).toBe(false);
    rememberIntroduction(pairedPhone);
    expect(shouldShowIntroduction(true, false, false, pairedPhone)).toBe(false);
    expect(shouldShowIntroduction(true, false, true, installation())).toBe(false);
  });
});
