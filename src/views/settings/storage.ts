// Pure helpers of Settings › Storage (#971): which agents the page lists and what fills the disk
// (#970).

import type {
  AgentStorage,
  AutoClean,
  AutoCleanBreakdown,
  AutoCleanPart,
  BuildBudget,
  BuildRun,
  CleanupSuggestion,
  CopyUsage,
  DiskReport,
  DiskUsage,
  HostOffer,
  HostRemoval,
  RepoBuild,
  RepoJob,
  StorageOverview,
  WorktreeFacts,
} from "../../core/types";
import { formatAge, t, tp } from "../../i18n";

/** Why candidates stayed, in the order the page names them. */
const KEPT_ORDER = ["recent", "in_use", "protected", "unknown"] as const;
export type KeptKey = (typeof KEPT_ORDER)[number];

/** The reasons something stayed in one part, with their counts; empty: nothing stayed. */
export function keptCounts(
  account: AutoCleanPart | undefined,
): readonly (readonly [KeptKey, number])[] {
  if (account === undefined) return [];
  return KEPT_ORDER.map((k) => [k, account.kept[k] ?? 0] as const).filter(([, n]) => n > 0);
}

/**
 * What the cleanup did in one part of "other programs", for its quiet line (#970): what went in
 * the last 24 hours by itself and after the user's confirmation, what the confirmed removal
 * would take now (`offer`, only for the build output of the user's repositories) and why the
 * rest stays. Never a total since the first pass: next to the free space it read as a
 * contradiction, and it held what versions before #1418 removed from the user's repositories.
 */
export type PartNote =
  | { readonly kind: "auto" | "confirmed" | "offer"; readonly bytes: number }
  | { readonly kind: "kept"; readonly reasons: readonly (readonly [KeptKey, number])[] };

export function partNotes(account: AutoCleanPart | undefined, offer = 0): readonly PartNote[] {
  const out: PartNote[] = [];
  const auto = account?.auto_day ?? 0;
  const confirmed = account?.confirmed_day ?? 0;
  if (auto > 0) out.push({ kind: "auto", bytes: auto });
  if (confirmed > 0) out.push({ kind: "confirmed", bytes: confirmed });
  if (offer > 0) out.push({ kind: "offer", bytes: offer });
  const reasons = keptCounts(account);
  if (reasons.length > 0) out.push({ kind: "kept", reasons });
  return out;
}

/**
 * The automatic cleanup's one line: it runs, what it freed by itself in the last 24 hours and
 * when last, or that there was nothing. An older service without `day` counts its last pass
 * when it ran by itself within the day.
 */
export type AutoLine =
  | { readonly kind: "running" | "nothing" }
  | { readonly kind: "freed"; readonly bytes: number; readonly at: number };

export function autoLine(auto: AutoClean | null, nowMs: number, quiet = false): AutoLine {
  if (auto?.running_since != null && !quiet) return { kind: "running" };
  const day = auto?.day;
  if (day !== undefined) {
    return day.auto > 0 ? { kind: "freed", bytes: day.auto, at: day.auto_at } : { kind: "nothing" };
  }
  const last = auto?.last_run ?? null;
  if (
    last !== null &&
    last.freed > 0 &&
    last.reason.kind !== "confirmed" &&
    nowMs - last.at * 1000 < 86_400_000
  ) {
    return { kind: "freed", bytes: last.freed, at: last.at };
  }
  return { kind: "nothing" };
}

/**
 * Agents worth a row: those that hold data of Gitoodo's runs or were cleaned before. An agent
 * that never ran for Gitoodo has nothing to say, so the page stays short.
 */
export function shownAgents(overview: StorageOverview): readonly AgentStorage[] {
  return overview.agents.filter((a) => a.runs > 0 || a.bytes > 0 || a.last !== null);
}

/** One part of the disk in the breakdown (#970). */
export interface DiskPart {
  readonly id: "worktrees" | "build" | "agents" | "own" | "repos" | "other" | "free";
  readonly bytes: number;
  /** Share of the whole disk, 0–1. */
  readonly share: number;
}

/**
 * What fills the disk, in parts that add up to its size (#970): Gitoodo's working copies without
 * their build output, the build output, the coding agents' data of Gitoodo's runs, Gitoodo's own
 * data, the user's own repositories (`repos`, taken out of `other_bytes`), everything else and
 * the free space. Empty parts are left out.
 */
export function diskParts(usage: DiskUsage, repos = 0): readonly DiskPart[] {
  const total = Math.max(usage.total_bytes, 1);
  const mine = Math.min(Math.max(0, repos), usage.other_bytes);
  const parts: readonly (readonly [DiskPart["id"], number])[] = [
    ["worktrees", usage.worktree_bytes],
    ["build", usage.build_bytes],
    ["agents", usage.agent_bytes],
    ["own", usage.own_bytes],
    ["repos", mine],
    ["other", usage.other_bytes - mine],
    ["free", usage.free_bytes],
  ];
  return parts
    .filter(([, bytes]) => bytes > 0)
    .map(([id, bytes]) => ({ id, bytes, share: Math.min(1, bytes / total) }));
}

/** The parts of the cleanup's survey that are the user's own repositories, not other programs. */
const REPO_KEYS: readonly OtherPart["key"][] = ["build", "projects"];

/** What fills the disk, with the user's repositories apart from the other programs. */
export interface DiskLayout {
  readonly parts: readonly DiskPart[];
  /** The user's repositories: their build output and the rest of the checkouts, largest first. */
  readonly repos: readonly OtherPart[];
  /** What the other programs are made of ([`otherParts`]). */
  readonly other: readonly OtherPart[];
}

/**
 * The disk's parts with the user's repositories as a part of their own: the cleanup's survey
 * measures their build output and their checkouts inside "other programs" (Gitoodo's working
 * copies are never in there), so both move out of it into `repos`. Without a survey the
 * repositories are not known and stay in "other programs".
 */
export function diskLayout(
  usage: DiskUsage,
  breakdown: AutoCleanBreakdown | null | undefined,
): DiskLayout {
  const survey = breakdown?.parts ?? [];
  const repos = cutParts(
    usage.other_bytes,
    survey.filter((p) => REPO_KEYS.includes(p.key)),
  );
  const mine = repos.reduce((sum, p) => sum + p.bytes, 0);
  const rest =
    breakdown == null
      ? null
      : { ...breakdown, parts: survey.filter((p) => !REPO_KEYS.includes(p.key)) };
  return {
    parts: diskParts(usage, mine),
    repos,
    other: otherParts(usage.other_bytes - mine, rest),
  };
}

/**
 * Where the bar marks what stays free for the user and the build a waiting worker needs (#1809),
 * as shares of the disk (0–1). `reserveAt`: where the space kept free starts, counted back from
 * the end of the disk (`null` while nothing is kept free). `need`: the build of the repository
 * that waits for the least, laid from the end of the used space, so the part of it that reaches
 * into the reserve is what is missing.
 */
export interface DiskMarks {
  readonly reserve: number;
  readonly reserveAt: number | null;
  readonly need: {
    readonly repo: string;
    readonly bytes: number;
    readonly short: number;
    /** Repositories that wait besides it. */
    readonly more: number;
    readonly from: number;
    readonly to: number;
  } | null;
}

export function diskMarks(usage: DiskUsage, budget: BuildBudget | null | undefined): DiskMarks {
  const total = Math.max(usage.total_bytes, 1);
  const share = (bytes: number) => Math.min(1, Math.max(0, bytes / total));
  const reserve = Math.max(0, budget?.keep_free ?? 0);
  const [first, ...others] = budget?.held ?? [];
  const used = Math.max(0, usage.total_bytes - usage.free_bytes);
  return {
    reserve,
    reserveAt: reserve > 0 ? share(usage.total_bytes - reserve) : null,
    need:
      first === undefined || first.need <= 0
        ? null
        : {
            repo: first.repo,
            bytes: first.need,
            short: first.short,
            more: others.length,
            from: share(used),
            to: share(used + first.need),
          },
  };
}

/**
 * The measurement brought up to the dispatcher's live reading (#970): free space and size come
 * from the same reading that sets the warning, the notification and the worker gate, so the
 * header, the bar and the warning never disagree. The walk of the worktrees is older; what the
 * reading adds to or takes from the used space lands in "other".
 */
export function liveUsage(
  usage: DiskUsage | null,
  report: DiskReport | null | undefined,
  run?: BuildRun | null,
): DiskUsage | null {
  // What a removal took away since the walk is no longer build output.
  const gone = usage !== null && run != null && run.started_at >= usage.at ? run.bytes : 0;
  if (usage !== null && gone > 0) {
    usage = { ...usage, build_bytes: Math.max(0, usage.build_bytes - gone) };
  }
  const volume = report?.volumes.find((v) => v.roles.includes("worktrees"));
  const free = volume?.free_bytes ?? null;
  const total = volume?.total_bytes ?? null;
  if (free === null || total === null || total <= 0) return usage;
  const base: DiskUsage = usage ?? {
    at: 0,
    total_bytes: total,
    free_bytes: free,
    worktrees: 0,
    worktree_bytes: 0,
    kept: 0,
    kept_bytes: 0,
    build_folders: 0,
    build_bytes: 0,
    agent_bytes: 0,
    own_bytes: 0,
    other_bytes: 0,
  };
  const used = Math.max(0, total - free);
  // A removal can leave the walk behind the reading for a moment: then the known parts shrink to
  // what the reading says is used, the build output first (that is what went).
  const rest = base.worktree_bytes + base.agent_bytes + base.own_bytes;
  const build = Math.min(base.build_bytes, Math.max(0, used - rest));
  return {
    ...base,
    total_bytes: total,
    free_bytes: free,
    build_bytes: build,
    other_bytes: Math.max(0, used - rest - build),
  };
}

/** Where a removal of build output stands on the page. */
export type BuildPhase =
  | { readonly kind: "idle" }
  /**
   * Asked; the dispatcher has not started it. `why`, from the real state: `queued` (the
   * dispatcher runs and picks it up within seconds), `behind` (a cleanup pass runs; the request
   * starts right after it), `offline` (the dispatcher does not run).
   */
  | { readonly kind: "waiting"; readonly why: "queued" | "behind" | "offline" }
  | { readonly kind: "running"; readonly run: BuildRun }
  | { readonly kind: "done"; readonly run: BuildRun };

/** What the page knows of the dispatcher while a request waits (#1418). */
export interface DispatcherNow {
  /** `false`: its status says it does not run; `null`: not known (yet). */
  readonly running: boolean | null;
  /** A cleanup pass runs: the disk guard's pass for a low disk or the automatic cleanup. */
  readonly cleaning: boolean;
}

/**
 * The phase from the last run the dispatcher reported, the time the user asked (Unix seconds;
 * `null`: not on this page) and what the dispatcher does now. Any run in progress shows, also an
 * automatic one for a low disk; a result shows only for the user's own request. A waiting
 * request says why it waits from the dispatcher's real state (#1418): it never says the
 * dispatcher has not started while it runs a cleanup pass the request waits for.
 */
export function buildPhase(
  run: BuildRun | null | undefined,
  askedAt: number | null,
  now: DispatcherNow,
): BuildPhase {
  if (run?.finished_at === 0) return { kind: "running", run };
  if (askedAt === null) return { kind: "idle" };
  // One second of slack: the request and the run carry whole seconds.
  if (run != null && !run.auto && run.started_at >= askedAt - 1) return { kind: "done", run };
  const why = now.running === false ? "offline" : now.cleaning ? "behind" : "queued";
  return { kind: "waiting", why };
}

/** Whether a cleanup pass runs now: the disk guard's pass or the automatic cleanup. */
export function cleaningNow(
  report: DiskReport | null | undefined,
  auto: { readonly running_since: number | null } | null | undefined,
): boolean {
  return report?.cleanup?.running === true || auto?.running_since != null;
}

/** The build output of the user's repositories the confirmed removal takes, and its total. */
export function repoBuild(
  auto: { readonly repo_build?: readonly RepoBuild[] } | null | undefined,
): { readonly items: readonly RepoBuild[]; readonly bytes: number } {
  const items = auto?.repo_build ?? [];
  return { items, bytes: items.reduce((sum, i) => sum + i.bytes, 0) };
}

/** What the button for the repositories' build output shows: nothing asked, waiting, running, done. */
export type RepoPhase =
  | { readonly kind: "idle" }
  | { readonly kind: "queued" }
  | { readonly kind: "running"; readonly freed: number }
  | { readonly kind: "done"; readonly freed: number };

/**
 * The phase of the removal the user asked for, from the service's `job`; `askedAt` (Unix seconds,
 * this page's own click) keeps it waiting until the service has the request, for at most ten
 * minutes when the service never answers.
 */
export function repoPhase(
  job: RepoJob | undefined,
  askedAt: number | null,
  nowSecs: number,
): RepoPhase {
  if (job?.state === "running") return { kind: "running", freed: job.freed };
  if (job?.state === "queued") return { kind: "queued" };
  const fresh = askedAt !== null && nowSecs - askedAt < 600;
  if (job?.state === "done" && !(fresh && job.at < askedAt - 1)) {
    return { kind: "done", freed: job.freed };
  }
  return fresh ? { kind: "queued" } : { kind: "idle" };
}

/** What one working copy's line says (#970): who uses it and what its worker was told. */
export type CopyState =
  | { readonly kind: "free" | "worker" | "pending" | "held" }
  | { readonly kind: "reminded"; readonly at: number }
  | { readonly kind: "cleared"; readonly at: number; readonly bytes: number };

/**
 * The state of `copy`: Gitoodo's own removal while its worker sat idle first, then a reminder
 * waiting for the worker's next turn end, then the last one typed.
 */
export function copyState(copy: CopyUsage): CopyState {
  if (copy.use === "free") return { kind: "free" };
  if (copy.use === "held") return { kind: "held" };
  if (copy.cleared_at > 0 && copy.cleared_at >= copy.reminded_at) {
    return { kind: "cleared", at: copy.cleared_at, bytes: copy.cleared_bytes };
  }
  if (copy.reminder_pending) return { kind: "pending" };
  if (copy.reminded_at > 0) return { kind: "reminded", at: copy.reminded_at };
  return { kind: "worker" };
}

/** One named part of "other programs", or what is left of them (`rest`). */
export interface OtherPart {
  readonly key: AutoCleanBreakdown["parts"][number]["key"] | "rest";
  readonly bytes: number;
  /** `false`: at least this much. */
  readonly complete: boolean;
}

/**
 * What "other programs" are made of: the named parts the cleanup measured, largest first, and
 * the rest (system, app data, personal files). The parts never exceed the whole: when the
 * survey is older than the reading, they are cut to it and the rest is left out.
 */
export function otherParts(
  other: number,
  breakdown: AutoCleanBreakdown | null | undefined,
): readonly OtherPart[] {
  if (breakdown == null || other <= 0) return [];
  const out = cutParts(other, breakdown.parts);
  if (out.length === 0) return [];
  const left = other - out.reduce((sum, p) => sum + p.bytes, 0);
  return left > 0 ? [...out, { key: "rest", bytes: left, complete: true }] : out;
}

/** The measured parts, largest first, each cut so that together they never exceed `whole`. */
function cutParts(whole: number, parts: AutoCleanBreakdown["parts"]): OtherPart[] {
  const out: OtherPart[] = [];
  let left = whole;
  for (const p of parts.filter((q) => q.bytes > 0).sort((a, b) => b.bytes - a.bytes)) {
    if (left <= 0) break;
    const bytes = Math.min(p.bytes, left);
    out.push({ key: p.key, bytes, complete: p.complete });
    left -= bytes;
  }
  return out;
}

/** `/Users/ana/Library/Caches` → `~/Library/Caches` (also `/home/…` and `C:\Users\…`). */
export function shortPath(path: string): string {
  const m =
    /^(?:\/Users\/[^/]+|\/home\/[^/]+|(?:\\\\\?\\)?[A-Za-z]:\\Users\\[^\\]+)(?=[/\\]|$)/.exec(path);
  return m === null ? path : `~${path.slice(m[0].length)}`;
}

/** What a confirmed suggestion removes, and how much: the whole worktree or its build output. */
export function offerBytes(item: CleanupSuggestion): number {
  if (item.act.kind === "build_output") return item.tree?.build_bytes ?? 0;
  return item.bytes;
}

/** The build folders of a worktree by name, once each: `target/, node_modules/`. */
export function buildNames(item: CleanupSuggestion): string {
  const names = (item.tree?.build ?? []).map((p) => `${p.split(/[/\\]/).pop() ?? p}/`);
  return [...new Set(names)].join(", ");
}

/**
 * The pull request of a worktree's branch as the facts line names it (#1543), with the link to
 * open it; `null` when the forge was not asked.
 */
export function pullFact(
  tree: WorktreeFacts,
): { readonly text: string; readonly url: string | null } | null {
  const pull = tree.pull;
  if (pull === undefined) return null;
  switch (pull.state) {
    case "open":
      return { text: t("storage.factPrOpen", { number: pull.number }), url: pull.url || null };
    case "merged":
      return { text: t("storage.factPrMerged", { number: pull.number }), url: pull.url || null };
    case "none":
      return { text: t("storage.factPrNone"), url: null };
    case "unknown":
      return { text: t("storage.factPrUnknown"), url: null };
  }
}

/**
 * The other facts behind a worktree's advice: in use, branch, changes, unpushed commits, last
 * change (`now` in milliseconds).
 */
export function treeFacts(tree: WorktreeFacts, now: number): readonly string[] {
  const facts: string[] = [];
  if (tree.in_use !== null) facts.push(t("storage.factInUse"));
  if (tree.state === "merged") {
    facts.push(t("storage.factMerged", { base: (tree.base ?? "").replace(/^origin\//, "") }));
  } else if (tree.state === "pushed") {
    facts.push(t("storage.factPushed"));
  } else if (tree.state === "local") {
    facts.push(t("storage.factLocal"));
  } else {
    facts.push(t("storage.factBranchUnknown"));
  }
  facts.push(t(tree.dirty ? "storage.factDirty" : "storage.factClean"));
  if (tree.unpushed > 0) facts.push(tp("storage.factUnpushed", tree.unpushed));
  if (tree.changed !== null) {
    facts.push(
      t("storage.factChanged", { age: formatAge(Math.max(0, now - tree.changed * 1000)) }),
    );
  }
  return facts;
}

/** The worktrees safe to remove as a whole, and what they free together. */
export function safeTrees(items: readonly CleanupSuggestion[]): {
  readonly items: readonly CleanupSuggestion[];
  readonly bytes: number;
} {
  const safe = items.filter((i) => i.act.kind === "worktree");
  return { items: safe, bytes: safe.reduce((sum, i) => sum + i.bytes, 0) };
}

/** The age bands of a history group picked at first: the ones likely not needed any more. */
export function preselected(item: CleanupSuggestion): ReadonlySet<number> {
  return new Set(
    (item.history?.bands ?? []).filter((b) => b.advice === "likely").map((b) => b.days),
  );
}

/** What the picked bands free; bands to keep never count, even when picked. */
export function pickedBytes(item: CleanupSuggestion, picked: ReadonlySet<number>): number {
  return (item.history?.bands ?? [])
    .filter((b) => b.advice !== "keep" && picked.has(b.days))
    .reduce((sum, b) => sum + b.bytes, 0);
}

/** A worker machine's suggestions and confirmed removals (#1680). */
export interface HostOffers {
  readonly host: string;
  readonly offers: readonly HostOffer[];
  /** Removals of folders no longer offered: running, removed, or refused and dropped. */
  readonly ended: readonly HostRemoval[];
  /** The removal of an offer still listed, by its id (a refusal while it stays offered). */
  readonly removals: Readonly<Record<string, HostRemoval>>;
}

/** The worker machines with suggestions or confirmed removals, by name (#1680). */
export function hostOffers(
  hosts: Readonly<Record<string, DiskReport>> | undefined,
): readonly HostOffers[] {
  return Object.entries(hosts ?? {})
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([host, report]) => {
      const offers = report.suggestions ?? [];
      const all = report.removals ?? [];
      const offered = new Set(offers.map((o) => o.id));
      const removals: Record<string, HostRemoval> = {};
      for (const r of all) if (offered.has(r.id)) removals[r.id] = r;
      // A refusal before the check knew the folder has no path: nothing to list on its own.
      const ended = all.filter((r) => !offered.has(r.id) && r.path !== "");
      return { host, offers, ended, removals };
    })
    .filter((h) => h.offers.length > 0 || h.ended.length > 0);
}

/** Why a worker machine kept a confirmed folder (`suggest::still_offered` in Rust). */
export type RefusalKey =
  | "storage.hostReasonInUse"
  | "storage.hostReasonChanged"
  | "storage.hostReasonGone"
  | "storage.hostReasonBusy"
  | "storage.hostReasonOther";

/** The message for a worker machine's reason code. */
export function refusalKey(reason: string | null | undefined): RefusalKey {
  switch (reason) {
    case "in-use":
      return "storage.hostReasonInUse";
    case "changed-recently":
      return "storage.hostReasonChanged";
    case "gone":
    case "unknown-suggestion":
      return "storage.hostReasonGone";
    case "busy":
      return "storage.hostReasonBusy";
    default:
      return "storage.hostReasonOther";
  }
}
