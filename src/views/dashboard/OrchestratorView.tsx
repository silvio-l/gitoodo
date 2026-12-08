// Main view in orchestrator mode (#305): the classifier's read model, never the app's own poll.
// A failure stays visible with a retry; there is no silent fallback to direct mode. Since #729 the
// board is split into subpages instead of one long scroll; since #933 only the pages a user acts
// on are left: "Sessions" (every running session and the queue), "Issues" (the repo tree of #518
// with its search, filters and the quick filters that took over "In progress" and "Control": held
// merges, failing checks, blocked, stalled, up next) and "Release"; the statistics are the start
// page. Hold and veto sit on the pull request's row; the forge log is on the status page. A
// click on an item opens it in a sheet.

import { isHalted, showsHalted, useControlState } from "../../state/halt";
import { boardItemHint } from "./overlapWait";
import { prWaitText } from "./prWait";
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { WorkKindMark } from "../../ui/WorkKindMark";
import { WorkingMark } from "../../ui/WorkingMark";
import { searchInputProps } from "../../ui/searchInput";
import {
  boostIssue,
  openUrl,
  dispatcherWorkers,
  getSettings,
  orchestratorReadModel,
  cancelWorker,
  holdWorker,
  parkWorker,
  pauseRepo,
  restartWorker,
  resumeRepo,
  setupStatus,
  stopWorker,
  unholdWorker,
  unboostIssue,
} from "../../core/api";
import { agentList } from "../../core/agent";
import { AGENT_NAME, stepAgent } from "../../core/aiModels";
import type {
  DispatcherWorker,
  DoneIssue,
  IssueModel,
  LinkedPull,
  RepoModel,
  Steered,
} from "../../core/types";
import { formatDateTime, formatSoon, t, tp, type MessageKey } from "../../i18n";
import { useRouter } from "../../state/router";
import { useNow, useSync } from "../../state/sync";
import { useRetryGrace } from "../../state/useRetryGrace";
import { ErrorBar } from "../../ui/ErrorBar";
import { ListDetail } from "../../ui/ListDetail";
import { SectionHeader } from "../../ui/SectionHeader";
import { useShellLayout } from "../shell/layout";
import { NeedsYouMark } from "../../ui/NeedsYouMark";
import { Notice } from "../../ui/Notice";
import { ViewHeader } from "../../ui/ViewHeader";
import { HelpLink } from "../help/HelpLink";
import { TAB_TOPICS } from "../help/topics";
import { Chip } from "../../ui/Chip";
import { DashboardView } from "./DashboardView";
import { DistributionView } from "./DistributionView";
import { DoneGroup } from "./DoneGroup";
import { weekStartOf } from "./doneModel";
import { useDoneLists } from "./useDoneLists";
import { useActivity } from "../overview/useActivity";
import { countKpi } from "../overview/dashboardModel";
import {
  boardBehind,
  boardRetryMs,
  boardWait,
  orchestratorErrorState,
  withTimeout,
  orchestratorState,
  readinessCounts,
  retriedAtStart,
  type BoardWait,
  type OrchestratorFailure,
  type OrchestratorState,
} from "./orchestrator";
import { TokenAccessStatus } from "../settings/TokenAccess";
import { ReleaseChoiceDialog } from "./ReleaseDialogs";
import { ReleasePanel, type ReleaseOpen } from "./ReleaseView";
import { workerRef } from "./ReleaseAssign";
import { ReleaseToggle, type BoardRelease } from "./ReleaseToggle";
import { ReleaseMemberChip } from "./ReleaseMemberChip";
import { memberRelease } from "./releaseMembers";
import { PENDING_MS } from "./releaseEdit";

import { BoardNav, useBoardPage } from "./BoardNav";
import { BOARD_PAGE_HINT, BOARD_PAGE_LABEL, boardWorkers, type BoardIssue } from "./boardPages";
import { workerNote } from "./workerPlace";
import { BoardSessionButton, DiscussButton, type SessionAgent } from "./BoardActions";
import { BoardSheet, type SheetTarget } from "./BoardSheet";
import { READINESS_LABEL } from "./boardLabels";
import {
  BOARD_FILTERS_KEY,
  BOARD_TOGGLED_KEY,
  boardChosenCount,
  boardFilterOptions,
  boardFiltersActive,
  buildBoard,
  doneSearched,
  doneWants,
  emptyBoardFilters,
  boardFailing,
  gatedIssues,
  idPart,
  QUICK_VIEWS,
  activeQuick,
  quickCounts,
  quickFilters,
  workFilters,
  nodeOpen,
  parseBoardFilters,
  sessionAvailability,
  toggleBoardFilter,
  toggleNode,
  type Board,
  type BoardFilters,
  type BoardGroup,
  type BoardRepo,
  type QuickView,
} from "./boardModel";
import {
  DesktopWaitReason,
  HostWaitReason,
  MergeControl,
  useControl,
  type Control,
  type MergePrefill,
} from "./ControlPanel";
import { approvalHintKey, approvalWait, gatedPulls, reasonKey, rowMerge } from "./control";
import { FindingCards } from "./FindingCards";
import {
  IssueSteering,
  RepoSteeringButton,
  RepoSteeringLine,
  repoSteerId,
} from "./SteeringControls";
import {
  applySuccess,
  boostAction,
  NO_OVERRIDES,
  pruneOverrides,
  repoAction,
  repoKey,
  steerFailure,
  workerActions,
  type Overrides,
  type SteerAction,
  type SteerPhase,
} from "./steering";
import { Attention } from "../status/Attention";
import { heldKeys, runningKeys, terminalRunKey, terminalWorker, workerKey } from "./terminal";
import { TerminalView } from "./TerminalView";
import { useWorkspace } from "../sidebar/workspace";
import { BlockadeActions, blockadeSummary } from "../overview/BlockadeNotice";
import { inSidebarOrder } from "../sidebar/sidebarOrder";
import { OrphanPanel } from "./OrphanPanel";
import { orphansNeedingYou } from "./orphans";
import type { WorkerTileModel } from "./workerGrid";
import { Button } from "../../ui/Button";
import { EmptyState } from "../../ui/EmptyState";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { ShareActions } from "../../ui/ShareActions";
import "./DashboardView.css";
import "./OrchestratorView.css";
import { noteReadModel } from "../../state/classifierPassStore";
import { RepoSessions } from "../overview/RepoSessions";
import { useIdleWorkersText } from "../shell/useIdleWorkers";
import {
  activeStatus,
  activeStatusText,
  announceRepoWork,
  missingWorkerAccess,
  retryRepoPoll,
  storedRepoStates,
  useRepoWorkChanged,
  withStoredStates,
} from "../../state/repoWork";
import { GrantAccessButton } from "./GrantAccessButton";

const FAILURE_TEXT: Readonly<Record<OrchestratorFailure, MessageKey>> = {
  cli_missing: "dashboard.orchCliMissing",
  start_failed: "dashboard.orchStartFailed",
  services_off: "dashboard.orchServicesOff",
  unreachable: "dashboard.orchUnreachable",
  protocol: "dashboard.orchProtocol",
  busy: "dashboard.orchBusy",
  unknown: "dashboard.orchUnknown",
};

const STATE_LABEL: Readonly<Record<RepoModel["state"], MessageKey>> = {
  // One switch (#877): on or paused; a repo that never worked reads as paused.
  off: "settings.repoHidden",
  observed: "settings.repoStatePaused",
  paused: "settings.repoStatePaused",
  active: "settings.repoAutopilotOn",
};

function polledText(polledAt: string | null): string {
  const ms = polledAt === null ? Number.NaN : Date.parse(polledAt);
  return Number.isNaN(ms)
    ? t("dashboard.orchPolling")
    : t("dashboard.orchPolled", { time: formatDateTime(ms) });
}

const WAIT_TEXT: Record<BoardWait, { title: MessageKey; text: MessageKey }> = {
  first_poll: { title: "dashboard.orchFirstPollTitle", text: "dashboard.orchFirstPollText" },
  keychain: { title: "dashboard.orchKeychainTitle", text: "dashboard.orchKeychainText" },
  no_repos: { title: "dashboard.orchEmptyTitle", text: "dashboard.orchEmptyText" },
};

/** The board without repos (#714): first poll, keychain access the poll waits for, or none on. */
function BoardWaitNotice({ wait }: { readonly wait: BoardWait }) {
  return (
    <div role="status" data-wait={wait} data-testid="dashboard-orchestrator-wait">
      <Notice
        testId={
          wait === "no_repos" ? "dashboard-orchestrator-empty" : `dashboard-orchestrator-${wait}`
        }
        title={t(WAIT_TEXT[wait].title)}
        text={t(WAIT_TEXT[wait].text)}
      />
    </div>
  );
}

/** How often the dashboard asks the dispatcher which workers run (quietly, never an error). */
const WORKER_POLL_MS = 5000;

/** How long a success message stays under its row. */
const DONE_MS = 4000;

/** The command behind a worker action (`key` is the worker key); boosts need the issue. */
function workerCommand(action: SteerAction, key: string): () => Promise<Steered> {
  switch (action) {
    case "stop":
      return () => stopWorker(key);
    case "restart":
      return () => restartWorker(key);
    case "hold":
      return () => holdWorker(key);
    case "unhold":
      return () => unholdWorker(key);
    case "cancel":
      return () => cancelWorker(key);
    default:
      return () => parkWorker(key);
  }
}

/** Park, stop and restart for the worker zoomed in on the worker dashboard (#306). */
function WorkerSteering({
  tile,
  steering,
}: {
  readonly tile: WorkerTileModel;
  readonly steering: Steering;
}) {
  if (!steering.enabled) return null;
  return (
    <IssueSteering
      target={`workers-${tile.key.replace(/[^a-zA-Z0-9]+/g, "-")}`}
      issue={tile.number}
      workerActions={workerActions(
        true,
        steering.isHeld(tile.key, tile.held || steering.held.has(tile.key)),
      )}
      boost={null}
      phase={steering.phases.get(tile.key)}
      onSteer={(action) => {
        steering.run(tile.key, action, workerCommand(action, tile.key));
      }}
      onDismiss={() => {
        steering.dismiss(tile.key);
      }}
      release={workerRef(tile.key, tile.repo, tile.number)}
    />
  );
}

/** The command behind a steering action on an issue (`key` is the worker key). */
function issueCommand(
  action: SteerAction,
  key: string,
  repo: RepoModel,
  issue: IssueModel,
): () => Promise<Steered> {
  switch (action) {
    case "park":
    case "stop":
    case "restart":
    case "hold":
    case "unhold":
    case "cancel":
      return workerCommand(action, key);
    case "unboost":
      return () => unboostIssue(repo.account_id, repo.full_name, issue.number);
    default:
      return () => boostIssue(repo.account_id, repo.full_name, issue.number);
  }
}

/** Steering as the rows see it; `enabled` is false once the app turned out to be in direct mode. */
interface Steering {
  readonly enabled: boolean;
  readonly phases: ReadonlyMap<string, SteerPhase>;
  readonly overrides: Overrides;
  /** `undo` (a repo's pause or resume) is offered by the toast that confirms it (#1109). */
  readonly run: (
    key: string,
    action: SteerAction,
    command: () => Promise<Steered>,
    undo?: () => void,
  ) => void;
  readonly dismiss: (key: string) => void;
  /** Workers paused softly (#884): they offer "Continue" instead of "Pause". */
  readonly held: ReadonlySet<string>;
  /** Whether the worker counts as held: a confirmed pause or continue wins until the polls agree. */
  readonly isHeld: (key: string, observed: boolean) => boolean;
}

/** The worker whose terminal is open. */
interface OpenTerminal {
  readonly key: string;
  readonly label: string;
  readonly title: string;
}

function readStored(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStored(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Private mode or full storage: the board still works, it only forgets.
  }
}

function readToggled(): Set<string> {
  try {
    const value: unknown = JSON.parse(readStored(BOARD_TOGGLED_KEY) ?? "[]");
    return new Set(Array.isArray(value) ? value.filter((v) => typeof v === "string") : []);
  } catch {
    return new Set();
  }
}

/** The quiet disclosure caret; the chevron mirrors itself in right-to-left text. */
function Caret({ open }: { readonly open: boolean }) {
  return (
    <span className={open ? "board-caret board-caret--open" : "board-caret"} aria-hidden="true">
      <Icon name="chevron" />
    </span>
  );
}

/** The pull request of an in-review row (#583): its link, its gate and hold, veto or release. */
function RowPull({
  repo,
  pull,
  control,
  target,
}: {
  readonly repo: RepoModel;
  readonly pull: LinkedPull;
  readonly control: Control;
  readonly target: string;
}) {
  const number = String(pull.number);
  const merge =
    control.state === null ? null : rowMerge(control.state, repo.account_id, repo.full_name, pull);
  const setGate = (gate: "open" | "held" | "vetoed") => {
    control.setGate(repo.account_id, repo.full_name, pull.number, gate);
  };
  return (
    <span className="board-pull" role="group" aria-label={t("control.rowPull", { number })}>
      <button
        type="button"
        className="board-link board-pull__link"
        title={t("control.rowPullHint", { number })}
        aria-label={t("control.rowPullHint", { number })}
        data-testid={`dashboard-orchestrator-pull-${target}`}
        onClick={() => void openUrl(pull.html_url)}
      >
        {t("control.rowPull", { number })}
      </button>
      {merge !== null && merge.gate !== "open" && (
        <Chip
          tone={merge.gate === "vetoed" ? "error" : "waiting"}
          data-testid={`dashboard-orchestrator-pull-gate-${target}`}
        >
          {merge.gate === "vetoed" ? t("control.gateVetoed") : t("control.gateHeld")}
        </Chip>
      )}
      {merge?.actions.map((action) => (
        <Button
          variant="secondary"
          key={action}
          className="orch-steer__button"
          title={
            action === "release"
              ? t("control.releaseHint", { repo: repo.full_name, number })
              : action === "hold"
                ? t("control.rowHoldHint", { number })
                : t("control.rowVetoHint", { number })
          }
          data-testid={`dashboard-orchestrator-pull-${action}-${target}`}
          onClick={() => {
            setGate(action === "release" ? "open" : action === "hold" ? "held" : "vetoed");
          }}
        >
          {t(`control.${action}`)}
        </Button>
      ))}
    </span>
  );
}

function IssueRow({
  repo,
  issue,
  running,
  steering,
  agent,
  onOpen,
  onTerminal,
  onGate,
  control,
  now,
  release,
}: {
  readonly repo: RepoModel;
  readonly issue: IssueModel;
  readonly running: ReadonlyMap<string, string>;
  readonly steering: Steering;
  readonly agent: SessionAgent;
  readonly onOpen: () => void;
  readonly onTerminal: (open: OpenTerminal) => void;
  readonly onGate: () => void;
  readonly control: Control;
  /** Epoch ms, for whether the lease still holds the issue. */
  readonly now: number;
  readonly release: BoardRelease;
}) {
  const reason = reasonKey(issue.reason);
  const approval = approvalWait(issue);
  const key = workerKey(repo.account_id, repo.full_name, issue.number);
  const testRepo = idPart(repo.full_name);
  const n = String(issue.number);
  const worker = issue.lease?.worker ?? `#${n}`;
  const boosted = steering.overrides.boosted.get(key) ?? issue.boosted ?? false;
  const item = `${repo.full_name} #${n}`;
  const note = workerNote(issue, running.get(key), now);
  const pullWait = prWaitText(issue.pull?.wait);
  const releaseTitle = release.titleOf(repo.account_id, repo.full_name, issue.number);
  // The resolver works the issue: the row takes its hue, like its session tile.
  const resolving = issue.resolver?.state === "running";
  return (
    <li
      className={`board-item${resolving ? " kind-tint" : ""}`}
      data-kind={resolving ? "resolver" : undefined}
    >
      <button
        type="button"
        className="board-item__open"
        aria-haspopup="dialog"
        title={boardItemHint(issue.title, issue.overlap_wait)}
        data-testid={`dashboard-orchestrator-issue-${testRepo}-${n}`}
        onClick={onOpen}
      >
        <span className="board-item__title">{issue.title}</span>
        <span className="board-item__meta">
          <span>#{issue.number}</span>
          {resolving && <WorkKindMark kind="resolver" decorative />}
          {boosted && <span className="orch-issue__boosted">{t("dashboard.steerBoosted")}</span>}
          {issue.labels.map((label) => (
            <span key={label} className="board-item__label">
              {label}
            </span>
          ))}
          {issue.host_wait !== undefined && (
            <HostWaitReason
              wait={issue.host_wait}
              testId={`dashboard-orchestrator-reason-${idPart(repo.full_name)}-${String(issue.number)}`}
            />
          )}
          {issue.desktop_wait !== undefined && (
            <DesktopWaitReason
              wait={issue.desktop_wait}
              testId={`dashboard-orchestrator-desktop-${testRepo}-${n}`}
            />
          )}
          {issue.resource_wait !== undefined && (
            <span
              className="board-item__reason"
              title={t("control.rowResourceWaitHint")}
              data-testid={`dashboard-orchestrator-resource-wait-${testRepo}-${n}`}
            >
              {t("control.rowResourceWait", {
                resource: issue.resource_wait.resource,
                time: formatSoon(issue.resource_wait.until * 1000, now),
              })}
            </span>
          )}
          {issue.pull?.auto_merge === true && (
            <span
              className="board-item__reason"
              title={t("control.rowAutoMergeHint")}
              data-testid={`dashboard-orchestrator-pull-automerge-${testRepo}-${n}`}
            >
              {t("control.rowAutoMerge")}
            </span>
          )}
          {pullWait !== null && issue.pull !== undefined && (
            <span
              className="board-item__reason"
              title={t("control.prWaitHint", { number: String(issue.pull.number) })}
              data-testid={`dashboard-orchestrator-pull-wait-${testRepo}-${n}`}
            >
              {pullWait}
            </span>
          )}
          {issue.host_wait === undefined && reason !== null && (
            <span
              className="board-item__reason"
              title={
                approval === null
                  ? undefined
                  : t(`control.${approvalHintKey(approval)}`, { author: approval.author })
              }
              data-testid={`dashboard-orchestrator-reason-${idPart(repo.full_name)}-${String(issue.number)}`}
            >
              {t(`control.${reason}`)}
            </span>
          )}
          {issue.dependencies.length > 0 && (
            <span>{t("dashboard.orchDeps", { deps: issue.dependencies.join(", ") })}</span>
          )}
          {issue.cycle && (
            <span className="orch-issue__cycle" title={t("dashboard.orchCycleHint")}>
              {t("dashboard.orchCycle")}
            </span>
          )}
          {note !== null && (
            <span
              className={`board-item__lease${note.stale ? " board-item__lease--stale" : ""}`}
              data-testid={`dashboard-orchestrator-lease-${testRepo}-${n}`}
            >
              {note.text}
            </span>
          )}
        </span>
      </button>
      <div className="board-actions" role="group" aria-label={t("board.itemActions", { item })}>
        {running.has(key) && (
          <Button
            variant="secondary"
            className="board-terminal"
            title={t("dashboard.termOpenHint", { worker })}
            aria-label={t("dashboard.termOpenHint", { worker })}
            data-testid={`dashboard-orchestrator-terminal-${testRepo}-${n}`}
            onClick={() => {
              onTerminal({ key, label: item, title: issue.title });
            }}
          >
            <WorkingMark />
            {t("dashboard.termOpen")}
          </Button>
        )}
        {issue.readiness === "in-review" && issue.pull !== undefined && (
          <RowPull repo={repo} pull={issue.pull} control={control} target={`${testRepo}-${n}`} />
        )}
        {issue.readiness === "in-review" && issue.pull === undefined && (
          <button
            type="button"
            className="board-link"
            title={t("control.inReviewGateHint", { number: n })}
            aria-label={t("control.inReviewGateHint", { number: n })}
            data-testid={`dashboard-orchestrator-gate-${testRepo}-${n}`}
            onClick={onGate}
          >
            {t("control.inReviewGate")}
          </button>
        )}
        {/* Text actions first, so the icon pair forms one aligned column at the row's end. */}
        {steering.enabled && (
          <IssueSteering
            target={`${testRepo}-${n}`}
            issue={issue.number}
            workerActions={workerActions(
              running.has(key),
              steering.isHeld(key, steering.held.has(key)),
            )}
            boost={boostAction(issue, boosted)}
            phase={steering.phases.get(key)}
            onSteer={(action) => {
              steering.run(key, action, issueCommand(action, key, repo, issue));
            }}
            onDismiss={() => {
              steering.dismiss(key);
            }}
          />
        )}
        <ReleaseMemberChip
          account={repo.account_id}
          repo={repo.full_name}
          number={issue.number}
          title={releaseTitle ?? null}
          testId={`dashboard-orchestrator-release-title-${testRepo}-${n}`}
        />
        {release.enabled(repo.account_id, repo.full_name) && (
          <ReleaseToggle
            reason={release.reasonOf(repo.account_id, repo.full_name, issue.number)}
            item={item}
            testId={`dashboard-orchestrator-release-${testRepo}-${n}`}
            onChoose={() => {
              release.choose(repo.account_id, repo.full_name, issue.number);
            }}
          />
        )}
        <ShareActions
          url={issue.html_url}
          title={issue.title}
          source="board"
          testIdBase={["board", `${testRepo}-${n}`]}
        />
        <DiscussButton
          scope={{
            kind: "item",
            account: repo.account_id,
            repo: repo.full_name,
            number: issue.number,
          }}
          label={t("dashboard.orchDiscussItemHint", { item: `#${n}` })}
          testId={`dashboard-orchestrator-discuss-${testRepo}-${n}`}
        />
        <BoardSessionButton
          compact
          account={repo.account_id}
          repo={repo.full_name}
          issue={issue.number}
          agent={agent}
          testId={`dashboard-orchestrator-session-${testRepo}-${n}`}
        />
      </div>
    </li>
  );
}

/** What a repo section needs from the board. */
interface RepoContext {
  readonly running: ReadonlyMap<string, string>;
  readonly steering: Steering;
  readonly agent: SessionAgent;
  readonly isOpen: (id: string) => boolean;
  readonly onToggle: (id: string) => void;
  readonly onOpen: (repo: RepoModel, issue: IssueModel) => void;
  readonly onTerminal: (open: OpenTerminal) => void;
  readonly onGate: (repo: RepoModel) => void;
  readonly control: Control;
  readonly onRefresh: () => void;
  /** Epoch ms, for whether a lease still holds its issue. */
  readonly now: number;
  readonly release: BoardRelease;
  /** The "Done" group's actions (#1458). */
  readonly done: {
    readonly onOpen: (repo: RepoModel, item: DoneIssue) => void;
    readonly onMore: (key: string) => void;
    readonly onRetry: (key: string) => void;
  };
}

function GroupNode({
  node,
  repo,
  id,
  ctx,
}: {
  readonly node: BoardGroup;
  readonly repo: RepoModel;
  readonly id: string;
  readonly ctx: RepoContext;
}) {
  const open = ctx.isOpen(node.id);
  const panel = `board-group-${id}-${node.readiness}`;
  return (
    <div className="board-group">
      <h4 className="board-group__heading">
        <button
          type="button"
          className="board-disclosure board-disclosure--group"
          aria-expanded={open}
          aria-controls={panel}
          data-testid={`dashboard-orchestrator-group-toggle-${id}-${node.readiness}`}
          onClick={() => {
            ctx.onToggle(node.id);
          }}
        >
          <Caret open={open} />
          <span className={`orch-readiness orch-readiness--${node.readiness}`}>
            {t(READINESS_LABEL[node.readiness])}
          </span>
          <span className="board-count">{node.issues.length}</span>
        </button>
      </h4>
      {open && (
        <ul className="board-group__items" id={panel}>
          {node.issues.map((issue) => (
            <IssueRow
              key={issue.number}
              repo={repo}
              issue={issue}
              running={ctx.running}
              steering={ctx.steering}
              agent={ctx.agent}
              onOpen={() => {
                ctx.onOpen(repo, issue);
              }}
              onTerminal={ctx.onTerminal}
              onGate={() => {
                ctx.onGate(repo);
              }}
              control={ctx.control}
              now={ctx.now}
              release={ctx.release}
            />
          ))}
        </ul>
      )}
    </div>
  );
}

/**
 * One repository of the work subpage. `pinned`: the detail pane of the large window shows the
 * chosen repo always open, so its name is a plain heading there instead of a disclosure.
 */
function RepoNode({
  node,
  ctx,
  pinned = false,
}: {
  readonly node: BoardRepo;
  readonly ctx: RepoContext;
  readonly pinned?: boolean;
}) {
  const { repo, key } = node;
  const { showTab } = useRouter();
  const id = idPart(repo.full_name);
  const state = ctx.steering.overrides.repoState.get(key) ?? repo.state;
  // While everything is stopped a working repo says so instead of its own state or wait.
  const stopped = showsHalted(state, isHalted(useControlState()));
  const open = pinned || ctx.isOpen(node.id);
  const panel = `board-repo-${id}`;
  // Pause or resume right in the header (#337), the same switch as the sidebar's.
  const headAction = ctx.steering.enabled ? repoAction(state) : null;
  // Why an active repo shows no work (#337): it waits for ready issues, or its poll failed.
  const note = stopped
    ? null
    : activeStatus(state, repo.issues, repo.poll_error, repo.poll_problem);
  // The worker account cannot reach this repo: granting it access is the way out.
  const access = missingWorkerAccess(note);
  return (
    <section
      className="board-repo"
      aria-labelledby={`${panel}-name`}
      data-testid={`dashboard-orchestrator-repo-${id}`}
    >
      <div className="board-repo__head">
        <h3 className="board-repo__heading">
          {pinned ? (
            <span className="board-repo__pinned">
              <span className="board-repo__name" id={`${panel}-name`}>
                {repo.full_name}
              </span>
              <span className="board-count">{node.shown}</span>
            </span>
          ) : (
            <button
              type="button"
              className="board-disclosure board-disclosure--repo"
              aria-expanded={open}
              aria-controls={panel}
              data-testid={`dashboard-orchestrator-repo-toggle-${id}`}
              onClick={() => {
                ctx.onToggle(node.id);
              }}
            >
              <Caret open={open} />
              <span className="board-repo__name" id={`${panel}-name`}>
                {repo.full_name}
              </span>
              <span className="board-count">{node.shown}</span>
            </button>
          )}
        </h3>
        {stopped ? (
          <Chip tone="outline" data-testid={`dashboard-orchestrator-repo-halted-${id}`}>
            {t("halt.stateHalted")}
          </Chip>
        ) : note === null ? (
          <Chip tone={state === "active" ? "selected" : "outline"}>{t(STATE_LABEL[state])}</Chip>
        ) : (
          <span
            className="board-repo__status"
            role="status"
            data-kind={note.kind}
            data-testid={`dashboard-orchestrator-repo-status-${id}`}
          >
            <span className="board-repo__status-text">{activeStatusText(note)}</span>
            {note.kind === "blocked" && (
              <span data-testid={`dashboard-orchestrator-repo-blockade-reason-${id}`}>
                {blockadeSummary(note.blockade)}
              </span>
            )}
            {access !== null && (
              <GrantAccessButton
                problem={access}
                repo={repo.full_name}
                testId={`dashboard-orchestrator-repo-grant-${id}`}
              />
            )}
            {note.kind === "failed" && access === null && (
              <button
                type="button"
                className="board-repo__retry"
                aria-label={t("overview.pollRetryFor", { repo: repo.full_name })}
                title={t("overview.pollRetryHint")}
                data-testid={`dashboard-orchestrator-repo-retry-${id}`}
                onClick={() => {
                  retryRepoPoll().catch(() => {
                    // The next regular poll reads the repo anyway.
                  });
                }}
              >
                {t("overview.pollRetry")}
              </button>
            )}
            {note.kind === "blocked" && (
              <BlockadeActions
                account={repo.account_id}
                repo={repo.full_name}
                blockade={note.blockade}
                testId={`dashboard-orchestrator-repo-blockade-${id}`}
                className="board-repo__blockade"
              />
            )}
            {note.kind === "answers" && (
              <button
                type="button"
                className="board-repo__retry"
                aria-label={t("overview.answersOpenFor", { repo: repo.full_name })}
                data-testid={`dashboard-orchestrator-repo-answers-${id}`}
                onClick={() => {
                  showTab("questions");
                }}
              >
                {t("overview.answersOpen")}
              </button>
            )}
          </span>
        )}
        {headAction !== null && (
          <RepoSteeringButton
            target={`head-repo-${id}`}
            repo={repo.full_name}
            action={headAction}
            phase={ctx.steering.phases.get(key)}
            onSteer={function steer(next) {
              const back = next === "pause" ? "resume" : "pause";
              ctx.steering.run(
                key,
                next,
                () =>
                  next === "pause"
                    ? pauseRepo(repo.account_id, repo.full_name)
                    : resumeRepo(repo.account_id, repo.full_name),
                () => {
                  steer(back);
                  // The toast's button is gone: the focus goes back to the repo's switch.
                  document.getElementById(repoSteerId(`head-repo-${id}`))?.focus();
                },
              );
            }}
          />
        )}
        <span className="board-repo__counts">
          {readinessCounts(repo.issues).map(({ readiness, count }) => (
            <span key={readiness}>
              {count} {t(READINESS_LABEL[readiness])}
            </span>
          ))}
        </span>
        <div
          className="board-actions board-repo__actions"
          role="group"
          aria-label={t("board.repoActions", { repo: repo.full_name })}
        >
          <DiscussButton
            scope={{ kind: "repo", account: repo.account_id, repo: repo.full_name }}
            label={t("dashboard.orchDiscussRepoHint", { repo: repo.full_name })}
            testId={`dashboard-orchestrator-discuss-repo-${id}`}
          />
          <BoardSessionButton
            compact
            account={repo.account_id}
            repo={repo.full_name}
            agent={ctx.agent}
            testId={`dashboard-orchestrator-session-repo-${id}`}
          />
        </div>
      </div>
      {ctx.steering.enabled && (
        <RepoSteeringLine
          target={`head-repo-${id}`}
          phase={ctx.steering.phases.get(key)}
          onDismiss={() => {
            ctx.steering.dismiss(key);
          }}
        />
      )}
      {open && (
        <div className="board-repo__body" id={panel}>
          <FindingCards repo={repo} idPart={id} onChanged={ctx.onRefresh} />
          {node.groups.length === 0 && node.shown === 0 ? (
            <p className="board-repo__empty">{t("dashboard.orchNoIssues")}</p>
          ) : (
            node.groups.map((group) => (
              <GroupNode key={group.id} node={group} repo={repo} id={id} ctx={ctx} />
            ))
          )}
          {node.done !== null && (
            <DoneGroup
              node={node.done}
              repo={repo}
              id={id}
              open={ctx.isOpen(node.done.id)}
              now={ctx.now}
              onToggle={() => {
                if (node.done !== null) ctx.onToggle(node.done.id);
              }}
              onOpen={(item) => {
                ctx.done.onOpen(repo, item);
              }}
              onMore={() => {
                ctx.done.onMore(key);
              }}
              onRetry={() => {
                ctx.done.onRetry(key);
              }}
            />
          )}
        </div>
      )}
    </section>
  );
}

function FilterGroup({
  legend,
  field,
  options,
  chosen,
  onToggle,
}: {
  readonly legend: string;
  readonly field: "repo" | "state" | "label";
  readonly options: readonly { readonly value: string; readonly label: string }[];
  readonly chosen: readonly string[];
  readonly onToggle: (value: string) => void;
}) {
  if (options.length < 2 && chosen.length === 0) return null;
  return (
    <fieldset className="board-filter">
      <legend className="board-filter__legend">{legend}</legend>
      <div className="board-filter__chips">
        {options.map((option) => (
          <button
            key={option.value}
            type="button"
            className="board-filter__chip"
            aria-pressed={chosen.includes(option.value)}
            data-testid={`dashboard-orchestrator-filter-${field}-${idPart(option.value)}`}
            onClick={() => {
              onToggle(option.value);
            }}
          >
            {option.label}
          </button>
        ))}
      </div>
    </fieldset>
  );
}

/** The failing-checks toggle with its count; shown while some issue fails or it is on. */
function FailingFilter({
  count,
  chosen,
  onToggle,
}: {
  readonly count: number;
  readonly chosen: boolean;
  readonly onToggle: () => void;
}) {
  if (count === 0 && !chosen) return null;
  return (
    <fieldset className="board-filter">
      <legend className="board-filter__legend">{t("board.filterChecks")}</legend>
      <div className="board-filter__chips">
        <button
          type="button"
          className="board-filter__chip board-filter__chip--failing"
          aria-pressed={chosen}
          data-testid="dashboard-orchestrator-filter-failing"
          onClick={onToggle}
        >
          {t("board.filterFailing", { count })}
        </button>
      </div>
    </fieldset>
  );
}

const QUICK_TEXT: Readonly<Record<QuickView, MessageKey>> = {
  held: "board.quickHeld",
  failing: "kpi.checks",
  blocked: "dashboard.orchBlocked",
  stalled: "dashboard.orchStalled",
  next: "board.nowUpNext",
  done: "board.doneGroup",
};

/**
 * The quick filters of the Issues page (#933): one click to the views that ask something of the
 * user. A view shows only while it finds something or is on; a click on the one that is on shows
 * everything again.
 */
function QuickBar({
  filters,
  counts,
  onChange,
}: {
  readonly filters: BoardFilters;
  readonly counts: Readonly<Record<QuickView, number>>;
  readonly onChange: (next: BoardFilters) => void;
}) {
  const active = activeQuick(filters);
  const shown = QUICK_VIEWS.filter((view) => counts[view] > 0 || view === active);
  if (shown.length === 0) return null;
  return (
    <div
      className="board-quick"
      role="group"
      aria-label={t("board.quickLabel")}
      data-testid="dashboard-orchestrator-quick"
    >
      {shown.map((view) => (
        <button
          key={view}
          type="button"
          className={`board-quick__chip board-quick__chip--${view}`}
          aria-pressed={view === active}
          title={view === "done" ? t("board.quickDoneHint") : undefined}
          data-testid={`dashboard-orchestrator-quick-${view}`}
          onClick={() => {
            onChange(
              view === active
                ? {
                    ...emptyBoardFilters,
                    repos: filters.repos,
                    search: filters.search,
                    done: filters.done,
                  }
                : quickFilters(filters, view),
            );
          }}
        >
          <span className="board-quick__label">{t(QUICK_TEXT[view])}</span>
          <span className="board-quick__count">{counts[view]}</span>
        </button>
      ))}
    </div>
  );
}

function BoardToolbar({
  repos,
  filters,
  failing,
  board,
  quick,
  doneReading,
  onChange,
}: {
  readonly repos: readonly RepoModel[];
  readonly filters: BoardFilters;
  /** Done lists a done search or the quick filter needs are being read. */
  readonly doneReading: boolean;
  /** Keys of the issues whose pull request fails its checks. */
  readonly failing: ReadonlySet<string>;
  readonly board: Board;
  /** What each quick filter finds. */
  readonly quick: Readonly<Record<QuickView, number>>;
  readonly onChange: (next: BoardFilters) => void;
}) {
  // The filter panel always starts closed: it takes much room, and "Filter (n)" and the count
  // line already say which filters are on.
  const [open, setOpen] = useState(false);
  const options = boardFilterOptions(repos, filters, failing);
  const chosen = boardChosenCount(filters);
  return (
    <div className="board-toolbar">
      <div className="board-toolbar__row">
        <label className="board-search">
          <span className="visually-hidden">{t("board.search")}</span>
          <span className="board-search__icon" aria-hidden="true">
            <Icon name="search" />
          </span>
          <Input
            type="search"
            {...searchInputProps}
            className="board-search__input"
            placeholder={t("board.search")}
            value={filters.search}
            data-testid="dashboard-orchestrator-search"
            onChange={(event) => {
              onChange({ ...filters, search: event.target.value });
            }}
            onKeyDown={(event) => {
              if (event.key === "Escape" && filters.search !== "") {
                event.preventDefault();
                onChange({ ...filters, search: "" });
              }
            }}
          />
        </label>
        <button
          type="button"
          className="board-disclosure board-filters-toggle"
          aria-expanded={open}
          aria-controls="board-filters"
          data-testid="dashboard-orchestrator-filters-toggle"
          onClick={() => {
            setOpen((v) => !v);
          }}
        >
          <Caret open={open} />
          {chosen > 0 ? t("board.filtersActive", { count: chosen }) : t("board.filters")}
        </button>
        {/* Only where it changes something: while search or labels filter (or it is on). */}
        {(filters.done || filters.search.trim() !== "" || filters.labels.length > 0) &&
          !filters.doneWeek && (
            <button
              type="button"
              className="board-filter__chip board-done-toggle"
              aria-pressed={filters.done}
              title={t("board.doneIncludeHint")}
              data-testid="dashboard-orchestrator-filter-done"
              onClick={() => {
                onChange({ ...filters, done: !filters.done });
              }}
            >
              {t("board.doneInclude")}
            </button>
          )}
      </div>
      <QuickBar filters={filters} counts={quick} onChange={onChange} />
      {open && (
        <div
          className="board-filters"
          id="board-filters"
          data-testid="dashboard-orchestrator-filters"
        >
          <FilterGroup
            legend={t("board.filterRepo")}
            field="repo"
            options={options.repos.map((r) => ({ value: r.key, label: r.label }))}
            chosen={filters.repos}
            onToggle={(value) => {
              onChange(toggleBoardFilter(filters, "repos", value));
            }}
          />
          <FilterGroup
            legend={t("board.filterState")}
            field="state"
            options={options.states.map((s) => ({ value: s, label: t(READINESS_LABEL[s]) }))}
            chosen={filters.states}
            onToggle={(value) => {
              onChange(toggleBoardFilter(filters, "states", value));
            }}
          />
          <FilterGroup
            legend={t("board.filterLabel")}
            field="label"
            options={options.labels.map((l) => ({ value: l, label: l }))}
            chosen={filters.labels}
            onToggle={(value) => {
              onChange(toggleBoardFilter(filters, "labels", value));
            }}
          />
          <FailingFilter
            count={options.failing}
            chosen={filters.failing}
            onToggle={() => {
              onChange({ ...filters, failing: !filters.failing });
            }}
          />
        </div>
      )}
      {board.filtersActive && (
        <p className="board-toolbar__count" role="status">
          {filters.gated && (
            <span className="filter-chip board-failing-on">
              <span className="filter-chip__text">{t("board.quickHeld")}</span>
              <button
                type="button"
                className="filter-chip__remove"
                aria-label={t("dashSearch.chipRemove", { name: t("board.quickHeld") })}
                data-testid="dashboard-orchestrator-gated-remove"
                onClick={() => {
                  onChange({ ...filters, gated: false });
                }}
              >
                <span aria-hidden="true">×</span>
              </button>
            </span>
          )}
          {filters.failing && (
            <span className="filter-chip board-failing-on">
              <span className="filter-chip__text">{t("kpi.checks")}</span>
              <button
                type="button"
                className="filter-chip__remove"
                aria-label={t("dashSearch.chipRemove", { name: t("kpi.checks") })}
                data-testid="dashboard-orchestrator-failing-remove"
                onClick={() => {
                  onChange({ ...filters, failing: false });
                }}
              >
                <span aria-hidden="true">×</span>
              </button>
            </span>
          )}
          {filters.doneWeek && (
            <span className="filter-chip board-failing-on">
              <span className="filter-chip__text">{t("board.doneGroup")}</span>
              <button
                type="button"
                className="filter-chip__remove"
                aria-label={t("dashSearch.chipRemove", { name: t("board.doneGroup") })}
                data-testid="dashboard-orchestrator-done-remove"
                onClick={() => {
                  onChange({ ...filters, doneWeek: false });
                }}
              >
                <span aria-hidden="true">×</span>
              </button>
            </span>
          )}
          <span data-testid="dashboard-orchestrator-filters-count">
            {t("board.filteredMeta", { shown: board.shown, total: board.total })}
          </span>
          {doneReading && (
            <span data-testid="dashboard-orchestrator-done-reading">{t("board.doneLoading")}</span>
          )}
          <button
            type="button"
            className="board-link"
            data-testid="dashboard-orchestrator-filters-reset"
            onClick={() => {
              onChange(emptyBoardFilters);
            }}
          >
            {t("board.reset")}
          </button>
        </p>
      )}
    </div>
  );
}

/** The configured chat agent and whether it can start a session; read once per view. */
function useSessionAgent(): SessionAgent {
  const [agent, setAgent] = useState<SessionAgent>({
    availability: { ok: true },
    name: AGENT_NAME.claude_code,
  });
  useEffect(() => {
    let live = true;
    Promise.all([getSettings(), agentList()]).then(
      ([settings, list]) => {
        if (!live) return;
        const kind = stepAgent(settings.ai, "chat");
        setAgent({ availability: sessionAvailability(list, kind), name: AGENT_NAME[kind] });
      },
      () => {
        // Unknown stays "available": the core still refuses with a precise reason.
      },
    );
    return () => {
      live = false;
    };
  }, []);
  return agent;
}

/** A titled block of a subpage; its heading sits one level under the subpage heading. */
function PageSection({
  title,
  testId,
  children,
  meta,
}: {
  readonly title: string;
  readonly testId: string;
  readonly children: ReactNode;
  readonly meta?: ReactNode;
}) {
  const id = `${testId}-title`;
  return (
    <section className="board-page-section" aria-labelledby={id} data-testid={testId}>
      <SectionHeader title={title} id={id}>
        {meta}
      </SectionHeader>
      {children}
    </section>
  );
}

/**
 * The repositories of the work subpage. From the large window up list and detail side by side:
 * the repos with their counts on one side, the chosen one open on the other; below that the
 * collapsible tree.
 */
function WorkRepos({
  board,
  ctx,
  split,
  wide,
}: {
  readonly board: Board;
  readonly ctx: RepoContext;
  readonly split: boolean;
  readonly wide: boolean;
}) {
  const [chosen, setChosen] = useState<string | null>(null);
  // The sidebar's order (#1482) does not depend on a repo's state: pausing or resuming a repo
  // here moves it to no other place (#1109).
  const repos = board.repos;
  if (!split) {
    return (
      <div className="board-repos" data-testid="dashboard-orchestrator-repos">
        {repos.map((node) => (
          <RepoNode key={node.key} node={node} ctx={ctx} />
        ))}
      </div>
    );
  }
  const current = repos.find((node) => node.key === chosen) ?? repos[0];
  return (
    <div className="board-work-split" data-testid="dashboard-orchestrator-repos">
      <ListDetail
        testId="dashboard-orchestrator-work"
        widthId="boardWork"
        narrow
        wide={wide}
        list={
          <nav aria-label={t("board.filterRepo")} data-testid="dashboard-orchestrator-repo-nav">
            <ul className="board-work-list">
              {repos.map((node) => {
                const waiting = node.repo.issues.filter((i) =>
                  ["needs-human", "needs-approval", "needs-clarification"].includes(i.readiness),
                ).length;
                const selected = node.key === current?.key;
                return (
                  <li key={node.key}>
                    <button
                      type="button"
                      className="board-work-list__repo"
                      aria-current={selected ? "true" : undefined}
                      data-testid={`dashboard-orchestrator-work-repo-${idPart(node.repo.full_name)}`}
                      onClick={() => {
                        setChosen(node.key);
                      }}
                    >
                      <span className="board-work-list__name">{node.repo.full_name}</span>
                      {waiting > 0 && (
                        <span
                          className="board-work-list__waiting"
                          title={tp("board.workWaiting", waiting)}
                        >
                          <NeedsYouMark />
                          <span className="visually-hidden">
                            {tp("board.workWaiting", waiting)}
                          </span>
                        </span>
                      )}
                      <span className="board-count">{node.shown}</span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </nav>
        }
        detail={
          current === undefined ? null : (
            <div className="board-work-detail">
              <RepoNode key={current.key} node={current} ctx={ctx} pinned />
            </div>
          )
        }
      />
    </div>
  );
}

/** Every issue an agent works on, with its row actions: terminal, steering, sheet. */
function WorkerList({
  workers,
  ctx,
  id,
}: {
  readonly workers: readonly BoardIssue[];
  readonly ctx: RepoContext;
  readonly id?: string;
}) {
  const idle = useIdleWorkersText();
  if (workers.length === 0) return <EmptyState>{idle}</EmptyState>;
  return (
    <ul
      className="board-group__items board-workers"
      id={id}
      data-testid={id ?? "dashboard-orchestrator-workers"}
    >
      {workers.map(({ key, repo, issue }) => (
        <IssueRow
          key={key}
          repo={repo}
          issue={issue}
          running={ctx.running}
          steering={ctx.steering}
          agent={ctx.agent}
          onOpen={() => {
            ctx.onOpen(repo, issue);
          }}
          onTerminal={ctx.onTerminal}
          onGate={() => {
            ctx.onGate(repo);
          }}
          control={ctx.control}
          now={ctx.now}
          release={ctx.release}
        />
      ))}
    </ul>
  );
}

const NO_REPOS: readonly RepoModel[] = [];

const LOADING: OrchestratorState = { kind: "loading" };

function OrchestratorView() {
  const [read, setRead] = useState<OrchestratorState>(LOADING);
  const control = useControl();
  const [mergePrefill, setMergePrefill] = useState<MergePrefill | null>(null);
  const [overrides, setOverrides] = useState<Overrides>(NO_OVERRIDES);
  const [issueNote, setIssueNote] = useState<string | null>(null);
  // Release changes from the board (spec 10) until the classifier's poll shows them.
  // `title` is the chosen release's version (`null`: the next one without a version, or none).
  const [releaseMarks, setReleaseMarks] = useState<
    ReadonlyMap<
      string,
      { readonly in: boolean; readonly at: number; readonly title: string | null }
    >
  >(() => new Map());
  const [releaseChoice, setReleaseChoice] = useState<{
    readonly account: string;
    readonly repo: string;
    readonly number: number;
  } | null>(null);

  const pages = useBoardPage("orchestrator");
  const { page } = pages;
  const { board: boardRoute, showTab, takeBoardFilter, navRequest } = useRouter();
  const { snapshots } = useSync();
  // List and detail side by side only where the content area itself has room for both (#1161).
  const { sizeClass, split } = useShellLayout();
  // Leases run out between polls too; the board follows the clock.
  const now = useNow();

  // A repo picked from an in-review row prefills the merge form only while the held merges show
  // (adjusting state while rendering).
  const [filters, setFilters] = useState<BoardFilters>(() =>
    parseBoardFilters(readStored(BOARD_FILTERS_KEY)),
  );
  if ((page !== "work" || !filters.gated) && mergePrefill !== null) setMergePrefill(null);
  // Only the latest request may set the state, so a slow earlier answer cannot undo a newer one.
  const latestModel = useRef(0);
  const fetchModel = useCallback(() => {
    let live = true;
    latestModel.current += 1;
    const request = latestModel.current;
    // The timeout keeps "connecting" from hanging when the classifier does not answer (#337).
    // The stored states win: the read model learns a pause or switch-on only at its next poll.
    withTimeout(orchestratorReadModel())
      .then(async (read) => {
        const stored = await storedRepoStates(read.repos.map((r) => r.account_id));
        return { ...read, repos: withStoredStates(read.repos, stored) };
      })
      .then(
        (model) => {
          if (!live || request !== latestModel.current) return;
          noteReadModel(model);
          setRead(orchestratorState(model));
          setOverrides((current) => pruneOverrides(current, model.repos));
        },
        (err: unknown) => {
          if (live && request === latestModel.current) setRead(orchestratorErrorState(err));
        },
      );
    return () => {
      live = false;
    };
  }, []);

  useEffect(fetchModel, [fetchModel]);
  // While the start runs, services that are still coming up are asked again and the board says
  // "loading" meanwhile, not that they cannot be reached (#1692).
  const retrying =
    useRetryGrace(read.kind === "error" && retriedAtStart(read.reason) ? ["model"] : [], fetchModel)
      .size > 0;
  const state = retrying ? LOADING : read;
  // A repo paused or switched on in the sidebar or the settings shows its new state here too.
  useRepoWorkChanged(fetchModel);

  // A busy classifier (e.g. its long first poll after a restart) is asked again on its own.
  // Every busy or failed answer is a new state object, so each one schedules the next try.
  // The first poll is asked for the same way, until the classifier finished reading (#714); a
  // failure now and then, so its bar leaves once the services answer again (#1649).
  useEffect(() => {
    const wait = boardRetryMs(state);
    if (wait === null) return undefined;
    const timer = setTimeout(fetchModel, wait);
    return () => {
      clearTimeout(timer);
    };
  }, [state, fetchModel]);

  // With no repo to show, the classifier says whether its poll waits for keychain access (#714).
  const waiting = state.kind === "polling" || state.kind === "empty";
  const [approvals, setApprovals] = useState<readonly string[]>([]);
  useEffect(() => {
    if (!waiting) return undefined;
    let live = true;
    setupStatus().then(
      (status) => {
        if (live) setApprovals(status.classifier?.approvals_needed ?? []);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [waiting, state]);

  const [running, setRunning] = useState<ReadonlyMap<string, string>>(() => new Map());
  const [workerList, setWorkerList] = useState<readonly DispatcherWorker[]>([]);
  const [held, setHeld] = useState<ReadonlySet<string>>(() => new Set());
  // Whether a dispatcher answers: it puts orphans back into the queue by itself (#868).
  const [dispatcherRuns, setDispatcherRuns] = useState(false);
  // After a confirmed pause or continue the worker is taken as held or running until the polls
  // show it. The guess holds only while the polled state is still the one it was made against.
  const [heldGuess, setHeldGuess] = useState<
    ReadonlyMap<string, { readonly from: boolean; readonly held: boolean }>
  >(() => new Map());
  const [workersTick, setWorkersTick] = useState(0);
  const [phases, setPhases] = useState<ReadonlyMap<string, SteerPhase>>(() => new Map());
  const [directMode, setDirectMode] = useState(false);
  const timers = useRef(new Map<string, ReturnType<typeof setTimeout>>());

  // Done messages fade after a while; their timers end with the view.
  useEffect(() => {
    const pending = timers.current;
    return () => {
      for (const timer of pending.values()) clearTimeout(timer);
      pending.clear();
    };
  }, []);

  function setPhase(key: string, phase: SteerPhase | null) {
    clearTimeout(timers.current.get(key));
    timers.current.delete(key);
    setPhases((current) => {
      const next = new Map(current);
      if (phase === null) next.delete(key);
      else next.set(key, phase);
      return next;
    });
  }

  function run(
    key: string,
    action: SteerAction,
    command: () => Promise<Steered>,
    undo?: () => void,
  ) {
    setPhase(key, { kind: "pending", action });
    command().then(
      () => {
        setOverrides((current) => applySuccess(current, key, action));
        if (action === "hold" || action === "unhold")
          setHeldGuess((current) =>
            new Map(current).set(key, { from: action === "unhold", held: action === "hold" }),
          );
        setPhase(key, { kind: "done", action });
        // The sidebar and the toast follow a pause or resume made here (#337).
        if (action === "pause" || action === "resume") {
          const repo = key.slice(key.indexOf("/") + 1);
          announceRepoWork(repo, action === "pause" ? "pause" : "activate", undo);
        }
        timers.current.set(
          key,
          setTimeout(() => {
            setPhase(key, null);
          }, DONE_MS),
        );
        // The worker list and the read model show the effect; ask both again right away.
        setWorkersTick((tick) => tick + 1);
        fetchModel();
      },
      (err: unknown) => {
        const failure = steerFailure(err);
        if (failure.reason === "direct_mode") {
          setDirectMode(true);
          setPhase(key, null);
          return;
        }
        setPhase(key, { kind: "failed", action, failure });
        if (failure.reason === "invalid_state") fetchModel();
      },
    );
  }

  const steering: Steering = {
    enabled: !directMode,
    phases,
    overrides,
    run,
    dismiss: (key) => {
      setPhase(key, null);
    },
    held,
    isHeld: (key, observed) => {
      const guess = heldGuess.get(key);
      return guess?.from === observed ? guess.held : observed;
    },
  };
  const [terminal, setTerminal] = useState<(OpenTerminal & { worker: DispatcherWorker }) | null>(
    null,
  );
  function openTerminal(target: OpenTerminal) {
    const worker = workerList.find((entry) => entry.issue === target.key);
    if (worker) setTerminal({ ...target, worker });
  }
  // A session opened large on the sessions page is the whole page (#944).
  const [sessionOpen, setSessionOpen] = useState(false);
  const [sheet, setSheet] = useState<SheetTarget | null>(null);
  const agent = useSessionAgent();

  // Filters (above) and the remembered open/closed nodes outlive the view (and the app).
  const [toggled, setToggled] = useState<ReadonlySet<string>>(readToggled);
  // While filters are active, opening and closing is only for this search.
  const [searchToggled, setSearchToggled] = useState<ReadonlySet<string>>(() => new Set());

  const changeFilters = (next: BoardFilters) => {
    setFilters(next);
    setSearchToggled(new Set());
    writeStored(BOARD_FILTERS_KEY, JSON.stringify(next));
  };
  // A deep link's Work filter (the overview's checks tile, the "Stuck" counters) replaces the
  // filters in the same render (adjusting state while rendering); the toolbar remounts so its
  // panel opens on the new values. The router then forgets the link, so a later mount keeps the
  // user's own filters.
  const pendingFilter = boardRoute.filter;
  const [linked, setLinked] = useState(-1);
  const linkedFilters = pendingFilter === null ? null : workFilters(pendingFilter);
  if (linkedFilters !== null && linked !== boardRoute.request) {
    setLinked(boardRoute.request);
    setFilters(linkedFilters);
    setSearchToggled(new Set());
  }
  useEffect(() => {
    if (pendingFilter === null) return;
    const next = workFilters(pendingFilter);
    if (next !== null) writeStored(BOARD_FILTERS_KEY, JSON.stringify(next));
    takeBoardFilter();
  }, [pendingFilter, takeBoardFilter]);
  const filtering = boardFiltersActive(filters);
  // A done search or the quick filter opens the "Done" groups it fills (#1458).
  const isOpen = (id: string) =>
    nodeOpen(id, filtering ? searchToggled : toggled, doneSearched(filters));
  const onToggle = (id: string) => {
    if (filtering) {
      setSearchToggled((current) => toggleNode(current, id));
      return;
    }
    const next = toggleNode(toggled, id);
    setToggled(next);
    writeStored(BOARD_TOGGLED_KEY, JSON.stringify([...next]));
  };

  // Running workers, polled quietly while the board shows; stops where there is no dispatcher
  // socket (Windows).
  useEffect(() => {
    let live = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = () => {
      dispatcherWorkers().then(
        (reply) => {
          if (!live) return;
          setRunning(runningKeys(reply));
          const workers = reply.state === "running" ? reply.workers : [];
          setWorkerList(workers);
          setTerminal((open) => open && { ...open, worker: terminalWorker(open.worker, workers) });
          setHeld(heldKeys(reply));
          setDispatcherRuns(reply.state === "running");
          if (reply.state !== "unsupported") timer = setTimeout(poll, WORKER_POLL_MS);
        },
        () => {
          if (live) timer = setTimeout(poll, WORKER_POLL_MS);
        },
      );
    };
    poll();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [workersTick]);

  // The done issues (#1458): the week of the quick filter from the same activity as the
  // overview's "closed this week", the lists only where the board needs them.
  // The repos in the sidebar's order (#1482): groups, favourites and the chosen sort, live from
  // the shared workspace, so sorting the sidebar sorts the board as well.
  const workspace = useWorkspace();
  const { model: groups, repos: sidebarRepos } = workspace;
  const favorites = workspace.prefs.favorites;
  const readyRepos = state.kind === "ready" ? state.repos : NO_REPOS;
  const modelRepos = useMemo(
    () =>
      inSidebarOrder(
        readyRepos,
        (r) => ({ key: repoKey(r), accountId: r.account_id, fullName: r.full_name }),
        { groups, repos: sidebarRepos, favorites },
      ),
    [readyRepos, groups, sidebarRepos, favorites],
  );
  const scopeRepos = modelRepos
    .filter(
      (r) => filters.repos.length === 0 || filters.repos.includes(`${r.account_id}/${r.full_name}`),
    )
    .map((r) => ({ account: r.account_id, fullName: r.full_name }));
  const activity = useActivity(scopeRepos, state.kind === "ready" && page === "work", now);
  const weekStart = weekStartOf(activity.days);
  const closedWeek = countKpi(activity.load, "closedIssues");
  const [donePages, setDonePages] = useState<ReadonlyMap<string, number>>(() => new Map());
  const done = useDoneLists(
    page === "work" ? doneWants(modelRepos, filters, isOpen, donePages, weekStart) : [],
    now,
  );

  const retry = () => {
    setRead({ kind: "loading" });
    fetchModel();
  };

  if (terminal !== null) {
    return (
      <TerminalView
        key={terminalRunKey(terminal.worker)}
        issueKey={terminal.key}
        label={terminal.label}
        title={terminal.title}
        modelChoice={terminal.worker.model_choice}
        agent={terminal.worker.agent}
        autoFocus
        onClose={() => {
          setTerminal(null);
        }}
      />
    );
  }

  const repos = modelRepos;
  // Checks come from the synced pulls; the read model knows only which pull belongs to an issue.
  const failing = boardFailing(repos, snapshots).issues;
  const gated = gatedIssues(repos, control.state);
  const board = buildBoard(repos, filters, failing, gated, { lists: done.lists, weekStart });
  // Held merges of the chosen repositories, with those of no listed issue (the merge list shows them).
  const heldPulls = (control.state === null ? [] : gatedPulls(control.state, repos)).filter(
    (g) => filters.repos.length === 0 || filters.repos.includes(`${g.account}/${g.repo}`),
  );
  const quick = quickCounts(
    repos,
    filters,
    failing,
    heldPulls.length,
    closedWeek.state === "ready" ? closedWeek.week : 0,
  );
  const polled =
    state.kind === "ready" || state.kind === "empty" ? polledText(state.polledAt) : null;

  const openIssue = (repo: RepoModel, issue: IssueModel) => {
    setSheet({
      account: repo.account_id,
      repo: repo.full_name,
      number: issue.number,
      title: issue.title,
      url: issue.html_url,
      issue,
      release: null,
    });
  };
  const openRelease = ({ account, repo, item }: ReleaseOpen) => {
    const issue =
      repos
        .find((r) => r.account_id === account && r.full_name === repo)
        ?.issues.find((i) => i.number === item.number) ?? null;
    setSheet({
      account,
      repo,
      number: item.number,
      title: item.title,
      url: item.html_url,
      issue,
      release: item,
    });
  };

  const repoOf = (account: string, name: string) =>
    repos.find((r) => r.account_id === account && r.full_name === name);
  const issueOf = (account: string, name: string, number: number) =>
    repoOf(account, name)?.issues.find((i) => i.number === number);
  const boardRelease: BoardRelease = {
    reasonOf: (account, name, number) => {
      const mark = releaseMarks.get(workerKey(account, name, number));
      const reason = issueOf(account, name, number)?.release;
      if (mark === undefined || now - mark.at > PENDING_MS) return reason;
      if (mark.in) return reason ?? "label";
      return reason === "label" || reason === "milestone" ? undefined : reason;
    },
    titleOf: (account, name, number) => {
      const mark = releaseMarks.get(workerKey(account, name, number));
      // Only a member has a release: its milestone decides (#1530), never what it pulls along.
      const repo = repoOf(account, name);
      const issue = issueOf(account, name, number);
      const title =
        repo === undefined || issue === undefined ? undefined : memberRelease(repo, issue)?.title;
      if (mark === undefined || now - mark.at > PENDING_MS) return title;
      return mark.title ?? undefined;
    },
    choose: (account, name, number) => {
      setReleaseChoice({ account, repo: name, number });
    },
    enabled: (account, name) => repoOf(account, name)?.release?.enabled !== false,
  };

  const ctx: RepoContext = {
    release: boardRelease,
    running,
    steering,
    agent,
    isOpen,
    onToggle,
    onOpen: openIssue,
    onTerminal: openTerminal,
    // An in-review row without a known pull request: the held merges with the form for its repo.
    onGate: (repo) => {
      setMergePrefill((current) => ({
        account: repo.account_id,
        repo: repo.full_name,
        nonce: (current?.nonce ?? 0) + 1,
      }));
      if (!filters.gated) changeFilters(quickFilters(filters, "held"));
    },
    control,
    onRefresh: fetchModel,
    now,
    done: {
      onOpen: (repo, item) => {
        setSheet({
          account: repo.account_id,
          repo: repo.full_name,
          number: item.number,
          title: item.title,
          url: item.html_url,
          issue: null,
          release: null,
        });
      },
      onMore: (key) => {
        const read = done.lists.get(key)?.list?.pages ?? 0;
        setDonePages((current) => new Map(current).set(key, read + 1));
      },
      onRetry: done.retry,
    },
  };
  const sheetKey = sheet === null ? null : workerKey(sheet.account, sheet.repo, sheet.number);
  const workers = boardWorkers(repos, running, now);
  // Held on a known other machine: work, but no tile here (#337).
  const elsewhere = workers.working.filter((w) => !w.live);
  // The read model's own states: what the subpages built on it show instead of their content.
  const modelNotice = (
    <>
      {state.kind === "loading" && (
        <p className="orch-status" role="status" data-testid="dashboard-orchestrator-loading">
          {t("dashboard.orchLoading")}
        </p>
      )}
      {state.kind === "busy" && (
        <div className="orch-busy" data-testid="dashboard-orchestrator-busy">
          <p className="orch-status" role="status">
            {t("dashboard.orchBusy")}
          </p>
          <p className="orch-status">{t("dashboard.orchBusyHint")}</p>
          <Button
            variant="secondary"
            data-testid="dashboard-orchestrator-busy-retry"
            onClick={retry}
          >
            {t("dashboard.orchRetry")}
          </Button>
        </div>
      )}
      {(state.kind === "polling" || state.kind === "empty") && (
        <BoardWaitNotice wait={boardWait(state, approvals)} />
      )}
    </>
  );

  let content: ReactNode;
  switch (page) {
    case "work":
      content = (
        <>
          {state.kind === "ready" && (
            <BoardToolbar
              key={linked}
              repos={repos}
              filters={filters}
              failing={failing}
              board={board}
              quick={quick}
              doneReading={done.loading && doneSearched(filters)}
              onChange={changeFilters}
            />
          )}
          {modelNotice}
          {/* Held merges (#933, formerly "Control"): every held or vetoed pull request with its
              release, also those of no listed issue, and the form to hold one more. */}
          {state.kind === "ready" && filters.gated && (
            <PageSection
              title={t("control.mergeTitle")}
              testId="dashboard-orchestrator-held"
              meta={
                <HelpLink
                  target={{ topic: "merge", section: "control" }}
                  about={t("control.mergeTitle")}
                  testId="dashboard-orchestrator-merge-help"
                />
              }
            >
              <MergeControl control={control} repos={repos} prefill={mergePrefill} />
            </PageSection>
          )}
          {state.kind === "ready" && board.empty && !filters.gated && (
            <div className="board-no-match" data-testid="dashboard-orchestrator-no-match">
              <EmptyState>{t("board.noMatch")}</EmptyState>
              <Button
                variant="secondary"
                data-testid="dashboard-orchestrator-clear-filters"
                onClick={() => {
                  changeFilters(emptyBoardFilters);
                }}
              >
                {t("board.reset")}
              </Button>
            </div>
          )}
          {state.kind === "ready" && !board.empty && (
            <WorkRepos board={board} ctx={ctx} split={split} wide={sizeClass === "wide"} />
          )}
        </>
      );
      break;
    case "release":
      content = (
        <div data-testid="dashboard-orchestrator-release">
          <ReleasePanel
            onOpen={openRelease}
            issuesOf={(key) => {
              if (state.kind !== "ready") return null;
              return repos.find((r) => `${r.account_id}/${r.full_name}` === key)?.issues ?? [];
            }}
            modelRepos={repos}
            workers={workerList}
            snapshots={snapshots}
            controlState={control.state}
            onPolled={(polledAt) => {
              if (boardBehind(state, polledAt)) fetchModel();
            }}
            viewFailure={
              state.kind === "error"
                ? state.reason
                : state.kind === "busy" || state.kind === "polling"
                  ? "busy"
                  : null
            }
          />
        </div>
      );
      break;
    case "sessions":
      // Every repository's sessions as tiles beside the shared queue (#880).
      content = (
        <>
          <RepoSessions
            scope={null}
            readModel={repos}
            now={now}
            actions={(tile) => <WorkerSteering tile={tile} steering={steering} />}
            onZoom={setSessionOpen}
            resetRequest={navRequest}
            loading={state.kind === "loading" || state.kind === "busy" || state.kind === "polling"}
          />
          {!sessionOpen && state.kind === "ready" && elsewhere.length > 0 && (
            <PageSection
              title={t("board.elsewhereTitle")}
              testId="dashboard-orchestrator-elsewhere"
            >
              <WorkerList workers={elsewhere} ctx={ctx} />
            </PageSection>
          )}
          {!sessionOpen && state.kind === "ready" && (
            <OrphanPanel
              orphans={orphansNeedingYou(workers.orphans, dispatcherRuns)}
              onOpen={openIssue}
            />
          )}
        </>
      );
      break;
    case "distribution":
      content = <DistributionView />;
      break;
    case "now":
    case "pulls":
      // Direct-mode pages; the router never shows them here (shownBoardPage).
      content = null;
  }

  // An open session gets the height for its terminal (#1061): the page hint and the polling time
  // above it give way while it is zoomed, the heading and the way back stay.
  const sessionZoomed = page === "sessions" && sessionOpen;

  return (
    <div className="dashboard-view" data-testid="dashboard-orchestrator" data-page={page}>
      <BoardNav state={pages} counts={{ sessions: running.size }} />
      <ViewHeader
        className="dash-head"
        testId="dashboard-orchestrator-headline"
        title={t(BOARD_PAGE_LABEL[page])}
        headingRef={pages.heading}
        subtitle={sessionZoomed ? null : t(BOARD_PAGE_HINT[page])}
        meta={page === "release" || page === "distribution" || sessionZoomed ? null : polled}
        metaTestId="dashboard-orchestrator-polled"
      >
        <HelpLink
          // The release page has a topic of its own (#1139); the other pages are board sections.
          target={
            page === "release"
              ? { topic: "releases" }
              : { topic: TAB_TOPICS.dashboard, section: page }
          }
          about={t(BOARD_PAGE_LABEL[page])}
          testId="dashboard-orchestrator-help"
        />
      </ViewHeader>
      {directMode && (
        <p
          className="orch-steer-off"
          role="status"
          data-testid="dashboard-orchestrator-steering-off"
        >
          {t("dashboard.steerOff")}
        </p>
      )}
      <p className="orch-status" role="status" data-testid="dashboard-orchestrator-issue-note">
        {issueNote ?? ""}
      </p>
      {/* The cause concerns the whole view, so it shows once above the subpage (#337). */}
      {state.kind === "error" && (
        <div className="orch-error orch-error--view">
          <ErrorBar
            testId="dashboard-orchestrator-error"
            message={t(FAILURE_TEXT[state.reason])}
            actionLabel={t("dashboard.orchRetry")}
            onAction={retry}
          />
          <p className="orch-status">{t("dashboard.orchErrorHint")}</p>
        </div>
      )}
      <div className={`board-page board-page--${page}`}>
        {/* What only the user can fix, from every repo (#885); the status page offers the same step per part. */}
        <Attention account={null} testId="dashboard-attention" />
        {/* A token the services cannot read stops all work: shown on every page (#933). */}
        <TokenAccessStatus testId="dashboard-orchestrator-token" show="problems" />
        {content}
      </div>
      {sheet !== null && (
        <BoardSheet
          key={`${sheet.account}/${sheet.repo}#${String(sheet.number)}`}
          target={sheet}
          agent={agent}
          running={sheetKey !== null && running.has(sheetKey)}
          worker={
            sheet.issue === null
              ? null
              : workerNote(sheet.issue, sheetKey === null ? undefined : running.get(sheetKey), now)
          }
          onTerminal={() => {
            setSheet(null);
            openTerminal({
              key: sheetKey ?? "",
              label: `${sheet.repo} #${String(sheet.number)}`,
              title: sheet.title,
            });
          }}
          onClose={() => {
            setSheet(null);
          }}
          plan={boardRelease}
          onApprovals={() => {
            setSheet(null);
            showTab("questions");
          }}
        />
      )}
      {releaseChoice !== null &&
        (() => {
          const { account, repo, number } = releaseChoice;
          const key = workerKey(account, repo, number);
          const item = `${repo} #${String(number)}`;
          const reason = boardRelease.reasonOf(account, repo, number);
          return (
            <ReleaseChoiceDialog
              target={{
                key: `${account}/${repo}`,
                accountId: account,
                fullName: repo,
                number,
                item,
                title: boardRelease.titleOf(account, repo, number),
                inNext: reason !== undefined,
                dependency: reason === "dependency",
              }}
              releases={repoOf(account, repo)?.release?.releases ?? []}
              nextItems={repoOf(account, repo)?.release?.items ?? []}
              onDone={({ option }) => {
                setReleaseChoice(null);
                setReleaseMarks((m) =>
                  new Map(m).set(key, {
                    in: option.next,
                    at: Date.now(),
                    title: option.title,
                  }),
                );
                setIssueNote(
                  option.key === "none"
                    ? t("releasePlan.removed", { item })
                    : option.title === null
                      ? t("releasePlan.boardAdded", { item })
                      : t("releasePlan.moved", { item, title: option.title }),
                );
              }}
              onClose={() => {
                setReleaseChoice(null);
              }}
            />
          );
        })()}
    </div>
  );
}

/** The main view for the chosen app mode; an empty, busy frame until the settings are read. */
export function DashboardEntry() {
  const [mode, setMode] = useState<"direct" | "orchestrator" | null>(null);
  useEffect(() => {
    let live = true;
    getSettings().then(
      (settings) => {
        if (live) setMode(settings.app_mode ?? "direct");
      },
      () => {
        if (live) setMode("direct");
      },
    );
    return () => {
      live = false;
    };
  }, []);
  if (mode === null) return <div className="dashboard-view" aria-busy="true" />;
  return mode === "orchestrator" ? <OrchestratorView /> : <DashboardView />;
}
