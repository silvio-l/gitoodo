import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (p: string) => readFileSync(new URL(p, import.meta.url), "utf8");

describe("Onboarding-Steuerelemente", () => {
  it("nutzen den Akzent und die Anleitung zählt per CSS-Zähler", () => {
    expect(read("./Onboarding.css")).toMatch(
      /\.onboarding input\[type=["']checkbox["']\][^{]*\{\s*accent-color: var\(--color-accent\)/,
    );
    expect(read("../settings/Settings.css")).toMatch(
      /\.backlog-choice__option > input \{\s*accent-color/,
    );
    const w = read("../workerAccount/WorkerAccount.css");
    expect(w).toMatch(/counter-increment: worker-step/);
    expect(w).toMatch(/content: counter\(worker-step\)/);
  });
});
