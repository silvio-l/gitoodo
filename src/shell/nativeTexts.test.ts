import { afterEach, describe, expect, it } from "vitest";
import { LANGS, setLanguage } from "../i18n";
import { NATIVE_TEXT_MAX_CHARS, nativeTexts } from "./nativeTexts";

/** Characters as Rust's `chars().count()` counts them: code points. */
function codePoints(text: string): number {
  return Array.from(text).length;
}

/** Every string in the set with its path, digits apart (Rust counts those on their own). */
function texts(value: unknown, path: string): [string, string][] {
  if (typeof value === "string") return [[path, value]];
  if (value === null || typeof value !== "object") return [];
  return Object.entries(value).flatMap(([key, inner]) =>
    path === "" && key === "digits" ? [] : texts(inner, path === "" ? key : `${path}.${key}`),
  );
}

describe("nativeTexts", () => {
  afterEach(() => {
    setLanguage("en");
  });

  // Mirrors `UiTexts::sanitize`: an empty or too long text falls back to English (#1042, #1158).
  it.each(LANGS)("passes Rust's checks in %s", (lang) => {
    setLanguage(lang);
    const set = nativeTexts();
    expect(texts(set, "").length).toBeGreaterThan(90);
    const bad = texts(set, "")
      .filter(([, text]) => text.trim() === "" || codePoints(text) > NATIVE_TEXT_MAX_CHARS)
      .map(([path, text]) => `${path} (${String(codePoints(text))})`);
    expect(bad).toEqual([]);
    expect(codePoints(set.digits)).toBe(10);
  });
});
