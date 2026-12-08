import { describe, expect, it } from "vitest";
import type { TerminalEvent } from "../../core/types";
import {
  afterRetry,
  attachFailure,
  decodeOutput,
  fillHeight,
  type FlowBox,
  type FlowTree,
  holdWorkers,
  isFollowing,
  isMaximized,
  MIN_FILL,
  nextStatus,
  RECONNECT_MS,
  RETRY_MAX_MS,
  RETRY_MS,
  retryDelay,
  setMaximized,
  spaceBelow,
  runningAgents,
  runningKeys,
  terminalKeyAction,
  workerKey,
  terminalWorker,
  terminalRunKey,
  type SessionStatus,
  type TerminalKeyInput,
} from "./terminal";

function run(events: TerminalEvent[]): SessionStatus {
  return events.reduce<SessionStatus>(nextStatus, { kind: "connecting" });
}

describe("live terminal state", () => {
  it("builds the dispatcher's worker key and finds running workers", () => {
    const key = workerKey("acc", "owner/repo", 7);
    expect(key).toBe("acc/owner/repo#7");
    const workers = [
      { issue: key, worker: "w1", host: "mac", restarts: 0 },
      { issue: "automation:context-optimization", worker: "w2", host: "local", restarts: 0 },
    ];
    expect(runningKeys({ state: "running", workers }).get(key)).toBe("mac");
    expect(runningKeys({ state: "running", workers }).size).toBe(1);
    expect(runningKeys({ state: "offline", workers }).size).toBe(0);
    expect(runningKeys({ state: "unsupported", workers: [] }).size).toBe(0);
  });

  it("keeps the last worker after exit and attaches a fresh terminal to each replacement", () => {
    const first = { issue: "a/o/r#1", worker: "w1", host: "remote", restarts: 0 };
    expect(terminalWorker(first, [])).toBe(first);
    for (const next of [
      { ...first, worker: "w2" },
      { ...first, restarts: 1 },
    ]) {
      expect(terminalWorker(first, [next])).toBe(next);
      expect(terminalRunKey(next)).not.toBe(terminalRunKey(first));
    }
  });

  it("names each running worker's agent, null where the dispatcher names none (#966)", () => {
    const workers = [
      { issue: "a/o/r#1", worker: "w1", host: "local", restarts: 0, agent: "codex" as const },
      { issue: "a/o/r#2", worker: "w2", host: "local", restarts: 0 },
    ];
    const agents = runningAgents({ state: "running", workers });
    expect(agents.get("a/o/r#1")).toBe("codex");
    expect(agents.get("a/o/r#2")).toBeNull();
    expect(agents.has("a/o/r#3")).toBe(false);
    expect(runningAgents({ state: "offline", workers }).size).toBe(0);
  });

  it("goes live on output and stays final after the session ends", () => {
    const out: TerminalEvent = { kind: "output", data: "aGk=" };
    expect(run([])).toEqual({ kind: "connecting" });
    expect(run([out, out])).toEqual({ kind: "live" });
    expect(run([out, { kind: "exit", code: 3 }, out, { kind: "closed" }])).toEqual({
      kind: "exited",
      code: 3,
    });
    expect(run([{ kind: "exit" }])).toEqual({ kind: "exited", code: null });
    expect(run([{ kind: "refused" }, out])).toEqual({ kind: "refused" });
    // Closed without the end: the dispatcher went away (#965), the view attaches again.
    expect(run([out, { kind: "closed" }])).toEqual({ kind: "reconnecting" });
    expect(run([out, { kind: "closed" }, out])).toEqual({ kind: "live" });
    // The worker's size arrives before the screen: the session is live without output.
    expect(run([{ kind: "size", cols: 120, rows: 40 }])).toEqual({ kind: "live" });
  });

  it("maps attach errors to a reason", () => {
    expect(attachFailure({ kind: "terminal", reason: "offline", message: "" })).toBe("offline");
    expect(attachFailure({ kind: "terminal", reason: "unsupported" })).toBe("unsupported");
    expect(attachFailure({ kind: "terminal", reason: "protocol" })).toBe("failed");
    expect(attachFailure({ kind: "orchestrator", reason: "offline" })).toBe("failed");
    expect(attachFailure("boom")).toBe("failed");
  });

  it("decodes base64 output to raw bytes, invalid input to nothing", () => {
    expect(Array.from(decodeOutput("G1sxbWjDpA=="))).toEqual([
      0x1b, 0x5b, 0x31, 0x6d, 0x68, 0xc3, 0xa4,
    ]);
    expect(decodeOutput("not base64!").length).toBe(0);
  });
});

function key(k: string, mods: Partial<TerminalKeyInput> = {}): TerminalKeyInput {
  return { key: k, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods };
}

describe("terminal key routing", () => {
  it("sends every plain key, Esc and Tab included, to the agent", () => {
    for (const mac of [true, false]) {
      for (const k of ["a", "Enter", "Escape", "Tab", "ArrowUp", "Backspace"]) {
        expect(terminalKeyAction(key(k), mac, true)).toBe("agent");
      }
      expect(terminalKeyAction(key("Tab", { shiftKey: true }), mac, false)).toBe("agent");
    }
  });

  it("maximizes on Cmd-Shift-M (macOS) or Ctrl-Shift-M, never on the plain keys", () => {
    expect(terminalKeyAction(key("M", { metaKey: true, shiftKey: true }), true, false)).toBe(
      "maximize",
    );
    expect(terminalKeyAction(key("M", { ctrlKey: true, shiftKey: true }), false, false)).toBe(
      "maximize",
    );
    // The other platform's chord, Ctrl-M (Enter) and Alt variants stay the agent's.
    expect(terminalKeyAction(key("M", { ctrlKey: true, shiftKey: true }), true, false)).toBe(
      "agent",
    );
    expect(terminalKeyAction(key("m", { ctrlKey: true }), false, false)).toBe("agent");
    expect(
      terminalKeyAction(key("M", { ctrlKey: true, shiftKey: true, altKey: true }), false, false),
    ).toBe("agent");
  });

  it("remembers the maximized state per session", () => {
    expect(isMaximized("acc/o/r#1")).toBe(false);
    expect(setMaximized("acc/o/r#1", true)).toBe(true);
    expect(isMaximized("acc/o/r#1")).toBe(true);
    expect(isMaximized("own:w-1")).toBe(false);
    expect(setMaximized("acc/o/r#1", false)).toBe(false);
    expect(isMaximized("acc/o/r#1")).toBe(false);
  });

  it("leaves the terminal on Shift-Esc on every platform", () => {
    expect(terminalKeyAction(key("Escape", { shiftKey: true }), true, false)).toBe("leave");
    expect(terminalKeyAction(key("Escape", { shiftKey: true }), false, true)).toBe("leave");
  });

  it("macOS: Cmd-C copies and Cmd-V pastes, Ctrl-C always reaches the agent", () => {
    expect(terminalKeyAction(key("c", { metaKey: true }), true, true)).toBe("copy");
    expect(terminalKeyAction(key("c", { metaKey: true }), true, false)).toBe("copy");
    expect(terminalKeyAction(key("v", { metaKey: true }), true, false)).toBe("paste");
    expect(terminalKeyAction(key("c", { ctrlKey: true }), true, true)).toBe("agent");
    expect(terminalKeyAction(key("c", { ctrlKey: true }), true, false)).toBe("agent");
    expect(terminalKeyAction(key("v", { ctrlKey: true }), true, false)).toBe("agent");
  });

  it("Windows/Linux: Ctrl-C copies a selection, otherwise interrupts; Ctrl-Shift-C copies", () => {
    expect(terminalKeyAction(key("c", { ctrlKey: true }), false, true)).toBe("copy");
    expect(terminalKeyAction(key("c", { ctrlKey: true }), false, false)).toBe("agent");
    expect(terminalKeyAction(key("C", { ctrlKey: true, shiftKey: true }), false, false)).toBe(
      "copy",
    );
    expect(terminalKeyAction(key("v", { ctrlKey: true }), false, false)).toBe("paste");
    expect(terminalKeyAction(key("V", { ctrlKey: true, shiftKey: true }), false, false)).toBe(
      "paste",
    );
    expect(terminalKeyAction(key("d", { ctrlKey: true }), false, true)).toBe("agent");
    expect(terminalKeyAction(key("c", { ctrlKey: true, altKey: true }), false, true)).toBe("agent");
  });
});

describe("terminal follow state", () => {
  it("follows at the bottom and pauses when scrolled up", () => {
    expect(isFollowing(0, 0)).toBe(true);
    expect(isFollowing(120, 120)).toBe(true);
    expect(isFollowing(80, 120)).toBe(false);
  });
});

describe("terminal fill height", () => {
  it("fits the whole page when the terminal keeps enough room", () => {
    expect(fillHeight(900, 200, 120, 24)).toBe(676);
  });

  it("fills the pane with the session view alone in a short pane", () => {
    expect(fillHeight(600, 300, 120, 24)).toBe(456);
    expect(fillHeight(300, 300, 120, 24)).toBe(MIN_FILL);
  });
});

describe("terminal space below (#1935)", () => {
  interface Node {
    readonly box: FlowBox;
    readonly kids: Node[];
    up: Node | null;
  }
  const node = (box: Partial<FlowBox> & { top: number; bottom: number }, kids: Node[] = []) => {
    const made: Node = {
      box: {
        marginTop: 0,
        marginBottom: 0,
        paddingBottom: 0,
        borderBottom: 0,
        gap: 0,
        inFlow: true,
        ...box,
      },
      kids,
      up: null,
    };
    for (const kid of kids) kid.up = made;
    return made;
  };
  const tree: FlowTree<Node> = {
    parent: (n) => n.up,
    children: (n) => n.kids,
    box: (n) => n.box,
  };
  // The session view in a pane 900px high: header 0–200, the screen below it, the view padded by
  // 12px, the pane by 12px. `wrap` is the content wrapper the screen's view sits in.
  const page = (screenBottom: number, wrapBottom: number, after: Node[] = []) => {
    const screen = node({ top: 200, bottom: screenBottom });
    const frame = node({ top: 200, bottom: screenBottom }, [screen]);
    const head = node({ top: 0, bottom: 188 });
    const view = node({ top: 0, bottom: screenBottom + 12, paddingBottom: 12, gap: 12 }, [
      head,
      frame,
    ]);
    const wrap = node({ top: 0, bottom: wrapBottom }, [view, ...after]);
    const pane = node({ top: 0, bottom: 900, paddingBottom: 12 }, [wrap]);
    return { screen, pane };
  };

  it("does not count the empty room of a wrapper that fills the pane", () => {
    // A screen left small (400px) inside a wrapper stretched to the pane's end: the room below it
    // is empty, so the screen grows to the full height on the next measurement.
    const small = page(400, 888);
    const below = spaceBelow(small.screen, small.pane, tree);
    expect(below).toBe(24);
    expect(fillHeight(900, 200, 120, below)).toBe(676);
    // Grown, the measurement stays where it is: no fixed point at any other height.
    const grown = page(876, 888);
    expect(spaceBelow(grown.screen, grown.pane, tree)).toBe(24);
  });

  it("counts real content below the screen, not content beside it or out of the flow", () => {
    const footer = node({ top: 420, bottom: 460, marginTop: 8 });
    const beside = node({ top: 0, bottom: 300 });
    const overlay = node({ top: 500, bottom: 600, inFlow: false });
    const hidden = node({ top: 470, bottom: 470 });
    const filled = page(400, 888, [footer, beside, overlay, hidden]);
    // Only the footer is below the view: its height and margin on top of the paddings.
    expect(spaceBelow(filled.screen, filled.pane, tree)).toBe(24 + 48);
  });
});

describe("workers across a dispatcher update (#965)", () => {
  const worker = { issue: "a/o/r#1", worker: "w1", host: "local", restarts: 0 };
  const running = { state: "running" as const, workers: [worker] };
  const offline = { state: "offline" as const, workers: [] };

  it("keeps the running sessions while the dispatcher is away, then says it did not come back", () => {
    const live = holdWorkers(null, running, 0);
    expect(live).toEqual({ reply: running, lostAt: null, phase: "live" });
    const away = holdWorkers(live, offline, 1000);
    expect(away).toEqual({ reply: running, lostAt: 1000, phase: "reconnecting" });
    // A failed poll counts as away too; the wait runs from the first miss.
    const still = holdWorkers(away, null, 1000 + RECONNECT_MS - 1);
    expect(still?.phase).toBe("reconnecting");
    expect(still?.lostAt).toBe(1000);
    const lost = holdWorkers(still, null, 1000 + RECONNECT_MS);
    expect(lost).toEqual({ reply: offline, lostAt: 1000, phase: "lost" });
    expect(holdWorkers(lost, offline, 1000 + 2 * RECONNECT_MS)?.phase).toBe("lost");
    // Back: the new list, nothing held.
    expect(holdWorkers(lost, running, 1000 + 3 * RECONNECT_MS)?.phase).toBe("live");
    expect(holdWorkers(away, running, 2000)).toEqual({
      reply: running,
      lostAt: null,
      phase: "live",
    });
  });

  it("shows an idle dispatcher that stopped as offline, as before", () => {
    const idle = holdWorkers(null, { state: "running", workers: [] }, 0);
    expect(holdWorkers(idle, offline, 10)).toEqual({ reply: offline, lostAt: null, phase: "live" });
    // A failure before the first answer has nothing to keep.
    expect(holdWorkers(null, null, 0)).toBeNull();
  });

  it("attaches again while the dispatcher is away, never forever", () => {
    expect(afterRetry("offline", 0)).toBe("retry");
    expect(afterRetry("offline", RECONNECT_MS)).toEqual({ kind: "ended" });
    // The dispatcher is back but runs that worker no longer: the worker is gone.
    expect(afterRetry("failed", 10)).toEqual({ kind: "refused" });
    expect(afterRetry("unsupported", 10)).toEqual({ kind: "ended" });
  });

  it("keeps attaching to a worker the dispatcher still lists, never forever", () => {
    // A dispatcher that restarts refuses or breaks the stream for a moment (#965).
    expect(afterRetry("failed", 10, true)).toBe("retry");
    expect(afterRetry("offline", 10, true)).toBe("retry");
    expect(afterRetry("failed", RECONNECT_MS, true)).toEqual({ kind: "ended" });
  });

  it("waits longer after each failed attempt, at most half a minute", () => {
    expect([0, 1, 2, 3, 4, 5, 9].map(retryDelay)).toEqual([
      RETRY_MS,
      2 * RETRY_MS,
      4 * RETRY_MS,
      8 * RETRY_MS,
      RETRY_MAX_MS,
      RETRY_MAX_MS,
      RETRY_MAX_MS,
    ]);
    expect(retryDelay(-1)).toBe(RETRY_MS);
  });
});
