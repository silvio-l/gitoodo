import { describe, expect, it } from "vitest";
import type { AgentChoice, OwnSession } from "../../core/agentSession";
import { agentGates } from "../../core/agentUsage";
import type { DispatcherStatusReply, ProviderUsage, UsageWait } from "../../core/types";
import {
  activeSelection,
  announceStarted,
  choiceReady,
  cleanupProgress,
  copyInUse,
  holdsText,
  limitOf,
  preselectWorkspace,
  readyChoices,
  sessionOrder,
  startedVersion,
  subscribeStarted,
  takeStarted,
} from "./ownSessionModel";

const NOW = 1_800_000_000 * 1000;

function session(over: Partial<OwnSession>): OwnSession {
  return {
    id: "w-000000000001",
    key: "own:w-000000000001",
    account: "acc",
    repo: "acme/atlas",
    agent: "claude_code",
    workspace: "local_copy",
    branch: null,
    issue: null,
    started_at: NOW,
    ended: false,
    kept: false,
    holds: null,
    ...over,
  };
}

function provider(agent: ProviderUsage["agent"], wait?: UsageWait): ProviderUsage {
  return {
    agent,
    ready: true,
    usage: {
      five_hour: null,
      seven_day: null,
      models: {},
      updated_at: null,
      stale: true,
      source: null,
    },
    blocked: false,
    locked_until: null,
    ...(wait === undefined ? {} : { wait }),
  };
}

function running(providers: ProviderUsage[], queued = 0): DispatcherStatusReply {
  return {
    state: "running",
    status: {
      usage: provider("claude_code").usage,
      threshold_percent: 90,
      throttled: false,
      locked_until: null,
      workers: 0,
      max_workers: 2,
      queued,
      providers,
    },
  };
}

describe("own sessions (#991)", () => {
  it("keeps a second session out of a working copy one already uses", () => {
    const inCopy = [session({})];
    expect(copyInUse(inCopy)).toBe(true);
    expect(preselectWorkspace("local_copy", inCopy)).toBe("worktree");
    expect(preselectWorkspace(undefined, inCopy)).toBe("worktree");
    // An ended session or one in a worktree leaves the copy free.
    const free = [session({ ended: true }), session({ id: "w-2", workspace: "worktree" })];
    expect(copyInUse(free)).toBe(false);
    expect(preselectWorkspace(undefined, free)).toBe("local_copy");
    expect(preselectWorkspace("worktree", [])).toBe("worktree");
  });

  it("lists running sessions first, newest first", () => {
    const list = [
      session({ id: "old", started_at: NOW - 2000 }),
      session({ id: "ended", started_at: NOW, ended: true }),
      session({ id: "new", started_at: NOW - 1000 }),
    ];
    expect(sessionOrder(list).map((s) => s.id)).toEqual(["new", "old", "ended"]);
  });

  it("names the usage limit of the chosen agent, even with nothing in the queue", () => {
    const reply = running([
      provider("claude_code", { kind: "limit", window: "five_hour", until: 1_800_000_600 }),
      provider("codex", { kind: "checking" }),
    ]);
    const gates = agentGates(reply, NOW);
    expect(limitOf(gates, "claude_code")?.gate).toEqual({
      kind: "limit",
      window: "five_hour",
      until: 1_800_000_600 * 1000,
    });
    // Checking is no limit; an agent without a gate and no dispatcher show nothing.
    expect(limitOf(gates, "codex")).toBeNull();
    expect(limitOf(gates, "gemini")).toBeNull();
    expect(agentGates(null, NOW)).toEqual([]);
    expect(agentGates({ state: "offline", status: null }, NOW)).toEqual([]);
  });

  it("opens a started session once on its repository's page", () => {
    let told = 0;
    const stop = subscribeStarted(() => {
      told += 1;
    });
    const before = startedVersion();
    announceStarted(session({ id: "w-abc" }));
    expect(told).toBe(1);
    expect(startedVersion()).toBe(before + 1);
    expect(takeStarted("acc/acme/other")).toBeNull();
    expect(takeStarted("acc/acme/atlas")).toBe("w-abc");
    expect(takeStarted("acc/acme/atlas")).toBeNull();
    stop();
    announceStarted(session({}));
    expect(told).toBe(1);
  });

  it("says visibly what a running cleanup choice does", () => {
    expect(cleanupProgress("push")).toContain("pushing");
    expect(cleanupProgress("backup")).toBe(cleanupProgress("push"));
    expect(cleanupProgress("discard")).toBe("Removing the worktree …");
    expect(cleanupProgress(null)).toBe("Working …");
  });

  it("says what a kept worktree holds, unknown contents as such", () => {
    const kept = (holds: OwnSession["holds"]) =>
      holdsText(session({ workspace: "worktree", ended: true, kept: true, holds }));
    expect(kept({ dirty: true, commits: 2, known: true })).toBe(
      "2 unsaved commits · uncommitted changes",
    );
    expect(kept({ dirty: false, commits: 1, known: true })).toBe("1 unsaved commit");
    expect(kept({ dirty: false, commits: 0, known: false })).toBe("Contents could not be read");
    expect(kept(null)).toBe("Contents could not be read");
    // A half-removed folder whose branch is on a remote: only leftover files.
    expect(kept({ dirty: true, commits: 0, known: true, leftover: true })).toBe(
      "Only untracked leftover files (the branch is kept)",
    );
    // A kept one sorts after running sessions.
    const running = session({ id: "w-1" });
    const left = session({ id: "w-2", ended: true, kept: true, started_at: NOW + 1 });
    expect(sessionOrder([left, running]).map((s) => s.id)).toEqual(["w-1", "w-2"]);
  });
});

describe("session agent readiness and selection (#2420)", () => {
  const allChoices: readonly AgentChoice[] = [
    { kind: "claude_code", installed: true, ready: true, install: "claude" },
    { kind: "codex", installed: true, ready: true, install: "codex" },
    { kind: "antigravity", installed: true, ready: true, install: "agy" },
    { kind: "gemini", installed: true, ready: false, install: "gemini" },
    { kind: "opencode", installed: false, ready: false, install: "opencode" },
    { kind: "pi", installed: false, ready: false, install: "pi" },
  ];

  it("shows only agents that are installed and signed in, including Antigravity", () => {
    expect(readyChoices(allChoices, null).map((c) => c.kind)).toEqual([
      "claude_code",
      "codex",
      "antigravity",
    ]);
    // Older cores omit `ready` and report only `installed`.
    expect(choiceReady({ kind: "antigravity", installed: true, install: "" }, null)).toBe(true);
    expect(choiceReady({ kind: "gemini", installed: false, install: "" }, null)).toBe(false);
  });

  it("excludes agents the running dispatcher reports as signed out or with ended subscription", () => {
    const reply: DispatcherStatusReply = {
      state: "running",
      status: {
        usage: provider("claude_code").usage,
        threshold_percent: 90,
        throttled: false,
        locked_until: null,
        workers: 0,
        max_workers: 2,
        queued: 0,
        signed_out: { local: ["claude_code"], hpbox: ["antigravity"] },
        providers: [
          {
            ...provider("codex"),
            usage: {
              ...provider("codex").usage,
              problem: { kind: "not_signed_in" },
            },
          },
          { ...provider("gemini"), subscription_ended: true },
          // Antigravity is ready even when signed out on another worker machine or with 0 % share.
        ],
      },
    };
    const choices: readonly AgentChoice[] = [
      { kind: "claude_code", installed: true, ready: true, install: "" },
      { kind: "codex", installed: true, ready: true, install: "" },
      { kind: "antigravity", installed: true, ready: true, install: "" },
      { kind: "gemini", installed: true, ready: true, install: "" },
    ];
    expect(readyChoices(choices, reply).map((c) => c.kind)).toEqual(["antigravity"]);
  });

  it("falls back to Terminal when no agent is ready and keeps explicit picks while offered", () => {
    expect(
      activeSelection({
        ready: [],
        offerTerminal: true,
        picked: null,
        last: "codex",
        chat: "claude_code",
      }),
    ).toEqual({ plain: true, agent: null });

    expect(
      activeSelection({
        ready: ["claude_code", "antigravity"],
        offerTerminal: true,
        picked: "antigravity",
        last: "claude_code",
        chat: "claude_code",
      }),
    ).toEqual({ plain: false, agent: "antigravity" });

    expect(
      activeSelection({
        ready: ["claude_code", "antigravity"],
        offerTerminal: true,
        picked: "terminal",
        last: "claude_code",
        chat: "claude_code",
      }),
    ).toEqual({ plain: true, agent: null });

    // If the previously picked agent becomes unavailable, fall back to a ready one.
    expect(
      activeSelection({
        ready: ["antigravity"],
        offerTerminal: true,
        picked: "codex",
        last: "codex",
        chat: "claude_code",
      }),
    ).toEqual({ plain: false, agent: "antigravity" });

    // Issue sessions do not offer Terminal: keep the chat agent so the dialog can explain why.
    expect(
      activeSelection({
        ready: [],
        offerTerminal: false,
        picked: null,
        last: undefined,
        chat: "claude_code",
      }),
    ).toEqual({ plain: false, agent: "claude_code" });
  });
});
