// Instant save of the settings (#935): every change saves by itself, there is no save button.
// Pure parts: the queue that runs one save at a time per panel and the rules for text fields.
// Each save goes through the existing Tauri commands, which write the app's config files under
// their write lock; the queue only keeps one panel from racing itself.

/** How long a text or number field waits after the last keystroke before it saves. */
export const TEXT_SAVE_DELAY_MS = 700;

/** How long the quiet "Saved" stays before it fades. */
export const SAVED_SHOWN_MS = 2_000;

/** Where the saves of one panel stand. */
export type SaveState = "idle" | "saving" | "saved" | "failed";

type Task = () => Promise<unknown>;

/**
 * Runs the saves of one panel one after the other (#935). A save asked for while another runs
 * waits; of several waiting saves with the same `key` (one field typed on) only the newest runs,
 * so a field never writes an older value after a newer one. A failed save is kept for "Try again",
 * one per key; a later success of the same key drops it.
 */
export class SaveQueue {
  private running = false;
  private readonly waiting = new Map<string, Task>();
  private readonly failed = new Map<string, Task>();
  private state: SaveState = "idle";
  private readonly settledWaiters: ((state: SaveState) => void)[] = [];

  constructor(private readonly onState: (state: SaveState) => void) {}

  /** Queues `task` under `key`; it runs once the saves before it are done. */
  run(key: string, task: Task): void {
    this.waiting.delete(key);
    this.waiting.set(key, task);
    if (!this.running) void this.drain();
  }

  /** Runs every failed save again, in the order they failed. */
  retry(): void {
    const again = [...this.failed.entries()];
    this.failed.clear();
    for (const [key, task] of again) {
      if (!this.waiting.has(key)) this.waiting.set(key, task);
    }
    if (!this.running) void this.drain();
  }

  /** Whether a save runs or waits. */
  get busy(): boolean {
    return this.running || this.waiting.size > 0;
  }

  /**
   * Resolves once no save runs or waits, with the state then: "failed" while a failed save waits
   * for "Try again". Leaving a panel waits for it, so a refusal is not left behind unseen (#1321).
   */
  settled(): Promise<SaveState> {
    if (!this.busy) return Promise.resolve(this.failed.size > 0 ? "failed" : this.state);
    return new Promise((resolve) => {
      this.settledWaiters.push(resolve);
    });
  }

  get current(): SaveState {
    return this.state;
  }

  private set(next: SaveState): void {
    if (next === this.state) return;
    this.state = next;
    this.onState(next);
  }

  private async drain(): Promise<void> {
    this.running = true;
    this.set("saving");
    for (;;) {
      const next = this.waiting.entries().next();
      if (next.done === true) break;
      const [key, task] = next.value;
      this.waiting.delete(key);
      try {
        await task();
        this.failed.delete(key);
      } catch {
        this.failed.set(key, task);
      }
    }
    this.running = false;
    const end = this.failed.size > 0 ? "failed" : "saved";
    this.set(end);
    for (const resolve of this.settledWaiters.splice(0)) resolve(end);
  }
}

/**
 * Whether a text field's value should be saved: it differs from the stored one once both are
 * trimmed. Blank-only changes and the stored value typed again save nothing.
 */
export function textChanged(text: string, stored: string): boolean {
  return text.trim() !== stored.trim();
}

/** The lines of a list field (one entry per line): trimmed, without blanks and repeats. */
export function listLines(text: string): string[] {
  const out: string[] = [];
  for (const line of text.split(/\r?\n/u)) {
    const entry = line.trim();
    if (entry !== "" && !out.includes(entry)) out.push(entry);
  }
  return out;
}

/** Whether two lists hold the same entries in the same order. */
export function sameList(a: readonly string[], b: readonly string[]): boolean {
  return a.length === b.length && a.every((entry, i) => entry === b[i]);
}
