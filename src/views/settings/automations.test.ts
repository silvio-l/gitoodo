import { DAILY_PROMPT } from "../../core/builtinPrompts";
import { describe, expect, it } from "vitest";
import type { JobConfig, JobView, RunRecord } from "../../core/automationsApi";
import { setLanguage, t, tables } from "../../i18n";
import {
  PRESETS,
  automationErrorText,
  canRunNow,
  canSwitch,
  checkForm,
  excerptOf,
  formChanged,
  formFromJob,
  freeId,
  isOverdue,
  jobFromForm,
  presetJob,
  rowState,
  scheduleText,
  textOf,
  type AutomationForm,
} from "./automations";

const job: JobConfig = {
  id: "night",
  enabled: true,
  schedule: { kind: "interval", every_minutes: 60, window: { from: "22:00", to: "06:00" } },
  precheck: { kind: "shell", command: "test -s queue" },
  prompt: "Work the queue.",
  directory: "~/work",
};

function record(outcome: RunRecord["outcome"], excerpt = ""): RunRecord {
  return { job: "night", at: 1_000, outcome, excerpt, notify: outcome === "gave_up" };
}

function view(patch: Partial<JobView> = {}): JobView {
  return {
    job,
    last_run: null,
    next_run: 2_000,
    retrying: false,
    attempts: 0,
    last: null,
    failure: null,
    run_requested: false,
    replaced: false,
    ...patch,
  };
}

describe("presets", () => {
  it("offers only the reporting daily view; the queue is the autopilot's (#953)", () => {
    expect(PRESETS).toEqual(["daily"]);
    expect(presetJob("daily", [])).toEqual({
      id: "daily",
      enabled: true,
      schedule: { kind: "daily", at: "08:00" },
      precheck: { kind: "wake_digest" },
      prompt: DAILY_PROMPT,
      directory: "~",
    });
    expect(presetJob("daily", ["daily"]).id).toBe("daily-2");
    expect(freeId("tick", ["tick", "tick-2", " tick-3 "])).toBe("tick-4");
  });

  it("has no preset texts for tick and night run left in any language", () => {
    for (const table of Object.values(tables)) {
      const keys = Object.keys(table.automations);
      expect(keys.filter((key) => /tick|night/i.test(key))).toEqual([]);
      expect(keys).toContain("stateReplaced");
    }
  });
});

describe("form", () => {
  it("round-trips a job and keeps enabled and the precheck from the base", () => {
    for (const schedule of [
      job.schedule,
      { kind: "interval", every_minutes: 15, window: null } as const,
      { kind: "daily", at: "07:30" } as const,
      { kind: "cron", expr: "0 7 * * 1-5" } as const,
    ]) {
      const original = { ...job, schedule };
      const back = jobFromForm(formFromJob(original), {
        enabled: original.enabled,
        precheck: original.precheck,
      });
      expect(back).toEqual(original);
      expect(checkForm(formFromJob(original), [])).toEqual({});
    }
  });

  it("trims and normalises typed values", () => {
    const form: AutomationForm = {
      ...formFromJob(job),
      id: " x ",
      kind: "cron",
      expr: " 0  7 * *   1-5 ",
      prompt: " go ",
    };
    const out = jobFromForm(form, { enabled: false, precheck: { kind: "wake_digest" } });
    expect(out).toMatchObject({
      id: "x",
      enabled: false,
      schedule: { kind: "cron", expr: "0 7 * * 1-5" },
      precheck: { kind: "wake_digest" },
      prompt: "go",
    });
  });

  it("counts a form as changed only when a field differs from the opened one (#1386)", () => {
    const opened = formFromJob(job);
    expect(formChanged(opened, opened)).toBe(false);
    expect(formChanged({ ...opened }, opened)).toBe(false);
    expect(formChanged({ ...opened, prompt: `${opened.prompt} more` }, opened)).toBe(true);
    expect(formChanged({ ...opened, kind: "cron" }, opened)).toBe(true);
  });

  it("names each field problem", () => {
    const base = formFromJob(job);
    expect(checkForm({ ...base, id: " " }, [])).toEqual({ id: "automations.errRequired" });
    expect(checkForm(base, ["night"])).toEqual({ id: "automations.errIdTaken" });
    expect(checkForm({ ...base, every: "0" }, [])).toEqual({ every: "automations.errMinutes" });
    expect(checkForm({ ...base, every: "1.5" }, [])).toEqual({ every: "automations.errMinutes" });
    expect(checkForm({ ...base, from: "24:00" }, [])).toEqual({ from: "automations.errTime" });
    expect(checkForm({ ...base, to: "22:00" }, [])).toEqual({ to: "automations.errWindow" });
    expect(checkForm({ ...base, windowed: false, from: "x" }, [])).toEqual({});
    expect(checkForm({ ...base, kind: "daily", at: "8:00" }, [])).toEqual({
      at: "automations.errTime",
    });
    expect(checkForm({ ...base, kind: "cron", expr: "* * *" }, [])).toEqual({
      expr: "automations.errCron",
    });
    expect(checkForm({ ...base, prompt: "", directory: " " }, [])).toEqual({
      prompt: "automations.errRequired",
      directory: "automations.errRequired",
    });
  });
});

describe("row", () => {
  it("describes the schedule in minutes or hours", () => {
    expect(scheduleText({ kind: "interval", every_minutes: 45, window: null })).toEqual({
      key: "automations.everyMinutes",
      params: { minutes: 45 },
    });
    expect(scheduleText(job.schedule)).toEqual({
      key: "automations.everyHoursWindow",
      params: { hours: 1, from: "22:00", to: "06:00" },
    });
    expect(scheduleText({ kind: "daily", at: "08:00" }).key).toBe("automations.dailyAt");
    expect(scheduleText({ kind: "cron", expr: "0 7 * * *" })).toEqual({
      key: "automations.cronExpr",
      params: { expr: "0 7 * * *" },
    });
  });

  it("leads with the most pressing state", () => {
    const failed = record("gave_up", "boom");
    expect(rowState(view({ job: { ...job, enabled: false }, run_requested: true }))).toBe("off");
    expect(rowState(view({ run_requested: true, failure: failed }))).toBe("requested");
    expect(rowState(view({ failure: failed, retrying: true }))).toBe("failed");
    expect(rowState(view({ retrying: true, last: record("failed") }))).toBe("retrying");
    expect(rowState(view())).toBe("new");
    expect(rowState(view({ last: record("no_hit") }))).toBe("ok");
    const replaced = { replaced: true, job: { ...job, enabled: false } };
    expect(rowState(view({ ...replaced, failure: failed }))).toBe("replaced");
  });

  it("offers the failure excerpt first, then the last run's", () => {
    expect(excerptOf(view())).toBeNull();
    expect(excerptOf(view({ last: record("succeeded", "  ") }))).toBeNull();
    expect(excerptOf(view({ last: record("succeeded", " done ") }))).toBe("done");
    expect(
      excerptOf(view({ last: record("succeeded", "done"), failure: record("gave_up", "boom") })),
    ).toBe("boom");
  });

  it("runs now only when enabled and not already requested", () => {
    expect(canRunNow(view())).toBe(true);
    expect(canRunNow(view({ run_requested: true }))).toBe(false);
    expect(canRunNow(view({ job: { ...job, enabled: false } }))).toBe(false);
    expect(canRunNow(view({ replaced: true }))).toBe(false);
  });

  it("does not switch on a job the autopilot replaced, but lets it be switched off", () => {
    expect(canSwitch(view())).toBe(true);
    expect(canSwitch(view({ replaced: true, job: { ...job, enabled: false } }))).toBe(false);
    expect(canSwitch(view({ replaced: true }))).toBe(true);
  });

  it("marks enabled jobs overdue only when their planned slot has passed", () => {
    expect(isOverdue(view({ next_run: 2_000 }), 2_000_000)).toBe(true);
    expect(isOverdue(view({ next_run: 2_000 }), 1_999_999)).toBe(false);
    expect(isOverdue(view({ next_run: null }), 3_000_000)).toBe(false);
    expect(isOverdue(view({ next_run: 2_000, job: { ...job, enabled: false } }), 3_000_000)).toBe(
      false,
    );
    expect(isOverdue(view({ next_run: 2_000, replaced: true }), 3_000_000)).toBe(false);
  });
});

describe("core refusals (#1088)", () => {
  it("words every code with its values in the user's language", () => {
    setLanguage("de");
    try {
      expect(
        textOf(
          automationErrorText({
            code: "schedule",
            id: "tick",
            schedule: { code: "interval_zero" },
          }),
        ),
      ).toBe("„tick“: der Abstand muss mindestens 1 Minute betragen");
      expect(
        textOf(
          automationErrorText({
            code: "job_invalid",
            schedule: { code: "cron_number", value: "61", min: 0, max: 59 },
          }),
        ),
      ).toBe(t("automations.schedCronNumber", { value: "61", min: 0, max: 59 }));
      expect(
        textOf(
          automationErrorText({
            code: "job_invalid",
            schedule: { code: "time_out_of_range", hour: 24, minute: 5 },
          }),
        ),
      ).toBe("die Uhrzeit 24:05 gibt es nicht");
      expect(textOf(automationErrorText({ code: "works_queue", id: "q" }))).toContain("Autopilot");
    } finally {
      setLanguage("en");
    }
  });

  it("falls back to a generic sentence for a code the app does not know yet", () => {
    const unknown = { code: "brand_new" } as unknown as Parameters<typeof automationErrorText>[0];
    expect(automationErrorText(unknown).key).toBe("automations.coreFailed");
    expect(textOf(automationErrorText({ code: "config_invalid" }))).toBe(
      "its content is not a valid format",
    );
  });
});
