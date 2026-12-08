// Imported only when both test build flags are enabled; no production telemetry.
import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { Unseen } from "./types";

const transitionLimit = 128;
type TransitionEntry = Readonly<Record<string, number | string | boolean>>;
const transitionEntries: TransitionEntry[] = [];
let transitionObserved = 0;
let nextMount = 0;
let notifyTransition: (() => void) | undefined;
const seenStates = new WeakMap<RefObject<HTMLElement | null>, { mount: number; unseen: Unseen }>();

function transition(entry: TransitionEntry): void {
  transitionObserved += 1;
  if (transitionEntries.length < transitionLimit) {
    transitionEntries.push({ atMs: performance.now(), ...entry });
  }
  notifyTransition?.();
}

function unseenCount(value: Unseen): number {
  return Object.values(value).reduce((count, keys) => count + keys.length, 0);
}

// Account/key contents stay inside this comparison; the report contains only counts/booleans.
function sameUnseen(left: Unseen, right: Unseen): boolean {
  const accounts = new Set([...Object.keys(left), ...Object.keys(right)]);
  return [...accounts].every((account) => {
    const a = new Set(left[account] ?? []);
    const b = new Set(right[account] ?? []);
    return a.size === b.size && [...a].every((key) => b.has(key));
  });
}

export function traceSeenRequest(root: RefObject<HTMLElement | null>): void {
  transition({
    kind: "get-unseen-request",
    view: root.current?.dataset["testid"] ?? "unknown",
    mount: seenStates.get(root)?.mount ?? 0,
  });
}

export function traceSeenSource(
  root: RefObject<HTMLElement | null>,
  kind: "get-unseen" | "unseen-event",
  value: Unseen,
  accepted: boolean,
): void {
  const state = seenStates.get(root);
  transition({
    kind,
    view: root.current?.dataset["testid"] ?? "unknown",
    mount: state?.mount ?? 0,
    accepted,
    items: unseenCount(value),
    sameAsCommitted: sameUnseen(state?.unseen ?? {}, value),
  });
}

/** Wall intervals, not CPU or paint time. No geometry reads or forced layout. */
export function useQuestionTransition(
  root: RefObject<HTMLElement | null>,
  unseen: Unseen,
  heldCount: number,
): void {
  const [mount] = useState(() => ++nextMount);
  const commit = useRef(0);
  const previous = useRef<{ unseen: Unseen; heldCount: number } | null>(null);
  // eslint-disable-next-line react-hooks/purity -- Test-only timing sample; never feeds rendered UI or state.
  const renderStarted = performance.now();
  useLayoutEffect(() => {
    const committedAt = performance.now();
    const view = root.current?.dataset["testid"] ?? "unknown";
    commit.current += 1;
    const number = commit.current;
    transition({
      kind: "view-commit",
      view,
      mount,
      commit: number,
      phase: previous.current === null ? "mount" : "update",
      renderToCommitMs: committedAt - renderStarted,
      unseenReferenceChanged: previous.current !== null && previous.current.unseen !== unseen,
      unseenContentsChanged:
        previous.current !== null && !sameUnseen(previous.current.unseen, unseen),
      heldChanged: previous.current !== null && previous.current.heldCount !== heldCount,
      unseenItems: unseenCount(unseen),
      heldItems: heldCount,
    });
    previous.current = { unseen, heldCount };
    seenStates.set(root, { mount, unseen });
    requestAnimationFrame(() => {
      transition({
        kind: "commit-next-raf",
        view,
        mount,
        commit: number,
        sinceCommitMs: performance.now() - committedAt,
      });
    });
  });
}

const sampleLimit = 4096;
const quietMs = 250;
/** Most recent bursts kept for per-action reads (#1165); older ones drop out first. */
const recentLimit = 48;

function series() {
  const samples: number[] = [];
  let observed = 0;
  return {
    add(value: number) {
      observed += 1;
      if (samples.length < sampleLimit) samples.push(value);
    },
    summary() {
      const sorted = [...samples].sort((a, b) => a - b);
      return {
        observed,
        retained: sorted.length,
        dropped: observed - sorted.length,
        p50Ms: sorted[Math.ceil(sorted.length * 0.5) - 1] ?? 0,
        p95Ms: sorted[Math.ceil(sorted.length * 0.95) - 1] ?? 0,
        maxMs: sorted.at(-1) ?? 0,
      };
    },
  };
}

export function installTestPerformance(): void {
  const installedAt = performance.now();
  const frameGaps = series();
  const scheduling = series();
  const events = { keydown: 0, pointerdown: 0, wheel: 0, scroll: 0 };
  const pending: number[] = [];
  let rejected = 0;
  let overflow = 0;
  let bursts = 0;
  let activeWindowMs = 0;
  let burstStart = 0;
  let lastEvent = 0;
  let previousFrame: number | null = null;
  let frame: number | null = null;
  // Per burst: its first event to the next animation callback, and its last event to the
  // callback that ended it. Rounded to 0.1 ms; values only, no event targets or keys.
  const recent: [number, number][] = [];
  let burstFirst: number | null = null;
  let burstLast = 0;
  let reportTimer: number | undefined;
  function makeOutput(id: string, label: string): HTMLTextAreaElement {
    const element = document.createElement("textarea");
    element.id = id;
    element.dataset["testid"] = id;
    element.setAttribute("aria-label", label);
    element.readOnly = true;
    element.tabIndex = -1;
    element.style.cssText =
      "position:fixed;left:-10000px;top:0;width:1px;height:1px;padding:0;border:0;pointer-events:none";
    document.body.append(element);
    return element;
  }
  const output = makeOutput("test-performance", "Test performance report header");
  const parts: HTMLTextAreaElement[] = [];
  let sequence = 0;

  function report(): void {
    if (frame !== null) return;
    // Publish only outside measured bursts. AX tools may truncate values after 120 characters.
    const json = JSON.stringify({
      version: 1,
      elapsedWindowMs: performance.now() - installedAt,
      activeWindowMs,
      quietMs,
      sampleLimit,
      bursts,
      events,
      rejected,
      pendingOverflow: overflow,
      questionTransition: {
        limit: transitionLimit,
        observed: transitionObserved,
        dropped: transitionObserved - transitionEntries.length,
        entries: transitionEntries,
      },
      frameGapMs: frameGaps.summary(),
      eventToNextRafSchedulingMs: scheduling.summary(),
      recentBursts: { limit: recentLimit, firstToNextRafMs_lastToNextRafMs: recent },
    });
    sequence += 1;
    const count = Math.ceil(json.length / 96);
    for (let index = 0; index < count; index += 1) {
      const part = (parts[index] ??= makeOutput(
        `test-performance-part-${index}`,
        `Test performance part ${index}`,
      ));
      part.value = `${sequence}:${index}:${json.slice(index * 96, (index + 1) * 96)}`;
    }
    for (const part of parts.slice(count)) part.value = "";
    // Publish the header last; readers reject mixed sequences rather than combine different bursts.
    output.value = JSON.stringify({ version: 1, sequence, parts: count, characters: json.length });
  }

  function tick(): void {
    // Use the same monotonic clock as Event.timeStamp, not the earlier RAF frame timestamp.
    const now = performance.now();
    if (previousFrame !== null) frameGaps.add(now - previousFrame);
    previousFrame = now;
    if (burstFirst !== null) {
      recent.push([Math.round((now - burstFirst) * 10) / 10, 0]);
      if (recent.length > recentLimit) recent.shift();
      burstFirst = null;
    }
    if (pending.length > 0) {
      const last = recent.at(-1);
      if (last) last[1] = Math.round((now - burstLast) * 10) / 10;
    }
    for (const timestamp of pending) {
      scheduling.add(now - timestamp);
      transition({
        kind: "input-next-raf",
        eventTimestampMs: timestamp,
        schedulingMs: now - timestamp,
      });
    }
    pending.length = 0;
    if (now - lastEvent < quietMs) {
      frame = requestAnimationFrame(tick);
    } else {
      frame = null;
      previousFrame = null;
      activeWindowMs += now - burstStart;
      report();
    }
  }

  function capture(type: keyof typeof events, event: Event): void {
    const now = performance.now();
    const timestamp = event.timeStamp;
    if (!event.isTrusted || !Number.isFinite(timestamp) || timestamp <= 0 || timestamp > now) {
      rejected += 1;
      window.clearTimeout(reportTimer);
      reportTimer = window.setTimeout(report, quietMs);
      return;
    }
    events[type] += 1;
    transition({ kind: "input", type, eventTimestampMs: timestamp });
    if (pending.length < sampleLimit) pending.push(timestamp);
    else overflow += 1;
    burstLast = timestamp;
    lastEvent = now;
    window.clearTimeout(reportTimer);
    if (frame === null) {
      bursts += 1;
      burstStart = now;
      burstFirst = timestamp;
      frame = requestAnimationFrame(tick);
    }
  }

  notifyTransition = () => {
    window.clearTimeout(reportTimer);
    reportTimer = window.setTimeout(report, quietMs);
  };
  report();
  for (const type of ["keydown", "pointerdown", "wheel", "scroll"] as const) {
    document.addEventListener(
      type,
      (event) => {
        capture(type, event);
      },
      { capture: true, passive: true },
    );
  }
}
