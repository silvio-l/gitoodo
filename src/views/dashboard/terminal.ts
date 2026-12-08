// Pure state of the live terminal (#306): which issues have a running worker, how the session
// stands after each event from the dispatcher, and why an attach failed. No DOM, no xterm.

import type {
  AgentKind,
  DispatcherWorker,
  DispatcherWorkers,
  TerminalEvent,
} from "../../core/types";
import { parseWorkerKey } from "./workerGrid";

/** Key of a worker in the dispatcher (`account/owner/name#n`), as `dispatcher_attach` takes it. */
export function workerKey(accountId: string, fullName: string, issue: number): string {
  return `${accountId}/${fullName}#${String(issue)}`;
}

/**
 * The issues whose worker this dispatcher runs right now, by key, with the host it runs on
 * (`local` for this machine, else the worker machine's name); empty while no dispatcher answers.
 * Background automation sessions (`automation:*`) are excluded to match `dashboardTiles`.
 */
export function runningKeys(reply: DispatcherWorkers): ReadonlyMap<string, string> {
  return reply.state === "running"
    ? new Map(
        reply.workers.filter((w) => parseWorkerKey(w.issue) !== null).map((w) => [w.issue, w.host]),
      )
    : new Map<string, string>();
}

/** Worker shown above the open issue terminal after a dispatcher poll. */
export function terminalWorker(previous: DispatcherWorker, workers: readonly DispatcherWorker[]) {
  return workers.find((worker) => worker.issue === previous.issue) ?? previous;
}

export function terminalRunKey(worker: DispatcherWorker) {
  return JSON.stringify([
    worker.issue,
    worker.worker,
    worker.host,
    worker.started_at,
    worker.restarts,
  ]);
}

/**
 * The coding agent of each running worker, by key (#966); `null` where the dispatcher names none
 * (an older dispatcher). Empty without a running dispatcher.
 */
export function runningAgents(reply: DispatcherWorkers): ReadonlyMap<string, AgentKind | null> {
  return reply.state === "running"
    ? new Map(reply.workers.map((w) => [w.issue, w.agent ?? null]))
    : new Map<string, AgentKind | null>();
}

/** Workers paused softly (#884), by key; empty without a running dispatcher. */
export function heldKeys(reply: DispatcherWorkers): ReadonlySet<string> {
  return reply.state === "running"
    ? new Set(reply.workers.filter((w) => w.held === true).map((w) => w.issue))
    : new Set<string>();
}

/** Why attaching did not work; `failed` covers protocol errors and anything unexpected. */
export type AttachFailure = "offline" | "unsupported" | "failed";

export function attachFailure(err: unknown): AttachFailure {
  if (typeof err !== "object" || err === null) return "failed";
  const { kind, reason } = err as { kind?: unknown; reason?: unknown };
  if (kind !== "terminal") return "failed";
  return reason === "offline" || reason === "unsupported" ? reason : "failed";
}

/**
 * Where the session stands. Everything but `connecting`, `live` and `reconnecting` is final.
 * `reconnecting`: the stream closed without the worker's end, as when the dispatcher is updated
 * or restarted (#965); the worker keeps running and the view attaches again.
 */
export type SessionStatus =
  | { readonly kind: "connecting" }
  | { readonly kind: "live" }
  | { readonly kind: "reconnecting" }
  | { readonly kind: "exited"; readonly code: number | null }
  | { readonly kind: "refused" }
  | { readonly kind: "ended" }
  | { readonly kind: "failed"; readonly reason: AttachFailure };

export function isFinal(status: SessionStatus): boolean {
  return status.kind !== "connecting" && status.kind !== "live" && status.kind !== "reconnecting";
}

/** The status after `event`; a final status never changes again. */
export function nextStatus(status: SessionStatus, event: TerminalEvent): SessionStatus {
  if (isFinal(status)) return status;
  switch (event.kind) {
    case "output":
    case "size":
      return status.kind === "live" ? status : { kind: "live" };
    case "exit":
      return { kind: "exited", code: event.code ?? null };
    case "refused":
      return { kind: "refused" };
    case "closed":
      return { kind: "reconnecting" };
  }
}

/** How long sessions wait for a dispatcher that went away before they count as ended (#965). */
export const RECONNECT_MS = 180_000;
/** First pause between two attempts to attach again; each further attempt waits twice as long. */
export const RETRY_MS = 2000;
/** Longest pause between two attempts to attach again. */
export const RETRY_MAX_MS = 30_000;

/** The pause before attempt `attempt` (0 for the first) to attach again: 2 s, 4 s, … 30 s. */
export function retryDelay(attempt: number): number {
  return Math.min(RETRY_MAX_MS, RETRY_MS * 2 ** Math.max(0, attempt));
}

/**
 * What a failed attempt to attach again leads to (#965): while the wait is not over, another
 * attempt when the dispatcher is away (offline) or, for a worker the dispatcher still lists
 * (`listed`), after any failure, such as a stream refused while the dispatcher shuts down or
 * starts. A dispatcher that is back without this worker means the worker is gone (`refused`); a
 * wait that is over means the dispatcher did not come back (`ended`).
 */
export function afterRetry(
  failure: AttachFailure,
  waitedMs: number,
  listed = false,
): "retry" | SessionStatus {
  if (waitedMs >= RECONNECT_MS || failure === "unsupported") return { kind: "ended" };
  if (failure === "offline" || listed) return "retry";
  return { kind: "refused" };
}

/**
 * The worker list the work area shows (#965): while a dispatcher that ran workers is away (an
 * update, a restart), its last list stays with `reconnecting` for up to {@link RECONNECT_MS};
 * after that the list is empty and `lost` says the dispatcher did not come back.
 */
export interface HeldWorkers {
  readonly reply: DispatcherWorkers;
  /** When the dispatcher was first missed (ms); `null` while it answers. */
  readonly lostAt: number | null;
  readonly phase: "live" | "reconnecting" | "lost";
}

const NO_WORKERS: DispatcherWorkers = { state: "offline", workers: [] };

/** The list after a poll: `reply` from the dispatcher, `null` when the poll failed. */
export function holdWorkers(
  previous: HeldWorkers | null,
  reply: DispatcherWorkers | null,
  now: number,
): HeldWorkers | null {
  if (reply !== null && reply.state !== "offline") return { reply, lostAt: null, phase: "live" };
  if (previous === null || (previous.phase === "live" && previous.reply.workers.length === 0)) {
    return reply === null ? previous : { reply, lostAt: null, phase: "live" };
  }
  const lostAt = previous.lostAt ?? now;
  if (previous.phase !== "lost" && now - lostAt < RECONNECT_MS) {
    return { reply: previous.reply, lostAt, phase: "reconnecting" };
  }
  return { reply: reply ?? NO_WORKERS, lostAt, phase: "lost" };
}

/** Output bytes travel base64-encoded; invalid input yields no bytes instead of throwing. */
export function decodeOutput(data: string): Uint8Array {
  let binary: string;
  try {
    binary = atob(data);
  } catch {
    return new Uint8Array(0);
  }
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

/** Subset of `KeyboardEvent` the key routing reads. */
export type TerminalKeyInput = Pick<
  KeyboardEvent,
  "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey"
> & {
  /** The physical key (`KeyboardEvent.code`); the Option rules need it. */
  readonly code?: string;
};

/** Which Option key is held on macOS, as far as the view saw it go down. */
export type OptionSide = "left" | "right" | null;

/** What the Option rules know of the keyboard (macOS). */
export interface OptionContext {
  /** The character the key at `code` types without modifiers on this layout, if known. */
  readonly base: (code: string) => string | undefined;
  readonly side: OptionSide;
}

/** The unmodified character of a key on the US layout, the fallback for an unknown layout. */
const US_BASE: Readonly<Record<string, string>> = {
  Minus: "-",
  Equal: "=",
  BracketLeft: "[",
  BracketRight: "]",
  Backslash: "\\",
  Semicolon: ";",
  Quote: "'",
  Comma: ",",
  Period: ".",
  Slash: "/",
  Backquote: "`",
  Space: " ",
};

function usBase(code: string): string | undefined {
  if (/^Key[A-Z]$/.test(code)) return code.slice(3).toLowerCase();
  if (/^Digit[0-9]$/.test(code)) return code.slice(5);
  return US_BASE[code];
}

/** Keys that type a character (letters, digits, punctuation, space), by physical key. */
function isCharacterKey(code: string): boolean {
  return usBase(code) !== undefined || code === "IntlBackslash";
}

/**
 * Option plus a character key on macOS (#905). The agents read Option as Meta (Option-P picks
 * the model, Option-B/F move by word), but many layouts type characters with it that have no key
 * of their own (on a German layout Option-L is @, Option-5/6 are [ and ], Option-7 is |). So:
 *
 * - The right Option key always types the layout's character, as on any Mac text field.
 * - The left one types the character when it is plain ASCII punctuation (@ [ ] { } | \ ~ …),
 *   which the layout offers this way only; for any other character (π, †, ø) it is Meta: ESC and
 *   the key's own character (upper case with Shift), the way the agents expect it.
 * - Dead keys (accents to compose) and input methods are never touched.
 *
 * Returns the bytes, or `null` to leave the key to the terminal (which types the character).
 */
export function optionKeyBytes(event: TerminalKeyInput, option?: OptionContext): string | null {
  const { key, code } = event;
  if (option?.side === "right") return null;
  if (code === undefined || key === "Dead" || !isCharacterKey(code)) return null;
  const chars = Array.from(key);
  const [typed] = chars;
  if (chars.length !== 1 || typed === undefined) return null;
  const point = typed.codePointAt(0) ?? 0;
  if (point >= 0x21 && point <= 0x7e && !/[A-Za-z0-9]/.test(typed)) return null;
  const base = option?.base(code) ?? usBase(code);
  // ESC [ starts a control sequence: the key keeps typing its character.
  if (base === undefined || base === "[" || Array.from(base).length !== 1) return null;
  return `\x1b${event.shiftKey ? base.toUpperCase() : base}`;
}

/**
 * What a key pressed inside the focused terminal does (#944): every key goes to the agent (Esc,
 * Tab and Ctrl-C included) except the clipboard chords and Shift-Esc, which leaves the terminal.
 * macOS: Cmd-C copies, Cmd-V pastes, Ctrl-C reaches the agent. Windows and Linux: Ctrl-C copies
 * while text is selected and otherwise reaches the agent, Ctrl-Shift-C always copies; Ctrl-V and
 * Ctrl-Shift-V paste.
 */
export type TerminalKeyAction = "agent" | "copy" | "paste" | "leave" | "maximize";

export function terminalKeyAction(
  event: TerminalKeyInput,
  mac: boolean,
  hasSelection: boolean,
): TerminalKeyAction {
  const key = event.key.toLowerCase();
  if (event.key === "Escape" && event.shiftKey && !event.ctrlKey && !event.metaKey) return "leave";
  // Cmd-Shift-M (macOS) or Ctrl-Shift-M maximizes and restores, also from inside the terminal.
  const mod = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  if (mod && event.shiftKey && !event.altKey && key === "m") return "maximize";
  if (event.altKey) return "agent";
  if (mac) {
    if (event.metaKey && !event.ctrlKey && !event.shiftKey) {
      if (key === "c") return "copy";
      if (key === "v") return "paste";
    }
    return "agent";
  }
  if (!event.ctrlKey || event.metaKey) return "agent";
  if (key === "c") return event.shiftKey || hasSelection ? "copy" : "agent";
  if (key === "v") return "paste";
  return "agent";
}

/**
 * Keeps the keys of the focused terminal (`input`, its text field) from the app's own shortcuts
 * (#944): a key the agent may get stops at the terminal, so no page or window handler acts on it
 * as well (Ctrl-Shift-D, Ctrl-, and the like). Shift-Esc (leave) and the maximize chord go on to
 * the view. On macOS the Cmd chords stay the app's (the agents never get Cmd), so Cmd-Shift-D,
 * Cmd-, and the others keep working there. The system's own chords (Cmd-Q, Cmd-W, Alt-F4) are
 * no page events and keep working everywhere. Returns a way to undo it.
 */
export function holdKeysInTerminal(
  input: EventTarget,
  mac: boolean,
  hasSelection: () => boolean,
): () => void {
  const hold = (event: Event) => {
    const key = event as KeyboardEvent;
    if (mac && key.metaKey && !key.ctrlKey) return;
    const action = terminalKeyAction(key, mac, hasSelection());
    if (action !== "leave" && action !== "maximize") event.stopPropagation();
  };
  const options = { capture: true };
  input.addEventListener("keydown", hold, options);
  return () => {
    input.removeEventListener("keydown", hold, options);
  };
}

/**
 * The bytes the agent gets for keys the terminal itself encodes differently from what the agents
 * expect, as terminals set up for coding agents send them; `null` leaves the key to the
 * terminal's own encoding (Esc, Tab, Shift-Tab, Ctrl keys, arrows, Home/End, PageUp/Down, and
 * Alt-Enter and Alt-Backspace on Windows and Linux all arrive as a terminal sends them).
 *
 * - Shift-Enter: a new line in the prompt instead of sending it (ESC CR, the Meta-Enter the agents
 *   take as a line break; a plain terminal sends Enter).
 * - macOS: Cmd-Backspace deletes to the start of the line (Ctrl-U), Cmd-Delete to its end
 *   (Ctrl-K), Cmd-Left/Right jump to its start and end (Ctrl-A, Ctrl-E), Option-Left/Right move by
 *   word (ESC b, ESC f), Option-Delete deletes the next word (ESC d), Option-Backspace the one
 *   before (ESC DEL) and Option-Enter is a new line (ESC CR). Option with a character key follows
 *   {@link optionKeyBytes}: Meta for the agents, the layout's characters where they need Option.
 * - Windows and Linux: Ctrl-Backspace deletes the word before the cursor (Ctrl-W).
 */
export function terminalKeyBytes(
  event: TerminalKeyInput,
  mac: boolean,
  option?: OptionContext,
): string | null {
  const { key, metaKey: meta, ctrlKey: ctrl, altKey: alt, shiftKey: shift } = event;
  if (key === "Enter" && shift && !meta && !ctrl && !alt) return "\x1b\r";
  if (mac) {
    if (meta && !ctrl && !alt && !shift) {
      if (key === "Backspace") return "\x15";
      if (key === "Delete") return "\x0b";
      if (key === "ArrowLeft") return "\x01";
      if (key === "ArrowRight") return "\x05";
    }
    if (alt && !meta && !ctrl) {
      if (key === "Enter") return "\x1b\r";
      if (!shift) {
        if (key === "ArrowLeft") return "\x1bb";
        if (key === "ArrowRight") return "\x1bf";
        if (key === "Delete") return "\x1bd";
        if (key === "Backspace") return "\x1b\x7f";
      }
      return optionKeyBytes(event, option);
    }
    return null;
  }
  if (ctrl && !meta && !alt && !shift && key === "Backspace") return "\x17";
  return null;
}

/**
 * Whether the terminal follows new output: its viewport shows the last line (`viewportY` is the
 * first line shown, `baseY` the first line of the bottom screen). Scrolling up pauses following;
 * back at the bottom it resumes, the way the terminal itself scrolls on output.
 */
export function isFollowing(viewportY: number, baseY: number): boolean {
  return viewportY >= baseY;
}

/** Smallest grid worth sending to the worker; a hidden or collapsed box measures less. */
export const MIN_COLS = 20;
export const MIN_ROWS = 5;

/** A grid in cells. */
export interface Grid {
  readonly cols: number;
  readonly rows: number;
}

/**
 * The grid that fills a box of `width` × `height` CSS pixels with cells of `cell` (the renderer's
 * device cell divided by the pixel ratio, so the result depends on the box alone, not on the grid
 * drawn so far), leaving `scrollbar` pixels on the right for the scroll bar. Whole cells only;
 * `null` for a box too small to be worth a grid (hidden, collapsed, still laying out), so a
 * hidden view never shrinks the worker's terminal to a few columns.
 */
export function gridFor(
  width: number,
  height: number,
  cell: { readonly width: number; readonly height: number },
  scrollbar: number,
): Grid | null {
  if (!(cell.width > 0) || !(cell.height > 0)) return null;
  // A hair of tolerance: 0.5px of rounding in the layout must not cost a whole column.
  const cols = Math.floor((Math.floor(width) - scrollbar + 0.01) / cell.width);
  const rows = Math.floor((Math.floor(height) + 0.01) / cell.height);
  if (!Number.isFinite(cols) || !Number.isFinite(rows)) return null;
  if (cols < MIN_COLS || rows < MIN_ROWS) return null;
  return { cols, rows };
}

/** One element's box and the spacing around it, as `spaceBelow` reads it. */
export interface FlowBox {
  readonly top: number;
  readonly bottom: number;
  readonly marginTop: number;
  readonly marginBottom: number;
  readonly paddingBottom: number;
  readonly borderBottom: number;
  /** The gap between the element's own children (flex or grid), 0 otherwise. */
  readonly gap: number;
  /** False for an element out of the flow (absolute, fixed), which takes no room. */
  readonly inFlow: boolean;
}

/** How `spaceBelow` walks the tree: the DOM in the app, plain objects in the tests. */
export interface FlowTree<N> {
  parent(node: N): N | null;
  children(node: N): readonly N[];
  box(node: N): FlowBox;
}

/**
 * The room the content below `screen` takes inside `pane` (#1935): from the screen up to the
 * pane, the elements that follow each level and sit below it, with their margins and gaps, and
 * the bottom padding and border of every element in between. Sizes, not edges: a wrapper that
 * stretches to the pane's end (a flex filler, a `min-height`) leaves empty room under the screen
 * that would otherwise count as taken, so the screen, once small, never grew again.
 */
export function spaceBelow<N>(screen: N, pane: N, tree: FlowTree<N>): number {
  let below = 0;
  let node = screen;
  while (node !== pane) {
    const parent = tree.parent(node);
    if (parent === null) break;
    const own = tree.box(node);
    const around = tree.box(parent);
    below += own.marginBottom;
    let after = false;
    for (const child of tree.children(parent)) {
      if (child === node) {
        after = true;
        continue;
      }
      if (!after) continue;
      const box = tree.box(child);
      const height = box.bottom - box.top;
      // Beside the level (a row), not below it: it takes no height of its own.
      if (!box.inFlow || height <= 0 || box.top < own.bottom - 1) continue;
      below += around.gap + box.marginTop + height + box.marginBottom;
    }
    // The pane's border lies outside the height it offers (`clientHeight`).
    below += around.paddingBottom + (parent === pane ? 0 : around.borderBottom);
    node = parent;
  }
  return below;
}

/** Smallest height of the session view's terminal; below it the page scrolls instead. */
export const MIN_FILL = 240;
/** Below this the whole page is not worth fitting; the session view fills the pane alone. */
const MIN_PAGE_FILL = 360;

/**
 * Height of the session view's terminal so the view needs no second scroll bar (#944). `pane` is
 * the scrolling pane's visible height, `above` the content above the terminal (the page from its
 * top), `zoomAbove` only the session view's own header above it, `below` what follows the
 * terminal down to the pane's end. The whole page fits when that leaves the terminal enough room;
 * otherwise the session view alone fills the pane (scrolled to its top), never below `MIN_FILL`.
 */
export function fillHeight(pane: number, above: number, zoomAbove: number, below: number): number {
  const page = Math.floor(pane - above - below);
  if (page >= MIN_PAGE_FILL) return page;
  return Math.max(MIN_FILL, Math.floor(pane - zoomAbove - below));
}

// Which sessions show maximized, by terminal key, while the app runs: a session opened again
// comes back the way it was left; a restart starts all of them in their normal size.
const maximized = new Set<string>();

/** Whether the session `key` (`account/owner/name#n` or `own:<id>`) shows maximized. */
export function isMaximized(key: string): boolean {
  return maximized.has(key);
}

/** Remembers the maximized state of `key`; returns it. */
export function setMaximized(key: string, on: boolean): boolean {
  if (on) maximized.add(key);
  else maximized.delete(key);
  return on;
}
