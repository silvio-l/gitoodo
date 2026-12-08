import { afterEach, describe, expect, it } from "vitest";
import type { ActivityRecord } from "../../core/api";
import type { StepStatus, TriageRepoDetail } from "../../core/types";
import { setLanguage } from "../../i18n";
import {
  DISPATCHER_WARMUP_MS,
  health,
  STEP_IDS,
  STEP_RECENT_MS,
  stepPart,
  WARMUP_MAX_MS,
  type HealthInput,
} from "./model";
import { statusRows, statusSummary } from "./page";
import { COMPONENT_NAMES, problemText, stepActivityText, stepSystemText } from "./partTexts";

const NOW = Date.UTC(2026, 10, 19, 12, 0);
const LANGS = ["de", "en", "es", "ar", "zh-Hans", "hi"] as const;

function step(over: Partial<StepStatus> = {}): StepStatus {
  return { on: true, last_issue: null, last_at: null, waiting: 0, fault: null, ...over };
}

const input = (triage: StepStatus | null, resolver: StepStatus | null = null): HealthInput => ({
  setup: null,
  activity: { classifier: [], dispatcher: [] },
  workers: null,
  sync: { lastSuccessAt: NOW, running: false, errors: [] },
  steps: { triage, resolver },
  now: NOW,
});

describe("background steps on the status page (#837)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("read off, ready, running and disturbed from one status shape", () => {
    expect(stepPart("triage", step({ on: false }), NOW)?.state).toBe("off");
    expect(stepPart("triage", step(), NOW)?.state).toBe("idle");
    // An old last issue alone is ready, not running.
    const old = NOW / 1000 - (STEP_RECENT_MS / 1000 + 60);
    expect(stepPart("triage", step({ last_at: old }), NOW)?.state).toBe("idle");
    const busy = stepPart(
      "triage",
      step({ last_issue: "a/o/web#45", last_at: NOW / 1000 - 180, waiting: 2 }),
      NOW,
    );
    expect(busy?.state).toBe("running");
    expect(busy?.note).toEqual({
      kind: "step_activity",
      issue: "a/o/web#45",
      at: NOW - 180_000,
      waiting: 2,
      current: null,
      held: false,
      system: null,
    });
    // Issues that merely wait are not "running" (#1471): ready, and the line says they wait.
    const waits = stepPart("triage", step({ waiting: 1 }), NOW);
    expect(waits?.state).toBe("idle");
    expect(waits?.note).toMatchObject({ kind: "step_activity", waiting: 1 });
    const broken = stepPart(
      "triage",
      step({ fault: { kind: "failing", detail: "timeout", since: 100 } }),
      NOW,
    );
    expect(broken?.state).toBe("error");
    expect(broken?.lastError).toMatchObject({
      problem: "step_failing",
      params: { reason: "timeout" },
      action: { kind: "open_settings" },
    });
    expect(stepPart("triage", null, NOW)).toBeNull();
  });

  it("'All running' counts a disturbed step and ignores one switched off", () => {
    const off = health(input(step({ on: false })));
    const offRows = statusRows(off, null, true);
    expect(offRows.find((r) => r.id === "triage")?.state).toBe("off");
    const summary = statusSummary(off, offRows);
    expect(summary.kind === "stopped" ? summary.rows : []).not.toContain("triage");
    expect(off.failing).not.toContain("triage");

    const noModel = health(input(step({ fault: { kind: "no_model", detail: "", since: 100 } })));
    expect(noModel.components.find((c) => c.id === "triage")?.state).toBe("needs_you");
    expect(noModel.failing).toContain("triage");
    const rows = statusRows(noModel, null, true);
    expect(statusSummary(noModel, rows)).toMatchObject({ kind: "needs" });
  });

  it("place the steps after the workers and drop them in direct mode unless they fail", () => {
    const h = health(input(step({ waiting: 1 })));
    const ids = statusRows(h, null, true).map((r) => r.id);
    expect(ids.indexOf("triage")).toBeGreaterThan(ids.indexOf("app_sync"));
    expect(statusRows(h, null, false).some((r) => r.id === "triage")).toBe(false);
    // Without an answer the step has no line at all.
    expect(health(input(null)).components.some((c) => c.id === "triage")).toBe(false);
  });

  it("the resolver is the second step: triage first, then the resolver, its line opens the stuck issues", () => {
    const h = health(input(step(), step({ current: "a/o/gitoodo#123", waiting: 3 })));
    const rows = statusRows(h, null, true);
    const ids = rows.map((r) => r.id);
    expect(ids.indexOf("resolver")).toBe(ids.indexOf("triage") + 1);
    const row = rows.find((r) => r.id === "resolver");
    expect(row).toMatchObject({ state: "running", open: "stalled" });
    expect(rows.find((r) => r.id === "triage")?.open).toBeUndefined();
    setLanguage("de");
    const note = row?.part?.note;
    expect(note?.kind === "step_activity" ? stepActivityText(note, NOW) : "").toBe(
      "Arbeitet an gitoodo #123 · 3 warten · wartet auf einen freien Worker-Platz",
    );
    expect(h.failing).not.toContain("resolver");
    // The system slots are no capacity on top of the total (#1531): with one of them free the
    // attempts still wait for the next free worker slot.
    const free = stepPart("resolver", step({ current: "a/o/gitoodo#123", waiting: 3 }), NOW, {
      total: 2,
      used: 1,
    });
    expect(free?.note?.kind === "step_activity" ? stepActivityText(free.note, NOW) : "").toBe(
      "Arbeitet an gitoodo #123 · 3 warten · wartet auf einen freien Worker-Platz",
    );
    const full = stepPart("resolver", step({ waiting: 3 }), NOW, { total: 2, used: 2 });
    expect(full?.note?.kind === "step_activity" ? stepActivityText(full.note, NOW) : "").toBe(
      "3 warten · wartet auf einen freien Worker-Platz",
    );
  });

  it("the system slots show only in the details, on both steps", () => {
    const h = health(
      input(
        step({ waiting: 1 }),
        step({ current: "a/o/gitoodo#123", system: { total: 2, used: 1 } }),
      ),
    );
    setLanguage("de");
    for (const id of ["triage", "resolver"] as const) {
      const note = h.components.find((c) => c.id === id)?.note;
      const system = note?.kind === "step_activity" ? note.system : null;
      expect(stepSystemText(system)).toBe("System-Plätze: 1 von 2 belegt");
      expect(note?.kind === "step_activity" ? stepActivityText(note, NOW) : "").not.toContain(
        "System",
      );
    }
    expect(stepSystemText({ total: 0, used: 0 })).toBeUndefined();
  });

  it("the resolver's line names its run, the machine and since when", () => {
    const status = step({
      current: "a/o/gitoodo#1058",
      current_host: "hpbox",
      current_since: NOW / 1000 - 4 * 60,
    });
    const part = stepPart("resolver", status, NOW);
    expect(part?.state).toBe("running");
    const text = (lang: (typeof LANGS)[number]) => {
      setLanguage(lang);
      return part?.note?.kind === "step_activity" ? stepActivityText(part.note, NOW) : "";
    };
    expect(text("de")).toBe("Arbeitet an gitoodo #1058 auf hpbox · seit 4 Min.");
    expect(text("en")).toMatch(/^Working on gitoodo #1058 on hpbox · for 4/);
    for (const lang of LANGS) expect(text(lang)).toContain("hpbox");
    // Without a machine (an older service) the line names the issue alone.
    const bare = stepPart("resolver", step({ current: "a/o/gitoodo#1058" }), NOW);
    setLanguage("en");
    expect(bare?.note?.kind === "step_activity" ? stepActivityText(bare.note, NOW) : "").toBe(
      "Working on gitoodo #1058",
    );
  });

  it("a full disk holds the resolver's attempts: ready, and the line says why they wait", () => {
    const held = stepPart("resolver", step({ waiting: 2, held: true }), NOW);
    expect(held?.state).toBe("idle");
    setLanguage("en");
    expect(held?.note?.kind === "step_activity" ? stepActivityText(held.note, NOW) : "").toBe(
      "Waiting for disk space · 2 waiting",
    );
    // A running attempt still runs; nothing waiting means nothing held.
    expect(
      stepPart("resolver", step({ current: "a/o/r#1", waiting: 1, held: true }), NOW)?.state,
    ).toBe("running");
    expect(stepPart("resolver", step({ held: true }), NOW)?.note).toBeNull();
    // Attempts that fail in a row: disturbed, counted in the summary, with its own cause text.
    const broken = health(
      input(step(), step({ fault: { kind: "failing", detail: "attempts", since: 100 } })),
    );
    expect(broken.failing).toContain("resolver");
    expect(problemText("step_failing", undefined, { reason: "attempts" })).toMatch(/attempts/);
    // Triage's runaway guard, once it lasts, says what happens and what helps.
    expect(problemText("step_failing", undefined, { reason: "runaway" })).toMatch(
      /unusually many calls/,
    );
  });

  it("say the last issue and what waits, short, in every language", () => {
    setLanguage("de");
    expect(
      stepActivityText({ issue: "acct/acme/web#45", at: NOW - 180_000, waiting: 2 }, NOW),
    ).toMatch(/^zuletzt web #45 .+ · 2 warten$/);
    setLanguage("en");
    expect(stepActivityText({ issue: null, at: null, waiting: 1 }, NOW)).toBe("1 waiting");
    expect(stepActivityText({ issue: "acct/acme/web#45", at: NOW - 60_000, waiting: 0 }, NOW)).toBe(
      "last web #45 1 min ago",
    );
    for (const lang of LANGS) {
      setLanguage(lang);
      for (const id of STEP_IDS) expect(COMPONENT_NAMES[id]).toBeTruthy();
      const line = stepActivityText({ issue: "a/o/r#7", at: NOW - 120_000, waiting: 3 }, NOW);
      expect(line, lang).toContain("#7");
      expect(line, lang).toContain("3");
      expect(
        stepActivityText(
          { issue: null, at: null, waiting: 2, current: "a/o/r#9", held: true },
          NOW,
        ),
        lang,
      ).not.toMatch(/\{|health\./);
      for (const reason of ["timeout", "invalid", "failed", "attempts", "runaway"]) {
        expect(problemText("step_failing", undefined, { reason }), lang).not.toMatch(/\{|health\./);
      }
      expect(problemText("step_no_model", undefined, { reason: "" }), lang).not.toMatch(
        /\{|health\./,
      );
    }
  });
});

describe("triage says what holds it (#1471)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  const repo = (over: Partial<TriageRepoDetail> = {}): TriageRepoDetail => ({
    repo: "a/o/web",
    used: 3,
    limit: 200,
    exhausted: false,
    waiting: 0,
    waiting_since: 0,
    ...over,
  });
  const triage = (repos: TriageRepoDetail[], over: Partial<StepStatus> = {}): StepStatus =>
    step({
      waiting: repos.reduce((n, r) => n + r.waiting, 0),
      triage: { resets_at: NOW / 1000 + 3600, repos },
      ...over,
    });

  it("a used-up day while issues wait needs the user, with the way to the limit", () => {
    const part = stepPart(
      "triage",
      triage([repo({ used: 200, exhausted: true, waiting: 107 })]),
      NOW,
    );
    expect(part?.state).toBe("error");
    expect(part?.lastError).toMatchObject({
      problem: "step_budget",
      params: { until: NOW + 3_600_000 },
      action: { kind: "open_triage" },
    });
    const h = health(input(triage([repo({ used: 200, exhausted: true, waiting: 107 })])));
    expect(h.components.find((c) => c.id === "triage")?.state).toBe("needs_you");
    expect(h.failing).toContain("triage");
    setLanguage("de");
    expect(problemText("step_budget", undefined, { until: NOW + 3_600_000 })).toMatch(
      /^Dein Tageslimit für die Triage/,
    );
  });

  it("a used-up repository beside one that still runs is no problem", () => {
    const part = stepPart(
      "triage",
      triage([
        repo({ exhausted: true, waiting: 4 }),
        repo({ repo: "a/o/api", waiting: 2, waiting_since: NOW / 1000 - 60 }),
      ]),
      NOW,
    );
    expect(part?.lastError).toBeNull();
  });

  it("a line that stands still for more than ten minutes is a fault, not running", () => {
    const since = NOW / 1000 - 3600;
    const stuck = stepPart(
      "triage",
      triage([repo({ waiting: 107, waiting_since: since })], {
        last_issue: "a/o/web#1337",
        last_at: since,
      }),
      NOW,
    );
    expect(stuck?.state).toBe("error");
    expect(stuck?.lastError).toMatchObject({
      problem: "step_stuck",
      count: 107,
      params: { since: since * 1000 },
      action: { kind: "restart_service", service: "classifier" },
    });
    expect(health(input(triage([repo({ waiting: 107, waiting_since: since })]))).failing).toContain(
      "triage",
    );
    // A call that just ended, or a line that just formed, is no fault.
    const recent = NOW / 1000 - 120;
    for (const status of [
      triage([repo({ waiting: 5, waiting_since: since })], { last_at: recent }),
      triage([repo({ waiting: 5, waiting_since: recent })]),
      triage([repo({ waiting: 5, waiting_since: since })], { current: "a/o/web#9" }),
      triage([repo({ waiting: 5, waiting_since: since })], { held: true }),
      // Waiting for usage below the user's threshold is a choice, not a stuck line.
      triage([repo({ waiting: 5, waiting_since: since, held: "usage" })]),
    ]) {
      expect(stepPart("triage", status, NOW)?.lastError).toBeNull();
    }
    for (const language of LANGS) {
      setLanguage(language);
      expect(problemText("step_stuck", 107, { since: since * 1000 })).not.toContain("{age}");
      expect(problemText("step_budget", undefined, { until: NOW })).not.toContain("{time}");
    }
  });

  // #2589: a line the stopped services left behind is no fault while the new ones warm up.
  it("holds a finding back until the restarted services finished their first round", () => {
    const since = NOW / 1000 - 3600;
    const stuck = triage([repo({ waiting: 2, waiting_since: since })]);
    const at = (ms: number) => new Date(NOW - ms).toISOString();
    const record = (component: "classifier" | "dispatcher", event: string, ago: number) =>
      ({ v: 1, at: at(ago), component, version: "1", event }) as ActivityRecord;
    const withActivity = (classifier: ActivityRecord[], dispatcher: ActivityRecord[] = []) =>
      health({ ...input(stuck), activity: { classifier, dispatcher } });

    // The classifier started and has not polled yet: held back, shown as working.
    const fresh = withActivity([record("classifier", "started", 60_000)]);
    expect(fresh.failing).not.toContain("triage");
    expect(fresh.components.find((c) => c.id === "triage")?.state).toBe("running");
    // The dispatcher just started: held back too.
    expect(
      withActivity([], [record("dispatcher", "started", DISPATCHER_WARMUP_MS - 1_000)]).failing,
    ).not.toContain("triage");
    // After the first poll the finding is the new services' own: it shows.
    expect(
      withActivity([record("classifier", "started", 60_000), record("classifier", "poll", 1_000)])
        .failing,
    ).toContain("triage");
    // A first poll that never comes does not hide a fault for ever.
    expect(
      withActivity([record("classifier", "started", WARMUP_MAX_MS + 1_000)]).failing,
    ).toContain("triage");
    expect(
      withActivity([], [record("dispatcher", "started", DISPATCHER_WARMUP_MS + 1_000)]).failing,
    ).toContain("triage");
  });
});
