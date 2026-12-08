import { afterEach, describe, expect, it, vi } from "vitest";
import { TerminalProbe } from "./terminalProbe";
import {
  animationFrames,
  FRAME_FALLBACK_MS,
  HIGH_WATER,
  LOW_WATER,
  MAX_QUEUED,
  TerminalStream,
  type FrameScheduler,
  type StreamTarget,
} from "./terminalStream";

/** A terminal that records what it got and parses only when told to. */
class FakeTerminal implements StreamTarget {
  cols = 80;
  rows = 24;
  readonly log: string[] = [];
  readonly parsing: (() => void)[] = [];
  write(data: Uint8Array, done: () => void): void {
    this.log.push(
      `write ${new TextDecoder().decode(data)} @${String(this.cols)}x${String(this.rows)}`,
    );
    this.parsing.push(done);
  }
  resize(cols: number, rows: number): void {
    this.cols = cols;
    this.rows = rows;
    this.log.push(`resize ${String(cols)}x${String(rows)}`);
  }
  reset(): void {
    this.log.push("reset");
  }
  parseAll(): void {
    for (const done of this.parsing.splice(0)) done();
  }
}

/** Frames run when the test says so. */
function frames(): { schedule: FrameScheduler; run: () => number } {
  const waiting: (() => void)[] = [];
  return {
    schedule: (run) => {
      waiting.push(run);
      return () => {
        const at = waiting.indexOf(run);
        if (at >= 0) waiting.splice(at, 1);
      };
    },
    run: () => {
      const now = waiting.splice(0);
      for (const run of now) run();
      return now.length;
    },
  };
}

const bytes = (text: string) => new TextEncoder().encode(text);

describe("terminal stream", () => {
  it("writes the output of a frame as one write", () => {
    const term = new FakeTerminal();
    const f = frames();
    const stream = new TerminalStream(term, f.schedule);
    stream.output(bytes("a"));
    stream.output(bytes("b"));
    stream.output(bytes("c"));
    expect(term.log).toEqual([]);
    expect(f.run()).toBe(1);
    expect(term.log).toEqual(["write abc @80x24"]);
  });

  it("applies a size change where it happened, after the output before it is parsed", () => {
    const term = new FakeTerminal();
    const f = frames();
    const stream = new TerminalStream(term, f.schedule);
    stream.output(bytes("old"));
    stream.size(100, 30);
    stream.output(bytes("new"));
    f.run();
    // The output for the old grid is still parsing: the new size waits, and so does the output
    // drawn for it.
    expect(term.log).toEqual(["write old @80x24"]);
    term.parseAll();
    f.run();
    expect(term.log).toEqual(["write old @80x24", "resize 100x30", "write new @100x30"]);
  });

  it("skips a size change to the size the terminal has", () => {
    const term = new FakeTerminal();
    const f = frames();
    const stream = new TerminalStream(term, f.schedule);
    stream.size(80, 24);
    stream.size(0, 10);
    f.run();
    expect(term.log).toEqual([]);
    expect(stream.stats.resizes).toBe(0);
  });

  it("holds output back while the terminal parses a flood, and goes on below the low mark", () => {
    const term = new FakeTerminal();
    const f = frames();
    const stream = new TerminalStream(term, f.schedule);
    stream.output(new Uint8Array(HIGH_WATER));
    f.run();
    stream.output(bytes("later"));
    f.run();
    expect(term.log).toHaveLength(1);
    expect(stream.stats.throttled).toBe(1);
    expect(stream.pending).toBe(HIGH_WATER + 5);
    // Parsed: the next frame hands the rest over.
    term.parseAll();
    expect(f.run()).toBe(1);
    expect(term.log).toHaveLength(2);
    expect(term.log[1]).toContain("later");
    expect(LOW_WATER).toBeLessThan(HIGH_WATER);
  });

  it("reports an overflow when far more waits than is worth drawing", () => {
    const term = new FakeTerminal();
    const f = frames();
    const stream = new TerminalStream(term, f.schedule);
    stream.output(new Uint8Array(HIGH_WATER));
    f.run();
    expect(stream.overflowed).toBe(false);
    stream.output(new Uint8Array(MAX_QUEUED + 1));
    expect(stream.overflowed).toBe(true);
    stream.reset();
    expect(stream.overflowed).toBe(false);
  });

  it("drops what waits on reset and does nothing after close", () => {
    const term = new FakeTerminal();
    const f = frames();
    const stream = new TerminalStream(term, f.schedule);
    stream.output(bytes("stale"));
    stream.reset();
    stream.output(bytes("fresh"));
    f.run();
    expect(term.log).toEqual(["reset", "write fresh @80x24"]);
    stream.output(bytes("gone"));
    stream.close();
    expect(f.run()).toBe(0);
    stream.output(bytes("after"));
    stream.size(10, 10);
    expect(f.run()).toBe(0);
    expect(term.log).toEqual(["reset", "write fresh @80x24"]);
  });

  it("keeps the size of a new attach whose first output is the redraw", () => {
    // Attaching again: the dispatcher sends the size first, then the screen. The reset at the
    // start of the attach must not take the size with it.
    const term = new FakeTerminal();
    const f = frames();
    const stream = new TerminalStream(term, f.schedule);
    stream.reset();
    stream.size(100, 30);
    stream.output(bytes("screen"));
    f.run();
    expect(term.log).toEqual(["reset", "resize 100x30", "write screen @100x30"]);
  });

  it("clears the terminal only after the output it still parses", () => {
    const term = new FakeTerminal();
    const f = frames();
    const stream = new TerminalStream(term, f.schedule);
    stream.output(bytes("old"));
    f.run();
    stream.reset();
    stream.size(100, 30);
    stream.output(bytes("screen"));
    f.run();
    expect(term.log).toEqual(["write old @80x24"]);
    term.parseAll();
    expect(f.run()).toBe(1);
    expect(term.log).toEqual([
      "write old @80x24",
      "reset",
      "resize 100x30",
      "write screen @100x30",
    ]);
  });

  it("queues a long run of output without copying it again for every chunk", () => {
    const term = new FakeTerminal();
    const f = frames();
    const stream = new TerminalStream(term, f.schedule);
    const chunk = new Uint8Array(1024).fill(65);
    const started = performance.now();
    for (let i = 0; i < 8000; i += 1) stream.output(chunk);
    // Joining on every chunk copied the whole queue each time: seconds for this, not a blink.
    expect(performance.now() - started).toBeLessThan(200);
    expect(stream.pending).toBe(8000 * 1024);
    f.run();
    expect(stream.stats.writes).toBe(1);
    expect(stream.stats.bytes).toBe(8000 * 1024);
  });

  it("tells the probe once per frame that wrote", () => {
    const term = new FakeTerminal();
    const f = frames();
    let flushes = 0;
    const stream = new TerminalStream(term, f.schedule, () => {
      flushes += 1;
    });
    stream.size(90, 20);
    f.run();
    stream.output(bytes("x"));
    stream.output(bytes("y"));
    f.run();
    expect(flushes).toBe(1);
  });
});

describe("frame scheduler", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("still runs when the window draws no frames (hidden or minimized)", () => {
    vi.useFakeTimers();
    vi.stubGlobal("requestAnimationFrame", () => 1);
    vi.stubGlobal("cancelAnimationFrame", () => undefined);
    let runs = 0;
    animationFrames(() => {
      runs += 1;
    });
    vi.advanceTimersByTime(FRAME_FALLBACK_MS - 1);
    expect(runs).toBe(0);
    vi.advanceTimersByTime(1);
    expect(runs).toBe(1);
  });

  it("runs once when the frame comes first, and not at all when cancelled", () => {
    vi.useFakeTimers();
    let frame: (() => void) | null = null;
    vi.stubGlobal("requestAnimationFrame", (run: () => void) => {
      frame = run;
      return 1;
    });
    vi.stubGlobal("cancelAnimationFrame", () => undefined);
    let runs = 0;
    animationFrames(() => {
      runs += 1;
    });
    (frame as (() => void) | null)?.();
    vi.advanceTimersByTime(FRAME_FALLBACK_MS);
    expect(runs).toBe(1);
    const cancel = animationFrames(() => {
      runs += 1;
    });
    cancel();
    vi.advanceTimersByTime(FRAME_FALLBACK_MS);
    expect(runs).toBe(1);
  });
});

describe("terminal probe", () => {
  it("measures arrival to paint and counts late frames, not pauses", () => {
    const probe = new TerminalProbe();
    probe.painted(1);
    probe.arrived(10);
    probe.arrived(12);
    probe.painted(18);
    probe.arrived(100);
    probe.painted(104);
    for (const at of [0, 16, 33, 70, 86, 1000, 1016]) probe.frame(at);
    expect(probe.report()).toEqual({ samples: 2, p50: 8, p95: 8, max: 8, frames: 5, late: 1 });
  });
});
