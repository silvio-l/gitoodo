// The way a worker's terminal stream reaches the screen (session view and tiles): output and
// size changes are applied in the order the worker's terminal saw them, output is written once
// per animation frame, and a flood of output is held back while the terminal is still parsing
// the last one. No DOM besides the frame scheduler, no xterm import: tests drive it with a fake.

/** What the stream needs of the terminal (an xterm `Terminal`). */
export interface StreamTarget {
  readonly cols: number;
  readonly rows: number;
  /** Parses `data`; `done` runs once it is parsed. */
  write(data: Uint8Array, done: () => void): void;
  resize(cols: number, rows: number): void;
  /** Clears screen, scrollback and modes (a fresh screen of the worker follows). */
  reset(): void;
}

/** Schedules `run` for the next frame; returns a way to cancel it. */
export type FrameScheduler = (run: () => void) => () => void;

/**
 * Longest wait for a frame. A hidden or minimized window draws no frames; output then still goes
 * to the terminal at this pace instead of piling up until the window shows again.
 */
export const FRAME_FALLBACK_MS = 100;

/** The next animation frame, or after {@link FRAME_FALLBACK_MS} when the window draws none. */
export const animationFrames: FrameScheduler = (run) => {
  let done = false;
  const stop = () => {
    done = true;
    cancelAnimationFrame(id);
    clearTimeout(timer);
  };
  const once = () => {
    if (done) return;
    stop();
    run();
  };
  const id = requestAnimationFrame(once);
  const timer = setTimeout(once, FRAME_FALLBACK_MS);
  return stop;
};

/**
 * Bytes handed to the terminal but not parsed yet above which no further output is handed over
 * until it drops below {@link LOW_WATER}: the terminal keeps drawing and taking keys during a
 * flood instead of parsing megabytes in one go.
 */
export const HIGH_WATER = 512 * 1024;
export const LOW_WATER = 64 * 1024;
/**
 * Output waiting in the stream beyond this is worth less than the worker's current screen: the
 * owner then attaches again, which starts with that screen ({@link TerminalStream.overflowed}).
 */
export const MAX_QUEUED = 8 * 1024 * 1024;

type Step =
  // Output arriving between two other steps; joined into one write once, when it is handed over.
  | { readonly kind: "output"; readonly chunks: Uint8Array[]; length: number }
  | { readonly kind: "size"; readonly cols: number; readonly rows: number }
  | { readonly kind: "reset" };

/** Statistics for the latency probe (session view, `measure`). */
export interface StreamStats {
  /** Output steps applied, and their bytes. */
  writes: number;
  bytes: number;
  /** Size changes applied. */
  resizes: number;
  /** Times output was held back because the terminal still parsed earlier output. */
  throttled: number;
}

export class TerminalStream {
  private readonly steps: Step[] = [];
  private queued = 0;
  private inFlight = 0;
  private cancel: (() => void) | null = null;
  private closed = false;
  readonly stats: StreamStats = { writes: 0, bytes: 0, resizes: 0, throttled: 0 };

  constructor(
    private readonly target: StreamTarget,
    private readonly schedule: FrameScheduler = animationFrames,
    /** Called once per frame after output was handed to the terminal (the latency probe). */
    private readonly onFlush?: () => void,
  ) {}

  /** Output of the worker. */
  output(bytes: Uint8Array): void {
    if (this.closed || bytes.length === 0) return;
    const last = this.steps[this.steps.length - 1];
    if (last?.kind === "output") {
      last.chunks.push(bytes);
      last.length += bytes.length;
    } else {
      this.steps.push({ kind: "output", chunks: [bytes], length: bytes.length });
    }
    this.queued += bytes.length;
    this.request();
  }

  /** The worker's terminal has a new size here, between the output before and after it. */
  size(cols: number, rows: number): void {
    if (this.closed || cols <= 0 || rows <= 0) return;
    this.steps.push({ kind: "size", cols, rows });
    this.request();
  }

  /**
   * Starts over (attaching again): drops what waits and clears the terminal once the output
   * already handed to it is parsed, before the size and the screen of the new attach.
   */
  reset(): void {
    if (this.closed) return;
    this.drop();
    this.steps.push({ kind: "reset" });
    this.request();
  }

  /** More output waits than is worth drawing; the owner should attach again. */
  get overflowed(): boolean {
    return this.queued > MAX_QUEUED;
  }

  /** Output and size changes not yet applied, in bytes of output. */
  get pending(): number {
    return this.queued + this.inFlight;
  }

  close(): void {
    this.closed = true;
    this.drop();
    this.cancel?.();
    this.cancel = null;
  }

  private drop(): void {
    this.steps.length = 0;
    this.queued = 0;
  }

  private request(): void {
    if (this.cancel !== null || this.closed) return;
    this.cancel = this.schedule(() => {
      this.cancel = null;
      this.flush();
    });
  }

  /** Applies the waiting steps in order; output above the high-water mark waits for the parser. */
  flush(): void {
    if (this.closed) return;
    let wrote = false;
    while (this.steps.length > 0) {
      const step = this.steps[0];
      if (step === undefined) break;
      if (step.kind !== "output") {
        // A size change or reset applies only once the output before it is parsed; xterm's own
        // write queue would otherwise parse that output for the new grid or the cleared screen.
        if (this.inFlight > 0) break;
        this.steps.shift();
        if (step.kind === "reset") {
          this.target.reset();
        } else if (this.target.cols !== step.cols || this.target.rows !== step.rows) {
          this.target.resize(step.cols, step.rows);
          this.stats.resizes += 1;
        }
        continue;
      }
      if (this.inFlight >= HIGH_WATER) {
        this.stats.throttled += 1;
        break;
      }
      this.steps.shift();
      const bytes = join(step.chunks, step.length);
      this.queued -= bytes.length;
      this.inFlight += bytes.length;
      this.stats.writes += 1;
      this.stats.bytes += bytes.length;
      wrote = true;
      this.target.write(bytes, () => {
        this.inFlight -= bytes.length;
        if (this.closed || this.steps.length === 0) return;
        const next = this.steps[0];
        // Parsed: a size change or reset that waited for it, or output that waited for the
        // parser to catch up, goes on (in the next frame, with whatever arrives meanwhile).
        if (next?.kind === "output" ? this.inFlight <= LOW_WATER : this.inFlight === 0) {
          this.request();
        }
      });
    }
    if (wrote) this.onFlush?.();
  }
}

/** The chunks as one array; a single chunk as it is. */
function join(chunks: readonly Uint8Array[], length: number): Uint8Array {
  const [first] = chunks;
  if (chunks.length === 1 && first !== undefined) return first;
  const joined = new Uint8Array(length);
  let at = 0;
  for (const chunk of chunks) {
    joined.set(chunk, at);
    at += chunk.length;
  }
  return joined;
}
