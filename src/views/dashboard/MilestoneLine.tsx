// The milestone release planning works on in one repo (#569), as a quiet line: in the release
// view next to the repo name and in the repo detail. Read once per mount; a failed read says why
// (no access, not found, network, …) and offers to read again without blocking anything else
// (#1104). With `onName`, a release without a milestone offers to name it. While the app starts,
// a forge that does not answer yet is asked again and the line keeps saying "loading" (#1692).

import { useEffect, useState } from "react";
import { plannedMilestone, type PlannedMilestone } from "../../core/api";
import type { CmdError } from "../../core/types";
import { useRetryGrace } from "../../state/useRetryGrace";
import { formatDate, t, type MessageKey } from "../../i18n";
import "./MilestoneLine.css";

export type MilestoneRead =
  | { readonly state: "loading" }
  | { readonly state: "failed"; readonly cause: MessageKey }
  | { readonly state: "ready"; readonly milestone: PlannedMilestone };

/** The translated cause of a failed read; the raw core text could carry server details. */
const CAUSES: Readonly<Record<string, MessageKey>> = {
  token_rejected: "dashboard.milestoneFailedAccess",
  token_forbidden: "dashboard.milestoneFailedAccess",
  keychain_locked: "dashboard.milestoneFailedAccess",
  not_found: "dashboard.milestoneFailedNotFound",
  forge_unreachable: "dashboard.milestoneFailedNetwork",
  tls: "dashboard.milestoneFailedNetwork",
  forge_redirected: "dashboard.milestoneFailedNetwork",
  server_error: "dashboard.milestoneFailedServer",
  unexpected_response: "dashboard.milestoneFailedServer",
  rate_limited: "dashboard.milestoneFailedRateLimited",
  unknown_account: "dashboard.milestoneFailedAccount",
};

/** Causes that a new try may get over (the forge or the network is not there yet), #1692. */
const RETRIED: ReadonlySet<MessageKey> = new Set<MessageKey>([
  "dashboard.milestoneFailedNetwork",
  "dashboard.milestoneFailedServer",
  "dashboard.milestoneFailedRateLimited",
]);

/** Whether a failed read is still retried during the start instead of shown. */
export function milestoneRetried(read: MilestoneRead): boolean {
  return read.state === "failed" && RETRIED.has(read.cause);
}

export function milestoneFailure(error: unknown): MessageKey {
  const kind =
    typeof error === "object" && error !== null && "kind" in error
      ? (error as CmdError).kind
      : undefined;
  return (kind !== undefined ? CAUSES[kind] : undefined) ?? "dashboard.milestoneFailedOther";
}

const LOADING: MilestoneRead = { state: "loading" };

function text(read: MilestoneRead): string {
  if (read.state === "loading") return t("dashboard.milestoneLoading");
  if (read.state === "failed")
    return t("dashboard.milestoneFailedBecause", { cause: t(read.cause) });
  const { milestone } = read;
  if (milestone.ambiguous) return t("dashboard.milestoneAmbiguous", { count: milestone.open });
  if (milestone.title === null) return t("dashboard.milestoneNone");
  const due = milestone.due === null ? Number.NaN : Date.parse(`${milestone.due}T00:00:00`);
  return Number.isNaN(due)
    ? t("dashboard.milestoneTitle", { title: milestone.title })
    : t("dashboard.milestoneDue", { title: milestone.title, due: formatDate(new Date(due)) });
}

interface LineProps {
  readonly testId: string;
  /** For a row that names itself by this line (aria-labelledby). */
  readonly id?: string | undefined;
  /** "Benennen" next to "no milestone"; absent where the line only informs. */
  readonly onName?: (() => void) | undefined;
  readonly nameLabel?: string | undefined;
}

/** The line for one read; `onRetry` reads again after a failure. */
export function MilestoneLineView({
  read,
  onRetry,
  repo,
  testId,
  id,
  onName,
  nameLabel,
}: LineProps & {
  readonly read: MilestoneRead;
  readonly onRetry: () => void;
  readonly repo: string;
}) {
  const failed = read.state === "failed";
  const attention = failed || (read.state === "ready" && read.milestone.ambiguous);
  const unnamed =
    read.state === "ready" && read.milestone.title === null && !read.milestone.ambiguous;
  const line = (
    <span
      id={id}
      className="milestone-line"
      data-state={read.state}
      data-attention={attention}
      aria-live="polite"
      data-testid={testId}
    >
      <svg className="milestone-line__mark" viewBox="0 0 16 16" aria-hidden="true">
        <path d="M3 2v12M3 3h8l-2 2.5L11 8H3" />
      </svg>
      <span>{text(read)}</span>
    </span>
  );
  if (failed) {
    return (
      <>
        {line}
        <button
          type="button"
          className="milestone-line__action"
          aria-label={t("dashboard.milestoneRetryFor", { repo })}
          onClick={onRetry}
          data-testid={`${testId}-retry`}
        >
          {t("dashboard.milestoneRetry")}
        </button>
      </>
    );
  }
  if (onName === undefined || !unnamed) return line;
  return (
    <>
      {line}
      <button
        type="button"
        className="milestone-line__action"
        aria-label={nameLabel}
        onClick={onName}
        data-testid={`${testId}-name`}
      >
        {t("releasePlan.name")}
      </button>
    </>
  );
}

export function MilestoneLine({
  account,
  repo,
  ...props
}: LineProps & {
  readonly account: string;
  readonly repo: string;
}) {
  const [read, setRead] = useState<MilestoneRead>(LOADING);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let live = true;
    plannedMilestone(account, repo).then(
      (milestone) => {
        if (live) setRead({ state: "ready", milestone });
      },
      (error: unknown) => {
        if (live) setRead({ state: "failed", cause: milestoneFailure(error) });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, attempt]);
  // The failure stays until a new try answers, so its grace runs from the first one.
  const retrying =
    useRetryGrace(milestoneRetried(read) ? ["milestone"] : [], () => {
      setAttempt((a) => a + 1);
    }).size > 0;

  return (
    <MilestoneLineView
      {...props}
      read={retrying ? LOADING : read}
      repo={repo}
      onRetry={() => {
        setRead({ state: "loading" });
        setAttempt((a) => a + 1);
      }}
    />
  );
}
