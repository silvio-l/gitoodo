import { afterEach, describe, expect, it } from "vitest";
import { setLanguage } from "../../i18n";
import { machineFaultParts, type Problem, stepFaultParams } from "./model";
import { lastErrorText, problemText } from "./partTexts";

const LANGS = ["de", "en", "es", "ar", "zh-Hans", "hi"] as const;

/** Every problem a status notice can show. */
const PROBLEMS: readonly Problem[] = [
  "keychain_approval",
  "keychain_denied",
  "token_missing",
  "token_rejected",
  "missing_scope",
  "agent_login",
  "agent_missing",
  "network",
  "forge_server",
  "rate_limited",
  "other",
  "service_stopped",
  "classifier_down",
  "host_wait",
  "disk_low",
  "disk_critical",
  "start_failed",
  "no_checkout",
  "outdated_build",
  "host_signed_out",
  "login_items_approval",
  "step_no_model",
  "step_failing",
  "desktop_permission",
  "desktop_session",
  "step_budget",
  "step_stuck",
];

describe("no technical text reaches a notice (#1466)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("never shows a debug form, an error chain or a build hash, in any language", () => {
    // The banner a worker machine's update once raised, word for word.
    const reason =
      'cannot restart on macbook-setup: Err("satellite: outdated build: macbook-setup runs another build of gitoodo 0.1.0 (build 2227ec729be2, this one is 1f53176a6900); update Gitoodo there in Settings → Worker and test machines")';
    const variants = [
      undefined,
      { reason },
      { host: "macbook-setup", reason },
      { host: "macbook-setup", agent: "Codex", repo: "o/r", reason },
      { host: "macbook-setup", reason, cause: "start_confirmation" },
      { reason, cause: "start_confirmation" },
    ];
    for (const lang of LANGS) {
      setLanguage(lang);
      for (const problem of PROBLEMS) {
        for (const params of variants) {
          const text = problemText(problem, 1, params);
          const what = `${lang} ${problem} ${JSON.stringify(params)}`;
          expect(text, what).not.toMatch(/Err\(|Ok\(|satellite:|cannot (re)?start on [\w.-]+:/);
          expect(text, what).not.toMatch(/\b[0-9a-f]{12,}\b/);
          expect(text, what).not.toMatch(/\{\w+\}/);
          expect(text.trim(), what).not.toBe("");
        }
      }
    }
  });
});

describe("machine fault texts (#965)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("name the worker machine, the agent and the repository, never this computer", () => {
    setLanguage("en");
    const remote = { host: "mini", agent: "Codex", repo: "o/r", reason: "fatal: no access" };
    expect(problemText("agent_missing", undefined, remote)).toBe(
      "Codex is not installed on mini. Install it there; Gitoodo retries by itself.",
    );
    expect(problemText("no_checkout", undefined, remote)).toBe(
      "mini repeatedly cannot create its copy of o/r. Check the access to the forge there; Gitoodo retries by itself.",
    );
    expect(problemText("outdated_build", undefined, remote)).toBe(
      "mini cannot be updated automatically and gets no new workers until then. Settings → Worker and test machines says what is missing.",
    );
    expect(problemText("start_failed", undefined, remote)).toBe(
      "Workers repeatedly fail to start on mini. The other machines keep working and Gitoodo retries there by itself; Settings → Worker and test machines shows why.",
    );
    // Without the agent's name a worker machine's fault names the coding agent.
    expect(problemText("agent_login", undefined, { host: "mini", reason: "x" })).toBe(
      "The coding agent is not signed in on mini. Sign in there; Gitoodo retries by itself.",
    );
    // A start confirmation says what to do there, in the app's words (#1466).
    const confirm = { host: "mini", agent: "Claude Code", cause: "start_confirmation" };
    expect(problemText("start_failed", undefined, confirm)).toContain(
      "Confirm it once in a terminal on mini",
    );
    expect(problemText("start_failed", undefined, { cause: "start_confirmation" })).toContain(
      "The coding agent stops at a start confirmation on this computer",
    );
    expect(problemText("agent_missing", undefined, { agent: "Claude Code" })).toContain(
      "this computer",
    );
    // A copy git here could not fetch names this computer, not the worker machine (#2068).
    const offline = { ...remote, cause: "local_git_network" };
    expect(problemText("no_checkout", undefined, offline)).toBe(
      "This computer cannot reach the forge with git, so mini gets no copy of o/r. On a Mac, allow Gitoodo in System Settings → Privacy & Security → Local Network, or quit and reopen Gitoodo if its services still run an older program; Gitoodo retries by itself.",
    );
    for (const lang of LANGS) {
      setLanguage(lang);
      for (const problem of [
        "agent_missing",
        "agent_login",
        "start_failed",
        "no_checkout",
        "outdated_build",
      ] as const) {
        const text = problemText(problem, undefined, remote);
        expect(text, `${lang} ${problem}`).toContain("mini");
        expect(text, `${lang} ${problem}`).not.toMatch(/\{\w+\}/);
        // The English, technical reason never reaches the text (#1466).
        expect(text, `${lang} ${problem}`).not.toContain("fatal");
      }
      for (const params of [
        { ...remote, cause: "start_confirmation" },
        { cause: "start_confirmation" },
      ]) {
        const text = problemText("start_failed", undefined, params);
        expect(text, lang).not.toMatch(/\{\w+\}/);
      }
      const offline = problemText("no_checkout", undefined, {
        ...remote,
        cause: "local_git_network",
      });
      expect(offline, lang).toContain("mini");
      expect(offline, lang).toContain("o/r");
      expect(offline, lang).not.toMatch(/\{\w+\}/);
      expect(offline, lang).not.toBe(problemText("no_checkout", undefined, remote));
    }
  });
});

describe("desktop permission texts (#1451, #1452)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("name the permission, the program or the worker machine and an outdated grant", () => {
    setLanguage("en");
    expect(problemText("desktop_permission", undefined, { permission: "accessibility" })).toBe(
      "Desktop tests need Accessibility for Gitoodo Service. Until then, work that needs the desktop waits.",
    );
    expect(
      problemText("desktop_permission", undefined, { permission: "accessibility", stale: true }),
    ).toContain("After the update");
    expect(
      problemText("desktop_permission", undefined, {
        host: "mini",
        permission: "screen_recording",
      }),
    ).toContain("mini");
    for (const lang of LANGS) {
      setLanguage(lang);
      for (const params of [
        { permission: "accessibility" },
        { permission: "accessibility", stale: true },
        { host: "mini", permission: "screen_recording" },
      ]) {
        const text = problemText("desktop_permission", undefined, params);
        expect(text, `${lang} ${JSON.stringify(params)}`).not.toMatch(/\{\w+\}/);
        expect(text, lang).not.toContain("accessibility");
      }
    }
  });
});

// #1643: the banner said "waits for a worker machine that does not exist here or is offline"
// for a machine that only ran low on disk space. It names the reason and the machine now.
describe("lastErrorText of a host wait", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("says what waits and why, with the machine, in every language", () => {
    const hostWaits = {
      unknown: [],
      platforms: [],
      offline: 0,
      offlineMachines: [],
      offlineCauses: {},
      diskLow: 1,
      diskMachines: ["hpbox"],
      buildBudget: 0,
      buildMachines: [],
      osMismatch: 0,
      agentMissing: 0,
      loginExpired: 0,
      unexplained: 0,
      escalated: 0,
      escalatedCalm: 0,
    };
    const error = { problem: "host_wait" as const, count: 1, hostWaits };
    for (const lang of LANGS) {
      setLanguage(lang);
      const text = lastErrorText(error);
      expect(text, lang).toContain("hpbox");
      expect(text, lang).not.toBe(problemText("host_wait", 1));
      expect(text, lang).not.toContain("health.");
    }
    setLanguage("en");
    expect(lastErrorText(error)).toBe(
      "1 issue waits for the worker machine “hpbox”: it answers, but its disk is nearly full. Free up space there and it starts.",
    );
    // Without the summary (an older part) the general sentence stays.
    expect(lastErrorText({ problem: "host_wait", count: 2 })).toBe(problemText("host_wait", 2));
  });
});

// Triage passes an agent over that cannot answer any issue and names it (#1407).
describe("triage faults that name the agent", () => {
  afterEach(() => {
    setLanguage("en");
  });

  it("names the agent and what to do, in every language", () => {
    for (const lang of LANGS) {
      setLanguage(lang);
      for (const cause of ["login", "model", "unsupported"]) {
        const params = stepFaultParams(`${cause}:codex`);
        expect(params).toEqual({ reason: cause, agent: "Codex" });
        const text = problemText("step_failing", undefined, params);
        expect(text, `${lang} ${cause}`).toContain("Codex");
        expect(text).not.toMatch(/[{}]/);
        expect(text).not.toBe(problemText("step_failing", undefined, { reason: "" }));
      }
    }
    setLanguage("en");
    expect(problemText("step_failing", undefined, stepFaultParams("login:gemini"))).toBe(
      "Gemini CLI is not signed in, so triage does not assess new issues. Sign in to Gemini CLI or install another coding agent; Gitoodo tries again every 15 minutes.",
    );
    // A plain code keeps its own text; an unknown agent is no name.
    expect(stepFaultParams("timeout")).toEqual({ reason: "timeout" });
    expect(stepFaultParams("login:other")).toEqual({ reason: "login" });
    expect(problemText("step_failing", undefined, stepFaultParams("login"))).toContain(
      "The coding agent is not signed in",
    );
  });
});

describe("an agent that dies right after every start (#3013)", () => {
  afterEach(() => {
    setLanguage("en");
  });

  const fault = {
    host: "winbox",
    local: false,
    kind: "start_failed" as const,
    agent: "claude_code" as const,
    reason: "The syntax is wrong.",
    since: 1_800_000_000,
    failures: 3,
    retry_at: 1_800_000_060,
  };

  it.each(LANGS)("names the log line and the computer in %s", (lang) => {
    setLanguage(lang);
    for (const local of [false, true]) {
      const { problem, params } = machineFaultParts({ ...fault, local, log_line: fault.reason });
      const text = problemText(problem, undefined, params);
      expect(text).toContain("winbox");
      expect(text).toContain("The syntax is wrong.");
      expect(text).toContain("Claude");
      expect(text).not.toMatch(/\{\w+\}/);
    }
  });

  it("stays as before without a repeated log line", () => {
    const { problem, params } = machineFaultParts(fault);
    expect(problemText(problem, undefined, params)).not.toContain("The syntax is wrong.");
  });
});
