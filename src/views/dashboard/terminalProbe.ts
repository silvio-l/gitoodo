// Latency probe of the session view's terminal: how long output takes from its arrival in the
// view to the frame that shows it, and how many frames ran late while output was drawn. Cheap
// counters only; the test app reads them (`window.__gitoodoTerminalProbe`), nothing is sent.

/** A frame later than this (ms) counts as dropped (about 1.5 frames at 60 Hz). */
const LATE_FRAME_MS = 25;
const KEEP = 2000;

export interface ProbeReport {
  readonly samples: number;
  /** Arrival → painted, in ms. */
  readonly p50: number;
  readonly p95: number;
  readonly max: number;
  /** Frames while output was drawn, and how many of them came late. */
  readonly frames: number;
  readonly late: number;
}

export class TerminalProbe {
  private readonly latencies: number[] = [];
  private waitingSince: number | null = null;
  private lastFrame: number | null = null;
  frames = 0;
  late = 0;

  /** Output arrived from the worker. */
  arrived(now: number): void {
    this.waitingSince ??= now;
  }

  /** The terminal painted (xterm's `onRender`). */
  painted(now: number): void {
    if (this.waitingSince === null) return;
    this.latencies.push(now - this.waitingSince);
    if (this.latencies.length > KEEP) this.latencies.shift();
    this.waitingSince = null;
  }

  /** An animation frame while output flows; gaps between frames count as late frames. */
  frame(now: number): void {
    if (this.lastFrame !== null) {
      const gap = now - this.lastFrame;
      // A pause in the output is no dropped frame.
      if (gap < 250) {
        this.frames += 1;
        if (gap > LATE_FRAME_MS) this.late += 1;
      }
    }
    this.lastFrame = now;
  }

  report(): ProbeReport {
    const sorted = [...this.latencies].sort((a, b) => a - b);
    const at = (q: number) =>
      sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))] ?? 0;
    return {
      samples: sorted.length,
      p50: at(0.5),
      p95: at(0.95),
      max: sorted[sorted.length - 1] ?? 0,
      frames: this.frames,
      late: this.late,
    };
  }
}

/** The probe of the session view shown last, for the test app. */
export function exposeProbe(probe: TerminalProbe): void {
  if (import.meta.env["VITE_TEST_ACCESS"] !== "1") return;
  (window as unknown as { __gitoodoTerminalProbe?: TerminalProbe }).__gitoodoTerminalProbe = probe;
}
