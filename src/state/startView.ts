// The window's last view (#940): what it showed (accounts, questions and tasks, dashboard rows,
// the orchestrator's repo list, the releases (#1694), counts), stored by the core in the app's state folder so the next
// start paints it at once and replaces it part by part. Pure: composing and checking the shape;
// `sync.tsx` loads and saves it. Never holds a token: the frontend has none, and the core drops
// secret-looking fields and redacts every text again before writing (docs/startup.md).

import type { AccountConfig, Counts, ReleaseReport, RepoModel, SnapshotEvent } from "../core/types";

/** Bumped when the shape changes; another version is ignored (an added optional part is no change). */
export const START_VIEW_VERSION = 1;

export interface StartView {
  readonly version: number;
  /** Epoch ms the core stored it; added on load. */
  readonly savedAt: number;
  readonly accounts: readonly AccountConfig[];
  /** Last good snapshot per account, without errors. */
  readonly snapshots: readonly SnapshotEvent[];
  /** The orchestrator's repos (state, issues); empty without an orchestrator. */
  readonly readModel: readonly RepoModel[];
  readonly counts: Counts | null;
  /** The release planning's last report (#1694), with when it was read; `null` without one. */
  readonly releases: EarlierReleases | null;
}

/** A release report and the epoch ms it was read: its "Stand von" time, not the view's. */
export interface EarlierReleases {
  readonly at: number;
  readonly report: ReleaseReport;
}

/** What is stored: as shown, without errors (they belong to the moment) and without `savedAt`. */
export function composeStartView(input: {
  readonly accounts: readonly AccountConfig[];
  readonly snapshots: readonly SnapshotEvent[];
  readonly readModel: readonly RepoModel[];
  readonly counts: Counts | null;
  readonly releases?: EarlierReleases | null;
}): Omit<StartView, "savedAt"> {
  const known = new Set(input.accounts.map((a) => a.id));
  return {
    version: START_VIEW_VERSION,
    accounts: input.accounts.map(({ id, kind, label, base_url, login }) => ({
      id,
      kind,
      label,
      base_url,
      login,
    })),
    snapshots: input.snapshots
      .filter((s) => known.has(s.account) && (s.synced || s.dashboard.length > 0))
      .map((s) => ({ ...s, error: null, synced: true })),
    readModel: input.readModel
      .filter((r) => known.has(r.account_id))
      .map(({ account_id, full_name, state, issues }) => ({
        account_id,
        full_name,
        state,
        issues,
      })),
    counts: input.counts,
    releases: composeReleases(input.releases ?? null, known),
  };
}

/** The releases of the accounts still known; `null` when none is left. */
function composeReleases(
  releases: EarlierReleases | null,
  known: ReadonlySet<string>,
): EarlierReleases | null {
  if (releases === null) return null;
  const repos = releases.report.repos
    .filter((r) => known.has(r.account_id))
    .map(({ account_id, full_name, release }) => ({ account_id, full_name, release }));
  if (repos.length === 0) return null;
  return { at: releases.at, report: { polled_at: releases.report.polled_at ?? null, repos } };
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;
const isArray = (v: unknown): v is readonly unknown[] => Array.isArray(v);

function isAccount(v: unknown): v is AccountConfig {
  return (
    isObject(v) &&
    typeof v["id"] === "string" &&
    typeof v["kind"] === "string" &&
    typeof v["base_url"] === "string"
  );
}

function isSnapshot(v: unknown): v is SnapshotEvent {
  return (
    isObject(v) &&
    typeof v["account"] === "string" &&
    isArray(v["questions"]) &&
    isArray(v["dashboard"]) &&
    (v["repos"] === null || isArray(v["repos"]))
  );
}

function isRepoModel(v: unknown): v is RepoModel {
  return (
    isObject(v) &&
    typeof v["account_id"] === "string" &&
    typeof v["full_name"] === "string" &&
    typeof v["state"] === "string" &&
    isArray(v["issues"])
  );
}

function isRepoRelease(v: unknown): boolean {
  if (!isObject(v) || typeof v["account_id"] !== "string") return false;
  const release = v["release"];
  return (
    typeof v["full_name"] === "string" &&
    isObject(release) &&
    typeof release["enabled"] === "boolean" &&
    isArray(release["items"])
  );
}

/** The stored releases; `undefined` when they are malformed (the view is dropped whole). */
function parseReleases(v: unknown): EarlierReleases | null | undefined {
  if (v === undefined || v === null) return null;
  if (!isObject(v) || typeof v["at"] !== "number") return undefined;
  const report = v["report"];
  if (!isObject(report) || !isArray(report["repos"])) return undefined;
  const polled = report["polled_at"];
  if (!(polled === undefined || polled === null || typeof polled === "string")) return undefined;
  if (!report["repos"].every(isRepoRelease)) return undefined;
  return { at: v["at"], report: report as unknown as ReleaseReport };
}

function isCounts(v: unknown): v is Counts {
  return isObject(v) && typeof v["questions"] === "number" && typeof v["total"] === "number";
}

/**
 * The stored view, or `null` when there is none, it has another version or a part is malformed
 * (a damaged view is dropped whole: half a view would look like missing repos).
 */
export function parseStartView(raw: unknown): StartView | null {
  if (!isObject(raw) || raw["version"] !== START_VIEW_VERSION) return null;
  const { savedAt, accounts, snapshots, readModel, counts } = raw;
  if (typeof savedAt !== "number" || !isArray(accounts) || !isArray(snapshots)) return null;
  if (!isArray(readModel) || !(counts === null || isCounts(counts))) return null;
  if (!accounts.every(isAccount) || accounts.length === 0) return null;
  if (!snapshots.every(isSnapshot) || !readModel.every(isRepoModel)) return null;
  const releases = parseReleases(raw["releases"]);
  if (releases === undefined) return null;
  return {
    version: START_VIEW_VERSION,
    savedAt,
    accounts,
    snapshots: snapshots.map((s) => ({ ...s, error: null })),
    readModel,
    counts,
    releases,
  };
}

/** Repo full names the view knows for `account`: listing, dashboard rows and read model. */
export function earlierRepos(view: StartView | null, account: string): readonly string[] | null {
  if (view === null) return null;
  const snap = view.snapshots.find((s) => s.account === account);
  const names = new Set<string>([
    ...(snap?.repos ?? []),
    ...(snap?.dashboard.map((d) => d.full_name) ?? []),
    ...view.readModel.filter((r) => r.account_id === account).map((r) => r.full_name),
  ]);
  return snap === undefined && names.size === 0 ? null : [...names];
}
