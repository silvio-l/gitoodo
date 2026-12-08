import { describe, expect, it } from "vitest";
import type { ChatUsage, ProposalView } from "../../core/types";
import {
  CHAT_INITIAL,
  canSend,
  chatFailure,
  hasConversation,
  isProposal,
  isRunning,
  labelDiff,
  proposalFailure,
  reduceChat,
  resumeId,
  scopeKey,
  toolArgs,
  toolTarget,
  toolName,
  type ChatAction,
  type ChatEntry,
  type ChatPhase,
  type ChatState,
} from "./chat";
import type { DoctorReport } from "./doctor";

const USAGE: ChatUsage = {
  input_tokens: 1,
  output_tokens: 1,
  cache_read_tokens: 0,
  cache_creation_tokens: 0,
};

const done = (isError = false, result = ""): ChatAction => ({
  type: "turn_done",
  session_id: "s-2",
  is_error: isError,
  result,
  usage: USAGE,
  cost_usd: null,
});

function run(actions: readonly ChatAction[], from: ChatState = CHAT_INITIAL): ChatState {
  return actions.reduce(reduceChat, from);
}

/** An entry without its key, for comparison. */
type Bare = ChatEntry extends infer E ? (E extends ChatEntry ? Omit<E, "key"> : never) : never;

function shape(state: ChatState): readonly Bare[] {
  return state.entries.map(
    (entry) => Object.fromEntries(Object.entries(entry).filter(([k]) => k !== "key")) as Bare,
  );
}

describe("reduceChat: phases", () => {
  const cases: readonly (readonly [string, readonly ChatAction[], ChatPhase])[] = [
    ["start", [{ type: "local_start" }], "starting"],
    ["start returns", [{ type: "local_start" }, { type: "local_started" }], "ready"],
    [
      "started event before the command returns",
      [{ type: "local_start" }, { type: "started", session_id: "s", model: null, tools: [] }],
      "ready",
    ],
    [
      "send makes busy",
      [{ type: "local_start" }, { type: "local_started" }, { type: "local_send", text: "hi" }],
      "busy",
    ],
    [
      "init during a turn keeps busy",
      [
        { type: "local_start" },
        { type: "local_started" },
        { type: "local_send", text: "hi" },
        { type: "started", session_id: "s", model: "m", tools: [] },
      ],
      "busy",
    ],
    [
      "turn done",
      [
        { type: "local_start" },
        { type: "local_started" },
        { type: "local_send", text: "x" },
        done(),
      ],
      "ready",
    ],
    [
      "start fails",
      [{ type: "local_start" }, { type: "local_failed", failure: "cli_missing" }],
      "failed",
    ],
    [
      "send fails",
      [
        { type: "local_start" },
        { type: "local_started" },
        { type: "local_send", text: "x" },
        { type: "local_failed", failure: "chat_send_failed" },
      ],
      "ready",
    ],
    [
      "send to a dead session",
      [
        { type: "local_start" },
        { type: "local_started" },
        { type: "local_send", text: "x" },
        { type: "local_failed", failure: "chat_not_running" },
      ],
      "ended",
    ],
    ["process ends", [{ type: "local_start" }, { type: "ended", code: 0 }], "ended"],
    ["turn done after the end stays ended", [{ type: "ended", code: 1 }, done()], "ended"],
    ["late local_started after a failure", [{ type: "local_started" }], "idle"],
    [
      "clear while busy",
      [
        { type: "local_start" },
        { type: "local_started" },
        { type: "local_send", text: "x" },
        { type: "local_clear" },
      ],
      "ready",
    ],
  ];
  it.each(cases)("%s", (_name, actions, phase) => {
    expect(run(actions).phase).toBe(phase);
  });
});

describe("reduceChat: entries", () => {
  const ready = run([{ type: "local_start" }, { type: "local_started" }]);
  const cases: readonly (readonly [string, readonly ChatAction[], readonly Bare[]])[] = [
    ["user message", [{ type: "local_send", text: "hi" }], [{ kind: "user", text: "hi" }]],
    [
      "consecutive text blocks merge",
      [
        { type: "text", text: "a" },
        { type: "text", text: "b" },
      ],
      [{ kind: "assistant", text: "a\n\nb" }],
    ],
    [
      "a tool call splits text",
      [
        { type: "text", text: "a" },
        { type: "tool_use", id: "t1", name: "mcp__gitoodo__ledger_list", input: { repo: "x" } },
        { type: "text", text: "b" },
      ],
      [
        { kind: "assistant", text: "a" },
        {
          kind: "tool",
          toolId: "t1",
          name: "ledger_list",
          args: "repo: x",
          target: "x",
          outcome: null,
        },
        { kind: "assistant", text: "b" },
      ],
    ],
    [
      "a turn with only tool activity completes without an empty notice",
      [
        { type: "local_send", text: "check" },
        { type: "tool_use", id: "t1", name: "Read", input: null },
        { type: "tool_use", id: "t2", name: "Read", input: null },
        { type: "tool_result", id: "t1", text: "ok", is_error: false },
        { type: "tool_result", id: "t2", text: "no", is_error: true },
        done(),
      ],
      [
        { kind: "user", text: "check" },
        {
          kind: "tool",
          toolId: "t1",
          name: "Read",
          args: "",
          target: null,
          outcome: { text: "ok", isError: false },
        },
        {
          kind: "tool",
          toolId: "t2",
          name: "Read",
          args: "",
          target: null,
          outcome: { text: "no", isError: true },
        },
      ],
    ],
    [
      "result for an unknown call is ignored",
      [{ type: "tool_result", id: "nope", text: "x", is_error: false }],
      [],
    ],
    [
      "failed turn adds an error row",
      [done(true, "rate limited")],
      [{ kind: "turn_error", text: "rate limited" }],
    ],
    [
      "only the empty turn gets a notice, even if completion repeats",
      [
        { type: "local_send", text: "first" },
        { type: "text", text: "reply" },
        done(),
        { type: "local_send", text: "second" },
        { type: "text", text: "  " },
        done(),
        done(),
      ],
      [
        { kind: "user", text: "first" },
        { kind: "assistant", text: "reply" },
        { kind: "user", text: "second" },
        { kind: "empty_reply" },
      ],
    ],
    [
      "other and malformed change nothing",
      [
        { type: "other", kind: "system" },
        { type: "malformed", line: "{" },
      ],
      [],
    ],
    ["clear forgets everything", [{ type: "local_send", text: "x" }, { type: "local_clear" }], []],
  ];
  it.each(cases)("%s", (_name, actions, entries) => {
    expect(shape(run(actions, ready))).toEqual(entries);
  });

  it("explains the step limit and accepts the next message in the same session", () => {
    const state = run(
      [{ type: "local_send", text: "check" }, done(true, "error_max_turns")],
      ready,
    );
    expect(shape(state)).toEqual([{ kind: "user", text: "check" }, { kind: "turn_limit" }]);
    expect(canSend(state, "Weiter")).toBe(true);
    expect(run([{ type: "local_send", text: "Weiter" }], state).sessionId).toBe("s-2");
  });

  it("keys stay unique", () => {
    const state = run(
      [
        { type: "local_send", text: "a" },
        { type: "text", text: "b" },
        { type: "tool_use", id: "t", name: "x", input: {} },
        done(true, "e"),
      ],
      ready,
    );
    const keys = state.entries.map((e) => e.key);
    expect(new Set(keys).size).toBe(keys.length);
  });

  it("returns the same state for no-op events", () => {
    expect(reduceChat(ready, { type: "other", kind: "x" })).toBe(ready);
    expect(reduceChat(ready, { type: "tool_result", id: "x", text: "", is_error: false })).toBe(
      ready,
    );
  });
});

describe("reduceChat: session, failure, exit", () => {
  it.each([
    [
      "init sets the session",
      [{ type: "started", session_id: "s-1", model: "opus", tools: [] }],
      "s-1",
    ],
    [
      "empty init id keeps none",
      [{ type: "started", session_id: "", model: null, tools: [] }],
      null,
    ],
    ["turn done updates the session", [done()], "s-2"],
  ] as const)("%s", (_name, actions, session) => {
    expect(run(actions).sessionId).toBe(session);
  });

  it("a new start clears failure and exit code", () => {
    const state = run([
      { type: "local_start" },
      { type: "local_failed", failure: "chat_start_failed" },
      { type: "ended", code: 2 },
      { type: "local_start" },
    ]);
    expect([state.failure, state.exitCode]).toEqual([null, null]);
  });

  it("the end keeps the exit code", () => {
    expect(run([{ type: "ended", code: 3 }]).exitCode).toBe(3);
  });
});

describe("chatFailure", () => {
  it.each([
    [{ kind: "orchestrator", reason: "cli_missing" }, "cli_missing"],
    [{ kind: "orchestrator", reason: "agent_not_installed" }, "agent_not_installed"],
    [{ kind: "orchestrator", reason: "agent_not_logged_in" }, "agent_not_logged_in"],
    [{ kind: "orchestrator", reason: "chat_start_failed" }, "chat_start_failed"],
    [{ kind: "orchestrator", reason: "chat_not_running" }, "chat_not_running"],
    [{ kind: "orchestrator", reason: "chat_send_failed" }, "chat_send_failed"],
    [{ kind: "orchestrator", reason: "something_new" }, "unknown"],
    [{ kind: "network", reason: "cli_missing" }, "unknown"],
    ["boom", "unknown"],
    [null, "unknown"],
  ] as const)("%j → %s", (err, failure) => {
    expect(chatFailure(err)).toBe(failure);
  });
});

describe("toolName and toolArgs", () => {
  it.each([
    ["mcp__gitoodo__ledger_list_items", "ledger_list_items"],
    ["mcp__other__x", "mcp__other__x"],
    ["Read", "Read"],
  ])("%s → %s", (name, short) => {
    expect(toolName(name)).toBe(short);
  });

  it.each([
    [null, ""],
    [undefined, ""],
    [{}, ""],
    [{ repo: "a/b", n: 3, open: true, x: null }, "repo: a/b, n: 3, open: true, x: null"],
    [{ list: [1, 2] }, "list: [1,2]"],
    [{ text: "a\n  b" }, "text: a b"],
    ["plain", "plain"],
    [[1, 2], "[1,2]"],
    [{ long: "x".repeat(100) }, `long: ${"x".repeat(100)}`],
  ])("%j → %s", (input, args) => {
    expect(toolArgs(input)).toBe(args);
  });

  it.each([
    [null, null],
    ["o/r", null],
    [{}, null],
    [{ repo: "o/r", readiness: "ready" }, "o/r"],
    [{ repo: "  " }, null],
    [{ key: "acct/o/r#12", change: "comment" }, "o/r #12"],
    [{ key: "worker-7", repo: "o/r" }, "o/r"],
    [{ key: "worker-7" }, null],
  ])("target of %j → %s", (input, target) => {
    expect(toolTarget(input)).toBe(target);
  });
});

describe("canSend, isRunning, resumeId", () => {
  const at = (phase: ChatPhase): ChatState => ({ ...CHAT_INITIAL, phase });

  it.each([
    ["ready", "hi", true],
    ["ready", "  \n", false],
    ["busy", "hi", false],
    ["starting", "hi", false],
    ["ended", "hi", false],
  ] as const)("canSend %s %j → %s", (phase, draft, ok) => {
    expect(canSend(at(phase), draft)).toBe(ok);
  });

  it.each([
    ["idle", false],
    ["starting", true],
    ["ready", true],
    ["busy", true],
    ["ended", false],
    ["failed", false],
  ] as const)("isRunning %s → %s", (phase, running) => {
    expect(isRunning(at(phase))).toBe(running);
  });

  it("resumes only a conversation with entries", () => {
    const withSession = { ...CHAT_INITIAL, sessionId: "s" };
    expect(resumeId(withSession)).toBeNull();
    expect(resumeId(run([{ type: "local_send", text: "x" }], withSession))).toBe("s");
  });

  it("a system check alone is no conversation to resume", () => {
    const withSession = { ...CHAT_INITIAL, sessionId: "s" };
    const state = run([{ type: "local_doctor_start" }], withSession);
    expect(hasConversation(state.entries)).toBe(false);
    expect(resumeId(state)).toBeNull();
  });
});

describe("system check entries (/doctor)", () => {
  const report: DoctorReport = {
    items: [],
    counts: { ok: 0, attention: 0, problem: 0 },
    overall: "ok",
    at: 7,
  };

  it("starts a running entry, fills it, and a recheck resets the same entry", () => {
    const started = run([{ type: "local_doctor_start" }]);
    const [entry] = started.entries;
    expect(entry).toMatchObject({ kind: "doctor", report: null });
    const key = entry?.key ?? -1;
    const done = run([{ type: "local_doctor_done", key, report }], started);
    expect(done.entries).toEqual([{ kind: "doctor", key, report }]);
    const again = run([{ type: "local_doctor_start", key }], done);
    expect(again.entries).toEqual([{ kind: "doctor", key, report: null }]);
    expect(again.nextKey).toBe(done.nextKey);
  });

  it("ignores results for an entry that is gone", () => {
    const cleared = run([{ type: "local_doctor_done", key: 99, report }]);
    expect(cleared).toBe(CHAT_INITIAL);
  });
});

describe("scopeKey (#339)", () => {
  it("keys tell scopes apart", () => {
    const keys = [
      scopeKey({ kind: "all" }),
      scopeKey({ kind: "repo", account: "a", repo: "o/r" }),
      scopeKey({ kind: "repo", account: "b", repo: "o/r" }),
      scopeKey({ kind: "item", account: "a", repo: "o/r", number: 7 }),
      scopeKey({ kind: "item", account: "a", repo: "o/r", number: 8 }),
    ];
    expect(new Set(keys).size).toBe(keys.length);
  });
});

describe("proposal cards (#340)", () => {
  const VIEW: ProposalView = {
    id: "p1",
    proposal: {
      account: "a",
      repo: "o/r",
      number: 7,
      item_kind: "issue",
      change: { kind: "labels", add: ["bug"], remove: ["wip"] },
    },
    state: { phase: "pending" },
    preview: {
      title: "Crash",
      body: null,
      before: { open: true, labels: ["wip", "ui"] },
      after: { open: true, labels: ["ui", "bug"] },
    },
    preview_error: null,
  };

  it("loads, applies and refuses through the card", () => {
    const loaded = run([{ type: "local_proposal", view: VIEW }]);
    expect(loaded.proposals["p1"]).toEqual({ view: VIEW, busy: false, failure: null });

    const busy = run([{ type: "local_proposal_busy", id: "p1" }], loaded);
    expect(busy.proposals["p1"]?.busy).toBe(true);

    const applied = run(
      [
        {
          type: "local_proposal_state",
          id: "p1",
          state: { phase: "applied", link: "https://x/7" },
        },
      ],
      busy,
    );
    expect(applied.proposals["p1"]).toEqual({
      view: { ...VIEW, state: { phase: "applied", link: "https://x/7" } },
      busy: false,
      failure: null,
    });

    const refused = run(
      [
        { type: "local_proposal_busy", id: "p1" },
        { type: "local_proposal_failed", id: "p1", failure: "proposal_settled" },
      ],
      applied,
    );
    expect(refused.proposals["p1"]?.busy).toBe(false);
    expect(refused.proposals["p1"]?.failure).toBe("proposal_settled");
    expect(refused.proposals["p1"]?.view?.state.phase).toBe("applied");
  });

  it("a failed load leaves a card without a view, and a clear forgets all cards", () => {
    const failed = run([{ type: "local_proposal_failed", id: "p2", failure: "unknown" }]);
    expect(failed.proposals["p2"]).toEqual({ view: null, busy: false, failure: "unknown" });
    const late = run(
      [{ type: "local_proposal_state", id: "p2", state: { phase: "discarded" } }],
      failed,
    );
    expect(late.proposals["p2"]?.view).toBeNull();
    expect(run([{ type: "local_clear" }], late).proposals).toEqual({});
  });

  it("only an accepted propose call gets a card", () => {
    const propose = "mcp__gitoodo__forge_propose_change";
    const state = run([
      { type: "tool_use", id: "a", name: propose, input: null },
      { type: "tool_result", id: "a", text: "", is_error: false },
      { type: "tool_use", id: "b", name: propose, input: null },
      { type: "tool_result", id: "b", text: "", is_error: true },
      { type: "tool_use", id: "c", name: propose, input: null },
      { type: "tool_use", id: "d", name: "mcp__gitoodo__context_item", input: null },
      { type: "tool_result", id: "d", text: "", is_error: false },
    ]);
    const ids = state.entries.filter(isProposal).map((e) => (e.kind === "tool" ? e.toolId : ""));
    expect(ids).toEqual(["a"]);
  });

  it("reads refusals and label changes", () => {
    expect(proposalFailure({ kind: "orchestrator", reason: "proposal_settled" })).toBe(
      "proposal_settled",
    );
    expect(proposalFailure({ kind: "orchestrator", reason: "proposal_unknown" })).toBe(
      "proposal_unknown",
    );
    expect(proposalFailure({ kind: "forge", reason: "proposal_settled" })).toBe("unknown");
    expect(proposalFailure("boom")).toBe("unknown");

    expect(labelDiff(VIEW.preview?.before ?? null, VIEW.preview?.after ?? null)).toEqual({
      added: ["bug"],
      removed: ["wip"],
    });
    expect(labelDiff(null, { open: true, labels: ["x"] })).toEqual({ added: ["x"], removed: [] });
    expect(labelDiff({ open: true, labels: ["x"] }, null)).toEqual({ added: [], removed: [] });
  });
});

describe("reduceChat: a message the session did not get (#1218)", () => {
  const ready: readonly ChatAction[] = [{ type: "local_start" }, { type: "local_started" }];
  const failed = run([
    ...ready,
    { type: "local_send", text: "Wie steht es?" },
    { type: "local_failed", failure: "chat_send_failed" },
  ]);

  it("stays in the log marked as not sent", () => {
    expect(shape(failed)).toEqual([{ kind: "user", text: "Wie steht es?", unsent: true }]);
  });

  it("goes again in place, without a second entry", () => {
    const key = failed.entries[0]?.key ?? -1;
    const again = run([{ type: "local_send", text: "Wie steht es?", key }], failed);
    expect(shape(again)).toEqual([{ kind: "user", text: "Wie steht es?" }]);
    expect(again.phase).toBe("busy");
  });

  it("marks nothing for other failures", () => {
    const ended = run([
      ...ready,
      { type: "local_send", text: "x" },
      { type: "local_failed", failure: "chat_not_running" },
    ]);
    expect(shape(ended)).toEqual([{ kind: "user", text: "x" }]);
  });
});

describe("log scrolling after a system check (#1300)", () => {
  it("scrolls to the check's head when it is the newest entry", async () => {
    const { lastDoctorKey, logScrollTop } = await import("./chat");
    expect(lastDoctorKey([{ kind: "doctor", key: 4, report: null }])).toBe(4);
    expect(lastDoctorKey([{ kind: "assistant", key: 5, text: "x" }])).toBeNull();
    expect(logScrollTop({ scrollTop: 100, scrollHeight: 900, headOffset: 250 })).toBe(350);
  });
  it("follows the end for streamed text", async () => {
    const { logScrollTop } = await import("./chat");
    expect(logScrollTop({ scrollTop: 100, scrollHeight: 900, headOffset: null })).toBe(900);
  });
});
