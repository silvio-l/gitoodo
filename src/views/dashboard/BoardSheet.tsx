// The board's item sheet (#518): a click on an item opens it here, in the app. Discussing it in the
// chat is the main action; the agent session, the live terminal and the forge page are secondary.

import { useEffect, useRef, useState } from "react";
import { approveIssue, openUrl } from "../../core/api";
import { useNow } from "../../state/sync";
import type { IssueModel, ReleaseItem } from "../../core/types";
import { formatDateTime, formatSoon, t } from "../../i18n";
import { say } from "../questions/needActions";
import { resolverDone, stallReason } from "../questions/needsModel";
import { WorkingMark } from "../../ui/WorkingMark";
import { Chip } from "../../ui/Chip";
import { Icon } from "../../ui/Icon";
import { backdropClick, showModalWithOpener } from "../../ui/modalDialog";
import { BoardSessionButton, DiscussButton, type SessionAgent } from "./BoardActions";
import type { BoardRelease } from "./ReleaseToggle";
import { READINESS_LABEL, sessionBlockText } from "./boardLabels";
import { approvalHintKey, approvalWait } from "./control";
import { prWaitText } from "./prWait";
import { ReleaseMemberChip } from "./ReleaseMemberChip";
import { RELEASE_REASON_LABEL, RELEASE_STATE_LABEL } from "./ReleaseView";
import "./BoardSheet.css";

/** Stand-in for the command while the translated "Fix: {fix}" is split around it. */
const FIX_SLOT = "\u0000";

/** When the resolver's outcome came: the time today ("09:48"), else date and time. */
const resolverTime = (atMs: number, now: number): string =>
  new Date(atMs).toDateString() === new Date(now).toDateString()
    ? formatSoon(atMs, now)
    : formatDateTime(atMs);

/** What the sheet shows; `issue` is null for a release item the classifier does not list. */
export interface SheetTarget {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly title: string;
  readonly url: string;
  readonly issue: IssueModel | null;
  readonly release: ReleaseItem | null;
}

export function BoardSheet({
  target,
  agent,
  running,
  worker,
  onTerminal,
  onClose,
  plan,
  onApprovals,
}: {
  readonly target: SheetTarget;
  readonly agent: SessionAgent;
  /** Whether a worker runs on the item; offers its terminal. */
  readonly running: boolean;
  /** Where its worker runs, or that nobody works on it (`workerNote`); `null` for none. */
  readonly worker: {
    readonly text: string;
    readonly value: string;
    readonly stale: boolean;
  } | null;
  readonly onTerminal: () => void;
  readonly onClose: () => void;
  /** "Ins nächste Release" / "Aus Release entfernen" (spec 10); absent where planning is off. */
  readonly plan?: BoardRelease | undefined;
  /** Opens the approval requests (questions tab) where an approval question is open. */
  readonly onApprovals?: (() => void) | undefined;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const now = useNow();
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  const { issue, release } = target;
  // Release management by hand (rule 6): the sheet names the release and changes it.
  const choose =
    issue !== null && plan?.enabled(target.account, target.repo) === true ? plan.choose : null;
  const sheetReason = plan?.reasonOf(target.account, target.repo, target.number) ?? release?.reason;
  // A member shows its release as the chip that opens it (#1530); a pulled-in issue says it is not
  // in the release.
  const memberTitle = plan?.titleOf(target.account, target.repo, target.number);
  const sheetRelease =
    memberTitle ??
    t(
      sheetReason === undefined
        ? "releasePlan.moveNone"
        : sheetReason === "dependency"
          ? "releaseMembers.pulledLoose"
          : "releasePlan.nextUnnamed",
    );
  const item = `${target.repo} #${String(target.number)}`;
  const blocked = sessionBlockText(agent.availability, agent.name);
  const rawFix = agent.availability.ok ? null : agent.availability.fix;
  const fix = rawFix === null || rawFix === "" ? null : rawFix;
  // The command sits on its own line; the translated lead-in ("Fix:") stays with the sentence.
  const [fixLead = "", fixTail = ""] = t("board.sessionFix", { fix: FIX_SLOT }).split(FIX_SLOT);

  return (
    <dialog
      ref={dialog}
      className="board-sheet"
      aria-labelledby="board-sheet-title"
      data-testid="dashboard-orchestrator-sheet"
      onCancel={(event) => {
        event.preventDefault();
        onClose();
      }}
      onClick={(event) => {
        const hit = backdropClick(event);
        if (hit === null) return;
        onClose();
        // A sidebar line under the pointer opens in the same click.
        hit.through?.click();
      }}
    >
      <div className="board-sheet__body">
        <header className="board-sheet__head" data-testid="dashboard-orchestrator-sheet-head">
          <div className="board-sheet__titles">
            <p className="board-sheet__ref">{item}</p>
            <h2 className="board-sheet__title" id="board-sheet-title">
              {target.title}
            </h2>
          </div>
          <button
            type="button"
            className="board-icon-button"
            aria-label={t("board.close")}
            title={t("board.close")}
            data-testid="dashboard-orchestrator-sheet-close"
            onClick={onClose}
          >
            <Icon name="close" />
          </button>
        </header>

        <dl className="board-sheet__facts">
          <div className="board-sheet__fact">
            <dt>{t("board.sheetRepo")}</dt>
            <dd>{target.repo}</dd>
          </div>
          {issue !== null && (
            <div className="board-sheet__fact">
              <dt>{t("board.sheetState")}</dt>
              <dd>
                <span className={`orch-readiness orch-readiness--${issue.readiness}`}>
                  {t(READINESS_LABEL[issue.readiness])}
                </span>
              </dd>
            </div>
          )}
          {issue === null && release !== null && (
            <div className="board-sheet__fact">
              <dt>{t("board.sheetState")}</dt>
              <dd>
                <span className={`release-state release-state--${release.state}`}>
                  {t(RELEASE_STATE_LABEL[release.state])}
                </span>
              </dd>
            </div>
          )}
          {issue !== null && (
            <div className="board-sheet__fact">
              <dt>{t("board.sheetLabels")}</dt>
              <dd>
                {issue.labels.length === 0 ? (
                  <span className="board-sheet__none">{t("board.sheetNoLabels")}</span>
                ) : (
                  <span className="board-sheet__chips">
                    {issue.labels.map((label) => (
                      <Chip key={label} tone="outline">
                        {label}
                      </Chip>
                    ))}
                  </span>
                )}
              </dd>
            </div>
          )}
          {issue !== null && (
            <div className="board-sheet__fact">
              <dt>{t("board.sheetPriority")}</dt>
              <dd>
                {t("dashboard.orchScore", { score: issue.score })}
                {issue.boosted === true && ` · ${t("dashboard.steerBoosted")}`}
              </dd>
            </div>
          )}
          {issue?.milestone !== undefined && issue.milestone !== memberTitle && (
            <div className="board-sheet__fact" data-testid="dashboard-orchestrator-sheet-milestone">
              <dt>{t("board.sheetMilestone")}</dt>
              <dd>{issue.milestone}</dd>
            </div>
          )}
          {issue !== null && issue.dependencies.length > 0 && (
            <div className="board-sheet__fact">
              <dt>{t("board.sheetDeps")}</dt>
              <dd>
                {issue.dependencies.join(", ")}
                {issue.cycle && ` · ${t("dashboard.orchCycle")}`}
              </dd>
            </div>
          )}
          {issue !== null && (
            <ApprovalFact
              issue={issue}
              account={target.account}
              repo={target.repo}
              onApprovals={onApprovals}
            />
          )}
          {worker !== null && (
            <div className="board-sheet__fact" data-testid="dashboard-orchestrator-sheet-worker">
              <dt>{worker.stale ? t("kpi.workers") : t("board.sheetWorker")}</dt>
              <dd>{worker.value}</dd>
            </div>
          )}
          {issue?.pull !== undefined && (
            <div className="board-sheet__fact" data-testid="dashboard-orchestrator-sheet-pull">
              <dt>{t("control.pullLabel")}</dt>
              <dd>
                <button
                  type="button"
                  className="board-link"
                  title={t("control.rowPullHint", { number: String(issue.pull.number) })}
                  aria-label={t("control.rowPullHint", { number: String(issue.pull.number) })}
                  data-testid="dashboard-orchestrator-sheet-pull-open"
                  onClick={() => void openUrl(issue.pull?.html_url ?? target.url)}
                >
                  #{issue.pull.number}
                </button>
                {prWaitText(issue.pull.wait) !== null && (
                  <span
                    title={t("control.prWaitHint", { number: String(issue.pull.number) })}
                    data-testid="dashboard-orchestrator-sheet-pull-wait"
                  >
                    {` · ${prWaitText(issue.pull.wait) ?? ""}`}
                  </span>
                )}
              </dd>
            </div>
          )}
          {issue?.resolved_by !== undefined && (
            <div className="board-sheet__fact" data-testid="dashboard-orchestrator-sheet-resolver">
              <dt>{t("needs.resolverSheet")}</dt>
              <dd title={issue.resolved_by.reason}>
                {say(
                  resolverDone(
                    issue.resolved_by,
                    say(stallReason({ cause: issue.resolved_by.cause })),
                    resolverTime(issue.resolved_by.at * 1000, now),
                  ),
                )}
              </dd>
            </div>
          )}
          {choose === null && release !== null && (
            <div className="board-sheet__fact">
              <dt>{t("board.sheetRelease")}</dt>
              <dd>{t(RELEASE_REASON_LABEL[release.reason])}</dd>
            </div>
          )}
          {choose !== null && (
            <div
              className="board-sheet__fact"
              data-testid="dashboard-orchestrator-sheet-release-fact"
            >
              <dt>{t("board.pageRelease")}</dt>
              <dd className="board-sheet__release">
                {memberTitle === undefined ? (
                  <bdi>{sheetRelease}</bdi>
                ) : (
                  <ReleaseMemberChip
                    account={target.account}
                    repo={target.repo}
                    number={target.number}
                    title={memberTitle}
                    testId="dashboard-orchestrator-sheet-release-chip"
                    onGo={onClose}
                  />
                )}
                {sheetReason !== undefined &&
                  sheetReason !== "milestone" &&
                  sheetReason !== "dependency" && (
                    <span className="board-sheet__release-why">
                      {t(RELEASE_REASON_LABEL[sheetReason])}
                    </span>
                  )}
                {sheetReason !== "priority" && (
                  <button
                    type="button"
                    className="board-link"
                    aria-haspopup="dialog"
                    aria-label={t("releasePlan.moveFor", { item })}
                    onClick={() => {
                      choose(target.account, target.repo, target.number);
                    }}
                    data-testid="dashboard-orchestrator-sheet-release-change"
                  >
                    {t("releasePlan.sheetChange")}
                  </button>
                )}
              </dd>
            </div>
          )}
        </dl>

        <div className="board-sheet__actions">
          <DiscussButton
            primary
            scope={{
              kind: "item",
              account: target.account,
              repo: target.repo,
              number: target.number,
            }}
            label={t("dashboard.orchDiscussItemHint", { item })}
            testId="dashboard-orchestrator-sheet-discuss"
          />
          <BoardSessionButton
            account={target.account}
            repo={target.repo}
            issue={target.number}
            agent={agent}
            testId="dashboard-orchestrator-sheet-session"
            describedBy="board-sheet-session-reason"
          />

          {running && (
            <button
              type="button"
              className="button button--secondary board-sheet__terminal"
              data-testid="dashboard-orchestrator-sheet-terminal"
              onClick={onTerminal}
            >
              <WorkingMark />
              {t("dashboard.termOpen")}
            </button>
          )}
          <button
            type="button"
            className="button button--secondary board-sheet__forge"
            title={t("board.openForgeFor", { item })}
            data-testid="dashboard-orchestrator-sheet-forge"
            onClick={() => void openUrl(target.url)}
          >
            <Icon name="external" />
            <span>{t("board.openForge")}</span>
          </button>
        </div>
        {blocked !== null && (
          <div
            className="board-sheet__reason"
            id="board-sheet-session-reason"
            data-testid="dashboard-orchestrator-sheet-session-reason"
          >
            <p className="board-sheet__reason-text">
              {blocked}
              {fix !== null && ` ${fixLead.trim()}`}
            </p>
            {fix !== null && (
              // A command is never broken inside a token: one line that scrolls, selected whole.
              <code
                className="board-sheet__fix"
                dir="ltr"
                tabIndex={0}
                data-testid="dashboard-orchestrator-sheet-session-fix"
              >
                {fix}
              </code>
            )}
            {fix !== null && fixTail.trim() !== "" && (
              <p className="board-sheet__reason-text">{fixTail.trim()}</p>
            )}
          </div>
        )}
      </div>
    </dialog>
  );
}

type ApproveState = "idle" | "busy" | "done" | "failed";

/**
 * The approval row of the sheet (#1677): who wrote the issue and why it needs an approval. An
 * approval the classifier asked on the issue is answered in the approvals ("Zur Freigabe"); one
 * nobody asked for yet (a paused repo, a repo that does not ask strangers, a full question budget)
 * is given here with one click, so the approval is never only announced.
 */
export function ApprovalFact({
  issue,
  account,
  repo,
  onApprovals,
}: {
  readonly issue: IssueModel;
  readonly account: string;
  readonly repo: string;
  readonly onApprovals: (() => void) | undefined;
}) {
  const [state, setState] = useState<ApproveState>("idle");
  const wait = approvalWait(issue);
  if (wait === null) return null;
  const approve = () => {
    // Stays focusable while the approval runs (`aria-disabled`, #1599).
    if (state === "busy") return;
    setState("busy");
    approveIssue(account, repo, issue.number).then(
      () => {
        setState("done");
      },
      () => {
        setState("failed");
      },
    );
  };
  return (
    <div className="board-sheet__fact" data-testid="dashboard-orchestrator-sheet-approval">
      <dt>{t(wait.kind === "followUp" ? "control.reasonFollowUp" : "control.reasonUntrusted")}</dt>
      <dd>
        <bdi>{t(`control.${approvalHintKey(wait)}`, { author: wait.author })}</bdi>
        {wait.asked && onApprovals !== undefined && (
          <>
            {" "}
            <button
              type="button"
              className="board-link"
              onClick={onApprovals}
              data-testid="dashboard-orchestrator-sheet-approvals"
            >
              {t("control.reasonUntrustedOpen")}
            </button>
          </>
        )}
        {!wait.asked && state !== "done" && (
          <>
            {" "}
            <button
              type="button"
              className="board-link"
              aria-disabled={state === "busy"}
              aria-busy={state === "busy"}
              onClick={approve}
              data-testid="dashboard-orchestrator-sheet-approve"
            >
              {t(state === "busy" ? "control.reasonApproveBusy" : "control.reasonApproveNow")}
            </button>
          </>
        )}
        {state === "done" && (
          <span role="status" data-testid="dashboard-orchestrator-sheet-approved">
            {" "}
            {t("control.reasonApproveDone")}
          </span>
        )}
        {state === "failed" && (
          <span role="alert" data-testid="dashboard-orchestrator-sheet-approve-failed">
            {" "}
            {t("control.reasonApproveFailed")}
          </span>
        )}
      </dd>
    </div>
  );
}
