import { afterEach, describe, expect, it } from "vitest";
import { setLanguage, t } from "../../i18n";
import { recoverySteps } from "./recoverySteps";
import { desktopAccessProblem } from "./model";
import { problemText } from "./partTexts";

const LANGS = ["de", "en", "es", "ar", "zh-Hans", "hi"] as const;

describe("a worker computer whose desktop does not work gets a guided card, not a question", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("names the computer and checks it again instead of asking for a permission", () => {
    const problem = desktopAccessProblem([{ host: "hpbox", missing: ["session_stuck"] }]);
    expect(problem?.problem).toBe("desktop_session");
    expect(problem?.params).toEqual({ host: "hpbox", permission: "session_stuck" });
    expect(problem?.action).toEqual({ kind: "recheck_desktop", host: "hpbox" });
    const signedOut = desktopAccessProblem([{ host: "hpbox", missing: ["interactive_session"] }]);
    expect(signedOut?.params?.permission).toBe("interactive_session");
  });

  it("comes before a permission of this computer: it holds work only a person there can free", () => {
    const problem = desktopAccessProblem([
      { missing: ["accessibility"] },
      { host: "hpbox", missing: ["session_stuck"] },
    ]);
    expect(problem?.problem).toBe("desktop_session");
    // A macOS permission of a worker computer stays a permission request.
    const mac = desktopAccessProblem([{ host: "mini", missing: ["accessibility"] }]);
    expect(mac?.problem).toBe("desktop_permission");
  });

  it("retries a timed-out check without asking someone to restart the machine", () => {
    const steps = recoverySteps({
      problem: "desktop_session",
      params: { host: "hpbox", permission: "session_stuck" },
    });
    expect(steps).toEqual([]);
  });

  it("guides a computer nobody is signed in at to the sign-in", () => {
    const steps = recoverySteps({
      problem: "desktop_session",
      params: { host: "hpbox", permission: "interactive_session" },
    });
    expect(steps.map((s) => s.key)).toEqual([
      "health.recoveryGo",
      "health.recoverySignIn",
      "health.recoveryKeep",
      "health.recoveryCheck",
    ]);
    expect(recoverySteps({ problem: "desktop_permission" })).toEqual([]);
  });

  it("says every step and the problem in all languages, with the computer's name", () => {
    for (const lang of LANGS) {
      setLanguage(lang);
      for (const permission of ["session_stuck", "interactive_session"]) {
        const params = { host: "hpbox", permission };
        const text = problemText("desktop_session", 1, params);
        expect(text, lang).toContain("hpbox");
        expect(text, lang).not.toMatch(/\{\w+\}/);
        for (const step of recoverySteps({ problem: "desktop_session", params })) {
          const line = t(step.key, step.host === undefined ? {} : { host: step.host });
          expect(line.trim(), `${lang} ${step.key}`).not.toBe("");
          expect(line, `${lang} ${step.key}`).not.toMatch(/\{\w+\}/);
        }
      }
      expect(t("health.actionRecheck").trim(), lang).not.toBe("");
    }
    setLanguage("de");
    expect(t("health.actionRecheck")).toBe("Erneut prüfen");
  });
});
