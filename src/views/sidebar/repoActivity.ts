// Live work status per repository for the sidebar tree (#723, #740). Pure: derives one state per
// issue from data the app already holds (the dispatcher's worker list, the read model's
// readiness, leases and host waits, the snapshots' questions, issues and pull requests), tracks
// which workers just finished, and words the indicator and the live announcement.
//
// Only "working" turns: a worker the dispatcher lists is on the issue right now, or one of the
// user's own sessions whose agent works on its turn (its terminal says so). Ready, queued, held
// elsewhere or waiting for a host never spins (#735, #740), nor an own session idle at its prompt.

import type { OwnSessionLive } from "../../core/agentSession";
import { AGENT_NAME } from "../../core/aiModels";
import { leaseElsewhere } from "../../core/lease";
import { repoKey } from "../../core/repoGroups";
import type {
  AgentKind,
  DispatcherWorkers,
  QuestionEntry,
  IssueModel,
  RepoModel,
  ResourceWait,
  SnapshotEvent,
} from "../../core/types";
import { formatSoon, t, tp, type MessageKey, type PluralKey } from "../../i18n";
import { askedWait, hostWaitTarget, waitMessage } from "../dashboard/control";
import { machineUnavailable } from "../dashboard/workerGrid";

type Worker = DispatcherWorkers["workers"][number];

/** A finished worker stays visible (teal) this long. */
export const DONE_MS = 15 * 60_000;

/**
 * The one state of an issue in the tree (#740), after a common agent-tool vocabulary in Gitoodo's brand:
 * - `waiting`: a question or approval waits for the user (magenta "?", the only magenta);
 * - `stuck`: the autopilot gave up on it (`stalled`, e.g. its checks still fail after the restart
 *   limit), or it waits for a machine only the user can provide (an unknown `host:` name, a
 *   machine with another system, an expired agent login): the user picks a way out on "Asked of
 *   me" (the same magenta "?": it needs them);
 * - `working`: a worker the dispatcher lists works on it right now (teal ring, the only spinner);
 * - `blocked`: waits for a dependency or a missing or offline host (ink bar, static);
 * - `failing`: checks of its pull request fail; the worker gets it back to fix them (ink triangle);
 * - `review`: a pull request is open (outlined ink diamond);
 * - `claimed`: held by a worker this dispatcher does not list (a lease on another orchestrator);
 * - `ready`: may start, waits for a free slot (dashed ring);
 * - `done`: a worker just finished (teal check), shown for `DONE_MS`.
 */
export type IssueState =
  "waiting" | "stuck" | "working" | "blocked" | "failing" | "review" | "claimed" | "ready" | "done";

/** States that need the user: only these put a mark after the repo's name. */
type NeedState = Extract<IssueState, "waiting" | "stuck">;

const NEEDS: readonly NeedState[] = ["waiting", "stuck"];

/** Most urgent first. */
const URGENCY: readonly IssueState[] = [
  "waiting",
  "stuck",
  "blocked",
  "failing",
  "working",
  "review",
  "claimed",
  "ready",
  "done",
];

/** The states "only with open questions or work" keeps (#948). */
const OPEN_WORK: readonly IssueState[] = ["waiting", "stuck", "working", "claimed"];

/** For one issue a running worker outranks what it may be fixing (blocked, failing). */
const ISSUE_ORDER: readonly IssueState[] = [
  "waiting",
  "working",
  "stuck",
  "blocked",
  "failing",
  "review",
  "claimed",
  "ready",
  "done",
];

/**
 * Order of the issue lines under a repo (#867): work going on now first, so a running worker is
 * never cut off by the line limit; then what needs the user, then the rest.
 */
const LINE_ORDER: readonly IssueState[] = [
  "working",
  "waiting",
  "stuck",
  "blocked",
  "failing",
  "review",
  "claimed",
  "ready",
  "done",
];

/**
 * States that get their own line under the repo; the calm ones only count on the repo row. An
 * issue that waits for other issues or a busy machine ("blocked") is calm: the autopilot starts it
 * by itself once they are done, so as a line it only made the list long and its count look like
 * open work (#1436). Its reason stays in the row's tooltip and the board.
 */
const LINE_STATES: ReadonlySet<IssueState> = new Set<IssueState>([
  "waiting",
  "stuck",
  "working",
  "failing",
  "done",
]);

/** One issue row under a repo. */
export interface WorkLine {
  readonly number: number;
  /** Issue title; empty when no snapshot or read model knows the issue. */
  readonly title: string;
  readonly agent: AgentKind | null;
  /** Epoch ms of the start (working) or of the end (done); `null` when unknown or neither. */
  readonly at: number | null;
  readonly state: IssueState;
  /** Why the issue is in its state (the dependency, the host, …); empty when the state says it. */
  readonly reason: string;
}

type StateCounts = Readonly<Record<IssueState, number>>;

const NO_COUNTS: StateCounts = {
  waiting: 0,
  stuck: 0,
  working: 0,
  blocked: 0,
  failing: 0,
  review: 0,
  claimed: 0,
  ready: 0,
  done: 0,
};

/** An issue that needs the user, to open it from the row's mark. */
export interface NeedRef {
  readonly account: string;
  /** `owner/name`. */
  readonly repo: string;
  readonly number: number;
  readonly state: NeedState;
  /**
   * A stuck issue that waits for a machine only the user can provide (#919), not one the
   * autopilot gave up on; absent otherwise.
   */
  readonly host?: true;
}

export interface RepoActivity {
  /** Issues per state; failing also counts pull requests without a linked issue. */
  readonly counts: StateCounts;
  /** Issues a listed worker works on right now. */
  readonly running: number;
  /** Open pull requests whose checks still run. */
  readonly checks: number;
  /** Questions and issues that wait for a human. */
  readonly waiting: number;
  /** Open pull requests with failing checks. */
  readonly failing: number;
  /** Workers that ended within `DONE_MS`. */
  readonly done: number;
  /**
   * The user's own sessions whose agent works on its turn right now (not idle at its prompt, not
   * waiting for them); in no issue state, they belong to no issue.
   */
  readonly own: number;
  /** Most urgent first; working by start, done newest first, the rest by number. */
  readonly lines: readonly WorkLine[];
  /** What needs the user (waiting, then stuck, each by repo and number); summed nodes keep it. */
  readonly needs: readonly NeedRef[];
}

const IDLE: RepoActivity = {
  counts: NO_COUNTS,
  running: 0,
  checks: 0,
  waiting: 0,
  failing: 0,
  done: 0,
  own: 0,
  lines: [],
  needs: [],
};

/** A worker the sidebar saw running, remembered to notice when it ends. */
interface SeenWorker {
  readonly repo: string;
  readonly number: number;
  readonly agent: AgentKind | null;
  /** Epoch ms of the start, or of the first sighting when the dispatcher does not say. */
  readonly since: number;
}

interface FinishedWorker {
  readonly repo: string;
  readonly number: number;
  readonly agent: AgentKind | null;
  /** Epoch ms when it was seen gone. */
  readonly at: number;
}

export interface WorkerTrack {
  /** Issue key (`account/owner/name#n`) → running worker. */
  readonly seen: ReadonlyMap<string, SeenWorker>;
  readonly finished: readonly FinishedWorker[];
  /** A dispatcher reply (or its absence) was taken in at least once. */
  readonly polled?: boolean;
}

export const emptyTrack = (): WorkerTrack => ({ seen: new Map(), finished: [] });

/** `account/owner/name#n` → repo key and number; `null` for anything else. */
export function splitIssueKey(key: string): { repo: string; number: number } | null {
  const hash = key.lastIndexOf("#");
  if (hash <= 0) return null;
  const number = Number(key.slice(hash + 1));
  if (!Number.isInteger(number) || number <= 0) return null;
  return { repo: key.slice(0, hash), number };
}

/**
 * Next worker track after a dispatcher reply. A worker that is no longer listed while the
 * dispatcher answers counts as finished; when the dispatcher is offline nothing is known, so
 * nothing finishes (the sightings are dropped quietly). Finished workers older than `DONE_MS`
 * and those that run again are pruned.
 */
export function trackWorkers(
  prev: WorkerTrack,
  reply: DispatcherWorkers | null,
  now: number,
): WorkerTrack {
  const fresh = prev.finished.filter((f) => now - f.at < DONE_MS);
  if (reply?.state !== "running") {
    return prev.polled === true && prev.seen.size === 0 && fresh.length === prev.finished.length
      ? prev
      : { seen: new Map(), finished: fresh, polled: true };
  }
  const seen = new Map<string, SeenWorker>();
  for (const w of reply.workers) {
    const id = splitIssueKey(w.issue);
    if (!id) continue;
    const before = prev.seen.get(w.issue);
    seen.set(w.issue, {
      ...id,
      agent: w.agent ?? before?.agent ?? null,
      since: startOf(w) ?? before?.since ?? now,
    });
  }
  const ended: FinishedWorker[] = [];
  for (const [key, w] of prev.seen) {
    if (!seen.has(key)) ended.push({ repo: w.repo, number: w.number, agent: w.agent, at: now });
  }
  const running = new Set(seen.keys());
  const finished = [...ended, ...fresh].filter(
    (f) => !running.has(`${f.repo}#${String(f.number)}`),
  );
  // Same picture as before: keep the old object, so a quiet poll re-renders nothing.
  const same =
    prev.polled === true &&
    seen.size === prev.seen.size &&
    [...seen].every(([k, w]) => {
      const p = prev.seen.get(k);
      return p?.since === w.since && p.agent === w.agent;
    }) &&
    finished.length === prev.finished.length &&
    finished.every((f, i) => f === prev.finished[i]);
  return same ? prev : { seen, finished, polled: true };
}

const startOf = (w: Worker): number | null =>
  typeof w.started_at === "number" && w.started_at > 0 ? w.started_at * 1000 : null;

interface Draft {
  /** Issue number → candidate states with their reason and times. */
  issues: Map<
    number,
    Map<IssueState, { reason: string; agent: AgentKind | null; at: number | null }>
  >;
  checks: number;
  /** Failing pull requests without a linked issue. */
  failingPulls: number;
}

/** Why a blocked issue does not move, in words. */
function blockedReason(issue: IssueModel): string {
  if (issue.host_wait !== undefined) {
    // The concrete reason the dispatcher gave (#750), so the tooltip says what to fix.
    const message = waitMessage(issue.host_wait);
    return message === null
      ? t("overview.reasonHost", { target: hostWaitTarget(issue.host_wait) })
      : t(`control.${message.key}`, message.values);
  }
  if (issue.dependencies.length > 0) {
    return t("overview.reasonDependencies", { list: issue.dependencies.join(", ") });
  }
  return "";
}

/** What a held issue waits for and until when, in words. */
function resourceWaitReason(wait: ResourceWait, now: number): string {
  return t("control.rowResourceWait", {
    resource: wait.resource,
    time: formatSoon(wait.until * 1000, now),
  });
}

/** The read model's own state of an issue, or `null` when it is plain open. */
function modelState(issue: IssueModel, now: number): { state: IssueState; reason: string } | null {
  switch (issue.readiness) {
    // Labelled as waiting for a human: the "?" comes only from an open question or approval in the
    // snapshot, as in "Asked of me" (#921). The label outlives the answer until the worker picks it
    // up, and then it is the worker's turn, not the user's.
    case "needs-clarification":
    case "needs-approval":
    case "needs-human":
      return null;
    case "blocked":
      return { state: "blocked", reason: blockedReason(issue) };
    // The autopilot gave up: restarts used up (its checks still red after the last one) or the
    // worker ended without a result. It waits for the user's look; the state says it all. Not
    // while the resolver still takes it (its attempt queued, running or sure to come), nor while
    // it moves again by itself (`passing`: a working copy a run held, the resolver's outcome on
    // its way). Only what the resolver could not solve is the user's (core `resolver::stuck`,
    // #1493); the rest counts nowhere.
    case "stalled":
      return issue.resolver === undefined && issue.passing !== true
        ? { state: "stuck", reason: "" }
        : null;
    case "in-review":
      return { state: "review", reason: "" };
    case "in-progress":
      return claimState(issue, now);
    case "ready":
      // Held while its worker waits for a busy shared resource: not ready to start until then.
      if (issue.resource_wait !== undefined) {
        return { state: "blocked", reason: resourceWaitReason(issue.resource_wait, now) };
      }
      if (issue.host_wait === undefined) return { state: "ready", reason: "" };
      // A machine only the user can provide (#919): it needs them, like a stalled issue.
      if (askedWait(issue.host_wait)) return { state: "stuck", reason: blockedReason(issue) };
      // No machine can take it (missing, offline, being updated): blocked, as the repository
      // view's queue lists it apart. Waiting for a busy or full machine, a limit or the
      // repository's fair share (#959) is a place in the queue: calm and ready (#1183).
      return machineUnavailable(issue.host_wait)
        ? { state: "blocked", reason: blockedReason(issue) }
        : { state: "ready", reason: blockedReason(issue) };
    case "held":
      return null;
  }
}

/**
 * An issue labelled "in progress": held on a known other machine ("claimed"), or orphaned
 * (#337: the label alone, or a lease of no known machine, proves no worker anywhere). An orphan
 * blocks nothing and the dispatcher puts it back into the queue by itself (#868), so it reads as
 * calm "ready", not as a problem. A worker of this dispatcher overrides both with "working".
 */
function claimState(issue: IssueModel, now: number): { state: IssueState; reason: string } {
  const machine = leaseElsewhere(issue.lease, now);
  return machine === null
    ? { state: "ready", reason: t("overview.reasonOrphaned") }
    : { state: "claimed", reason: t("overview.reasonClaimed", { host: machine }) };
}

/**
 * Activity of every repo that has any, keyed like the sidebar (`account/owner/name`). Repos
 * without anything going on are absent; `activityOf` answers them with an idle value.
 */
export function deriveActivity(input: {
  readonly snapshots: readonly SnapshotEvent[];
  readonly readModel: readonly RepoModel[];
  readonly track: WorkerTrack;
  readonly now: number;
  /**
   * Questions answered through the app wait no longer, as on "Asked of me" and in the core's count
   * (#919); omitted, every open question waits.
   */
  readonly isAnswered?: (account: string, entry: QuestionEntry) => boolean;
  /**
   * Stuck issues the user just picked a way out for on "Asked of me" (`account/owner/name#n`):
   * they need nobody until the read model catches up (#919); omitted, none.
   */
  readonly isResolved?: (key: string) => boolean;
  /**
   * The app runs in orchestrator mode (#1048); omitted, it does. In direct mode no worker and no
   * autopilot work on the repos: the read model and the worker list add nothing, only questions
   * and pull requests remain, as the overview's tiles say.
   */
  readonly orchestrator?: boolean;
  /**
   * Repo key → the user's own sessions whose agent works right now ([`ownWorking`]); omitted,
   * none. They are the user's, so they count in direct mode too.
   */
  readonly own?: ReadonlyMap<string, number>;
}): ReadonlyMap<string, RepoActivity> {
  const direct = input.orchestrator === false;
  const { snapshots, now } = input;
  const readModel = direct ? [] : input.readModel;
  const track = direct ? emptyTrack() : input.track;
  const answered = input.isAnswered ?? (() => false);
  const resolved = input.isResolved ?? (() => false);
  const drafts = new Map<string, Draft>();
  const draft = (key: string): Draft => {
    let d = drafts.get(key);
    if (!d) {
      d = { issues: new Map(), checks: 0, failingPulls: 0 };
      drafts.set(key, d);
    }
    return d;
  };
  const mark = (
    key: string,
    number: number,
    state: IssueState,
    extra: { reason?: string; agent?: AgentKind | null; at?: number | null } = {},
  ) => {
    const d = draft(key);
    let states = d.issues.get(number);
    if (!states) {
      states = new Map();
      d.issues.set(number, states);
    }
    if (!states.has(state)) {
      states.set(state, {
        reason: extra.reason ?? "",
        agent: extra.agent ?? null,
        at: extra.at ?? null,
      });
    }
  };
  /** Repo key → account and `owner/name`, for the refs of what needs the user. */
  const places = new Map<string, { account: string; repo: string }>();
  /** Issue keys of stuck issues that wait for a machine (#919). */
  const hostNeeds = new Set<string>();
  /** Issue keys with an open question: they wait for an answer, they are not stuck (#1403). */
  const asking = new Set<string>();
  const titles = new Map<string, string>();
  const title = (repo: string, number: number): string =>
    titles.get(`${repo}#${String(number)}`) ?? "";

  // What waits marks only repos with the autopilot on (#897), like every counter; an account the
  // core sends no list for counts every repo.
  const scopes = new Map(snapshots.map((snap) => [snap.account, snap.autopilot ?? null]));
  const waitsHere = (account: string, repo: string) => {
    const repos = scopes.get(account);
    return repos == null || repos.includes(repo);
  };
  for (const snap of snapshots) {
    const counts = (repo: string) => waitsHere(snap.account, repo);
    for (const q of snap.questions) {
      if (!counts(q.repo) || answered(snap.account, q)) continue;
      const key = repoKey(snap.account, q.repo);
      places.set(key, { account: snap.account, repo: q.repo });
      titles.set(`${key}#${String(q.number)}`, q.title);
      asking.add(`${key}#${String(q.number)}`);
      mark(key, q.number, "waiting");
    }
    for (const row of snap.dashboard) {
      const key = repoKey(snap.account, row.full_name);
      for (const issue of row.issues ?? []) {
        titles.set(`${key}#${String(issue.number)}`, issue.title);
      }
      for (const pull of row.pulls) {
        if (pull.checks === "pending") draft(key).checks += 1;
        else if (pull.checks === "failure") {
          if (pull.linked_issues.length === 0) draft(key).failingPulls += 1;
          for (const n of pull.linked_issues) {
            mark(key, n, "failing", { reason: t("overview.reasonPull", { number: pull.number }) });
          }
        }
      }
    }
  }
  for (const repo of readModel) {
    const key = repoKey(repo.account_id, repo.full_name);
    places.set(key, { account: repo.account_id, repo: repo.full_name });
    for (const issue of repo.issues) {
      titles.set(`${key}#${String(issue.number)}`, issue.title);
      const own = modelState(issue, now);
      const id = `${key}#${String(issue.number)}`;
      // Like what waits, a stalled issue needs the user only in a repo with the autopilot on
      // (#919): elsewhere nothing would work on it anyway, and it feeds no "needs you". One the
      // user just resolved needs nobody until the read model catches up.
      // A question the worker or the resolver asked beats "stuck" (#1403): the issue waits for
      // its answer in "Asked of me", even while its labels still say `stalled`.
      const outside =
        own?.state === "stuck" &&
        (!waitsHere(repo.account_id, repo.full_name) || resolved(id) || asking.has(id));
      if (own !== null && !outside) {
        mark(key, issue.number, own.state, { reason: own.reason });
        if (own.state === "stuck" && issue.readiness !== "stalled") hostNeeds.add(id);
      }
      // A lease in force without a listed worker: held elsewhere, not working here (#740). One
      // left behind (expired, or the issue flagged) holds nothing.
      const machine = leaseElsewhere(issue.lease, now);
      if (machine !== null) {
        mark(key, issue.number, "claimed", {
          reason: t("overview.reasonClaimed", { host: machine }),
        });
      }
    }
  }
  for (const w of track.seen.values()) {
    mark(w.repo, w.number, "working", { agent: w.agent, at: w.since });
  }
  for (const f of track.finished) {
    if (now - f.at >= DONE_MS) continue;
    mark(f.repo, f.number, "done", { agent: f.agent, at: f.at });
  }

  const own = input.own ?? new Map<string, number>();
  for (const key of own.keys()) draft(key);
  const out = new Map<string, RepoActivity>();
  for (const [key, d] of drafts) {
    const counts: Record<IssueState, number> = { ...NO_COUNTS };
    const lines: WorkLine[] = [];
    const needs: NeedRef[] = [];
    const place = places.get(key);
    for (const [number, states] of d.issues) {
      // A finished worker whose issue moved on calmly (review, ready again, waiting for others) reads "done" for a
      // while; anything that needs attention still outranks it.
      const first = ISSUE_ORDER.find((s) => states.has(s));
      const state =
        states.has("done") &&
        (first === "review" || first === "claimed" || first === "ready" || first === "blocked")
          ? "done"
          : first;
      if (state === undefined) continue;
      counts[state] += 1;
      if (place !== undefined && (state === "waiting" || state === "stuck")) {
        const host = state === "stuck" && hostNeeds.has(`${key}#${String(number)}`);
        needs.push(host ? { ...place, number, state, host } : { ...place, number, state });
      }
      if (!LINE_STATES.has(state)) continue;
      const info = states.get(state);
      lines.push({
        number,
        title: title(key, number),
        agent: info?.agent ?? null,
        at: info?.at ?? null,
        state,
        reason: info?.reason ?? "",
      });
    }
    counts.failing += d.failingPulls;
    lines.sort((a, b) => {
      const rank = LINE_ORDER.indexOf(a.state) - LINE_ORDER.indexOf(b.state);
      if (rank !== 0) return rank;
      if (a.state === "working")
        return (a.at ?? Infinity) - (b.at ?? Infinity) || a.number - b.number;
      if (a.state === "done") return (b.at ?? 0) - (a.at ?? 0) || a.number - b.number;
      return a.number - b.number;
    });
    const activity: RepoActivity = {
      counts,
      running: counts.working,
      checks: d.checks,
      waiting: counts.waiting,
      failing: counts.failing,
      done: counts.done,
      own: own.get(key) ?? 0,
      lines,
      needs: needs.sort(byNeed),
    };
    if (isBusy(activity)) out.set(key, activity);
  }
  return out;
}

const byNeed = (a: NeedRef, b: NeedRef): number =>
  NEEDS.indexOf(a.state) - NEEDS.indexOf(b.state) ||
  a.account.localeCompare(b.account) ||
  a.repo.localeCompare(b.repo) ||
  a.number - b.number;

const isBusy = (a: RepoActivity): boolean =>
  a.checks > 0 || a.own > 0 || URGENCY.some((state) => a.counts[state] > 0);

/**
 * Repo key → own sessions whose agent works on its turn. One idle at its prompt ("done") or
 * waiting for a permission or an answer ("needs_you") does not turn the ring: the user is the
 * one to act, and their own session says so on its tile.
 */
export function ownWorking(list: readonly OwnSessionLive[]): ReadonlyMap<string, number> {
  const out = new Map<string, number>();
  for (const s of list) {
    if (s.state !== "working") continue;
    const key = repoKey(s.account, s.repo);
    out.set(key, (out.get(key) ?? 0) + 1);
  }
  return out;
}

export const activityOf = (map: ReadonlyMap<string, RepoActivity>, key: string): RepoActivity =>
  map.get(key) ?? IDLE;

/**
 * What the repos' marks add up to (#919): the questions, tasks and approvals that wait for the
 * user, the issues the autopilot gave up on and those that wait for a machine only the user can
 * provide, over every repo. The header's "needs you", the badge on "Asked of me" and that page
 * read this, so the sum of the marks is their repo part ([`repoNeedsCount`]).
 */
export interface RepoNeeds {
  readonly waiting: number;
  /** Stalled issues in repos with the autopilot on, listed on "Asked of me". */
  readonly stalled: readonly NeedRef[];
  /**
   * Ready issues in repos with the autopilot on that wait for a machine only the user can provide
   * (an unknown `host:` name, a machine with another system, an expired agent login), listed on
   * "Asked of me" with their ways out.
   */
  readonly hosts: readonly NeedRef[];
}

export function repoNeeds(map: ReadonlyMap<string, RepoActivity>): RepoNeeds {
  let waiting = 0;
  const stalled: NeedRef[] = [];
  const hosts: NeedRef[] = [];
  for (const a of map.values()) {
    waiting += a.counts.waiting;
    for (const n of a.needs) {
      if (n.state !== "stuck") continue;
      if (n.host === true) hosts.push(n);
      else stalled.push(n);
    }
  }
  return { waiting, stalled: stalled.sort(byNeed), hosts: hosts.sort(byNeed) };
}

/**
 * Stuck issues the resolver still takes (its attempt queued, running, or sure to come): in no
 * count, only behind the quiet "N the resolver takes" line on "Asked of me". The same rule that
 * keeps them out of the needs of [`deriveActivity`], by repo and number; an issue the user just
 * resolved is left out as there.
 */
export function resolverTakes(
  readModel: readonly RepoModel[],
  isResolved: (key: string) => boolean = () => false,
): readonly NeedRef[] {
  const out: NeedRef[] = [];
  for (const repo of readModel) {
    const key = repoKey(repo.account_id, repo.full_name);
    for (const issue of repo.issues) {
      if (issue.readiness !== "stalled" || issue.resolver === undefined) continue;
      if (isResolved(`${key}#${String(issue.number)}`)) continue;
      out.push({
        account: repo.account_id,
        repo: repo.full_name,
        number: issue.number,
        state: "stuck",
      });
    }
  }
  return out.sort(byNeed);
}

/** Everything the repos' marks count ([`RepoNeeds`]), the sum of their marks. */
export const repoNeedsCount = (needs: RepoNeeds): number =>
  needs.waiting + needs.stalled.length + needs.hosts.length;

/**
 * The repo needs the user or is being worked on right now ("only with open questions or work",
 * #758, #948): a question waiting for a human, an issue stuck until the user looks at it, a
 * worker running or starting, here or on another machine, or an own session's agent at work. Blocked, ready, in-review or finished issues and running checks alone are not
 * open work: they wait for someone else or need nothing from the user.
 */
export const hasOpenWork = (a: RepoActivity): boolean =>
  a.own > 0 || OPEN_WORK.some((state) => a.counts[state] > 0);

/** Sum over several repos (a collapsed group or owner node); lines are not carried. */
export function sumActivity(list: readonly RepoActivity[]): RepoActivity {
  const counts: Record<IssueState, number> = { ...NO_COUNTS };
  let checks = 0;
  let own = 0;
  const needs: NeedRef[] = [];
  for (const a of list) {
    checks += a.checks;
    own += a.own;
    for (const state of URGENCY) counts[state] += a.counts[state];
    needs.push(...a.needs);
  }
  return {
    counts,
    running: counts.working,
    checks,
    waiting: counts.waiting,
    failing: counts.failing,
    done: counts.done,
    own,
    lines: [],
    needs: needs.sort(byNeed),
  };
}

/**
 * What a repo row shows (#740, #870). After the name only what needs the user: questions and
 * approvals waiting for them, and issues the autopilot gave up on. Everything the autopilot
 * handles by itself (dependencies, missing hosts, failing checks a worker fixes, review, work
 * elsewhere, the queue) gets no mark; the tooltip says it, the queue as one quiet line.
 */
export interface Indicator {
  /**
   * A worker runs in the repo right now (#867), or an own session's agent works: the row turns
   * its spinner in front of its name, whatever else goes on.
   */
  readonly working: boolean;
  /** Issues that need the user; the mark after the name shows only when this is above 0. */
  readonly needs: number;
  /** What goes on now, in plain words with a number each ("4 workers running"). */
  readonly now: readonly string[];
  /** What needs the user, one entry per kind, each with what to do. */
  readonly asks: readonly string[];
  /**
   * What may start now and waits its turn ("52 queued"), the same count as the repository view's
   * queue (#1183); empty when nothing does. Blocked issues are not in it: the quiet line names
   * them apart ("52 queued · 12 blocked").
   */
  readonly queued: string;
  /** Text alternative: now, asks and queued in that order; empty when idle. */
  readonly label: string;
  /** Tooltip lines below the repo's name: now (one line), each ask, the quiet line (queue, blocked). */
  readonly lines: readonly string[];
}

/** The name of a state, as the screen reader and the tooltip say it. */
export const STATE_TEXT: Readonly<Record<IssueState, MessageKey>> = {
  waiting: "overview.issueWaiting",
  stuck: "overview.issueStuck",
  working: "overview.issueWorking",
  blocked: "overview.issueBlocked",
  failing: "overview.issueFailing",
  review: "overview.issueReview",
  claimed: "overview.issueClaimed",
  ready: "overview.issueReady",
  done: "overview.issueDone",
};

/** What a state means and what the user can do about it, for the issue lines' tooltips (#870). */
export const STATE_HELP: Readonly<Record<IssueState, MessageKey>> = {
  waiting: "overview.helpWaiting",
  stuck: "overview.helpStuck",
  working: "overview.helpWorking",
  blocked: "overview.helpBlocked",
  failing: "overview.helpFailing",
  review: "overview.helpReview",
  claimed: "overview.helpClaimed",
  ready: "overview.helpReady",
  done: "overview.helpDone",
};

/** What goes on now, in this order; failing counts pull requests (a worker fixes them). */
const NOW_TEXT: readonly (readonly [IssueState, PluralKey])[] = [
  ["working", "overview.workRunning"],
  ["review", "overview.workReview"],
  ["claimed", "overview.workClaimed"],
  ["failing", "overview.workFailing"],
  ["done", "overview.workDone"],
];

/** What needs the user, with what to do. */
const ASK_TEXT: Readonly<Record<NeedState, PluralKey>> = {
  waiting: "overview.workWaiting",
  stuck: "overview.workStuck",
};

/** The repo's mark and words (#740, #870); running pull request checks add nothing. */
export function indicatorOf(a: RepoActivity): Indicator {
  const issues = NOW_TEXT.filter(([s]) => a.counts[s] > 0).map(([s, key]) => tp(key, a.counts[s]));
  // The user's own sessions at work come right after the workers.
  const workers = a.counts.working > 0 ? 1 : 0;
  const now =
    a.own > 0
      ? [...issues.slice(0, workers), tp("overview.workOwn", a.own), ...issues.slice(workers)]
      : issues;
  const asks = NEEDS.filter((s) => a.counts[s] > 0).map((s) => tp(ASK_TEXT[s], a.counts[s]));
  // The queue counts only what may start now, as the repository view's queue and the status
  // bar's dispatcher count do (#1183); blocked issues wait for a dependency or a host and are
  // named apart, as the repository view's "blocked" chip names them.
  const queued = a.counts.ready > 0 ? tp("overview.workQueued", a.counts.ready) : "";
  const blocked = a.counts.blocked > 0 ? tp("overview.sumBlocked", a.counts.blocked) : "";
  const tail = [queued, blocked].filter((s) => s !== "");
  return {
    working: a.counts.working > 0 || a.own > 0,
    needs: a.counts.waiting + a.counts.stuck,
    now,
    asks,
    queued,
    label: [...now, ...asks, ...tail].join(", "),
    lines: [
      ...(now.length > 0 ? [now.join(" · ")] : []),
      ...asks,
      ...(tail.length > 0 ? [tail.join(" · ")] : []),
    ],
  };
}

/**
 * Where the row's mark leads: the one question that needs the user to its answer, else "Asked of
 * me", which lists every question and every stuck issue with its ways out (#919).
 */
export type NeedsTarget =
  { readonly kind: "question"; readonly ref: NeedRef } | { readonly kind: "questions" };

/** The mark's target; `null` when nothing needs the user. */
export function needsTarget(a: RepoActivity): NeedsTarget | null {
  if (a.needs.length === 0) return null;
  const [only] = a.needs;
  return a.needs.length === 1 && only?.state === "waiting"
    ? { kind: "question", ref: only }
    : { kind: "questions" };
}

/** Agent product name of a line, or empty. */
export const agentName = (agent: AgentKind | null): string =>
  agent === null ? "" : AGENT_NAME[agent];

const reposOf = (track: WorkerTrack): Set<string> =>
  new Set([...track.seen.values()].map((w) => w.repo));

/**
 * Polite announcement of what changed between two worker tracks: repos where work started (no
 * worker before, some now) and repos where all workers ended. Only transitions after the first
 * dispatcher answer count (`prev.polled`), so opening the app announces nothing; checks,
 * questions and failures stay out, they have their own places. Empty when nothing changed.
 */
export function workAnnouncement(
  prev: WorkerTrack,
  next: WorkerTrack,
  name: (key: string) => string,
): string {
  if (prev === next || prev.polled !== true) return "";
  const before = reposOf(prev);
  const after = reposOf(next);
  const started = [...after].filter((k) => !before.has(k)).map(name);
  const ended = [...before].filter((k) => !after.has(k)).map(name);
  const parts: string[] = [];
  if (started.length > 0) parts.push(t("overview.workStarted", { repos: started.join(", ") }));
  if (ended.length > 0) parts.push(t("overview.workEnded", { repos: ended.join(", ") }));
  return parts.join(" ");
}
