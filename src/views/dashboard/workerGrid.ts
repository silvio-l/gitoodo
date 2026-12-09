// Worker dashboard (#306): every running worker as a live tile. Pure model: which tiles, in which
// order, what state each shows, how arrow keys move through the grid, how a preview scales and
// which output lines stand in for it as text. No DOM, no xterm, no i18n calls.

import type {
  AgentKind,
  DesktopWait,
  EmergencyStop,
  DispatcherWorker,
  HostWait,
  HostWaitReasonKind,
  IssueModel,
  OverlapWait,
  Readiness,
  RepoModel,
  WorkerLive,
} from "../../core/types";
import type { WorkKind } from "../../ui/WorkKindMark";

/**
 * What a tile says the worker is doing. `limit`: its login hit the usage limit, it goes on by
 * itself at the reset; `idle`: its turn ended without a result and someone is talking to it;
 * `done`: its turn ended and Gitoodo takes the next step; `silent`: it worked, but nothing came
 * from it for [`SILENT_MS`] (#1427).
 */
export type TileState =
  "working" | "asks" | "dialog" | "checks" | "held" | "limit" | "idle" | "done" | "silent";

/** After this long without any signal a working agent shows as silent (`SILENT_SECS` in crates/core/src/agent/live.rs). */
export const SILENT_MS = 30 * 60 * 1000;

export interface WorkerTileModel {
  /** The dispatcher's worker key `account/owner/name#n`. */
  readonly key: string;
  /** `owner/name #n`. */
  readonly label: string;
  readonly repo: string;
  readonly number: number;
  /** The issue title from the read model; empty while the issue is not known yet. */
  readonly title: string;
  /** `local` for this machine, else the worker machine's name. */
  readonly host: string;
  /** Unix milliseconds of the worker's latest start; `null` from older dispatchers. */
  readonly startedAt: number | null;
  readonly agent: AgentKind | null;
  readonly modelChoice?: DispatcherWorker["model_choice"];
  readonly state: TileState;
  /**
   * Whose session it is: a worker on the issue, or the resolver's one attempt on a stuck issue
   * (`docs/orchestrator/resolver.md`). Triage runs no session; it shows only in the queue.
   */
  readonly kind: WorkKind;
  readonly restarts: number;
  /** Paused softly (#884): the agent finished its step and waits. */
  readonly held: boolean;
  /** Unix milliseconds of the usage-limit reset a `limit` tile waits for; `null` if unknown. */
  readonly limitedUntil: number | null;
  /** Unix milliseconds of the agent's last signal (#1427); `null` before its first. */
  readonly signalAt: number | null;
  /** Unix milliseconds since a tool runs; `null` between tools. */
  readonly toolSince: number | null;
  /** The state comes from the terminal's title, its hooks being quiet. */
  readonly fromTerminal: boolean;
  /** The session lost the local network; macOS may wait for "Allow" (#2682). */
  readonly networkLost: boolean;
  readonly desktopWait?: DesktopWait;
  /** The machine the run was moved to for its desktop tests. */
  readonly desktopMoved?: string;
  /** The emergency brake ended a process of this run: a finished note, no question (#2997). */
  readonly emergencyStop?: EmergencyStop;
}

/** Remember the terminal heading after the dispatcher stops listing the worker. */
export function lastZoomedTile(
  previous: WorkerTileModel | null,
  open: WorkerTileModel | null,
): WorkerTileModel | null {
  if (
    open !== null &&
    (previous?.key !== open.key ||
      previous.title !== open.title ||
      previous.restarts !== open.restarts ||
      previous.modelChoice !== open.modelChoice)
  ) {
    return open;
  }
  return previous;
}

const KEY = /^([^/]+)\/(.+)#(\d+)$/;

/** `account/owner/name#n` split up; `null` for automation sessions and anything else. */
export function parseWorkerKey(
  key: string,
): { readonly account: string; readonly repo: string; readonly number: number } | null {
  const match = KEY.exec(key);
  if (match === null) return null;
  const [, account = "", repo = "", number = "0"] = match;
  return { account, repo, number: Number(number) };
}

/** The tile state for an issue's readiness: a question first, then the review checks. */
export function tileState(readiness: Readiness | undefined): TileState {
  switch (readiness) {
    case "needs-human":
    case "needs-clarification":
    case "needs-approval":
      return "asks";
    case "in-review":
      return "checks";
    default:
      return "working";
  }
}

/**
 * What a worker's tile says: a pause first (soft or for disk space, #884, #970), then the usage
 * limit, then what the session itself says (#1427), then an idle turn end, then the issue's
 * readiness. A session that works shows as working whatever the labels say (they lag behind it);
 * one that needs a person (a permission or a question in the session) asks, one at a dialog of
 * its own shows the dialog; nothing for
 * [`SILENT_MS`] from a working session is said as such, never read as waiting. The issue's
 * question counts only once the session's turn ended or nothing is known of it.
 */
export function workerState(
  worker: DispatcherWorker,
  readiness: Readiness | undefined,
  now: number = Date.now(),
): TileState {
  if (worker.held === true || worker.disk_paused === true) return "held";
  if (worker.limited === true) return "limit";
  const live = worker.live;
  if (live?.state === "needs_you") return "asks";
  if (live?.state === "dialog") return "dialog";
  if (live?.state === "working") {
    return now - live.signal_at * 1000 >= SILENT_MS ? "silent" : "working";
  }
  if (worker.idle === true) return "idle";
  if (live?.state === "done") {
    const byIssue = tileState(readiness);
    return byIssue === "working" ? "done" : byIssue;
  }
  return tileState(readiness);
}

function liveTimes(live: WorkerLive | undefined): {
  readonly signalAt: number | null;
  readonly toolSince: number | null;
  readonly fromTerminal: boolean;
} {
  return {
    signalAt: live === undefined ? null : live.signal_at * 1000,
    toolSince: live?.tool_since === undefined ? null : live.tool_since * 1000,
    fromTerminal: live?.source === "terminal",
  };
}

/**
 * The tiles for the dispatcher's workers, titled from the read model. Longest running first, so a
 * tile keeps its place while new workers join at the end.
 */
export function dashboardTiles(
  workers: readonly DispatcherWorker[],
  repos: readonly RepoModel[],
  now: number = Date.now(),
): readonly WorkerTileModel[] {
  const tiles: WorkerTileModel[] = [];
  for (const w of workers) {
    const parsed = parseWorkerKey(w.issue);
    if (parsed === null) continue;
    const issue = repos
      .find((r) => r.account_id === parsed.account && r.full_name === parsed.repo)
      ?.issues.find((i) => i.number === parsed.number);
    tiles.push({
      key: w.issue,
      label: `${parsed.repo} #${String(parsed.number)}`,
      repo: parsed.repo,
      number: parsed.number,
      title: issue?.title ?? "",
      host: w.host,
      startedAt: typeof w.started_at === "number" && w.started_at > 0 ? w.started_at * 1000 : null,
      modelChoice: w.model_choice,
      agent: w.agent ?? null,
      // A soft pause (#884) is what the tile says first: the agent waits on purpose. A worker
      // paused for disk space (#970) reads "Paused" too; only the disk's space resumes it.
      state: workerState(w, issue?.readiness, now),
      ...liveTimes(w.live),
      // The run on a stuck issue is the resolver's (`docs/orchestrator/resolver.md`).
      kind: issue?.resolver?.state === "running" ? "resolver" : "worker",
      restarts: w.restarts,
      held: w.held === true,
      networkLost: w.network_lost === true,
      limitedUntil:
        w.limited === true && typeof w.limited_until === "number" ? w.limited_until * 1000 : null,
      ...(issue?.desktop_wait === undefined ? {} : { desktopWait: issue.desktop_wait }),
      ...(issue?.desktop_moved === undefined ? {} : { desktopMoved: issue.desktop_moved }),
      ...(issue?.emergency_stop === undefined ? {} : { emergencyStop: issue.emergency_stop }),
    });
  }
  return tiles.sort(
    (a, b) =>
      (a.startedAt ?? Number.MAX_SAFE_INTEGER) - (b.startedAt ?? Number.MAX_SAFE_INTEGER) ||
      a.key.localeCompare(b.key),
  );
}

/**
 * Where focus goes from tile `index` on `key` in a grid of `columns` columns and `count` tiles;
 * `null` when the key does not move (or there is nowhere to go). Right to left the grid fills
 * from the right, so the left and right arrows swap (#337).
 */
export function gridMove(
  index: number,
  key: string,
  columns: number,
  count: number,
  rtl = false,
): number | null {
  if (count === 0) return null;
  const cols = Math.max(1, columns);
  const mirrored =
    rtl && key === "ArrowRight" ? "ArrowLeft" : rtl && key === "ArrowLeft" ? "ArrowRight" : key;
  let next: number;
  switch (mirrored) {
    case "ArrowRight":
      next = index + 1;
      break;
    case "ArrowLeft":
      next = index - 1;
      break;
    case "ArrowDown":
      next = index + cols;
      break;
    case "ArrowUp":
      next = index - cols;
      break;
    case "Home":
      next = 0;
      break;
    case "End":
      next = count - 1;
      break;
    default:
      return null;
  }
  if (next < 0 || next >= count || next === index) return null;
  return next;
}

/** Columns of a CSS grid from its computed `grid-template-columns` (`"240px 240px 240px"`). */
export function gridColumns(template: string): number {
  const tracks = template
    .trim()
    .split(/\s+/)
    .filter((part) => part !== "" && part !== "none");
  return Math.max(1, tracks.length);
}

/** How far a tile's preview may grow beyond its drawn size to fill a wide tile (#933). */
export const PREVIEW_MAX_SCALE = 3;

/**
 * The scale that fits a terminal of `cols` x `rows` cells (each `cell` px wide and high) into a
 * `width` x `height` box, never above `max`: 1 keeps it at most its drawn size; a tile passes
 * `PREVIEW_MAX_SCALE`, so its preview fills the tile's width instead of leaving an empty band.
 */
export function previewScale(
  cols: number,
  rows: number,
  cell: { readonly width: number; readonly height: number },
  box: { readonly width: number; readonly height: number },
  max = 1,
): number {
  const w = cols * cell.width;
  const h = rows * cell.height;
  if (w <= 0 || h <= 0 || box.width <= 0 || box.height <= 0) return 1;
  return Math.min(max, box.width / w, box.height / h);
}

/** The last `count` lines with text in them, trimmed: the tile's text alternative. */
export function latestLines(lines: readonly string[], count: number): readonly string[] {
  const out: string[] = [];
  for (let i = lines.length - 1; i >= 0 && out.length < count; i -= 1) {
    const line = (lines[i] ?? "").trim();
    if (line !== "") out.unshift(line);
  }
  return out;
}

/** The tiles of one repository (#879): the repo view shows only its own sessions. */
export function repoTiles(
  tiles: readonly WorkerTileModel[],
  account: string,
  repo: string,
): readonly WorkerTileModel[] {
  // The repo stands in the view's title, so a tile names only its issue.
  return tiles
    .filter((tile) => tile.key.startsWith(`${account}/${repo}#`))
    .map((tile) => ({ ...tile, label: `#${String(tile.number)}` }));
}

/**
 * The narrowest a tile may get (#879): a few sessions get large tiles, many shrink so they all
 * stay in sight. A click enlarges any of them. The grid fills its row with empty tracks of this
 * width (`auto-fill`, #933), so a tile never grows past twice it: one session no longer stretches
 * across a wide window.
 */
export function tileMinWidth(count: number): number {
  if (count <= 1) return 560;
  if (count <= 2) return 480;
  if (count <= 4) return 360;
  if (count <= 9) return 260;
  return 200;
}

/** One issue waiting in a repository's queue (#879): ready, started when a slot is free. */
export interface QueueEntry {
  /**
   * What the issue waits for: triage's assessment (new issues, before a worker), the resolver's
   * attempt (a stuck issue, ahead of new work) or a worker slot.
   */
  readonly kind: WorkKind;
  /** `owner/name`, for the queue across all repositories (#880). */
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  readonly url: string;
  readonly boosted: boolean;
  /** The machine it waits for (`os:`/`host:` labels); `null` when any may take it. */
  readonly waitsFor: string | null;
  readonly hostWait: HostWait | null;
  /** It waits for a running branch with the same files (#1576), said on hover only. */
  readonly overlapWait?: OverlapWait | null;
  /** The account of the repository and the issue's labels, for the priority steps. */
  readonly account?: string;
  readonly labels?: readonly string[];
}

/**
 * The queue from the read model, in the order the orchestrator gets to it: first the issues that
 * wait for triage (it assesses them on its next pass, oldest first, before a worker may take
 * them), then the stuck issues that wait for the resolver (they take the next slot ahead of new
 * work: those of a fresh stall first, then the backlog, each the longest waiting first), then the
 * ready issues nobody holds, boosted ones first, then the next release, then by the intake's
 * score, the order the dispatcher takes them. One repository (`account`, `repo`), or all of them
 * (#880) when `scope` is `null`.
 */
export function repoQueue(
  repos: readonly RepoModel[],
  scope: { readonly account: string; readonly repo: string } | null,
): readonly QueueEntry[] {
  const models =
    scope === null
      ? repos
      : repos.filter((r) => r.account_id === scope.account && r.full_name === scope.repo);
  const all = models.flatMap((model) =>
    model.issues.map((issue) => ({ issue, repo: model.full_name, account: model.account_id })),
  );
  const free = (issue: IssueModel) => (issue.lease ?? null) === null;
  const triage = all
    .filter(({ issue }) => issue.triage_waiting !== undefined && free(issue))
    .sort(
      (a, b) =>
        (a.issue.triage_waiting ?? 0) - (b.issue.triage_waiting ?? 0) ||
        a.repo.localeCompare(b.repo) ||
        a.issue.number - b.issue.number,
    );
  const resolver = all
    .filter(({ issue }) => issue.resolver?.state === "queued" && issue.readiness === "stalled")
    .sort(
      (a, b) =>
        Number(a.issue.resolver?.backlog === true) - Number(b.issue.resolver?.backlog === true) ||
        (a.issue.resolver?.since ?? 0) - (b.issue.resolver?.since ?? 0) ||
        a.repo.localeCompare(b.repo) ||
        a.issue.number - b.issue.number,
    );
  const workers = all
    .filter(
      ({ issue }) =>
        issue.readiness === "ready" &&
        free(issue) &&
        issue.triage_waiting === undefined &&
        // Held while its worker waits for a busy shared resource: no slot takes it until then.
        issue.resource_wait === undefined &&
        // Outside the autopilot's release focus nothing starts (#1442); the queue says how many wait.
        issue.outside_focus !== true,
    )
    .sort(
      (a, b) =>
        Number(b.issue.boosted === true) - Number(a.issue.boosted === true) ||
        Number(b.issue.next_release === true) - Number(a.issue.next_release === true) ||
        b.issue.score - a.issue.score ||
        a.repo.localeCompare(b.repo) ||
        a.issue.number - b.issue.number,
    );
  const entry =
    (kind: WorkKind) =>
    ({ issue, repo, account }: (typeof all)[number]): QueueEntry => ({
      kind,
      repo,
      account,
      labels: issue.labels,
      number: issue.number,
      title: issue.title,
      url: issue.html_url,
      boosted: issue.boosted === true,
      waitsFor: issue.host_wait?.host ?? issue.host_wait?.os ?? null,
      hostWait: issue.host_wait ?? null,
      overlapWait: issue.overlap_wait ?? null,
    });
  return [
    ...triage.map(entry("triage")),
    ...resolver.map(entry("resolver")),
    ...workers.map(entry("worker")),
  ];
}

/** A tile label split for the heading (#912): the owner gives way first, then the repository
 *  name; the issue number never shrinks. `owner` and `repo` are empty when the label has none. */
export function labelParts(label: string): {
  readonly owner: string;
  readonly repo: string;
  readonly number: string;
} {
  const at = label.lastIndexOf(" #");
  if (at < 0) return { owner: "", repo: "", number: label };
  const path = label.slice(0, at);
  const slash = path.lastIndexOf("/");
  return {
    owner: slash < 0 ? "" : path.slice(0, slash + 1),
    repo: slash < 0 ? path : path.slice(slash + 1),
    number: label.slice(at + 1),
  };
}

/** Machine configuration/availability waits cannot advance just because a slot opens. */
/**
 * A host wait no machine can end by taking its turn: the machine is missing, offline, being
 * updated or lacks the agent, its login or a command. The queue lists such entries apart, and
 * the sidebar counts them as blocked, not as queued (#1183); every other wait (a busy or full
 * machine, a limit, the repository's fair share) is a place in the queue.
 */
export function machineUnavailable(wait: Pick<HostWait, "reason"> | null | undefined): boolean {
  const reason = wait?.reason;
  return reason !== undefined && UNAVAILABLE.has(reason);
}

const UNAVAILABLE: ReadonlySet<HostWaitReasonKind> = new Set([
  "unknown_host",
  "no_platform",
  "os_mismatch",
  "test_machine",
  "offline",
  "update_pending",
  "agent_missing",
  "login_expired",
  "tool_missing",
]);

export function partitionQueue(queue: readonly QueueEntry[]): {
  next: readonly QueueEntry[];
  machines: readonly QueueEntry[];
} {
  const machines: QueueEntry[] = [];
  const next: QueueEntry[] = [];
  for (const entry of queue) {
    (machineUnavailable(entry.hostWait) ? machines : next).push(entry);
  }
  return { next, machines };
}
