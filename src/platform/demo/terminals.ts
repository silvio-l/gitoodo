// Demo worker terminals (#306): invented agent output, streamed like the dispatcher does, so the
// worker dashboard's tiles and the zoomed terminal move in the browser demo. Deterministic per
// worker key; previews get their output in batches like the app's preview sessions. Typed keys
// (after "Take over") are echoed back. No network, no real worker.

type Emit = (message: unknown) => void;

interface Stream {
  readonly timer: ReturnType<typeof setInterval>;
  readonly emit: Emit;
  /** Own sessions (#991) redraw at a new size, as an agent does; workers just keep writing. */
  readonly redraw?: (cols: number, rows: number) => void;
}

const streams = new Map<number, Stream>();
let next = 1;

/**
 * `?tiles=states`: workers whose terminal stands still (idle, paused at the limit) and workers
 * that are really gone (their stream ends with the worker's exit).
 */
export const demoStill = new Set<string>();
export const demoGone = new Set<string>();

const COLS = 110;
const ROWS = 32;
/** Matches `PREVIEW_MS` in src-tauri/src/dispatcher.rs. */
const PREVIEW_MS = 250;

const ESC = "\u001b";
const dim = (s: string) => `${ESC}[2m${s}${ESC}[0m`;
const bold = (s: string) => `${ESC}[1m${s}${ESC}[0m`;
const green = (s: string) => `${ESC}[32m${s}${ESC}[0m`;
const cyan = (s: string) => `${ESC}[36m${s}${ESC}[0m`;
const yellow = (s: string) => `${ESC}[33m${s}${ESC}[0m`;

const FILES = [
  "src/views/dashboard/BoardNav.tsx",
  "crates/core/src/orchestration/read_model.rs",
  "src/state/router.tsx",
  "crates/cli/src/dispatcher.rs",
  "src/i18n/board.ts",
  "app/src/main/java/acme/atlas/SyncWorker.kt",
  "lib/billing/invoice.ex",
];

const COMMANDS = [
  "npm run typecheck",
  "cargo test -p gitoodo-core --lib",
  "npx vitest run src/views",
  "./gradlew :app:testDebugUnitTest",
  "mix test test/billing",
  "git diff --stat",
];

function hash(text: string): number {
  let h = 2166136261;
  for (let i = 0; i < text.length; i += 1) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

/** The scripted lines of one worker, starting at its own offset. */
function script(key: string): string[] {
  const seed = hash(key);
  const pick = <T>(list: readonly T[], n: number): T => list[(seed + n) % list.length] as T;
  const lines: string[] = [];
  for (let round = 0; round < 6; round += 1) {
    const file = pick(FILES, round);
    const command = pick(COMMANDS, round * 3);
    const tests = 20 + ((seed >>> round) % 180);
    lines.push(
      `${green("⏺")} ${bold("Read")}(${file})`,
      dim(`  ⎿  Read ${String(80 + ((seed >>> (round + 2)) % 400))} lines`),
      "",
      `${green("⏺")} I'll adjust the handling here and keep the existing tests green.`,
      "",
      `${green("⏺")} ${bold("Update")}(${file})`,
      dim(`  ⎿  Updated ${file} with ${String(3 + round)} additions and ${String(round)} removals`),
      `      ${cyan(String(120 + round * 7))}  ${green("+")}  const next = current.filter((item) => item.live);`,
      `      ${cyan(String(121 + round * 7))}  ${green("+")}  return next.length > 0 ? next : fallback;`,
      "",
      `${green("⏺")} ${bold("Bash")}(${command})`,
      dim(`  ⎿  running ${String(tests)} tests`),
      `     ${green("✓")} ${String(tests - 1)} passed`,
      round % 3 === 2
        ? `     ${yellow("!")} 1 skipped (needs network)`
        : `     ${green("✓")} 1 passed`,
      "",
      `${yellow("✻")} ${dim("Thinking…")}`,
      "",
    );
  }
  lines.push(`${green("⏺")} Pushing the branch and opening the pull request.`, "");
  return lines;
}

/**
 * The screen of one of the person's own sessions (#991): the agent waits for a message. It
 * draws inline at the bottom, where a tile's preview looks.
 */
function ownScreen(cols: number, rows: number): string {
  const lines = [
    `${green("✻")} ${bold("Welcome!")}`,
    "",
    dim("  /help for help, /status for your current setup"),
    "",
    `${green("⏺")} I read the Gitoodo context for this repository and wait for your first message.`,
    "",
    dim("─".repeat(Math.max(1, cols - 2))),
    `${bold(">")} `,
  ];
  return [...Array<string>(Math.max(0, rows - lines.length)).fill(""), ...lines].join("\r\n");
}

/** Starts a demo stream for `issue`; returns the session id. */
export function demoAttach(issue: string, preview: boolean, emit: Emit): number {
  const id = next;
  next += 1;
  if (issue.startsWith("own:")) {
    // The agent's welcome screen, as a worker's backlog arrives; then nothing moves until the
    // person types.
    emit({ kind: "output", data: encode(ownScreen(COLS, ROWS)) });
    emit({ kind: "size", cols: COLS, rows: ROWS });
    const redraw = (cols: number, rows: number) => {
      emit({ kind: "size", cols, rows });
      // Clear the screen and the scrollback, then draw for the new size.
      emit({ kind: "output", data: encode(`\x1b[2J\x1b[3J\x1b[H${ownScreen(cols, rows)}`) });
    };
    streams.set(id, { timer: setInterval(() => undefined, 60_000), emit, redraw });
    return id;
  }
  const lines = script(issue);
  const seed = hash(issue);
  // A backlog as if the worker had been running for a while.
  let at = 18 + (seed % 30);
  const backlog = lines.slice(0, at).map((l) => `${l}\r\n`);
  emit({ kind: "output", data: encode(backlog.join("")) });
  emit({ kind: "size", cols: COLS, rows: ROWS });
  if (demoGone.has(issue)) {
    const timer = setInterval(() => undefined, 60_000);
    streams.set(id, { timer, emit });
    setTimeout(() => {
      if (streams.has(id)) emit({ kind: "exit", code: 0 });
    }, 50);
    return id;
  }
  if (demoStill.has(issue)) {
    streams.set(id, { timer: setInterval(() => undefined, 60_000), emit });
    return id;
  }
  let pending = "";
  const step = () => {
    const line = lines[at % lines.length] ?? "";
    at += 1;
    pending += `${line}\r\n`;
  };
  // Workers write at their own pace; previews get batches every PREVIEW_MS.
  const pace = 180 + (seed % 5) * 90;
  let last = Date.now();
  const timer = setInterval(
    () => {
      const now = Date.now();
      while (now - last >= pace) {
        step();
        last += pace;
      }
      if (pending !== "") {
        emit({ kind: "output", data: encode(pending) });
        pending = "";
      }
    },
    preview ? PREVIEW_MS : 60,
  );
  streams.set(id, { timer, emit });
  return id;
}

export function demoDetach(id: number): void {
  const stream = streams.get(id);
  if (stream === undefined) return;
  clearInterval(stream.timer);
  streams.delete(id);
}

/** The view's new size (`dispatcher_resize`): an own session's agent redraws for it. */
export function demoResize(id: number, cols: number, rows: number): void {
  streams.get(id)?.redraw?.(cols, rows);
}

/** Echoes typed keys, as a shell would; Ctrl-C shows as `^C`. */
export function demoInput(id: number, data: string): void {
  const stream = streams.get(id);
  if (stream === undefined) return;
  const text = data.replaceAll("\u0003", "^C\r\n").replaceAll("\r", "\r\n");
  stream.emit({ kind: "output", data: encode(text) });
}

function encode(text: string): string {
  const bytes = new TextEncoder().encode(text);
  let binary = "";
  for (const b of bytes) binary += String.fromCharCode(b);
  return btoa(binary);
}
