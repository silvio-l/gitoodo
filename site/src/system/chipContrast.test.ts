import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const css = readFileSync(new URL("./system.css", import.meta.url), "utf8");

describe("system graphic: chip kind label contrast (#1085)", () => {
  it("the kind label of an active chip uses the normal text colour, not muted ink", () => {
    const rule = /([^{}]*\.sys__chip\.is-active \.sys__chip-kind[^{}]*)\{([^}]*)\}/.exec(css);
    expect(rule?.[2]).toMatch(/color:\s*inherit/);
  });
});
