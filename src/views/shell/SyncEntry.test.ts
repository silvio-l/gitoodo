import { readFileSync, readdirSync } from "node:fs";
import { afterEach, describe, expect, it } from "vitest";
import { CHANGE_COMMANDS, lastChange, noteChange, subscribeChanges } from "../../core/changes";
import { setLanguage } from "../../i18n";
import { takesEffectText } from "./SyncEntry";

afterEach(() => {
  setLanguage("de");
});

describe("sync entry (#1421)", () => {
  it("says calmly when a change takes effect", () => {
    setLanguage("de");
    expect(takesEffectText(33_000)).toBe("Greift in ~40 s");
    expect(takesEffectText(150_000)).toBe("Greift in ~3 Min.");
    expect(takesEffectText(null)).toBe("Greift gleich");
    setLanguage("en");
    expect(takesEffectText(4_000)).toBe("Takes effect in ~5 s");
  });
});

describe("changes of the user", () => {
  it("are told to every listener with the time they were sent", () => {
    const heard: (number | null)[] = [];
    const stop = subscribeChanges(() => heard.push(lastChange()));
    noteChange(1_234);
    stop();
    noteChange(5_678);
    expect(heard).toEqual([1_234]);
    expect(lastChange()).toBe(5_678);
  });

  it("each nudge the classifier, so the change takes effect with the next poll at once", () => {
    const dir = new URL("../../../src-tauri/src/", import.meta.url);
    const sources = readdirSync(dir, { recursive: true, encoding: "utf8" })
      .filter((file) => file.endsWith(".rs"))
      .map((file) => readFileSync(new URL(file, dir), "utf8"));
    const nudges = ["changed(", "nudge_classifier(", "repoll(", "poll_classifier_now("];
    for (const command of CHANGE_COMMANDS) {
      const head = new RegExp(`pub(?:\\(crate\\))? (?:async )?fn ${command}\\b[^{]*\\{`);
      const source = sources.find((text) => head.test(text));
      expect(source, command).toBeDefined();
      const start = source?.search(head) ?? 0;
      const body = source?.slice(start, source.indexOf("\n}\n", start)) ?? "";
      expect(
        nudges.some((nudge) => body.includes(nudge)),
        `${command} does not nudge the classifier`,
      ).toBe(true);
    }
  });

  it("name only commands the app has", () => {
    const lib = readFileSync(new URL("../../../src-tauri/src/lib.rs", import.meta.url), "utf8");
    for (const command of CHANGE_COMMANDS) {
      expect(lib, command).toMatch(new RegExp(`::${command},`));
    }
  });
});
