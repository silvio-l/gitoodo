// Pausing and switching on a single repo from where it shows (sidebar, board header, #337): the
// same stored state as Settings → Repos and the onboarding (orchestration.json, `active` or
// `paused`). Pausing stops new workers and lets running ones finish; switching on a repo that
// never worked records `adopted_at` with backlog "ask": open contributions are never trusted on
// their own, the intake asks for approval (answered in bulk). Every switch is announced
// in a short toast and tells the views to read the repo states again.

import { useCallback, useEffect, useRef, useState } from "react";
import {
  adoptRepo,
  classifierPollNow,
  repoStates,
  setRepoState,
  subscribe,
  syncNow,
  type RepoState,
} from "../core/api";
import { repoKey } from "../core/repoGroups";
import type { IssueModel, PollProblem, RepoModel, RepoSteeredEvent } from "../core/types";
import { grantWorkerAccess, prepareRepo, type Prepared } from "../core/workerApi";
import { t, tp } from "../i18n";
import { repoBlockade, type Blockade } from "./repoBlockade";
import "../ui/Toast.css";

/** The event every view that shows repo states listens to after a switch. */
const REPO_WORK_EVENT = "gitoodo:repo-work";
/** Sent after a poll retry so the views read the read model again. */
const REPO_POLL_EVENT = "gitoodo:repo-poll";
/** A poll takes a moment; the views read once more after it. */
const RETRY_READ_MS = 5_000;

const TOAST_MS = 4_000;
/** A note with "Undo" stays long enough to reach the button (#1109). */
const UNDO_TOAST_MS = 10_000;

/** What the switch of a repo in `state` does; `null` where it offers none (a repo not read). */
export function workAction(state: RepoState | undefined): "pause" | "activate" | null {
  if (state === "active") return "pause";
  if (state === "paused" || state === "observed") return "activate";
  return null;
}

/**
 * The state a repo shows beside its name (#1048). In direct mode no autopilot works, so neither
 * "on" nor "paused" is true there and the repo has no switch: only a hidden repo (`off`) keeps
 * its state. `orchestrator` `null` (the mode not read yet) shows the stored state.
 */
export function shownRepoState(
  state: RepoState | undefined,
  orchestrator: boolean | null,
): RepoState | undefined {
  return orchestrator === false && state !== "off" ? undefined : state;
}

/**
 * The stored states (orchestration.json) of the accounts' listed repos by `repoKey`. The
 * classifier's read model only learns a switch at its next poll, so the switch reads these;
 * an account whose states cannot be read adds none.
 */
export async function storedRepoStates(
  accounts: Iterable<string>,
): Promise<ReadonlyMap<string, RepoState>> {
  const out = new Map<string, RepoState>();
  const replies = await Promise.all(
    [...new Set(accounts)].map((account) =>
      repoStates(account).then(
        (states) => ({ account, states }),
        () => ({ account, states: {} }),
      ),
    ),
  );
  for (const { account, states } of replies) {
    for (const [repo, state] of Object.entries(states)) out.set(repoKey(account, repo), state);
  }
  return out;
}

/**
 * `model` plus the stored repos it does not list yet, with their stored state: a repo just
 * created and switched on (#1653) shows before the classifier or the sync read it. `accounts`
 * are the connected account ids (a stored key is `account/owner/name`; the longest id wins);
 * the same array when nothing is missing.
 */
export function withStoredRepos(
  model: readonly RepoModel[],
  stored: ReadonlyMap<string, RepoState>,
  accounts: readonly string[],
): readonly RepoModel[] {
  const seen = new Set(model.map((r) => repoKey(r.account_id, r.full_name)));
  const ids = [...accounts].sort((a, b) => b.length - a.length);
  const extra: RepoModel[] = [];
  for (const [key, state] of stored) {
    if (seen.has(key)) continue;
    const account = ids.find((id) => key.startsWith(`${id}/`));
    if (account === undefined) continue;
    extra.push({
      account_id: account,
      full_name: key.slice(account.length + 1),
      state,
      issues: [],
    });
  }
  return extra.length === 0 ? model : [...model, ...extra];
}

/** `repos` with the stored state where one is stored; the same array when nothing differs. */
export function withStoredStates<R extends Pick<RepoModel, "account_id" | "full_name" | "state">>(
  repos: readonly R[],
  stored: ReadonlyMap<string, RepoState>,
): readonly R[] {
  const stateOf = (repo: R) => stored.get(repoKey(repo.account_id, repo.full_name)) ?? repo.state;
  if (repos.every((repo) => stateOf(repo) === repo.state)) return repos;
  return repos.map((repo) => ({ ...repo, state: stateOf(repo) }));
}

/** What an active repo is doing when no worker shows it; `null` for other states. */
export type ActiveStatus =
  | {
      readonly kind: "failed";
      readonly message: string;
      /** What the failure means and how to get out of it; absent from older services. */
      readonly problem?: PollProblem;
    }
  | { readonly kind: "waiting" }
  /** Nothing to start because its issues wait for the user's answers (#1511). */
  | { readonly kind: "answers"; readonly count: number }
  /** Every ready issue waits for something that does not end by itself (#2531). */
  | { readonly kind: "blocked"; readonly blockade: Blockade }
  | null;

/**
 * A failed last poll comes first (nothing new is read until it works again); otherwise an
 * active repo without a ready or running issue waits for one.
 */
export function activeStatus(
  state: RepoState | undefined,
  issues: readonly (Pick<IssueModel, "readiness"> &
    Partial<Pick<IssueModel, "host_wait" | "labels" | "number">>)[],
  pollError: string | null | undefined,
  pollProblem?: PollProblem | null,
): ActiveStatus {
  if (state !== "active") return null;
  const message = pollError?.trim() ?? "";
  if (message !== "") {
    return pollProblem == null
      ? { kind: "failed", message }
      : { kind: "failed", message, problem: pollProblem };
  }
  // Ready work that cannot start at all is no calm wait: it is said plainly (#2531).
  const blockade = repoBlockade(issues);
  if (blockade !== null) return { kind: "blocked", blockade };
  const busy = issues.some((i) => i.readiness === "ready" || i.readiness === "in-progress");
  if (busy) return null;
  // Waiting on answers is no fault and nothing for the fair share to fix (#1511): it says so.
  const count = issues.filter((i) => i.readiness === "needs-human").length;
  return count > 0 ? { kind: "answers", count } : { kind: "waiting" };
}

/**
 * The short text of `status`, e.g. "Active · waiting for ready issues". A failed poll names its
 * cause in the user's words and what happens next; only an unknown cause shows the forge's
 * reason.
 */
export function activeStatusText(status: Exclude<ActiveStatus, null>): string {
  if (status.kind === "waiting") return t("overview.activeWaiting");
  if (status.kind === "answers") return tp("overview.activeAnswers", status.count);
  if (status.kind === "blocked") return t("blockade.title");
  switch (status.problem?.kind) {
    case "worker_access":
      return t("overview.activeWorkerAccess", { login: status.problem.login });
    case "repo_access":
      return t("overview.activeRepoAccess");
    case "forge_server":
      return t("overview.activeForgeServer");
    case "network":
      return t("overview.activeNetwork");
    default:
      return t("overview.activePollFailed", { message: status.message });
  }
}

/** A failed poll because the separate worker account cannot reach the repo. */
export type WorkerAccessProblem = Extract<PollProblem, { kind: "worker_access" }>;

/** The worker account that lacks access to the repo of `status`, if that is the failure. */
export function missingWorkerAccess(status: ActiveStatus): WorkerAccessProblem | null {
  return status?.kind === "failed" && status.problem?.kind === "worker_access"
    ? status.problem
    : null;
}

/**
 * Gives the worker account named by `problem` write access to `repo` from the user's own
 * account, then reads the repo again. Tells the outcome in the toast; `true` when it worked.
 */
export async function grantRepoAccess(
  problem: WorkerAccessProblem,
  repo: string,
): Promise<boolean> {
  let ok: boolean;
  let left: string | null = null;
  try {
    const { repos } = await grantWorkerAccess(problem.account_id, repo);
    ok = repos.length > 0 && repos.every((r) => r.status === "done" || r.status === "unchanged");
    left = repos.find((r) => r.status === "manual")?.detail ?? null;
  } catch {
    ok = false;
  }
  const vars = { login: problem.login, repo };
  announceRepoNote(
    ok
      ? t("overview.accessGranted", vars)
      : left === "no_admin"
        ? t("overview.prepareNoAdmin", vars)
        : left === "accept_invitation"
          ? t("overview.prepareAcceptInvitation", vars)
          : t("overview.accessGrantFailed", vars),
  );
  if (ok) await retryRepoPoll();
  return ok;
}

/**
 * The note after the autopilot was switched on in `repo`, from what was set up on the forge:
 * what the user has to do first, else what was done; `null` when everything was there already.
 * Labels that failed for another reason are only logged (the app's log names the forge's reason).
 */
export function preparedNote(prepared: Prepared, repo: string): string | null {
  const { access, labels } = prepared;
  if (access.kind === "no_admin")
    return t("overview.prepareNoAdmin", { repo, login: access.login });
  if (access.kind === "manual")
    return t("overview.prepareAcceptInvitation", { repo, login: access.login });
  if (access.kind === "failed")
    return t("overview.prepareAccessFailed", { repo, login: access.login });
  if (labels.kind === "no_right") return t("overview.prepareLabelsNoRight", { repo });
  const done: string[] = [];
  if (access.kind === "granted") done.push(t("overview.prepareGranted", { login: access.login }));
  if (labels.kind === "created") done.push(tp("overview.prepareLabelsCreated", labels.count));
  return done.length === 0 ? null : t("overview.prepareDone", { repo, done: done.join(" · ") });
}

/**
 * Sets up `account`/`repo` on the forge after the autopilot was switched on there (the worker
 * account's access, the labels) and tells the outcome in the toast when there is one. A failure
 * stays quiet: the repo's next poll names what is missing, with its way out.
 */
export async function prepareActivated(account: string, repo: string): Promise<void> {
  try {
    const note = preparedNote(await prepareRepo(account, repo), repo);
    if (note !== null) announceRepoNote(note);
  } catch {
    // Named by the repo's poll.
  }
}

/**
 * Reads every repo again now: asks the classifier for a poll (older apps without that command
 * fall back to the app's own sync) and tells the views to read the states again.
 */
export async function retryRepoPoll(): Promise<void> {
  await classifierPollNow().catch(() => syncNow());
  window.dispatchEvent(new CustomEvent(REPO_POLL_EVENT));
  window.setTimeout(() => {
    window.dispatchEvent(new CustomEvent(REPO_POLL_EVENT));
  }, RETRY_READ_MS);
}

/** Tells the views to read the repos' states and the read model again. */
export function announceRepoPoll(): void {
  window.dispatchEvent(new CustomEvent(REPO_POLL_EVENT));
}

type WorkSwitch =
  | {
      readonly repo: string;
      readonly action: "pause" | "activate";
      /** Takes the switch back; the note then offers "Undo" (#1109). */
      readonly undo?: () => void;
    }
  /**
   * Any other short note, e.g. the outcome of granting access or of a priority step; with
   * `undo` it offers "Undo" (a deleted sidebar group, #1355).
   */
  | { readonly text: string; readonly undo?: () => void };

/**
 * Pauses or switches on `account`/`repo`. A repo that only was read is adopted with backlog
 * `ask` (open contributions need an approval), which stores `adopted_at`; a paused one goes back
 * to work (the core adds a missing `adopted_at` then too). Switching on also sets the repo up on
 * the forge in the background (`prepareActivated`).
 */
export async function switchRepoWork(
  account: string,
  repo: string,
  state: RepoState | undefined,
): Promise<void> {
  const action = workAction(state);
  if (action === null) return;
  if (action === "pause") await setRepoState(account, repo, "paused");
  else if (state === "observed") await adoptRepo(account, repo, "active", "ask");
  else await setRepoState(account, repo, "active");
  announceRepoWork(repo, action);
  if (action === "activate") void prepareActivated(account, repo);
}

/** One repo of a bulk switch from the sidebar's multi-selection. */
export interface WorkTarget {
  readonly account: string;
  readonly repo: string;
  readonly state: RepoState | undefined;
}

/**
 * Pauses (or switches on) every target that `action` applies to, one after the other, and
 * confirms once with `name` (e.g. "3 repos"). Resolves the full names that failed.
 */
export async function switchReposWork(
  targets: readonly WorkTarget[],
  action: "pause" | "activate",
  name: string,
): Promise<readonly string[]> {
  const failed: string[] = [];
  const switched: WorkTarget[] = [];
  for (const target of targets) {
    if (workAction(target.state) !== action) continue;
    try {
      if (action === "pause") await setRepoState(target.account, target.repo, "paused");
      else if (target.state === "observed")
        await adoptRepo(target.account, target.repo, "active", "ask");
      else await setRepoState(target.account, target.repo, "active");
      switched.push(target);
    } catch {
      failed.push(target.repo);
    }
  }
  if (switched.length > 0) announceRepoWork(name, action);
  if (action === "activate")
    void (async () => {
      for (const target of switched) await prepareActivated(target.account, target.repo);
    })();
  return failed;
}

/** Tells every view (and the toast) that `repo` was paused or switched on elsewhere. */
export function announceRepoWork(
  repo: string,
  action: "pause" | "activate",
  undo?: () => void,
): void {
  const detail: WorkSwitch = undo === undefined ? { repo, action } : { repo, action, undo };
  window.dispatchEvent(new CustomEvent<WorkSwitch>(REPO_WORK_EVENT, { detail }));
}

/** Shows `text` in the repo toast; with `undo` the note offers "Undo" for 10 s. */
export function announceRepoNote(text: string, undo?: () => void): void {
  const detail: WorkSwitch = undo === undefined ? { text } : { text, undo };
  window.dispatchEvent(new CustomEvent<WorkSwitch>(REPO_WORK_EVENT, { detail }));
}

/**
 * The note after a paired phone switched a repo's autopilot (#1895): "… on <phone>". Another
 * client than a phone gets the plain note.
 */
export function steeredNote(event: RepoSteeredEvent): string {
  const vars = { repo: event.repo };
  if (event.by.via !== "phone")
    return t(event.action === "pause" ? "overview.workPaused" : "overview.workActivated", vars);
  const device = event.by.name;
  return t(
    event.action === "pause" ? "overview.workPausedOnPhone" : "overview.workActivatedOnPhone",
    { ...vars, device },
  );
}

/** Calls `onChange` after every switch, wherever it was made, and after a poll retry. */
export function useRepoWorkChanged(onChange: () => void): void {
  const latest = useRef(onChange);
  useEffect(() => {
    latest.current = onChange;
  });
  useEffect(() => {
    const listener = () => {
      latest.current();
    };
    window.addEventListener(REPO_WORK_EVENT, listener);
    window.addEventListener(REPO_POLL_EVENT, listener);
    return () => {
      window.removeEventListener(REPO_WORK_EVENT, listener);
      window.removeEventListener(REPO_POLL_EVENT, listener);
    };
  }, []);
}

/** The confirmation of the last switch; mounted once in the app. */
export function RepoWorkToast() {
  const [last, setLast] = useState<{
    readonly n: number;
    readonly text: string;
    readonly undo: (() => void) | null;
  } | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const hideLater = useCallback((ms: number) => {
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      setLast(null);
    }, ms);
  }, []);
  useEffect(() => {
    const listener = (event: Event) => {
      const detail = (event as CustomEvent<WorkSwitch>).detail;
      const text =
        "text" in detail
          ? detail.text
          : t(detail.action === "pause" ? "overview.workPaused" : "overview.workActivated", {
              repo: detail.repo,
            });
      const undo = detail.undo ?? null;
      setLast((prev) => ({ n: (prev?.n ?? 0) + 1, text, undo }));
      // A note with a way out stays long enough to be read (about 15 characters a second).
      hideLater(Math.max(undo === null ? TOAST_MS : UNDO_TOAST_MS, text.length * 65));
    };
    window.addEventListener(REPO_WORK_EVENT, listener);
    // A phone's switch (#1895): every view reads the states again and the note names the phone.
    const stop = subscribe("repo-steered", (event) => {
      announceRepoNote(steeredNote(event));
    });
    return () => {
      stop();
      window.removeEventListener(REPO_WORK_EVENT, listener);
      window.clearTimeout(timer.current);
    };
  }, [hideLater]);
  const undo = last?.undo ?? null;
  return (
    <div className="toast-region" role="status" aria-live="polite">
      {last !== null && (
        <div
          className={`toast${undo === null ? "" : " toast--action"}`}
          key={last.n}
          data-testid="repo-work-toast"
          // While the pointer or the focus is on a note with "Undo" it stays (WCAG 2.2.1).
          {...(undo !== null && {
            onPointerEnter: () => {
              window.clearTimeout(timer.current);
            },
            onPointerLeave: () => {
              hideLater(UNDO_TOAST_MS);
            },
            onFocus: () => {
              window.clearTimeout(timer.current);
            },
            onBlur: () => {
              hideLater(UNDO_TOAST_MS);
            },
          })}
        >
          <span className="toast__text">{last.text}</span>
          {undo !== null && (
            <button
              type="button"
              className="toast__action"
              data-testid="repo-work-toast-undo"
              onClick={() => {
                window.clearTimeout(timer.current);
                setLast(null);
                undo();
              }}
            >
              {t("dashboard.issueUndo")}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
