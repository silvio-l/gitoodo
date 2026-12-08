import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import { LANGS, setLanguage } from "../../i18n";
import { START_STEPS, type StartStep, type StartStepId } from "../../state/startDialog";
import { LoadLineView, countText } from "./LoadLine";
import { StartView, detailText, overallText } from "./StartDialog";
import { stepText } from "./loadText";

const noop = () => undefined;

const STEPS: readonly StartStep[] = [
  { id: "accounts", state: "done", detail: null, slow: false },
  { id: "repos", state: "running", detail: { kind: "count", done: 12, total: 33 }, slow: false },
  { id: "services", state: "error", detail: { kind: "service" }, slow: false },
  { id: "review", state: "waiting", detail: null, slow: false },
  { id: "machines", state: "warn", detail: { kind: "offline", names: ["winpc"] }, slow: false },
  { id: "plan", state: "waiting", detail: null, slow: false },
];

/** The markup without the isolates around names. */
const render = (
  steps: readonly StartStep[],
  skipped: StartStepId[] = [],
  elapsed: ReadonlyMap<StartStepId, number | null> = new Map(),
) =>
  renderToStaticMarkup(
    createElement(StartView, {
      steps,
      skipped: new Set(skipped),
      elapsed,
      onSkip: noop,
      onSkipAll: noop,
      onStatus: noop,
      onLog: noop,
    }),
  )
    .replace(/[\u2068\u2069]/g, "")
    .replace(/[\u00a0\u202f]/g, " ");

/** Percent signs come with a narrow no-break space in some languages. */
const plain = (text: string | null) => text?.replace(/[\u00a0\u202f]/g, " ") ?? null;

afterEach(() => {
  setLanguage("de");
});

describe("start dialog view (#1421)", () => {
  it("names every step with its state and progress in words from the user's side", () => {
    setLanguage("en");
    const html = render(STEPS);
    expect(html).toContain("Gitoodo is starting");
    expect(html).toContain("Loading repositories");
    expect(html).toContain("12 of 33 repositories (36%)");
    expect(html).toContain("A background service is not running.");
    expect(html).toContain("winpc does not answer. Gitoodo goes on without it.");
    expect(html).toContain('data-state="error"');
    expect(html).toContain('aria-current="step"');
    expect(html).toContain('aria-live="polite"');
    // No internal names.
    expect(html).not.toMatch(/dispatcher|classifier|Klassifizierer|Dispatcher/i);
  });

  it("offers the ways out of a failed step, and to stop waiting only when asked to", () => {
    setLanguage("en");
    const html = render(STEPS);
    expect(html).toContain("View status");
    expect(html).toContain("Open log");
    expect(html).toContain('data-testid="start-step-services-skip"');
    // The note on the worker machines needs nothing from the user.
    expect(html).not.toContain('data-testid="start-step-machines-skip"');
    // The way out is always there: "Start now" and the close button (Escape does the same).
    expect(html).toContain('data-testid="start-dialog-skip-all"');
    expect(html).toContain("Start now");
    expect(html).toContain('data-testid="start-dialog-close"');
    expect(html).toContain('aria-label="Close"');
    // A step left behind offers nothing more.
    expect(render(STEPS, ["services"])).not.toContain("start-step-services-skip");
  });

  it("offers to go on without a slow step, without the error's actions", () => {
    setLanguage("en");
    const slow: StartStep = {
      id: "review",
      state: "running",
      detail: null,
      slow: true,
      elapsedMs: 200_000,
    };
    const html = render([slow]);
    expect(html).toContain("Taking longer than usual.");
    expect(html).toContain("Go on without this step");
    expect(html).not.toContain("Open log");
  });

  it.each(LANGS)("%s has every text of the dialog and the load line", (language) => {
    setLanguage(language);
    const html = render(STEPS);
    expect(html).not.toMatch(/startDialog\.|startup\.|\{/);
    for (const id of START_STEPS) {
      expect(render([{ id, state: "running", detail: null, slow: true }])).not.toMatch(
        /startDialog\.|\{/,
      );
    }
    for (const detail of [
      { kind: "retry", name: "A" },
      { kind: "failed", name: "A" },
      { kind: "offline", names: ["a", "b"] },
      { kind: "load", step: { kind: "list", account: "A" } },
    ] as const) {
      const text = detailText({ id: "accounts", state: "running", detail, slow: false });
      expect(text).not.toMatch(/startDialog\.|startup\.|\{/);
    }
    for (const id of START_STEPS) {
      const text = detailText({
        id,
        state: "running",
        detail: { kind: "count", done: 1, total: 2 },
        slow: false,
      });
      expect(text).not.toMatch(/startDialog\.|\{/);
      expect(text).toContain("1");
    }
    expect(stepText({ kind: "read", repo: "o/r", pass: "issues", more: 2 })).toContain("o/r");
    const line = renderToStaticMarkup(
      createElement(LoadLineView, { what: "queue", model: { done: 12, total: 33, percent: 36 } }),
    );
    expect(line).not.toMatch(/startDialog\.|\{/);
    expect(line).toContain("12");
    expect(line).toContain("33");
  });
});

describe("step bars (#1421)", () => {
  const running = (id: StartStepId, count?: number): StartStep => ({
    id,
    state: "running",
    detail: count === undefined ? null : { kind: "count", done: count, total: 31 },
    slow: false,
  });

  it("a fast step stays clean: no bar and no time before two seconds", () => {
    setLanguage("en");
    const html = render([running("services")], [], new Map([["services", 1_500]]));
    expect(html).not.toContain('role="progressbar"');
    expect(html).not.toContain("start-step-services-time");
  });

  it("a longer step shows its time and a bar: filled by its count, else a running band", () => {
    setLanguage("de");
    const counted = render([running("review", 12)], [], new Map([["review", 31_000]]));
    expect(counted).toContain('role="progressbar"');
    expect(counted).toContain('aria-valuenow="38"');
    expect(plain(counted)).toContain("12 von 31 Repositories mit Autopilot (38 %)");
    expect(counted).toContain("start-step-review-time");
    const unknown = render([running("services")], [], new Map([["services", 5_000]]));
    expect(unknown).toContain('role="progressbar"');
    expect(unknown).toContain('data-indeterminate="true"');
    expect(unknown).not.toContain("aria-valuenow");
  });

  it("names the unit of each count", () => {
    setLanguage("de");
    const text = (id: StartStepId, done: number, total: number) =>
      plain(
        detailText({ id, state: "running", detail: { kind: "count", done, total }, slow: false }),
      );
    expect(text("accounts", 1, 4)).toBe("1 von 4 Konten");
    expect(text("machines", 1, 1)).toBe("1 von 1 Worker-Rechner");
    expect(text("plan", 2, 3)).toBe("2 von 3 Plätzen besetzt");
  });
});

describe("load line view (#1421)", () => {
  it("says what loads and how far, on a determinate bar", () => {
    setLanguage("de");
    const model = { done: 12, total: 33, percent: 36 };
    expect(plain(countText(model))).toBe("12/33 Repos (36 %)");
    const html = renderToStaticMarkup(createElement(LoadLineView, { what: "queue", model }));
    expect(html).toContain("Warteschlange wird geladen …");
    expect(html).toContain('role="progressbar"');
    expect(html).toContain('aria-valuenow="36"');
    expect(html).toContain('data-testid="load-line-queue"');
  });

  it("runs a quiet band while the total is not known", () => {
    setLanguage("en");
    const html = renderToStaticMarkup(
      createElement(LoadLineView, {
        what: "release",
        model: { done: 0, total: null, percent: null },
      }),
    );
    expect(html).toContain("Loading the release plan …");
    expect(html).toContain('data-indeterminate="true"');
    expect(html).not.toContain("aria-valuenow");
  });
});

describe("overall progress (#1421)", () => {
  it("shows the whole start's percentage and, when known, the time left", () => {
    setLanguage("en");
    const html = renderToStaticMarkup(
      createElement(StartView, {
        steps: STEPS,
        skipped: new Set<StartStepId>(),
        overall: { fraction: 0.374, etaMs: 18_000 },
        onSkip: noop,
        onSkipAll: noop,
        onLog: noop,
      }),
    );
    expect(html).toContain('data-testid="start-dialog-overall"');
    expect(html).toContain('aria-valuenow="37"');
    expect(plain(overallText({ fraction: 0.374, etaMs: 18_000 }))).toBe("37% · about 20 s left");
    expect(plain(overallText({ fraction: 0.9, etaMs: 150_000 }))).toBe("90% · about 3 min left");
    expect(plain(overallText({ fraction: 0.5, etaMs: null }))).toBe("50%");
    setLanguage("de");
    expect(plain(overallText({ fraction: 0.374, etaMs: 18_000 }))).toBe("37 % · noch ca. 20 s");
  });

  it("is absent where only the steps show", () => {
    expect(render(STEPS)).not.toContain("start-dialog-overall");
  });
});
