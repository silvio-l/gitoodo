import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return path.endsWith(".tsx") ? [path] : [];
  });
}

describe("search fields (#619)", () => {
  it("every search field spreads searchInputProps", () => {
    const missing = sources("src").flatMap((file) => {
      const lines = readFileSync(file, "utf8").split("\n");
      return lines.flatMap((line, i) =>
        line.includes('type="search"') && !lines[i + 1]?.includes("{...searchInputProps}")
          ? [`${file}:${String(i + 1)}`]
          : [],
      );
    });
    expect(missing).toEqual([]);
  });
});
