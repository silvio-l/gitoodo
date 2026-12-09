// One tile of the worker dashboard (#306): the issue, the machine, the running time and the state
// as text, and a scaled-down live view of the worker's terminal. The preview is read-only, gets
// its output in batches (`preview` sessions) and only attaches while the tile is on screen. On
// attaching it takes the worker's size, then the worker's current screen, then the live output,
// so a tile mounted mid-run (an app restart, a repository switched back to) shows the whole
// screen. Its text alternative is the latest output lines, read from the terminal every few
// seconds.

import { Unicode11Addon } from "@xterm/addon-unicode11";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { useEffect, useRef, useState, type RefObject } from "react";
import { dispatcherAttach, dispatcherDetach } from "../../core/api";
import { LOCAL_HOST } from "../../core/lease";
import { formatElapsed, formatSoon, t, tp, type MessageKey } from "../../i18n";
import { sessionModelText } from "./sessionModel";
import { AgentIcon } from "../../ui/AgentIcon";
import { agentIconName } from "../../ui/agentMark";
import { WorkKindMark, workKindName } from "../../ui/WorkKindMark";
import { desktopWaitMessage, desktopWaitNote, emergencyStopLine } from "./control";
import { ReleaseAssignButton, workerRef } from "./ReleaseAssign";
import type { FocusTag } from "./releaseFocus";
import { attachTerminalLinks } from "./terminalLinks";
import { applyTerminalStrings } from "./terminalStrings";
import {
  afterRetry,
  attachFailure,
  decodeOutput,
  isFinal,
  nextStatus,
  retryDelay,
  type AttachFailure,
  type SessionStatus,
} from "./terminal";
import { animationFrames, TerminalStream } from "./terminalStream";
import { TERMINAL_FONT, terminalTheme, watchTheme } from "./terminalTheme";
import {
  labelParts,
  latestLines,
  PREVIEW_MAX_SCALE,
  previewScale,
  type TileState,
  type WorkerTileModel,
} from "./workerGrid";

const STATE_TEXT: Readonly<Record<Exclude<TileState, "limit" | "silent">, MessageKey>> = {
  working: "workers.stateWorking",
  asks: "workers.stateAsks",
  dialog: "workers.stateDialog",
  checks: "workers.stateChecks",
  held: "workers.stateHeld",
  idle: "workers.stateIdle",
  done: "workers.stateDone",
};

const FAILURE_TEXT: Readonly<Record<AttachFailure, MessageKey>> = {
  offline: "dashboard.termOffline",
  unsupported: "dashboard.termUnsupported",
  failed: "dashboard.termFailed",
};

/** The short state next to the label. */
function tileLabelState(tile: WorkerTileModel, now: number): string {
  if (tile.state === "working" && tile.desktopWait !== undefined) return t("workers.stateWaiting");
  if (tile.state === "limit") {
    return tile.limitedUntil === null
      ? t("workers.stateLimit")
      : t("workers.stateLimitUntil", { time: formatSoon(tile.limitedUntil, now) });
  }
  if (tile.state === "silent") {
    return t("workers.stateSilent", {
      time: formatElapsed(Math.max(0, now - (tile.signalAt ?? now))),
    });
  }
  return t(STATE_TEXT[tile.state]);
}

/**
 * The details of the session's live state (#1427), on hover only: a running command and since
 * when, the last signal, and whether the terminal stood in for the hooks. `undefined` when there
 * is nothing to add.
 */
function tileStateHint(tile: WorkerTileModel, now: number): string | undefined {
  const parts: string[] = [];
  if (tile.state === "silent") parts.push(t("workers.liveSilentHint"));
  if (tile.state === "dialog") parts.push(t("workers.liveDialog"));
  if (tile.toolSince !== null && (tile.state === "working" || tile.state === "silent")) {
    parts.push(t("workers.liveTool", { time: formatElapsed(Math.max(0, now - tile.toolSince)) }));
  } else if (tile.signalAt !== null && tile.state !== "silent") {
    parts.push(t("workers.liveSignal", { time: formatElapsed(Math.max(0, now - tile.signalAt)) }));
  }
  if (tile.fromTerminal) parts.push(t("workers.liveTerminal"));
  return parts.length === 0 ? undefined : parts.join(" ");
}

/**
 * The line under the title that says why the worker waits and what happens next; `null` while
 * it simply works.
 */
function tileWaitLine(tile: WorkerTileModel): string | null {
  if (tile.state === "working" && tile.desktopWait !== undefined) {
    const message = desktopWaitMessage(tile.desktopWait);
    const note = desktopWaitNote(tile.desktopWait);
    const line = t(`control.${message.key}`, message.values);
    return note === null ? line : `${line} ${t(`control.${note}`)}`;
  }
  if (tile.state === "working" && tile.desktopMoved !== undefined) {
    return t("control.desktopMoved", { target: tile.desktopMoved });
  }
  if (tile.state === "working" && tile.emergencyStop !== undefined) {
    return emergencyStopLine(tile.emergencyStop);
  }
  if (tile.state === "limit") return t("workers.limitLine");
  if (tile.state === "idle") return t("workers.idleLine");
  if (tile.networkLost) return t("workers.networkLine");
  if (tile.kind === "resolver" && tile.state === "working") return t("workers.resolverLine");
  return null;
}

/** What the tile says once its stream is over: the worker's end, or why it cannot be shown. */
function endedText(status: SessionStatus): string {
  switch (status.kind) {
    case "exited":
      return status.code === null
        ? t("dashboard.termExitedPlain")
        : t("dashboard.termExited", { code: status.code });
    case "ended":
      return t("dashboard.termEnded");
    case "failed":
      return t(FAILURE_TEXT[status.reason]);
    default:
      return t("workers.endedDone");
  }
}

/** Font of the preview before scaling; small, so the scale stays near 1 on wide tiles. */
const PREVIEW_FONT = 7;
/** How often the text alternative is read from the preview. */
const LINES_MS = 2000;
/** Lines in the text alternative. */
const LINES = 3;

export function tilePlace(host: string): string {
  return host === LOCAL_HOST ? t("board.workerHere") : t("board.workerOn", { host });
}

/** Whether the stream says the worker itself is gone (not just the connection). */
function workerGone(status: SessionStatus): boolean {
  return status.kind === "exited" || status.kind === "refused";
}

/**
 * How long the run has been going, or `null`: a run stopped at its usage limit waits for the
 * reset ("Paused until ..."), and a running time beside it would read as work going on.
 */
export function tileElapsed(tile: WorkerTileModel, now: number): string | null {
  if (tile.startedAt === null || tile.state === "limit") return null;
  return formatElapsed(Math.max(0, now - tile.startedAt));
}

/**
 * The tile's name for assistive technology: issue, title, the kind (a resolver's session), state,
 * machine, agent, running time.
 */
function tileName(tile: WorkerTileModel, now: number, gone: boolean): string {
  const parts = [tile.title === "" ? tile.label : `${tile.label}: ${tile.title}`];
  const kind = workKindName(tile.kind);
  if (kind !== null) parts.push(kind);
  const wait = gone ? null : tileWaitLine(tile);
  parts.push(gone ? t("workers.stateEnded") : tileLabelState(tile, now));
  if (wait !== null) parts.push(wait);
  parts.push(tilePlace(tile.host), agentIconName(tile.agent));
  if (tile.modelChoice) parts.push(sessionModelText(tile.modelChoice, tile.agent));
  const elapsed = tileElapsed(tile, now);
  if (elapsed !== null) parts.push(t("workers.elapsed", { time: elapsed }));
  return parts.join(", ");
}

/** The live, read-only preview; reports its newest lines for the text alternative. */
export function TilePreview({
  issueKey,
  restarts = 0,
  onLines,
  onStatus,
}: {
  readonly issueKey: string;
  /** The worker's restarts: a new process (after an exit without a result) is attached anew. */
  readonly restarts?: number;
  readonly onLines: (lines: readonly string[]) => void;
  readonly onStatus: (status: SessionStatus) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const screen = useRef<HTMLDivElement>(null);
  const report = useRef({ onLines, onStatus });
  useEffect(() => {
    report.current = { onLines, onStatus };
  });

  useEffect(() => {
    const host = screen.current;
    const frame = box.current;
    if (host === null || frame === null) return undefined;
    applyTerminalStrings();
    const term = new Terminal({
      allowProposedApi: true,
      fontFamily: TERMINAL_FONT,
      fontSize: PREVIEW_FONT,
      lineHeight: 1,
      cursorBlink: false,
      cursorInactiveStyle: "none",
      disableStdin: true,
      scrollback: 0,
      cols: 120,
      rows: 40,
      theme: terminalTheme(frame),
    });
    term.open(host);
    // The preview takes no pointer, but a link in it never reaches xterm's own handler, which
    // cannot open it in the webview (#1833).
    const links = attachTerminalLinks(term);
    // Wide symbols (spinners, record dots) take the cells the agent counts with, as in the
    // session view; otherwise everything after them on a row shifts.
    term.loadAddon(new Unicode11Addon());
    term.unicode.activeVersion = "11";
    // Never a tab stop or a text field for assistive technology: the tile's button stands for it.
    term.textarea?.setAttribute("tabindex", "-1");
    term.textarea?.setAttribute("aria-hidden", "true");

    let alive = true;
    // The worker's size applies where it changed in the output, as in the session view.
    const stream = new TerminalStream(
      {
        get cols() {
          return term.cols;
        },
        get rows() {
          return term.rows;
        },
        write: (data, done) => {
          term.write(data, done);
        },
        resize: (cols, rows) => {
          term.resize(cols, rows);
        },
        reset: () => {
          term.reset();
        },
      },
      animationFrames,
    );
    let session: number | null = null;
    let status: SessionStatus = { kind: "connecting" };
    let lastLines = "";
    let lastVisible = "";

    const fitScale = () => {
      const drawn = host.querySelector<HTMLElement>(".xterm-screen");
      if (drawn === null || drawn.offsetWidth === 0) return;
      const scale = previewScale(
        term.cols,
        term.rows,
        { width: drawn.offsetWidth / term.cols, height: drawn.offsetHeight / term.rows },
        // Fill the width (#933: no empty band beside a small drawing in a wide tile); the bottom
        // (newest) rows show, the top is cut off.
        { width: frame.clientWidth, height: Number.POSITIVE_INFINITY },
        PREVIEW_MAX_SCALE,
      );
      host.style.transform = `scale(${String(scale)})`;
      // A narrow tile scales the drawing below the preview's height: it then starts at the top, so
      // no black band stays above the first row (#933) and the box still fills the tile (#2726).
      host.classList.toggle(
        "wtile__screen--short",
        drawn.offsetHeight * scale < frame.clientHeight,
      );
    };
    const readLines = () => {
      const buffer = term.buffer.active;
      const lines: string[] = [];
      for (let y = 0; y < term.rows; y += 1) {
        lines.push(buffer.getLine(buffer.viewportY + y)?.translateToString(true) ?? "");
      }
      const latest = latestLines(lines, LINES);
      const joined = latest.join("\n");
      if (joined.trim()) lastVisible = joined;
      if (!joined.trim() && isFinal(status) && lastVisible) {
        term.write(lastVisible.split("\n").join("\r\n"));
      }
      if (joined !== lastLines) {
        lastLines = joined;
        report.current.onLines(latest);
      }
    };
    const linesTimer = setInterval(readLines, LINES_MS);
    const unwatch = watchTheme(() => {
      term.options.theme = terminalTheme(frame);
    });
    const resizeWatch = new ResizeObserver(fitScale);
    resizeWatch.observe(frame);
    const renderSub = term.onResize(fitScale);
    fitScale();

    const show = (next: SessionStatus) => {
      if (next === status) return;
      status = next;
      report.current.onStatus(next);
      if (isFinal(next)) readLines();
    };
    // Attached again after the dispatcher was updated or restarted (#965), see TerminalView. A
    // tile is only shown while the dispatcher lists its worker, so every failure is retried.
    let lostAt: number | null = null;
    let attempt = 0;
    let redraw = false;
    let retry: ReturnType<typeof setTimeout> | undefined;
    // Each attach has its own number; events of an earlier one are ignored.
    let generation = 0;
    const again = () => {
      redraw = true;
      retry = setTimeout(attach, retryDelay(attempt));
      attempt += 1;
    };
    // Far behind (a flood of output in a tile that could not keep up): the worker's current
    // screen is worth more than drawing everything in between.
    const catchUp = () => {
      const old = session;
      session = null;
      if (old !== null) void dispatcherDetach(old).catch(() => undefined);
      redraw = true;
      attach();
    };
    const attach = () => {
      generation += 1;
      const mine = generation;
      let closed = false;
      // Attaching again: cleared in the stream's order, before the worker's size and screen.
      if (redraw) {
        redraw = false;
        stream.reset();
      }
      dispatcherAttach(
        issueKey,
        (event) => {
          if (!alive || closed || mine !== generation) return;
          if (event.kind === "output") {
            stream.output(decodeOutput(event.data));
            if (stream.overflowed) {
              catchUp();
              return;
            }
          }
          if (event.kind === "size") stream.size(event.cols, event.rows);
          if (event.kind === "output" || event.kind === "size") {
            lostAt = null;
            attempt = 0;
          }
          if (event.kind === "closed") {
            closed = true;
            session = null;
            lostAt ??= Date.now();
            const after = afterRetry("offline", Date.now() - lostAt, true);
            if (after !== "retry") {
              show(after);
              return;
            }
            again();
          }
          show(nextStatus(status, event));
        },
        { preview: true },
      ).then(
        (id) => {
          if (!alive || mine !== generation) {
            void dispatcherDetach(id).catch(() => undefined);
            return;
          }
          session = id;
        },
        (err: unknown) => {
          if (!alive || mine !== generation) return;
          if (lostAt === null) {
            show({ kind: "failed", reason: "failed" });
            return;
          }
          const after = afterRetry(attachFailure(err), Date.now() - lostAt, true);
          if (after === "retry") again();
          else show(after);
        },
      );
    };
    attach();

    return () => {
      alive = false;
      clearTimeout(retry);
      stream.close();
      if (session !== null) void dispatcherDetach(session).catch(() => undefined);
      clearInterval(linesTimer);
      unwatch();
      resizeWatch.disconnect();
      renderSub.dispose();
      links.dispose();
      term.dispose();
    };
  }, [issueKey, restarts]);

  return (
    <div ref={box} className="wtile__preview" aria-hidden="true" dir="ltr">
      <div ref={screen} className="wtile__screen" />
    </div>
  );
}

/**
 * The hidden text alternative of a tile's preview. A preview that never mounted (the tile was
 * never on screen) knows nothing about the output, so it says nothing instead of "no output" (#1106).
 */
export function previewText(lines: readonly string[], previewed: boolean): string {
  if (lines.length > 0) return t("workers.latest", { lines: lines.join(" / ") });
  return previewed ? t("workers.noOutput") : "";
}

/** True once the tile has been on screen. */
export function useEverShown(onScreen: boolean): boolean {
  const [ever, setEver] = useState(onScreen);
  if (onScreen && !ever) setEver(true);
  return ever || onScreen;
}

/** Attaches the preview only while the tile is on screen. */
export function useOnScreen(ref: RefObject<HTMLElement | null>): boolean {
  // Without an observer (tests, very old engines) every tile counts as shown.
  const [shown, setShown] = useState(typeof IntersectionObserver === "undefined");
  useEffect(() => {
    const node = ref.current;
    if (node === null || typeof IntersectionObserver === "undefined") return undefined;
    const watch = new IntersectionObserver(
      (entries) => {
        setShown(entries.some((e) => e.isIntersecting));
      },
      { rootMargin: "120px" },
    );
    watch.observe(node);
    return () => {
      watch.disconnect();
    };
  }, [ref]);
  return shown;
}

export function WorkerTile({
  tile,
  now,
  tabbable,
  onOpen,
  focusTag = null,
}: {
  readonly tile: WorkerTileModel;
  readonly now: number;
  /** "ohne Release" / "außerhalb des Fokus" when its issue lies outside the release focus. */
  readonly focusTag?: FocusTag | null;
  /** The grid's one tab stop (roving tabindex). */
  readonly tabbable: boolean;
  readonly onOpen: () => void;
}) {
  const item = useRef<HTMLLIElement>(null);
  const onScreen = useOnScreen(item);
  const previewed = useEverShown(onScreen);
  const [lines, setLines] = useState<readonly string[]>([]);
  const [status, setStatus] = useState<SessionStatus>({ kind: "connecting" });
  const [seen, setSeen] = useState(tile.restarts);
  if (seen !== tile.restarts) {
    // A new process: its preview attaches anew and the old end no longer applies.
    setSeen(tile.restarts);
    setStatus({ kind: "connecting" });
  }
  const gone = workerGone(status);
  // A worker that is gone no longer works or waits: the tile says it ended, the line below why.
  const wait = gone ? null : tileWaitLine(tile);
  const shownState = gone ? "ended" : tile.state;
  const target = tile.key.replace(/[^a-zA-Z0-9]+/g, "-");
  const linesId = `wtile-lines-${target}`;
  const elapsed = tileElapsed(tile, now);
  const ended = isFinal(status);
  const release = workerRef(tile.key, tile.repo, tile.number);

  return (
    <li
      ref={item}
      className={`wtile priority-host wtile--${tile.state} wtile--kind-${tile.kind}${tile.kind === "worker" ? "" : " kind-tint"}${ended ? " wtile--ended" : ""}`}
      data-kind={tile.kind}
      data-testid={`workers-tile-${target}`}
    >
      <div className="wtile__top">
        <button
          type="button"
          className="wtile__open"
          tabIndex={tabbable ? 0 : -1}
          aria-label={
            focusTag === null
              ? tileName(tile, now, gone)
              : `${tileName(tile, now, gone)}, ${focusTag.label}: ${focusTag.hint}`
          }
          aria-describedby={previewText(lines, previewed) === "" ? undefined : linesId}
          title={t("workers.zoomHint")}
          onClick={onOpen}
          data-grid-key={tile.key}
          data-testid={`workers-open-${target}`}
        >
          <span className="wtile__head">
            <AgentIcon agent={tile.agent} decorative />
            <TileLabel label={tile.label} />
            <WorkKindMark kind={tile.kind} decorative testId={`workers-kind-${target}`} />
            <span
              className={`wtile__state wtile__state--${shownState}`}
              title={gone ? undefined : tileStateHint(tile, now)}
            >
              <span className="wtile__state-mark" aria-hidden="true" />
              {gone ? t("workers.stateEnded") : tileLabelState(tile, now)}
            </span>
            {focusTag !== null && (
              <span
                className="wtile__focus"
                title={focusTag.hint}
                data-testid={`workers-focus-${target}`}
              >
                {focusTag.label}
              </span>
            )}
          </span>
          <span className="wtile__title" dir="auto">
            {tile.title === "" ? " " : tile.title}
          </span>
          <span
            className="wtile__meta"
            title={[
              tilePlace(tile.host),
              elapsed,
              tile.restarts > 0 ? tp("workers.restarts", tile.restarts) : null,
            ]
              .filter((part) => part !== null)
              .join(" · ")}
          >
            <span>{tilePlace(tile.host)}</span>
            {elapsed !== null && <span>{elapsed}</span>}
            {tile.restarts > 0 && <span>{tp("workers.restarts", tile.restarts)}</span>}
          </span>
          {tile.modelChoice && (
            <span className="worker-model" data-testid={`workers-model-${target}`}>
              {sessionModelText(tile.modelChoice, tile.agent)}
            </span>
          )}
          {wait !== null && (
            <span className="wtile__wait" data-testid={`workers-wait-${target}`}>
              {wait}
            </span>
          )}
        </button>
        {/* "Release zuordnen …" (#1439): a quiet flag at the end of the meta line on hover or focus,
          outside the tile's button; the grid keeps one tab stop, the enlarged tile's steering
          offers it to the keyboard. */}
        {release !== null && (
          <ReleaseAssignButton
            target={release}
            testId={`workers-release-${target}`}
            tabbable={false}
            className="wtile__release"
          />
        )}
      </div>
      {onScreen ? (
        <TilePreview
          issueKey={tile.key}
          restarts={tile.restarts}
          onLines={setLines}
          onStatus={setStatus}
        />
      ) : (
        <div className="wtile__preview" aria-hidden="true" />
      )}
      {ended && (
        <p className="wtile__ended" data-testid={`workers-ended-${target}`}>
          {endedText(status)}
        </p>
      )}
      <p id={linesId} className="visually-hidden">
        {previewText(lines, previewed)}
      </p>
    </li>
  );
}

/** The heading "owner/repo #number": the owner shrinks first, the number stays whole (#912). */
function TileLabel({ label }: { readonly label: string }) {
  const { owner, repo, number } = labelParts(label);
  return (
    <span className="wtile__label" title={label} dir="ltr">
      {owner !== "" && <span className="wtile__owner">{owner}</span>}
      {repo !== "" && <span className="wtile__repo">{repo}</span>}
      <span className="wtile__number">{number}</span>
    </span>
  );
}
