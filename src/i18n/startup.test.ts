import { expect, it, vi } from "vitest";

import { lang, setLanguage } from "./index";

it("starts in the test locale and follows an explicitly supplied system language", () => {
  expect(navigator.language).toBe("en-GB");
  expect(navigator.languages).toEqual(["en-GB"]);
  expect(lang).toBe("en");

  const languages = vi.spyOn(navigator, "languages", "get").mockReturnValue(["de-DE"]);
  try {
    setLanguage("system");
    expect(lang).toBe("de");
  } finally {
    languages.mockRestore();
    setLanguage("system");
  }
});
