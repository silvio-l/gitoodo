// The text size zooms the page (#1079), and WebKit then compares px lengths in container queries
// with the unzoomed width: at 200 % a 450 px wide page still matched `min-width: 760px` and kept
// the wide layout. rem lengths follow the zoom, so container conditions are written in rem.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const src = fileURLToPath(new URL("..", import.meta.url));

function containerConditions(): string[] {
  return readdirSync(src, { recursive: true, encoding: "utf8" })
    .filter((file) => file.endsWith(".css"))
    .flatMap((file) =>
      readFileSync(join(src, file), "utf8")
        .split("\n")
        .filter((line) => line.trim().startsWith("@container"))
        .map((line) => `${file}: ${line.trim()}`),
    );
}

describe("container queries under the text size zoom (#1079)", () => {
  it("finds the container queries", () => {
    expect(containerConditions().length).toBeGreaterThan(10);
  });

  it("measure in rem, never in px", () => {
    expect(containerConditions().filter((line) => /\dpx\b/.test(line))).toEqual([]);
  });
});
