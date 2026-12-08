import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it } from "vitest";
import type { RepoOptions } from "../../core/api";
import {
  dailyLimit,
  limitChoices,
  TRIAGE_LIMITS,
  triageLine,
  UNLIMITED_TRIAGE,
  withDailyLimit,
} from "../../core/triage";
import type { AiConfig, StepStatus, TriageRepoDetail } from "../../core/types";
import { LANGS, setLanguage } from "../../i18n";
import { handlers } from "../../platform/browser";
import { TriageItem } from "../settings/TriageItem";
import {
  resumeText,
  triageCanRaise,
  triageFooter,
  triageProgress,
  triageText,
  triageTitle,
} from "./triageText";

const NOW = new Date(2026, 10, 19, 12, 0).getTime();
const AI: AiConfig = { language: "app", custom_language: "" };

const repo = (over: Partial<TriageRepoDetail> = {}): TriageRepoDetail => ({
  repo: "a/o/web",
  used: 17,
  exhausted: false,
  waiting: 0,
  waiting_since: 0,
  ...over,
});

const status = (repos: TriageRepoDetail[], over: Partial<StepStatus> = {}): StepStatus => ({
  on: true,
  last_issue: null,
  last_at: null,
  waiting: 0,
  fault: null,
  triage: { resets_at: Math.floor(NOW / 1000) + 13 * 3600, repos },
  ...over,
});

const WEB = { account: "a", repo: "o/web" };

describe("triage's system row (#1471)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("stands only where triage has work", () => {
    expect(triageLine(null, null)).toBeNull();
    // Idle: nothing waits, no call runs, the older issues are done.
    expect(triageLine(status([repo({ backlog: { done: 40, left: 0, at: 0 } })]), null)).toBeNull();
    expect(triageLine(status([repo()], { on: false, current: "a/o/web#5" }), null)).toBeNull();
    expect(triageLine(status([repo({ waiting: 2 })]), WEB)?.kind).toBe("new");
    expect(triageLine(status([repo({ waiting: 2 })]), { account: "a", repo: "o/api" })).toBeNull();
    // A hold the user cannot act on (the runaway guard, no agent) stays off the row.
    expect(triageLine(status([repo({ waiting: 2, held: "runaway" })]), null)).toBeNull();
  });

  it("says which new issue it assesses, the day's calls only in the tooltip", () => {
    setLanguage("en");
    const line = triageLine(status([repo({ waiting: 2 })], { current: "a/o/web#1512" }), null);
    expect(line).not.toBeNull();
    if (line === null) return;
    expect(triageText(line, false, NOW)).toBe("assessing new issues: #1512");
    expect(triageText(line, true, NOW)).toBe("assessing new issues: web #1512");
    expect(triageFooter(line)).toBe("Triage: web #1512");
    expect(triageTitle(line)).toContain("17 calls today");
    expect(triageText(line, false, NOW)).not.toContain("17");
    expect(triageProgress(line)).toBeNull();
    expect(triageCanRaise(line)).toBe(false);
    // A call in another repository does not show on this one's page.
    const elsewhere = triageLine(
      status([repo({ waiting: 1 }), repo({ repo: "a/o/api" })], { current: "a/o/api#3" }),
      WEB,
    );
    expect(elsewhere).toEqual({ kind: "new", issue: null, used: 17 });
    expect(triageFooter(elsewhere)).toBeNull();
  });

  it("shows how far the older issues got and how long they still take", () => {
    setLanguage("en");
    const backlog = (over: Partial<NonNullable<TriageRepoDetail["backlog"]>>) =>
      status([repo({ backlog: { done: 53, left: 88, at: 10_000, ...over } })]);
    const early = triageLine(backlog({}), WEB);
    expect(early).toMatchObject({ kind: "backlog", done: 53, total: 141, etaMs: null });
    if (early === null) return;
    expect(triageText(early, false, NOW)).toBe("assessing older issues · 53 of 141");
    expect(triageFooter(early)).toBe("Triage: older issues 53 of 141");
    expect(triageProgress(early)).toBeCloseTo(53 / 141);
    // 33 issues in ten minutes: 88 left take about 26 minutes.
    const paced = triageLine(backlog({ since: 10_000 - 600, from: 20 }), WEB);
    expect(paced?.kind === "backlog" ? paced.etaMs : null).toBe(1_600_000);
    if (paced === null) return;
    expect(triageText(paced, false, NOW)).toBe("assessing older issues · 53 of 141 · ~26m left");
    // Too little progress yet for an honest estimate.
    const thin = triageLine(backlog({ since: 10_000 - 600, from: 52 }), WEB);
    expect(thin?.kind === "backlog" ? thin.etaMs : 0).toBeNull();
    // New issues going first do not stop the run; a usage wait does.
    expect(triageLine(backlog({ held: "new_issues" }), WEB)?.kind).toBe("backlog");
    expect(triageLine(backlog({ held: "usage" }), WEB)?.kind).toBe("waiting");
  });

  it("says in one sentence why it waits, the action only for a cap the user chose", () => {
    setLanguage("en");
    const usage = triageLine(status([repo({ waiting: 3, held: "usage" })]), WEB);
    expect(usage).toMatchObject({ kind: "waiting", reason: "usage", resetsAt: null });
    if (usage === null) return;
    expect(triageText(usage, false, NOW)).toBe(
      "waits until your usage is below your threshold again",
    );
    expect(triageCanRaise(usage)).toBe(false);
    expect(triageFooter(usage)).toBeNull();
    const budget = triageLine(
      status([repo({ used: 200, limit: 200, exhausted: true, waiting: 3, held: "budget" })]),
      WEB,
    );
    expect(budget?.kind).toBe("waiting");
    if (budget === null) return;
    expect(triageText(budget, false, NOW)).toMatch(
      /^paused, your daily limit is reached: continues /,
    );
    expect(triageCanRaise(budget)).toBe(true);
    expect(triageFooter(budget)).toBe("Triage: daily limit reached");
    // One repository still going is no wait.
    const mixed = triageLine(
      status([repo({ exhausted: true, waiting: 3 }), repo({ repo: "a/o/api", waiting: 1 })]),
      null,
    );
    expect(mixed?.kind).toBe("new");
  });

  it("has every sentence in every language", () => {
    const lines = [
      triageLine(status([repo({ waiting: 1 })], { current: "a/o/web#9" }), null),
      triageLine(
        status([repo({ backlog: { done: 9, left: 30, at: 1_000, since: 100, from: 1 } })]),
        null,
      ),
      triageLine(status([repo({ waiting: 1, held: "usage" })]), null),
      triageLine(status([repo({ waiting: 1, exhausted: true, held: "budget" })]), null),
    ];
    for (const language of LANGS) {
      setLanguage(language);
      for (const line of lines) {
        expect(line).not.toBeNull();
        if (line === null) continue;
        expect(triageText(line, true, NOW)).not.toMatch(/\{/);
        expect(triageTitle(line)).not.toMatch(/\{/);
        expect(triageFooter(line) ?? "").not.toMatch(/\{/);
      }
    }
  });

  it("reads tomorrow's start as tomorrow", () => {
    setLanguage("de");
    const tomorrow = new Date(2026, 10, 20, 1, 0).getTime();
    expect(resumeText(tomorrow, NOW)).toMatch(/^weiter morgen ab 01:00/);
    for (const language of LANGS) {
      setLanguage(language);
      expect(resumeText(tomorrow, NOW)).not.toMatch(/\{/);
      expect(resumeText(NOW + 3 * 86_400_000, NOW)).not.toMatch(/\{/);
    }
  });
});

describe("triage's daily limit (#1471)", () => {
  it("has no cap unless the user chose one, like the core", () => {
    expect(dailyLimit(undefined)).toBe(UNLIMITED_TRIAGE);
    expect(dailyLimit({ ...AI, triage: { daily_limit: 0 } })).toBe(UNLIMITED_TRIAGE);
    // The former defaults, never chosen, read as no cap.
    expect(dailyLimit({ ...AI, triage: { daily_limit: 25 } })).toBe(UNLIMITED_TRIAGE);
    expect(dailyLimit({ ...AI, triage: { daily_limit: 200 } })).toBe(UNLIMITED_TRIAGE);
    expect(dailyLimit({ ...AI, triage: { daily_limit: 200, daily_limit_set: true } })).toBe(200);
    expect(dailyLimit({ ...AI, triage: { daily_limit: 500 } })).toBe(500);
    expect(dailyLimit({ ...AI, triage: { daily_limit: 9_999 } })).toBe(2_000);
    expect(TRIAGE_LIMITS[0]).toBe(UNLIMITED_TRIAGE);
    expect(limitChoices(300)).toEqual([0, 50, 200, 300, 500, 1_000]);
    expect(limitChoices(200)).toBe(TRIAGE_LIMITS);
    const next = withDailyLimit({ ...AI, triage: { small_task_model: false } }, 1_000);
    expect(next.triage).toEqual({
      small_task_model: false,
      daily_limit: 1_000,
      daily_limit_set: true,
    });
  });

  it("offers the limits on the AI page", () => {
    const html = renderToStaticMarkup(
      createElement(TriageItem, { ai: AI, disabled: false, onChange: () => undefined }),
    );
    for (const limit of TRIAGE_LIMITS) {
      expect(html).toContain(`settings-aiAssist-triage-limit-${String(limit)}`);
    }
    expect(html).toMatch(/settings-aiAssist-triage-limit-0-input"[^>]*checked/);
    expect(html).toContain("Unlimited");
  });

  it("switches the older issues per repository in the demo", () => {
    const call = (command: string, args: Record<string, unknown>) =>
      handlers[command]?.(args) as RepoOptions;
    const args = { account: "demo-forgejo", repo: "alex/x" };
    expect(call("repo_options", args).triage_backlog).toBe(true);
    expect(call("set_repo_triage_backlog", { ...args, on: false }).triage_backlog).toBe(false);
    expect(call("set_repo_triage_backlog", { ...args, on: true }).triage_backlog).toBe(true);
  });
});
