// The macOS bundle declares every UI language (#1601): AppKit localises the menu items it inserts
// itself (Close All, Writing Tools, Emoji & Symbols, ...) only for the languages listed in
// `CFBundleLocalizations` and shows English otherwise (docs/localisation.md).
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import { LANGS } from "./define";

const plist = fileURLToPath(new URL("../../src-tauri/Info.plist", import.meta.url));

function bundleLocalizations(): string[] {
  const text = readFileSync(plist, "utf8").replace(/<!--[\s\S]*?-->/g, "");
  const array = /<key>CFBundleLocalizations<\/key>\s*<array>([\s\S]*?)<\/array>/.exec(text);
  return [...(array?.[1] ?? "").matchAll(/<string>([^<]*)<\/string>/g)].map((m) => m[1] ?? "");
}

describe("CFBundleLocalizations", () => {
  it("names exactly the supported languages", () => {
    expect([...bundleLocalizations()].sort()).toEqual([...LANGS].sort());
  });

  it("allows mixed localizations so the system panels follow the language (#1306)", () => {
    const text = readFileSync(plist, "utf8").replace(/<!--[\s\S]*?-->/g, "");
    expect(/<key>CFBundleAllowMixedLocalizations<\/key>\s*<true\/>/.test(text)).toBe(true);
  });
});
