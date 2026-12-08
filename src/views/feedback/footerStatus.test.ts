// A failed send must show in the always-visible footer (#1391): the error bar sits at the end of
// the scrolling form body and is out of sight in a small window.
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

describe("feedback footer status", () => {
  it("has a text for a failed send", () => {
    const source = readFileSync(
      fileURLToPath(new URL("./FeedbackDialog.tsx", import.meta.url)),
      "utf8",
    );
    expect(source).toMatch(/case "failed":\s*return t\("feedback\.failed"\)/);
  });
});
