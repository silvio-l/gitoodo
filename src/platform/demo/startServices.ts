// The background services of a slow start in the browser demo (#1421): with `?stagger` the
// demo's services start like after an update. The app's service step restarts them, they come
// up, the first look through the issues takes a while, the worker machines answer and the first
// round hands out work, all on the stagger's base step. With `&trouble` one worker machine never
// answers. Without `?stagger` the demo has no services and the start dialog only counts the
// accounts and repositories.

import type { ActivityRecord, ServiceActivity, ServiceProcess } from "../../core/api";
import type { LaunchState, MachineReach, PassProgress, ReadModel } from "../../core/types";

/** When each part of the start happens, in base steps after the page opened. */
const AT = {
  launchDone: 3,
  classifierUp: 4,
  dispatcherUp: 5,
  machineOnline: 14,
  reviewDone: 60,
  firstRound: 64,
} as const;

export interface DemoStart {
  readonly launch: LaunchState;
  readonly services: readonly ServiceProcess[];
  readonly activity: ServiceActivity;
  readonly machines: readonly MachineReach[];
  /** The dispatcher's last round in unix seconds; `undefined` before the first. */
  readonly lastRound: number | undefined;
}

/** The services `elapsed` ms after the page opened at `opened` (epoch ms). */
export function demoStart(
  opened: number,
  elapsed: number,
  step: number,
  trouble: boolean,
): DemoStart {
  const at = (n: number) => opened + n * step;
  const reached = (n: number) => elapsed >= n * step;
  const iso = (ms: number) => new Date(ms).toISOString();
  const record = (
    component: "classifier" | "dispatcher",
    ms: number,
    poll = false,
  ): ActivityRecord => {
    const base = { v: 1, at: iso(ms), component, version: "demo" };
    return poll
      ? { ...base, event: "poll", repos: 0, classified: 0, unclassified: 0, labels_set: [] }
      : { ...base, event: "started" };
  };
  // What the services wrote in their previous run, before the update restarted them.
  const old = opened - 3_600_000;
  const classifier: ActivityRecord[] = [
    record("classifier", old),
    record("classifier", old + 60_000, true),
  ];
  const dispatcher: ActivityRecord[] = [record("dispatcher", old)];
  if (reached(AT.classifierUp)) classifier.push(record("classifier", at(AT.classifierUp)));
  if (reached(AT.dispatcherUp)) dispatcher.push(record("dispatcher", at(AT.dispatcherUp)));
  if (reached(AT.reviewDone)) classifier.push(record("classifier", at(AT.reviewDone), true));

  const state = (n: number): ServiceProcess["state"] => (reached(n) ? "running" : "restarting");
  const machines: MachineReach[] = [{ name: "mac-mini", online: reached(AT.machineOnline) }];
  if (trouble) machines.push({ name: "build-pc", online: false });
  return {
    launch: {
      started_at: opened,
      done_at: reached(AT.launchDone) ? at(AT.launchDone) : null,
      restarted_at: opened,
    },
    services: [
      {
        service: "classifier",
        state: state(AT.classifierUp),
        pid: reached(AT.classifierUp) ? 101 : null,
      },
      {
        service: "dispatcher",
        state: state(AT.dispatcherUp),
        pid: reached(AT.dispatcherUp) ? 102 : null,
      },
    ],
    activity: { classifier, dispatcher },
    machines,
    lastRound: reached(AT.firstRound) ? Math.floor(at(AT.firstRound) / 1000) : undefined,
  };
}

/**
 * The classifier's picture during its first look through the issues: it reads the repositories
 * one by one between coming up and the end of its first pass, each with its own `polled_at`, and
 * the whole model gets its `polled_at` only at the end (#1422).
 */
export function demoPass(
  model: ReadModel,
  opened: number,
  elapsed: number,
  step: number,
): ReadModel {
  const { from, reads, to } = passWindow(step);
  if (elapsed >= to) return model;
  const count = model.repos.length;
  const read = readBy(elapsed, step, count);
  return {
    polled_at: null,
    // Only what is read: as after a first start without a model kept from before, so the
    // count has to come from the pass's plan, not from the repositories seen so far.
    repos: model.repos
      .map((repo, index) => ({
        ...repo,
        polled_at:
          index < read
            ? new Date(opened + from + ((index + 1) * (reads - from)) / count).toISOString()
            : null,
      }))
      .filter((repo) => repo.polled_at !== null),
  };
}

/** The demo pass: reads the repositories until `reads`, then stores its picture until `to`. */
function passWindow(step: number) {
  const from = AT.classifierUp * step;
  const to = AT.reviewDone * step;
  return { from, reads: from + (to - from) * 0.85, to };
}

function readBy(elapsed: number, step: number, count: number): number {
  const { from, reads } = passWindow(step);
  if (elapsed < from) return 0;
  return Math.min(count, Math.floor(((elapsed - from) / (reads - from)) * count));
}

/** How far the demo classifier's first pass is (`classifier_pass`), like the core tells it. */
export function demoPassProgress(count: number, elapsed: number, step: number): PassProgress {
  const { from, reads, to } = passWindow(step);
  if (elapsed >= to) return {};
  // The account lists its repositories a moment after the classifier is up.
  const listed = elapsed >= from + step / 2;
  return {
    running: true,
    unlisted: listed ? 0 : 1,
    planned: listed ? count : 0,
    read: readBy(elapsed, step, count),
    finishing: elapsed >= reads,
  };
}
