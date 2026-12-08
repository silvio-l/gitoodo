import { describe, expect, it } from "vitest";

import { detectOs, redirectLang, suggestLang, tabTarget } from "./logic";

describe("detectOs", () => {
  it("recognises desktop systems", () => {
    expect(detectOs("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_5)")).toBe("mac");
    expect(detectOs("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")).toBe("windows");
    expect(detectOs("Mozilla/5.0 (X11; Linux x86_64)")).toBe("other");
  });

  it("treats phones and iPads as other", () => {
    expect(detectOs("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Mobile")).toBe("other");
    expect(detectOs("Mozilla/5.0 (Linux; Android 15) Mobile")).toBe("other");
    expect(detectOs("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)", 5)).toBe("other");
  });

  it("prefers Client Hints over the user agent string", () => {
    const frozen = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)";
    expect(detectOs(frozen, 0, { platform: "macOS", mobile: false })).toBe("mac");
    expect(detectOs(frozen, 0, { platform: "Windows", mobile: false })).toBe("windows");
    expect(detectOs(frozen, 0, { platform: "Linux", mobile: false })).toBe("other");
    expect(detectOs(frozen, 0, { platform: "Android", mobile: true })).toBe("other");
    // Without a platform the string decides.
    expect(detectOs(frozen, 0, { platform: "" })).toBe("windows");
  });
});

describe("redirectLang", () => {
  it("follows an explicit choice", () => {
    expect(redirectLang("ar")).toBe("ar");
    expect(redirectLang("zh-Hans")).toBe("zh-Hans");
    expect(redirectLang("en")).toBeNull();
  });

  it("never redirects without a choice", () => {
    expect(redirectLang(null)).toBeNull();
  });

  it("ignores an unknown stored value", () => {
    expect(redirectLang("fr")).toBeNull();
  });
});

describe("suggestLang", () => {
  it("offers the first supported browser language", () => {
    expect(suggestLang(null, ["es-MX", "en"])).toBe("es");
    expect(suggestLang(null, ["zh-CN"])).toBe("zh-Hans");
    expect(suggestLang(null, ["fr", "de-AT"])).toBe("de");
  });

  it("offers nothing for English or unsupported browsers", () => {
    expect(suggestLang(null, ["en-GB", "de"])).toBeNull();
    expect(suggestLang(null, ["zh-TW", "fr"])).toBeNull();
    expect(suggestLang(null, [])).toBeNull();
  });

  it("offers nothing after any choice, including a dismissed hint", () => {
    expect(suggestLang("en", ["de-DE"])).toBeNull();
    expect(suggestLang("de", ["de-DE"])).toBeNull();
    expect(suggestLang("fr", ["de-DE"])).toBeNull();
  });
});

describe("tabTarget", () => {
  // Three tabs: with only two, forwards and backwards land on the same one.
  it("moves to the previous and next tab and wraps", () => {
    expect(tabTarget("ArrowRight", 1, 3, false)).toBe(2);
    expect(tabTarget("ArrowLeft", 1, 3, false)).toBe(0);
    expect(tabTarget("ArrowLeft", 0, 3, false)).toBe(2);
    expect(tabTarget("ArrowRight", 2, 3, false)).toBe(0);
  });

  it("mirrors the arrow keys in RTL", () => {
    expect(tabTarget("ArrowLeft", 1, 3, true)).toBe(2);
    expect(tabTarget("ArrowRight", 1, 3, true)).toBe(0);
    expect(tabTarget("ArrowRight", 0, 3, true)).toBe(2);
  });

  it("jumps with Home and End and ignores other keys", () => {
    expect(tabTarget("Home", 2, 3, false)).toBe(0);
    expect(tabTarget("End", 0, 3, false)).toBe(2);
    expect(tabTarget("Enter", 1, 3, false)).toBeNull();
  });
});
