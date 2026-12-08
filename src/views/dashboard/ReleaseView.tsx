// Release planning (#310), a section of the board since #518: per repo with planning on, how far
// the next release is and which issues belong to it and why. Fetched when the section opens,
// quietly again every half minute and on demand; a failed refresh keeps the last picture. Every
// request ends: a classifier that is busy (long first poll) shows as such and is asked again
// soon (#337).
//
// The repos form one keyboard tree (#337): sidebar group → repo, whose row carries its next
// release as one element (#1499: version, due date, a menu to edit, close or remove it and to
// choose what the autopilot works on), the open work, a slim progress bar and done/total → its open items; finished items wait behind
// one "N erledigt" node and repos without release work behind one "N ohne Release" node. Which
// nodes are open is remembered on this device.
//
// Planning happens here too (spec 10): "Issues hinzufügen" per repo, "Release abschließen" once
// everything is done and "Benennen" for the milestone. Changes show at once; the classifier's next
// poll confirms them.
//
// Release management by hand (rule 6): the later releases of a repo as their own nodes with their
// issues, "Neues Release" per repo (a milestone named from the version suggestion) and "Release
// ändern" per item (another release, or none). With it come (rules 9 to 11) "Release abschließen"
// with the plan of the automation steps, a row per release run that is not done yet, the release
// settings and the release session; on the rows only what asks for the person (a run that is
// stuck, a session that runs, suggestions of the rules), the rest on hover.

import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import {
  editRelease,
  releaseStatus,
  removeRelease,
  setReleaseFocus,
  type ReleaseCutOutcome,
  type ReleaseRemovePreview,
  type ReleaseRemoveProgress,
  type ReleaseRemoveRequest,
} from "../../core/api";
import type { RepoState } from "../../core/api";
import {
  announceRepoNote,
  announceRepoPoll,
  announceRepoWork,
  storedRepoStates,
  switchRepoWork,
  useRepoWorkChanged,
} from "../../state/repoWork";
import {
  nextAfter,
  pausedAfter,
  runEnded,
  runStatuses,
  type PausedAfter,
  type RunStatuses,
} from "./releaseAfter";
import { WorkingMark } from "../../ui/WorkingMark";
import {
  endWork,
  removalFailedText,
  startWork,
  stepWork,
  removedOverlay,
  reopenedOverlay,
  workText,
  type RowWork,
} from "./releaseWork";
import { blockerHint, bringBlocker, isMember, lateBlockers, plannedRanks } from "./releaseMembers";
import { readReveal } from "./releaseReveal";
import { ownSessionList, type OwnSession } from "../../core/agentSession";
import {
  activeRuns,
  currentStep,
  releaseRuns,
  takenStep,
  type ReleaseRun,
} from "../../core/releaseRun";
import { useRouter } from "../../state/router";
import { rememberReleases } from "../../state/releaseMemory";
import { useEarlierReleases, useNow } from "../../state/sync";
import { useRetryGrace } from "../../state/useRetryGrace";
import { announceStarted } from "../agentSession/ownSessionModel";
import {
  ReleaseCompleteDialog,
  ReleaseRunDialog,
  ReleaseSessionDialog,
  stepName,
  type ReleaseRef,
} from "./ReleaseRunDialogs";
import { ReleaseRemoveDialog, refusalText, removalNote } from "./ReleaseRemoveDialog";
import { ReleaseSettingsDialog } from "./ReleaseSettings";
import { ReleaseSuggestionsDialog } from "./ReleaseSuggestions";
import {
  releaseSuggestions,
  suggestionsOf,
  type RepoSuggestions,
  type RuleSuggestion,
} from "../../core/releaseSetup";

import { useWorkspace } from "../sidebar/workspace";
import { priorityOf } from "../../core/priority";
import { priorityKey, usePendingLabels, usePriorityNames } from "../../state/priority";
import { PriorityActions, priorityStepOf, takePriorityStep } from "../overview/PriorityActions";
import { useReleaseBatch, type TreeBatch } from "./ReleaseBatchBar";
import { batchKey, isEditable, sortItems } from "./releaseBatch";
import type {
  ClosedRelease,
  ControlState,
  DispatcherWorker,
  IssueModel,
  PassProgress,
  PlannedRelease,
  PullStatus,
  ReleaseFocusChoice,
  ReleaseItem,
  ReleaseItemState,
  ReleaseReason,
  RepoModel,
  SnapshotEvent,
} from "../../core/types";
import { useClassifierPass } from "../../state/classifierPassStore";
import { isHalted, useControlState } from "../../state/halt";
import { useDispatcherStatus } from "../shell/useDispatcherStatus";
import { useTriageStatus } from "../shell/useTriageStatus";
import { useStatusAccess } from "../status/statusAccess";
import { gateOf, pullKey } from "./control";
import {
  releaseBackground,
  releaseItemStatus,
  repoQueuePositions,
  type ReleaseBackground,
  type ReleaseItemReason,
} from "./releaseActivity";
import { formatDateTime, formatEarlier, formatPercent, t, tp, type MessageKey } from "../../i18n";
import { LoadLine } from "../shell/LoadLine";
import { EmptyState } from "../../ui/EmptyState";
import { ErrorBar } from "../../ui/ErrorBar";
import { Notice } from "../../ui/Notice";
import {
  ORCH_BUSY_RETRY_MS,
  retriedAtStart,
  withTimeout,
  type OrchestratorFailure,
} from "./orchestrator";
import { idPart } from "./boardModel";
import {
  isDone,
  openOutside,
  releaseProgress,
  releaseFailure,
  releaseNotice,
  releaseViewState,
  shownReleases,
  type ReleaseRepoView,
  type ReleaseViewState,
} from "./release";
import {
  buildReleaseTree,
  laterReleases,
  parseReleaseOpen,
  RELEASE_OPEN_KEY,
  releaseClosedItemNode,
  releaseClosedNode,
  releaseDoneNode,
  releaseNodeOpen,
  releaseRepoNode,
  repoBranches,
  setReleaseOpen,
  withLoose,
  entryNodes,
  itemEntries,
  treeKeyStep,
  type ItemEntry,
  type LooseBranch,
  type ReleaseBranch,
  type ReleaseOpenState,
  type ReleaseNode,
  type ReleaseSection,
  type ReleaseTree,
  type TreeKeyNode,
} from "./releaseTree";
import { Button } from "../../ui/Button";
import { Icon, type IconName } from "../../ui/Icon";
import { ShareActions } from "../../ui/ShareActions";
import { projectUrl } from "../../core/buildConfig";
import { copyText } from "../../core/share";
import { MilestoneLine } from "./MilestoneLine";
import { editWarningText, ReleaseEditDialog } from "./ReleaseEditDialog";
import { FocusMenu, MoreMenu, releaseEntries } from "./ReleaseMenu";
import {
  chipParts,
  dueState,
  isoDay,
  overlayKey,
  runOverlays,
  withFocus,
  type FocusOverlay,
  shortDate,
  withOverlays,
  type ReleaseOverlay,
} from "./releaseChip";
import { formatReleaseSummary, hasReleaseSummary } from "./releaseSummary";
import { forecastPart, type ForecastPart } from "./releaseForecast";
import { repoPulse, type RepoPulseModel } from "./releasePulse";
import { canCut, progressSegments } from "./releaseEdit";
import { blockedText, focusNote, focusRowLine, focusShort } from "./releaseFocus";
import {
  clearPending,
  dropPending,
  movePending,
  NO_PENDING,
  pendingTarget,
  savedPending,
  settlePending,
  withPending,
  type PendingTarget,
  type ReleasePending,
} from "./releasePending";
import { ReleaseAddDialog } from "./ReleaseAddDialog";
import {
  ReleaseChoiceDialog,
  ReleaseCutDialog,
  ReleaseNameDialog,
  type ReleaseChosen,
  type ReleaseTarget,
} from "./ReleaseDialogs";
import "./OrchestratorView.css";
import "./ReleaseView.css";

export const RELEASE_STATE_LABEL: Readonly<Record<ReleaseItemState, MessageKey>> = {
  open: "dashboard.releaseStateOpen",
  "in-progress": "dashboard.releaseStateInProgress",
  merged: "dashboard.releaseStateMerged",
  closed: "dashboard.releaseStateClosed",
};

export const RELEASE_REASON_LABEL: Readonly<Record<ReleaseReason, MessageKey>> = {
  milestone: "dashboard.releaseReasonMilestone",
  label: "dashboard.releaseReasonLabel",
  priority: "dashboard.releaseReasonPriority",
  dependency: "dashboard.releaseReasonDependency",
};

const REASON_HINT: Readonly<Record<ReleaseReason, MessageKey>> = {
  milestone: "dashboard.releaseReasonMilestoneHint",
  label: "dashboard.releaseReasonLabelHint",
  priority: "dashboard.releaseReasonPriorityHint",
  dependency: "dashboard.releaseReasonDependencyHint",
};

const FAILURE_TEXT: Readonly<Record<OrchestratorFailure, MessageKey>> = {
  cli_missing: "dashboard.orchCliMissing",
  start_failed: "dashboard.orchStartFailed",
  services_off: "dashboard.orchServicesOff",
  unreachable: "dashboard.orchUnreachable",
  protocol: "dashboard.orchProtocol",
  busy: "dashboard.orchBusy",
  unknown: "dashboard.orchUnknown",
};

/** How often the open view asks again; the classifier itself polls the forges. */
const REFRESH_MS = 30_000;
/** While a release run goes on, its row is read this often. */
const RUN_POLL_MS = 3000;
/** A run that finished keeps its row this long, so the person sees it end. */
const RUN_DONE_MS = 10 * 60_000;
/** After a run ended, the report is read again this much later: the classifier's poll runs. */
const RUN_END_READ_MS = 2000;

/** What "Release abschließen" offers for the autopilot of a repo in `state` (stored). */
function autopilotOf(state: RepoState | undefined): "active" | "paused" | null {
  return state === "active" || state === "paused" ? state : null;
}

function polledText(polledAt: string | null): string {
  const ms = polledAt === null ? Number.NaN : Date.parse(polledAt);
  return Number.isNaN(ms)
    ? t("dashboard.orchPolling")
    : t("dashboard.orchPolled", { time: formatDateTime(ms) });
}

/** A release item the board's sheet should show. */
export interface ReleaseOpen {
  readonly account: string;
  readonly repo: string;
  readonly item: ReleaseItem;
}

function readOpenState(): ReleaseOpenState {
  try {
    return parseReleaseOpen(localStorage.getItem(RELEASE_OPEN_KEY));
  } catch {
    return {};
  }
}

function writeOpenState(state: ReleaseOpenState): void {
  try {
    localStorage.setItem(RELEASE_OPEN_KEY, JSON.stringify(state));
  } catch {
    // Private mode or full storage: the tree still works, it only forgets.
  }
}

/** Where a row of the tree is listed: a later release, the next one (`null`), or in none. */
type ItemHome = PlannedRelease | null | "none";

/** What every node needs from the tree. */
interface TreeContext {
  readonly isOpen: (id: string) => boolean;
  readonly toggle: (id: string) => void;
  /** The one node in the tab order (roving tab stop). */
  readonly tabStop: string | null;
  readonly onOpen: (open: ReleaseOpen) => void;
  /** The account's label, as the sidebar shows it next to an owner. */
  readonly accountName: (account: string) => string;
  /** Planning actions of the panel (spec 10); `release` preselects a later release (#1683). */
  readonly onAdd: (repo: ReleaseRepoView, release?: number) => void;
  /** The plain "Release abschließen" of a next release that has no version yet. */
  readonly onCut: (repo: ReleaseRepoView) => void;
  readonly onName: (repo: ReleaseRepoView) => void;
  /** The autopilot's release focus of a repo chosen (#1442), with the chosen text. */
  readonly onFocus: (repo: ReleaseRepoView, choice: ReleaseFocusChoice, label: string) => void;
  /** What runs on a release row now (#1512), `null` when nothing does. */
  readonly workOf: (repo: ReleaseRepoView, release: number) => RowWork | null;
  /** The repo's autopilot choice is being saved (#1512). */
  readonly focusSaving: (repo: ReleaseRepoView) => boolean;
  /**
   * The completed release after which the repo's autopilot was paused ("Danach: Autopilot
   * anhalten"), while it is; `busy` while it is being switched on again.
   */
  readonly pausedOf: (repo: ReleaseRepoView) => (PausedAfter & { readonly busy: boolean }) | null;
  /** "Mit 1.6.0 starten": switches the paused autopilot of the repo on again. */
  readonly onStart: (repo: ReleaseRepoView) => void;
  /** Release management by hand (rule 6). */
  readonly manage: {
    readonly onCreate: (repo: ReleaseRepoView) => void;
    readonly onBring: (
      repo: ReleaseRepoView,
      number: number,
      release: PlannedRelease | null,
    ) => Promise<void>;
    readonly onMove: (repo: ReleaseRepoView, item: ReleaseItem, release: ItemHome) => void;
    /** "Release abschließen" with the plan of the steps (rules 9, 10). */
    readonly onComplete: (repo: ReleaseRepoView, release: ReleaseRef) => void;
    readonly onSession: (repo: ReleaseRepoView, release: ReleaseRef) => void;
    /** "Release entfernen …" (#1476). */
    readonly onRemove: (repo: ReleaseRepoView, release: ReleaseRef) => void;
    /** "Bearbeiten …" and "Datum verschieben" (#1499). */
    readonly onEdit: (repo: ReleaseRepoView, release: PlannedRelease, moveDate: boolean) => void;
    /** "Schließen …": the removal sheet set to closing. */
    readonly onCloseRelease: (repo: ReleaseRepoView, release: ReleaseRef) => void;
    /** "Wieder öffnen" of a release under "N abgeschlossen" (#1419). */
    readonly onReopenClosed: (repo: ReleaseRepoView, release: ClosedRelease) => void;
    readonly onSettings: (repo: ReleaseRepoView) => void;
    /** The running release session of a release, if any. */
    readonly sessionOf: (repo: ReleaseRepoView, release: number) => OwnSession | null;
    readonly onShowSession: (session: OwnSession) => void;
    /** The runs of the repo that are not done yet (or just done), newest first. */
    readonly runsOf: (repo: ReleaseRepoView) => readonly ReleaseRun[];
    readonly onRun: (run: ReleaseRun) => void;
    /** The waiting suggestions of the repo's rules (rule 5). */
    readonly suggestionsOf: (repo: ReleaseRepoView) => readonly RuleSuggestion[];
    readonly onSuggestions: (repo: ReleaseRepoView) => void;
  };
  /** Remounts the milestone lines after a change, so they read again. */
  readonly milestones: number;
  /** Live autopilot or waiting reason for one open or in-progress issue (#2412). */
  readonly statusOf?: (
    repo: ReleaseRepoView,
    item: ReleaseItem,
    hasShownBlockers: boolean,
  ) => ReleaseItemReason | null;
  /** Search, filter and selection (#1707). */
  readonly batch: TreeBatch;
}

/** One row of the tree; `children` is its group of child nodes, rendered only while open. */
function TreeRow({
  id,
  level,
  index,
  size,
  expanded,
  ctx,
  className,
  label,
  labelledBy,
  testId,
  onActivate,
  select,
  onKeyDown,
  row,
  children,
}: {
  readonly id: string;
  readonly level: number;
  /** 1-based position among its siblings. */
  readonly index: number;
  readonly size: number;
  /** `null` for a leaf. */
  readonly expanded: boolean | null;
  readonly ctx: TreeContext;
  readonly className: string;
  readonly label?: string | undefined;
  readonly labelledBy?: string | undefined;
  readonly testId?: string | undefined;
  readonly onActivate?: (() => void) | undefined;
  /** A selectable issue (#1707): whether it is selected and how a modified click selects it. */
  readonly select?:
    | {
        readonly key: string;
        readonly selected: boolean;
        readonly onSelect: (how: "toggle" | "range") => void;
      }
    | undefined;
  readonly onKeyDown?: ((event: KeyboardEvent<HTMLDivElement>) => void) | undefined;
  readonly row: ReactNode;
  readonly children?: ReactNode;
}) {
  const style = { "--release-level": String(level - 1) } as CSSProperties;
  return (
    <li role="none" className="release-node">
      <div
        role="treeitem"
        className={`release-row ${className}`}
        style={style}
        tabIndex={ctx.tabStop === id ? 0 : -1}
        aria-level={level}
        aria-posinset={index}
        aria-setsize={size}
        aria-expanded={expanded ?? undefined}
        aria-selected={select?.selected}
        aria-label={label}
        aria-labelledby={labelledBy}
        data-node={id}
        data-level={level}
        data-batch={select?.key}
        data-testid={testId}
        onKeyDown={onKeyDown}
        onClick={(event) => {
          // A button inside the row (share actions, #712) does its own thing, not the row's.
          if (
            event.target instanceof Element &&
            event.target.closest("button, select, label, input") !== null
          ) {
            return;
          }
          // Shift-click selects a range, Cmd/Ctrl-click one more issue (#1707).
          if (select !== undefined && (event.shiftKey || event.metaKey || event.ctrlKey)) {
            event.preventDefault();
            select.onSelect(event.shiftKey ? "range" : "toggle");
            return;
          }
          if (expanded === null) onActivate?.();
          else ctx.toggle(id);
        }}
      >
        {expanded !== null && (
          <span
            className={expanded ? "board-caret board-caret--open" : "board-caret"}
            aria-hidden="true"
          >
            <Icon name="chevron" />
          </span>
        )}
        {row}
      </div>
      {expanded === true && children !== undefined && (
        <ul role="group" className="release-group">
          {children}
        </ul>
      )}
    </li>
  );
}

/** The selectable issues of the tree around `from`, in the order they show (#1707). */
function batchOrder(from: Element): string[] {
  const tree = from.closest('[role="tree"]');
  if (tree === null) return [];
  return [...tree.querySelectorAll<HTMLElement>("[data-batch]")].map(
    (el) => el.dataset["batch"] ?? "",
  );
}

/** The places of a repo's release members (#2046), once per read of the report. */
const RANKS = new WeakMap<ReleaseRepoView, ReadonlyMap<number, number>>();

function ranksOf(repo: ReleaseRepoView): ReadonlyMap<number, number> {
  let ranks = RANKS.get(repo);
  if (ranks === undefined) {
    ranks = plannedRanks(repo.items, repo.releases ?? []);
    RANKS.set(repo, ranks);
  }
  return ranks;
}

/**
 * The place of a release in the repo's order: 0 for the next one, then the later ones; `null` for
 * one that is not open (a closed release).
 */
function rankIn(repo: ReleaseRepoView, release: ItemHome): number | null {
  if (release === "none") return null;
  if (release === null || release.next === true) return 0;
  const index = laterReleases(repo).findIndex((r) => r.id === release.id);
  return index < 0 ? null : index + 1;
}

function ItemNode({
  repo,
  repoId,
  item,
  release = null,
  level,
  index,
  size,
  ctx,
}: {
  readonly repo: ReleaseRepoView;
  readonly repoId: string;
  readonly item: ReleaseItem;
  /** Where the item is listed: a later release, `null` for the next one, or in none. */
  readonly release?: ItemHome;
  readonly level: number;
  readonly index: number;
  readonly size: number;
  readonly ctx: TreeContext;
}) {
  const n = String(item.number);
  const state = t(RELEASE_STATE_LABEL[item.state]);
  // Needed but not in the release (#1824: another repo, or taken out by hand): says whose it is
  // instead of a reason.
  const loose = release === "none";
  const pulled = !loose && !isMember(item);
  const reason = pulled
    ? item.via === undefined
      ? t("releaseMembers.pulledLoose")
      : item.repo !== undefined
        ? t("releaseMembers.foreignOf", { number: item.via, repo: item.repo })
        : t("releaseMembers.pulledOf", { number: item.via })
    : t(RELEASE_REASON_LABEL[item.reason]);
  const label = `${repo.fullName} #${n}`;
  // A blocker planned after this release or in none (#2046): the order cannot hold.
  const rank = pulled || loose || isDone(item.state) ? null : rankIn(repo, release);
  const late = rank === null ? [] : lateBlockers(item, rank, ranksOf(repo));
  const blockers = (item.blockers ?? []).filter((number) => !late.includes(number));
  const waits =
    blockers.length > 0
      ? t("releasePlan.waitsFor", { list: blockers.map((b) => `#${String(b)}`).join(", ") })
      : null;
  const hints = late.map((number) => {
    const rank = ranksOf(repo).get(number);
    const title =
      item.late_blockers?.[number] ??
      (rank === undefined ? null : (laterReleases(repo)[rank - 1]?.title ?? null));
    return { number, text: blockerHint(number, title) };
  });
  const liveStatus = ctx.statusOf?.(repo, item, blockers.length > 0 || hints.length > 0) ?? null;
  const [bringing, setBringing] = useState(false);
  // Search, priority and selection (#1707): only open work is edited.
  const { batch } = ctx;
  const key = batchKey(repo.key, item.number);
  const editable = isEditable(item);
  const selected = editable && batch.isSelected(key);
  const now = useNow();
  const labels = usePendingLabels(
    priorityKey(repo.accountId, repo.fullName, item.number),
    batch.labelsOf(repo, item),
    batch.names,
    now,
  );
  const priority = priorityOf(labels, batch.names);
  const priorityText = t("releasePick.priorityHint", { n: priority });
  const target = {
    account: repo.accountId,
    repo: repo.fullName,
    number: item.number,
    kind: "issue",
  } as const;
  return (
    <TreeRow
      id={`release-item:${repo.key}#${n}`}
      level={level}
      index={index}
      size={size}
      expanded={null}
      ctx={ctx}
      className={`release-row--item release-row--${item.state}${editable ? " priority-host" : ""}${selected ? " release-row--selected" : ""}`}
      label={`${item.title}, #${n}, ${state}${editable ? `, ${priorityText}` : ""}, ${loose ? t("releaseMenu.none") : reason}${waits === null ? "" : `, ${waits}`}${liveStatus === null ? "" : `, ${liveStatus.text}`}${hints.map((hint) => `, ${hint.text}`).join("")}. ${t("board.openItem", { item: label })}`}
      testId={`release-item-${repoId}-${n}`}
      onActivate={() => {
        ctx.onOpen({ account: repo.accountId, repo: repo.fullName, item });
      }}
      select={
        editable
          ? {
              key,
              selected,
              onSelect: (how) => {
                const row = document.querySelector(`[data-batch="${CSS.escape(key)}"]`);
                batch.onSelect(key, how, row === null ? [] : batchOrder(row));
              },
            }
          : undefined
      }
      onKeyDown={
        editable
          ? (event) => {
              if (event.target !== event.currentTarget) return;
              // Space selects (Enter opens), Shift+Space a range; "+" and "-" step the priority.
              if (event.key === " " && !event.metaKey && !event.ctrlKey && !event.altKey) {
                event.preventDefault();
                event.stopPropagation();
                batch.onSelect(
                  key,
                  event.shiftKey ? "range" : "toggle",
                  batchOrder(event.currentTarget),
                );
                return;
              }
              const step = priorityStepOf(event);
              if (step === null) return;
              event.preventDefault();
              event.stopPropagation();
              takePriorityStep(target, labels, step, batch.names);
            }
          : undefined
      }
      row={
        <>
          {editable ? (
            <input
              type="checkbox"
              className="release-row__select"
              checked={selected}
              readOnly
              tabIndex={-1}
              aria-hidden="true"
              title={t("releaseBatch.selectFor", { item: label })}
              onClick={(event) => {
                event.stopPropagation();
                batch.onSelect(
                  key,
                  event.shiftKey ? "range" : "toggle",
                  batchOrder(event.currentTarget),
                );
              }}
              data-testid={`release-select-${repoId}-${n}`}
            />
          ) : (
            <span className="release-row__select" aria-hidden="true" />
          )}
          <span className={`release-state release-state--${item.state}`}>{state}</span>
          <span className="release-row__main">
            <span className="release-row__title">
              <bdi>{item.title}</bdi>
            </span>
            {pulled && (
              <span
                className="release-row__pulled"
                data-testid={`release-pulled-of-${repoId}-${n}`}
              >
                {reason}
              </span>
            )}
            {waits !== null && (
              <span className="release-row__waits" data-testid={`release-waits-${repoId}-${n}`}>
                {waits}
              </span>
            )}
            {liveStatus !== null && (
              <span
                className={`release-row__status release-row__status--${liveStatus.tone}`}
                title={liveStatus.title ?? liveStatus.text}
                data-testid={`release-status-${repoId}-${n}`}
              >
                {liveStatus.text}
              </span>
            )}
            {release !== "none" &&
              hints.map(({ number, text }) => (
                <span key={number} className="release-row__late">
                  <span>{text}</span>
                  <button
                    type="button"
                    className="release__note-action"
                    disabled={bringing}
                    aria-label={`${t("releaseMembers.bring")} (#${String(number)})`}
                    data-testid={`release-bring-${repoId}-${n}-${String(number)}`}
                    onClick={() => {
                      setBringing(true);
                      void ctx.manage.onBring(repo, number, release).finally(() => {
                        setBringing(false);
                      });
                    }}
                  >
                    {t("releaseMembers.bring")}
                  </button>
                </span>
              ))}
          </span>
          <span className="release-row__number">#{n}</span>
          {editable ? (
            <span
              className={`release-row__priority release-row__priority--p${String(priority)}`}
              title={priorityText}
              aria-hidden="true"
              data-testid={`release-priority-${repoId}-${n}`}
            >
              P{priority}
            </span>
          ) : (
            <span className="release-row__priority" aria-hidden="true" />
          )}
          {editable ? (
            <PriorityActions
              target={target}
              labels={labels}
              names={batch.names}
              testId={`release-priority-step-${repoId}-${n}`}
            />
          ) : (
            <span className="release-row__steps" aria-hidden="true" />
          )}
          {/* In by its release milestone is the normal case: no tag, the reason stays in the
              accessible name. A pulled-in issue says whose it is below its title. */}
          {item.reason === "milestone" || pulled || loose ? (
            <span className="release-reason release-reason--milestone" aria-hidden="true" />
          ) : (
            <span
              className={`release-reason release-reason--${item.reason}`}
              title={t(REASON_HINT[item.reason])}
            >
              {reason}
            </span>
          )}
          <ShareActions
            url={item.html_url}
            title={item.title}
            source="release"
            testIdBase={["release", `${repoId}-${n}`]}
          />
          {pulled ? (
            <span className="release-row__remove" aria-hidden="true" />
          ) : item.reason !== "priority" ? (
            <button
              type="button"
              className="release-row__remove release-row__move"
              aria-label={t("releasePlan.moveFor", { item: label })}
              aria-haspopup="dialog"
              title={t("releasePlan.move")}
              onClick={() => {
                ctx.manage.onMove(repo, item, release);
              }}
              data-testid={`release-move-${repoId}-${n}`}
            >
              <Icon name="flag" />
            </button>
          ) : (
            <span className="release-row__remove" aria-hidden="true" />
          )}
        </>
      }
    />
  );
}

/**
 * The entries of a release's list as tree rows, numbered from `first` among `size` siblings; the
 * dependencies of a row follow it one level deeper.
 */
function EntryNodes({
  repo,
  repoId,
  entries,
  release,
  level,
  first,
  size,
  ctx,
}: {
  readonly repo: ReleaseRepoView;
  readonly repoId: string;
  readonly entries: readonly ItemEntry[];
  readonly release: ItemHome;
  readonly level: number;
  readonly first: number;
  readonly size: number;
  readonly ctx: TreeContext;
}) {
  // Each row, then its dependencies one level deeper (#1824).
  return entries.flatMap((entry, i) => [
    <ItemNode
      key={entry.item.number}
      repo={repo}
      repoId={repoId}
      item={entry.item}
      release={release}
      level={level}
      index={first + i}
      size={size}
      ctx={ctx}
    />,
    ...entry.children.map((child, c) => (
      <ItemNode
        key={child.number}
        repo={repo}
        repoId={repoId}
        item={child}
        release={release}
        level={level + 1}
        index={c + 1}
        size={entry.children.length}
        ctx={ctx}
      />
    )),
  ]);
}

/** "2 open · 1 in progress" of a list, or "All done" once nothing is left, or "No open issues". */
function openSummary(items: readonly ReleaseItem[]): string {
  const { counts, total } = releaseProgress(items);
  const parts: string[] = [];
  if (counts.open > 0) parts.push(tp("overview.sumOpen", counts.open));
  if (counts["in-progress"] > 0) {
    parts.push(t("overview.sumInProgress", { count: counts["in-progress"] }));
  }
  const outside = openOutside(items);
  if (outside > 0) parts.push(t("releaseMembers.outside", { count: outside }));
  if (parts.length > 0) return parts.join(" · ");
  return total > 0 ? t("board.releaseAllDone") : t("releaseMenu.empty");
}

/**
 * The items of a list the search and the filters leave (#1707), in the chosen order (#1716). The
 * state filter applies without a search too: by default only open work shows, done items only
 * once "Done" or "All" is chosen.
 */
function shownOf(
  repo: ReleaseRepoView,
  items: readonly ReleaseItem[],
  batch: TreeBatch,
): readonly ReleaseItem[] {
  return sortItems(
    items.filter((i) => batch.shows(repo, i)),
    batch.sort,
    (i) => batch.labelsOf(repo, i),
    batch.names,
  );
}

/**
 * The nodes a repo shows below it: with a search, only the releases and "Ohne Release" with a
 * match; the issues listed directly as the filters leave them.
 */
function branchesShown(repo: ReleaseRepoView, batch: TreeBatch) {
  const all = repoBranches(repo);
  if (!batch.narrowing) return all;
  const hits = (items: readonly ReleaseItem[]) => items.some((i) => batch.shows(repo, i));
  return {
    releases: all.releases.filter((b) => hits(b.items)),
    loose: all.loose !== null && hits(all.loose.items) ? all.loose : null,
    direct: all.direct,
  };
}

/** The closed releases the tree offers (#1419); none while a search narrows the tree. */
function closedShown(repo: ReleaseRepoView, batch: TreeBatch): readonly ClosedRelease[] {
  return batch.narrowing ? [] : (repo.closed ?? []);
}

/**
 * Whether the autopilot works on `branch` (a release, or "Ohne Release" for `null`): the release
 * it focuses, every node while it takes all issues, none while the releases cannot be read.
 */
function worksOn(repo: ReleaseRepoView, branch: ReleaseBranch | null): boolean {
  // Without autopilot nothing works on its own: no "aktiv" mark, no focus line.
  if (repo.autopilotOff === true) return false;
  const focus = repo.focus;
  if (focus === undefined) return branch?.next === true;
  if (focus.unknown === true) return false;
  if (!focus.active) return true;
  if (branch === null) return false;
  if (focus.release_id !== undefined) return branch.release?.id === focus.release_id;
  return branch.next && branch.release === null;
}

/**
 * The line under the release the focus holds (#1442): why nothing starts and how it goes on,
 * `null` while work can start.
 */
function focusLineOf(repo: ReleaseRepoView, branch: ReleaseBranch): string | null {
  if (repo.focus?.active !== true || !worksOn(repo, branch)) return null;
  return focusRowLine({
    focus: repo.focus,
    done: branch.next && canCut(repo),
    later: laterReleases(repo).find((r) => r.id !== branch.release?.id)?.title ?? null,
    blocked: blockedText(branch.items),
  });
}

/** The actions slot a node keeps for its running session, so its menus stand where the others'. */
function SessionSlot({
  repo,
  release,
  id,
  ctx,
}: {
  readonly repo: ReleaseRepoView;
  readonly release: PlannedRelease | null;
  readonly id: string;
  readonly ctx: TreeContext;
}) {
  const session = release === null ? null : ctx.manage.sessionOf(repo, release.id);
  if (session === null || release === null) {
    return <span className="release-row__slot" aria-hidden="true" />;
  }
  // The running release session stays visible: it is the person's own work (rule 11).
  return (
    <button
      type="button"
      className="release-session-chip"
      aria-label={t("releaseRun.sessionRunningFor", { title: release.title })}
      title={t("releaseRun.sessionRunning")}
      onClick={() => {
        ctx.manage.onShowSession(session);
      }}
      data-testid={`release-session-open-${id}`}
    >
      <Icon name="terminal" />
      <span className="release-session-chip__live" aria-hidden="true" />
    </button>
  );
}

/**
 * "▷" of a node: the repo's one autopilot choice; without autopilot an empty slot, so the menus
 * stand where the other rows' do.
 */
function FocusButton({
  repo,
  here,
  id,
  ctx,
}: {
  readonly repo: ReleaseRepoView;
  readonly here: boolean;
  readonly id: string;
  readonly ctx: TreeContext;
}) {
  if (repo.autopilotOff === true) return <span className="release-row__slot" aria-hidden="true" />;
  return (
    <FocusMenu
      releases={repo.releases ?? []}
      focus={repo.focus}
      here={here}
      saving={ctx.focusSaving(repo)}
      onFocus={(choice, label) => {
        ctx.onFocus(repo, choice, label);
      }}
      label={t("releaseFocus.labelFor", { repo: repo.fullName })}
      testId={`release-focus-${id}`}
    />
  );
}

/** The progress of a release: the slim bar and done/total, read out in words. */
function Progress({
  items,
  repo,
  title,
  ids,
  testId,
}: {
  readonly items: readonly ReleaseItem[];
  readonly repo: ReleaseRepoView;
  readonly title: string;
  readonly ids: string;
  readonly testId: string;
}) {
  const progress = releaseProgress(items);
  const segments = progressSegments(progress);
  const text = t("dashboard.releaseProgress", { done: progress.done, total: progress.total });
  return (
    <>
      <span
        className="release-progress"
        role="progressbar"
        aria-label={t("dashboard.releaseProgressLabel", { repo: `${repo.fullName} ${title}` })}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={progress.percent}
        aria-valuetext={text}
        data-testid={`release-progress-${testId}`}
      >
        <span
          className="release-progress__bar"
          style={{ inlineSize: `${String(segments.done)}%` }}
        />
        <span
          className="release-progress__bar release-progress__bar--working"
          style={{ inlineSize: `${String(segments.inProgress)}%` }}
        />
      </span>
      <span
        className="release-row__fraction"
        title={t("releaseMembers.countsHint")}
        data-testid={`release-progress-text-${testId}`}
      >
        <span aria-hidden="true">
          {progress.done}/{progress.total}
        </span>
        <span className="visually-hidden" id={`${ids}-progress`}>
          {text}.{" "}
          {t("releasePlan.progressDetail", {
            done: progress.done,
            progress: progress.counts["in-progress"],
            open: progress.counts.open,
          })}{" "}
          {t("releaseMembers.countsHint")}
        </span>
      </span>
    </>
  );
}

/** The name a release node shows: its version, or "Nächstes Release" before it has one. */
function branchTitle(branch: ReleaseBranch): string {
  return branch.release?.title ?? t("releasePlan.nextUnnamed");
}

/** The due date of the release a repo row's bar shows, "due 27 Nov" or "overdue since …". */
function pulseDue(
  branch: ReleaseBranch,
  now: Date,
): { readonly text: string; readonly overdue: boolean } | null {
  const [text] = chipParts(branch.release?.due, null, now);
  if (text === undefined) return null;
  return { text, overdue: dueState(branch.release?.due, now).kind === "overdue" };
}

/** The forecast part beside a release (#2671): "likely 9 Dec" with its range and basis. */
function ForecastText({ part, testId }: { readonly part: ForecastPart; readonly testId: string }) {
  return (
    <span
      className={`release-row__part${part.late ? " release-row__part--overdue" : ""}`}
      title={part.title}
      data-testid={testId}
    >
      {part.text}
    </span>
  );
}

/** The tooltip of a repo row: each release and "Ohne Release" with its open work. */
function pulseBreakdown(model: RepoPulseModel): string {
  return [
    ...model.places.map((place) =>
      t("releaseMenu.breakdown", {
        title: place.branch === null ? t("releaseMenu.none") : branchTitle(place.branch),
        open: place.open,
        progress: place.inProgress,
      }),
    ),
    ...model.finished.map((b) => t("releaseMenu.finishedHint", { title: branchTitle(b) })),
  ].join("\n");
}

/**
 * The next release at a glance on its collapsed repo row: version, a wide bar (done solid, in
 * progress hatched), the share done and done/total, so the closed tree reads as a dashboard.
 */
function RepoPulse({
  repo,
  branch,
  ids,
  testId,
}: {
  readonly repo: ReleaseRepoView;
  readonly branch: ReleaseBranch;
  readonly ids: string;
  readonly testId: string;
}) {
  const progress = releaseProgress(branch.items);
  const segments = progressSegments(progress);
  const title = branchTitle(branch);
  const text = t("dashboard.releaseProgress", { done: progress.done, total: progress.total });
  return (
    <span className="release-pulse" id={`${ids}-pulse`} data-testid={`release-pulse-${testId}`}>
      <bdi className="release-pulse__title" title={title}>
        {title}
      </bdi>
      <span
        className="release-pulse__track"
        role="progressbar"
        aria-label={t("dashboard.releaseProgressLabel", { repo: `${repo.fullName} ${title}` })}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={progress.percent}
        aria-valuetext={text}
      >
        <span className="release-pulse__bar" style={{ inlineSize: `${String(segments.done)}%` }} />
        <span
          className="release-pulse__bar release-pulse__bar--working"
          style={{ inlineSize: `${String(segments.inProgress)}%` }}
        />
      </span>
      <span className="release-pulse__percent" aria-hidden="true">
        {formatPercent(progress.percent)}
      </span>
      <span className="release-pulse__fraction" aria-hidden="true">
        {progress.done}/{progress.total}
      </span>
    </span>
  );
}

/**
 * The issues of a list below its node: the open ones (each with its dependencies below it), the
 * finished ones behind "N erledigt" (`done`: that node's id).
 */
function ListNodes({
  repo,
  repoId,
  items,
  release,
  done,
  level,
  first = 1,
  size,
  ctx,
}: {
  readonly repo: ReleaseRepoView;
  readonly repoId: string;
  readonly items: readonly ReleaseItem[];
  readonly release: ItemHome;
  readonly done: string;
  readonly level: number;
  /** Position of the first row among its siblings (after the runs listed before it). */
  readonly first?: number;
  /** All siblings of the rows; `undefined`: just these rows. */
  readonly size?: number;
  readonly ctx: TreeContext;
}) {
  const split = itemEntries(shownOf(repo, items, ctx.batch));
  const count = size ?? split.active.length + (split.done.length > 0 ? 1 : 0);
  return (
    <>
      <EntryNodes
        repo={repo}
        repoId={repoId}
        entries={split.active}
        release={release}
        level={level}
        first={first}
        size={count}
        ctx={ctx}
      />
      {split.done.length > 0 && (
        <TreeRow
          id={done}
          level={level}
          index={first + split.active.length}
          size={count}
          expanded={ctx.isOpen(done)}
          ctx={ctx}
          className="release-row--more"
          testId={`release-done-toggle-${idPart(done)}`}
          row={
            <span className="release-row__more">{tp("board.releaseDone", split.doneCount)}</span>
          }
        >
          <EntryNodes
            repo={repo}
            repoId={repoId}
            entries={split.done}
            release={release}
            level={level + 1}
            first={1}
            size={split.done.length}
            ctx={ctx}
          />
        </TreeRow>
      )}
    </>
  );
}

/** How many rows [`ListNodes`] shows for `items`. */
function listSize(repo: ReleaseRepoView, items: readonly ReleaseItem[], batch: TreeBatch): number {
  const split = itemEntries(shownOf(repo, items, batch));
  return split.active.length + (split.done.length > 0 ? 1 : 0);
}

function RepoNode({
  repo,
  display,
  level,
  index,
  size,
  ctx,
}: {
  readonly repo: ReleaseRepoView;
  /** The name the sidebar shows there (#1484); screen readers always hear the full name. */
  readonly display: string;
  readonly level: number;
  readonly index: number;
  readonly size: number;
  readonly ctx: TreeContext;
}) {
  const id = idPart(repo.fullName);
  const node = releaseRepoNode(repo.key);
  const ids = `release-${id}`;
  const { releases, loose, direct } = branchesShown(repo, ctx.batch);
  const runs = ctx.manage.runsOf(repo);
  const suggestions = ctx.manage.suggestionsOf(repo);
  const closed = closedShown(repo, ctx.batch);
  const before = runs.length;
  const directSize = listSize(repo, direct, ctx.batch);
  const children =
    before + releases.length + (loose === null ? 0 : 1) + directSize + (closed.length > 0 ? 1 : 0);
  // The repo in one line: its open releases and its own open issues, wherever they are listed.
  const all = repoBranches(repo);
  // Without a release node the line offers one; a node of its own offers it in its menu.
  const named = all.releases.length > 0;
  const own = new Map(
    [...all.releases.flatMap((b) => b.items), ...(all.loose?.items ?? []), ...all.direct]
      .filter((i) => i.repo === undefined && !isDone(i.state))
      .map((i) => [i.number, i.state]),
  );
  const working = [...own.values()].filter((state) => state === "in-progress").length;
  const waiting = own.size - working;
  const focus = repo.focus;
  const note = focusNote(focus);
  const attention = focus?.fallback === true || focus?.unknown === true;
  // Paused after a completed release: the way on stands under the release the autopilot works on
  // next, here only when it works on no release of its own (every issue, none left).
  const paused = all.releases.some((b) => pausedHere(repo, b)) ? null : ctx.pausedOf(repo);
  const lined = paused !== null || (attention && note !== null);
  // Closed, the row shows how far the release with open work is (#2670: a finished release
  // before it only waits to be completed); open, its own node does.
  const model = repoPulse(all.releases, all.loose?.items ?? all.direct);
  const pulse = children > 0 && !ctx.isOpen(node) ? model.pulse : null;
  const now = new Date(useNow());
  const due = pulse === null ? null : pulseDue(pulse, now);
  const forecast =
    pulse === null ? null : forecastPart(pulse.release?.forecast, pulse.release?.due, now);
  // Beside the bar every count names its place, so none reads as the release's own (#2670).
  const counts =
    pulse === null
      ? [
          ...(waiting > 0 ? [tp("overview.sumOpen", waiting)] : []),
          ...(working > 0 ? [t("overview.sumInProgress", { count: working })] : []),
        ]
      : [
          ...model.finished.map((b) => t("releaseMenu.finished", { title: branchTitle(b) })),
          ...(model.restNone > 0 ? [tp("releaseMenu.restNone", model.restNone)] : []),
          ...(model.restLater > 0 ? [tp("releaseMenu.restLater", model.restLater)] : []),
        ];
  const summary = [
    ...(all.releases.length > 0 ? [tp("releaseMenu.releases", all.releases.length)] : []),
    ...counts,
    ...(own.size === 0 ? [t("releaseMenu.empty")] : []),
    // Every issue, not one release: said once here, the nodes all carry the mark.
    ...(focus !== undefined && !focus.active && focus.unknown !== true && all.releases.length > 0
      ? [`${t("releaseFocus.labelShort")} ${focusShort(focus)}`]
      : []),
  ].join(" · ");
  const breakdown = pulse === null ? undefined : pulseBreakdown(model);
  return (
    <TreeRow
      id={node}
      level={level}
      index={index}
      size={size}
      expanded={children > 0 ? ctx.isOpen(node) : null}
      ctx={ctx}
      className={`release-row--repo${lined ? " release-row--focus" : ""}${
        pulse !== null ? " release-row--pulse" : ""
      }`}
      labelledBy={`${ids}-name${repo.autopilotPaused === true ? ` ${ids}-autopilot-paused` : ""}${
        named ? "" : ` ${ids}-milestone`
      }${pulse !== null ? ` ${ids}-pulse` : ""} ${ids}-summary${
        paused !== null ? ` ${ids}-paused` : attention && note !== null ? ` ${ids}-note` : ""
      }`}
      testId={`release-repo-${id}`}
      row={
        <>
          <span className="release-row__head">
            <span className="release-row__icon" aria-hidden="true">
              <Icon name="repo" />
            </span>
            <span className="release-row__name" id={`${ids}-name`} title={repo.fullName}>
              {display === repo.fullName ? (
                display
              ) : (
                <>
                  <span className="visually-hidden">
                    {repo.fullName.slice(0, repo.fullName.length - display.length)}
                  </span>
                  {display}
                </>
              )}
            </span>
            {repo.autopilotPaused === true && (
              <span
                className="release-row__paused-tag"
                id={`${ids}-autopilot-paused`}
                title={t("releasePlan.activityPausedHint")}
                data-testid={`release-repo-paused-${id}`}
              >
                {t("releasePlan.activityPaused")}
              </span>
            )}
            {/* No release with a version yet: the line names the planned one or offers it. */}
            {!named && (
              <MilestoneLine
                key={ctx.milestones}
                account={repo.accountId}
                repo={repo.fullName}
                testId={`release-milestone-${id}`}
                id={`${ids}-milestone`}
                onName={() => {
                  ctx.onName(repo);
                }}
                nameLabel={t("releasePlan.nameFor", { repo: repo.fullName })}
              />
            )}
            {suggestions.length > 0 && (
              // Waiting for the person: on the row itself, open or closed (rule 5).
              <button
                type="button"
                className="release-row__suggestions"
                aria-haspopup="dialog"
                aria-label={tp("releaseSetup.suggestionsRowFor", suggestions.length, {
                  repo: repo.fullName,
                })}
                onClick={() => {
                  ctx.manage.onSuggestions(repo);
                }}
                data-testid={`release-suggestions-${id}`}
              >
                <span className="release-run__dot release-run__dot--suggest" aria-hidden="true" />
                {tp("releaseSetup.suggestionsRow", suggestions.length)}
              </button>
            )}
          </span>
          <span
            className="release-row__summary"
            id={`${ids}-summary`}
            title={breakdown}
            data-testid={`release-summary-${id}`}
          >
            {summary}
            {due !== null && (
              <span
                className={`release-row__part${due.overdue ? " release-row__part--overdue" : ""}`}
                data-testid={`release-pulse-due-${id}`}
              >
                {due.text}
              </span>
            )}
            {forecast !== null && (
              <ForecastText part={forecast} testId={`release-pulse-forecast-${id}`} />
            )}
          </span>
          {pulse !== null && <RepoPulse repo={repo} branch={pulse} ids={ids} testId={id} />}
          <RepoActions repo={repo} id={id} ctx={ctx} />
          {paused !== null ? (
            <PausedLine repo={repo} paused={paused} next={null} ids={ids} testId={id} ctx={ctx} />
          ) : (
            attention &&
            note !== null && (
              <span className="release-row__focus" data-testid={`release-focus-note-${id}`}>
                <span id={`${ids}-note`}>{note}</span>
              </span>
            )
          )}
        </>
      }
    >
      {runs.map((run, i) => (
        <RunNode key={run.id} run={run} level={level + 1} index={i + 1} size={children} ctx={ctx} />
      ))}
      {releases.map((branch, i) => (
        <BranchNode
          key={branch.id}
          repo={repo}
          repoId={id}
          branch={branch}
          level={level + 1}
          index={before + i + 1}
          size={children}
          ctx={ctx}
        />
      ))}
      {loose !== null && (
        <LooseNode
          repo={repo}
          repoId={id}
          branch={loose}
          level={level + 1}
          index={before + releases.length + 1}
          size={children}
          ctx={ctx}
        />
      )}
      {directSize > 0 && (
        <ListNodes
          repo={repo}
          repoId={id}
          items={direct}
          release="none"
          done={releaseDoneNode(node)}
          level={level + 1}
          first={before + 1}
          size={children}
          ctx={ctx}
        />
      )}
      {closed.length > 0 && (
        <ClosedNode
          repo={repo}
          repoId={id}
          closed={closed}
          level={level + 1}
          index={children}
          size={children}
          ctx={ctx}
        />
      )}
    </TreeRow>
  );
}

/** Whether `branch` is the release a paused autopilot would start with: the one it works on. */
function pausedHere(repo: ReleaseRepoView, branch: ReleaseBranch): boolean {
  return repo.focus?.active !== false && worksOn(repo, branch);
}

/**
 * "Autopilot angehalten nach 1.5.5 · Mit 1.6.0 starten": the completion of a release paused the
 * repo's autopilot (the person's choice), so the next release waits for the person. The button
 * switches the autopilot on again; `next` names the release it starts with, `null` every issue.
 */
function PausedLine({
  repo,
  paused,
  next,
  ids,
  testId,
  ctx,
}: {
  readonly repo: ReleaseRepoView;
  readonly paused: PausedAfter & { readonly busy: boolean };
  readonly next: string | null;
  readonly ids: string;
  readonly testId: string;
  readonly ctx: TreeContext;
}) {
  return (
    <span
      className="release-row__focus release-row__paused"
      data-testid={`release-paused-${testId}`}
    >
      <span className="release-row__paused-text" id={`${ids}-paused`}>
        <Icon name="pause" />
        <bdi>{t("releaseRun.pausedAfter", { version: paused.version })}</bdi>
      </span>
      <Button
        variant="secondary"
        className="release-row__start"
        busy={paused.busy}
        aria-describedby={`${ids}-paused`}
        onClick={() => {
          ctx.onStart(repo);
        }}
        data-testid={`release-start-${testId}`}
      >
        <Icon name="play" />
        <bdi>
          {paused.busy
            ? t("releaseRun.starting")
            : next === null
              ? t("releaseRun.startAll")
              : t("releaseRun.startNext", { next })}
        </bdi>
      </Button>
    </span>
  );
}

/**
 * An open release below its repo: version, due date, "aktiv" where the autopilot works on it,
 * what is open or "Release abschließen" once all is done, the progress, and its actions: the
 * running session, "▷" and "…". The line on why nothing starts stands under the one the focus
 * holds.
 */
function BranchNode({
  repo,
  repoId,
  branch,
  level,
  index,
  size,
  ctx,
}: {
  readonly repo: ReleaseRepoView;
  readonly repoId: string;
  readonly branch: ReleaseBranch;
  readonly level: number;
  readonly index: number;
  readonly size: number;
  readonly ctx: TreeContext;
}) {
  const { release } = branch;
  const rowId = `${repoId}-${release === null ? "next" : String(release.id)}`;
  const ids = `release-${rowId}`;
  const title = release?.title ?? t("releasePlan.nextUnnamed");
  const now = new Date(useNow());
  const parts = chipParts(release?.due, null, now);
  const overdue = dueState(release?.due, now).kind === "overdue";
  const forecast = forecastPart(release?.forecast, release?.due, now);
  const here = worksOn(repo, branch);
  // Paused after the release before or paused manually: not marked "aktiv" while paused.
  const paused = pausedHere(repo, branch) ? ctx.pausedOf(repo) : null;
  const active =
    here && repo.focus?.active !== false && paused === null && repo.autopilotPaused !== true;
  const work = release === null ? null : ctx.workOf(repo, release.id);
  const focusLine = paused === null ? focusLineOf(repo, branch) : null;
  const lined = paused !== null || focusLine !== null;
  // Once everything is done, the open work gives way to the one next step.
  const cut = branch.next && canCut(repo);
  const rows = listSize(repo, branch.items, ctx.batch);
  const ref = release === null ? null : { id: release.id, title: release.title };
  const entries =
    release === null || ref === null
      ? [
          {
            key: "add",
            label: t("releasePlan.add"),
            action: () => {
              ctx.onAdd(repo);
            },
          },
          {
            key: "complete",
            label: t("releasePlan.cut"),
            action: () => {
              ctx.onCut(repo);
            },
          },
          {
            key: "name",
            label: t("releasePlan.name"),
            action: () => {
              ctx.onName(repo);
            },
          },
        ]
      : releaseEntries(
          release,
          {
            onAdd: () => {
              ctx.onAdd(repo, release.id);
            },
            onComplete: () => {
              ctx.manage.onComplete(repo, ref);
            },
            onSession: () => {
              ctx.manage.onSession(repo, ref);
            },
            onEdit: (moveDate) => {
              ctx.manage.onEdit(repo, release, moveDate);
            },
            onClose: () => {
              ctx.manage.onCloseRelease(repo, ref);
            },
            onRemove: () => {
              ctx.manage.onRemove(repo, ref);
            },
          },
          now,
          ctx.manage.sessionOf(repo, release.id) === null,
        );
  return (
    <TreeRow
      id={branch.id}
      level={level}
      index={index}
      size={size}
      expanded={rows > 0 ? ctx.isOpen(branch.id) : null}
      ctx={ctx}
      className={`release-row--release${work === null ? "" : " release-row--working"}${
        lined ? " release-row--focus" : ""
      }`}
      labelledBy={`${ids}-title ${ids}-open ${ids}-progress${
        paused !== null ? ` ${ids}-paused` : focusLine === null ? "" : ` ${ids}-focus`
      }`}
      testId={`release-node-${rowId}`}
      row={
        <>
          <span className="release-row__head">
            <span className="release-row__release" id={`${ids}-title`}>
              <bdi className="release-row__version">{title}</bdi>
              {parts.map((part, i) => (
                <span
                  key={part}
                  className={
                    overdue && i === 0
                      ? "release-row__part release-row__part--overdue"
                      : "release-row__part"
                  }
                  data-testid={overdue && i === 0 ? `release-overdue-${rowId}` : undefined}
                >
                  {part}
                </span>
              ))}
              {forecast !== null && (
                <ForecastText part={forecast} testId={`release-forecast-${rowId}`} />
              )}
              {active && (
                <span
                  className="release-row__active"
                  title={t("releaseMenu.autopilotHere")}
                  data-testid={`release-active-${rowId}`}
                >
                  <span className="visually-hidden">, </span>
                  {t("releaseMenu.active")}
                </span>
              )}
            </span>
            {work !== null && <WorkStatus work={work} testId={`release-work-${rowId}`} />}
          </span>
          {cut ? (
            <span className="release-row__open">
              <span className="visually-hidden" id={`${ids}-open`}>
                {openSummary(branch.items)}
              </span>
              <Button
                variant="primary"
                className="release-row__cut"
                aria-label={t("releasePlan.cutFor", { repo: `${repo.fullName} ${title}` })}
                onClick={() => {
                  if (ref !== null) ctx.manage.onComplete(repo, ref);
                  else ctx.onCut(repo);
                }}
                data-testid={`release-cut-${rowId}`}
              >
                {t("releasePlan.cut")}
              </Button>
            </span>
          ) : (
            <span className="release-row__open" id={`${ids}-open`}>
              {openSummary(branch.items)}
            </span>
          )}
          <Progress items={branch.items} repo={repo} title={title} ids={ids} testId={rowId} />
          <span className="release-row__actions">
            <SessionSlot repo={repo} release={release} id={rowId} ctx={ctx} />
            <FocusButton repo={repo} here={here} id={rowId} ctx={ctx} />
            <MoreMenu
              entries={entries}
              label={t("releaseMenu.menuFor", { title })}
              title={release === null ? undefined : t("releaseMenu.storedAs")}
              testId={`release-menu-${rowId}`}
            />
          </span>
          {paused !== null && (
            <PausedLine
              repo={repo}
              paused={paused}
              next={title}
              ids={ids}
              testId={rowId}
              ctx={ctx}
            />
          )}
          {focusLine !== null && (
            <span className="release-row__focus" data-testid={`release-focus-line-${rowId}`}>
              <span id={`${ids}-focus`}>{focusLine}</span>
              <button
                type="button"
                className="release-row__focus-all"
                aria-label={t("releaseFocus.takeAllFor", { repo: repo.fullName })}
                onClick={() => {
                  ctx.onFocus(repo, { kind: "all" }, t("releaseFocus.all"));
                }}
                data-testid={`release-focus-all-${rowId}`}
              >
                {t("releaseFocus.takeAll")}
              </button>
            </span>
          )}
        </>
      }
    >
      <ListNodes
        repo={repo}
        repoId={repoId}
        items={branch.items}
        release={branch.next ? null : (release ?? null)}
        done={releaseDoneNode(branch.id)}
        level={level + 1}
        ctx={ctx}
      />
    </TreeRow>
  );
}

/**
 * "Ohne Release": the repo's open issues no release holds, last below the releases, so every open
 * issue of the repo is found below it. Its "…" puts issues into a release or starts a new one.
 */
function LooseNode({
  repo,
  repoId,
  branch,
  level,
  index,
  size,
  ctx,
}: {
  readonly repo: ReleaseRepoView;
  readonly repoId: string;
  readonly branch: LooseBranch;
  readonly level: number;
  readonly index: number;
  readonly size: number;
  readonly ctx: TreeContext;
}) {
  const rowId = `${repoId}-none`;
  const ids = `release-${rowId}`;
  const rows = listSize(repo, branch.items, ctx.batch);
  return (
    <TreeRow
      id={branch.id}
      level={level}
      index={index}
      size={size}
      expanded={rows > 0 ? ctx.isOpen(branch.id) : null}
      ctx={ctx}
      className="release-row--release release-row--loose"
      labelledBy={`${ids}-title ${ids}-open`}
      testId={`release-loose-${repoId}`}
      row={
        <>
          <span className="release-row__head">
            <span className="release-row__release" id={`${ids}-title`}>
              <span className="release-row__version">{t("releaseMenu.none")}</span>
            </span>
          </span>
          <span className="release-row__open" id={`${ids}-open`}>
            {openSummary(branch.items)}
          </span>
          <span className="release-row__actions">
            <SessionSlot repo={repo} release={null} id={rowId} ctx={ctx} />
            <FocusButton repo={repo} here={worksOn(repo, null)} id={rowId} ctx={ctx} />
            <MoreMenu
              entries={[
                {
                  key: "add",
                  label: t("releasePlan.add"),
                  action: () => {
                    ctx.onAdd(repo);
                  },
                },
                {
                  key: "new",
                  label: t("releasePlan.addNewRelease"),
                  action: () => {
                    ctx.manage.onCreate(repo);
                  },
                },
              ]}
              label={t("releaseMenu.noneMenuFor")}
              testId={`release-menu-${rowId}`}
            />
          </span>
        </>
      }
    >
      <ListNodes
        repo={repo}
        repoId={repoId}
        items={branch.items}
        release="none"
        done={releaseDoneNode(branch.id)}
        level={level + 1}
        ctx={ctx}
      />
    </TreeRow>
  );
}

/**
 * "N abgeschlossen" (#1419): the repo's closed releases, highest version first, shown on demand;
 * each one reopens with "Wieder öffnen".
 */
function ClosedNode({
  repo,
  repoId,
  closed,
  level,
  index,
  size,
  ctx,
}: {
  readonly repo: ReleaseRepoView;
  readonly repoId: string;
  readonly closed: readonly ClosedRelease[];
  readonly level: number;
  readonly index: number;
  readonly size: number;
  readonly ctx: TreeContext;
}) {
  const node = releaseClosedNode(repo.key);
  const now = new Date(useNow());
  const count = tp("releaseMenu.closedCount", closed.length);
  return (
    <TreeRow
      id={node}
      level={level}
      index={index}
      size={size}
      expanded={ctx.isOpen(node)}
      ctx={ctx}
      className="release-row--more release-row--closed"
      label={t("releaseMenu.closedFor", { count, repo: repo.fullName })}
      testId={`release-closed-${repoId}`}
      row={<span className="release-row__more">{count}</span>}
    >
      {closed.map((release, i) => {
        const due = dueState(release.due, now);
        const date = due.kind === "none" ? null : shortDate(due.date, now);
        const work = ctx.workOf(repo, release.id);
        const rowId = `${repoId}-${String(release.id)}`;
        return (
          <TreeRow
            key={release.id}
            id={releaseClosedItemNode(repo.key, release.id)}
            level={level + 1}
            index={i + 1}
            size={closed.length}
            expanded={null}
            ctx={ctx}
            className="release-row--closed-item"
            label={t("releaseMenu.closedRelease", { title: release.title })}
            testId={`release-closed-item-${rowId}`}
            row={
              <>
                <span className="release-row__more">
                  <bdi>{release.title}</bdi>
                  {date !== null && (
                    <span className="release-row__later-count">
                      {t("releaseMenu.closedDue", { date })}
                    </span>
                  )}
                </span>
                {work === null ? (
                  <button
                    type="button"
                    className="release__note-action release-row__reopen"
                    aria-label={t("releaseMenu.reopenFor", { title: release.title })}
                    onClick={() => {
                      ctx.manage.onReopenClosed(repo, release);
                    }}
                    data-testid={`release-closed-reopen-${rowId}`}
                  >
                    {t("releaseMenu.reopen")}
                  </button>
                ) : (
                  <WorkStatus work={work} testId={`release-work-${rowId}`} />
                )}
              </>
            }
          />
        );
      })}
    </TreeRow>
  );
}

/**
 * What runs on a release row (#1512): the working mark and "Wird entfernt …", after a moment the
 * steps, "Issues verschieben 3 von 4 · Release löschen".
 */
function WorkStatus({ work, testId }: { readonly work: RowWork; readonly testId: string }) {
  const now = useNow(500);
  return (
    <span className="release-row__work" role="status" data-testid={testId}>
      <WorkingMark />
      <span className="release-row__work-text">{workText(work, Math.max(now, work.started))}</span>
    </span>
  );
}

/**
 * The state of a run in one line: where it is, the step it hangs at, or at a taken tag what the
 * person can do ("v1.5.0 exists already – pick a version or discard").
 */
export function runState(run: ReleaseRun): string {
  if (run.status === "done") return t("releaseRun.runDone");
  if (run.status === "pending") return t("releaseRun.runPending");
  const taken = takenStep(run);
  if (taken !== null) return t("releaseRun.runConflict", { tag: taken.taken.tag });
  const at = currentStep(run);
  const step = run.steps[at];
  if (run.status === "failed" && step !== undefined) {
    return t("releaseRun.runFailed", { step: stepName(step.step) });
  }
  return t("releaseRun.runRunning", {
    done: run.steps.filter((s) => s.state === "done" || s.state === "skipped").length,
    total: run.steps.length,
  });
}

/** A release run that is not done yet: its version and state; it opens the run. */
function RunNode({
  run,
  level,
  index,
  size,
  ctx,
}: {
  readonly run: ReleaseRun;
  readonly level: number;
  readonly index: number;
  readonly size: number;
  readonly ctx: TreeContext;
}) {
  const state = runState(run);
  const title = t("releaseRun.runRow", { version: run.event.version });
  return (
    <TreeRow
      id={`run:${run.id}`}
      level={level}
      index={index}
      size={size}
      expanded={null}
      ctx={ctx}
      className={`release-row--more release-row--run release-row--run-${run.status}`}
      label={`${title}, ${state}`}
      testId={`release-run-${run.id}`}
      onActivate={() => {
        ctx.manage.onRun(run);
      }}
      row={
        <span className="release-row__more release-run__row">
          <span className="release-run__dot" aria-hidden="true" />
          <bdi>{title}</bdi>
          <span className="release-run__row-state">{state}</span>
        </span>
      }
    />
  );
}

/** The repository's actions at the row's end: release settings, a new release, issues in. */
function RepoActions({
  repo,
  id,
  ctx,
}: {
  readonly repo: ReleaseRepoView;
  readonly id: string;
  readonly ctx: TreeContext;
}) {
  return (
    <span className="release-row__actions">
      <button
        type="button"
        className="release-row__icon-button"
        aria-haspopup="dialog"
        aria-label={t("releaseRun.settingsFor", { repo: repo.fullName })}
        title={t("releaseRun.settings")}
        onClick={() => {
          ctx.manage.onSettings(repo);
        }}
        data-testid={`release-settings-${id}`}
      >
        <Icon name="settings" />
      </button>
      <button
        type="button"
        className="release-row__icon-button"
        aria-label={t("releasePlan.newReleaseFor", { repo: repo.fullName })}
        aria-haspopup="dialog"
        title={t("releasePlan.newRelease")}
        onClick={() => {
          ctx.manage.onCreate(repo);
        }}
        data-testid={`release-new-${id}`}
      >
        <Icon name="layers" />
      </button>
      <button
        type="button"
        className="release-row__icon-button"
        aria-haspopup="dialog"
        aria-label={t("releasePlan.addFor", { repo: repo.fullName })}
        title={t("releasePlan.add")}
        onClick={() => {
          ctx.onAdd(repo);
        }}
        data-testid={`release-add-${id}`}
      >
        <Icon name="plus" />
      </button>
    </span>
  );
}

/** The sidebar's icon for each kind of row (#1484). */
const SECTION_ICON = {
  favorites: "star",
  group: "folder",
  owner: "owner",
} as const satisfies Readonly<Record<ReleaseSection["section"], IconName>>;

/** A section or a repo, at any depth. */
function TreeNode({
  node,
  level,
  index,
  size,
  ctx,
}: {
  readonly node: ReleaseNode;
  readonly level: number;
  readonly index: number;
  readonly size: number;
  readonly ctx: TreeContext;
}) {
  if (node.kind === "repo") {
    return (
      <RepoNode
        repo={node.repo}
        display={node.display}
        level={level}
        index={index}
        size={size}
        ctx={ctx}
      />
    );
  }
  return <SectionNode section={node} level={level} index={index} size={size} ctx={ctx} />;
}

function SectionNode({
  section,
  level,
  index,
  size,
  ctx,
}: {
  readonly section: ReleaseSection;
  readonly level: number;
  readonly index: number;
  readonly size: number;
  readonly ctx: TreeContext;
}) {
  const name =
    section.section === "favorites"
      ? t("overview.favorites")
      : section.name || (section.account !== null ? ctx.accountName(section.account) : "");
  const account =
    section.section === "owner" && section.account !== null && section.name !== ""
      ? ctx.accountName(section.account)
      : null;
  const done = section.repos.reduce((sum, r) => sum + r.progress.done, 0);
  const total = section.repos.reduce((sum, r) => sum + r.progress.total, 0);
  return (
    <TreeRow
      id={section.id}
      level={level}
      index={index}
      size={size}
      expanded={ctx.isOpen(section.id)}
      ctx={ctx}
      className={`release-row--section release-row--${section.section}`}
      label={`${name}${account === null ? "" : ` (${account})`}, ${tp("overview.restCount", section.repos.length)}, ${t("dashboard.releaseProgress", { done, total })}`}
      testId={`release-section-${idPart(section.id)}`}
      row={
        <>
          <span className="release-row__icon" aria-hidden="true">
            <Icon name={SECTION_ICON[section.section]} />
          </span>
          <span className="release-row__section">{name}</span>
          {account !== null && (
            <span className="release-row__account" aria-hidden="true">
              {account}
            </span>
          )}
          <span className="release-row__count" aria-hidden="true">
            {section.repos.length}
          </span>
        </>
      }
    >
      {section.children.map((child, i) => (
        <TreeNode
          key={child.kind === "repo" ? child.repo.key : child.id}
          node={child}
          level={level + 1}
          index={i + 1}
          size={section.children.length}
          ctx={ctx}
        />
      ))}
    </TreeRow>
  );
}

/** Node ids of the rows [`ListNodes`] shows for `items`, in document order. */
function listNodes(
  repo: ReleaseRepoView,
  items: readonly ReleaseItem[],
  done: string,
  isOpen: (id: string) => boolean,
  batch: TreeBatch,
): string[] {
  const split = itemEntries(shownOf(repo, items, batch));
  const out = entryNodes(repo.key, split.active);
  if (split.done.length === 0) return out;
  out.push(done);
  if (isOpen(done)) out.push(...entryNodes(repo.key, split.done));
  return out;
}

/** Node ids in the order the tree shows them, for the roving tab stop. */
function visibleNodes(
  tree: ReleaseTree,
  isOpen: (id: string) => boolean,
  batch: TreeBatch,
  runsOf: (repo: ReleaseRepoView) => readonly ReleaseRun[],
): string[] {
  const out: string[] = [];
  const repoNodes = (repo: ReleaseRepoView) => {
    const node = releaseRepoNode(repo.key);
    out.push(node);
    if (!isOpen(node)) return;
    out.push(...runsOf(repo).map((run) => `run:${run.id}`));
    const { releases, loose, direct } = branchesShown(repo, batch);
    for (const branch of [...releases, ...(loose === null ? [] : [loose])]) {
      out.push(branch.id);
      if (isOpen(branch.id)) {
        out.push(...listNodes(repo, branch.items, releaseDoneNode(branch.id), isOpen, batch));
      }
    }
    out.push(...listNodes(repo, direct, releaseDoneNode(node), isOpen, batch));
    const closed = closedShown(repo, batch);
    if (closed.length > 0) {
      const node = releaseClosedNode(repo.key);
      out.push(node);
      if (isOpen(node)) out.push(...closed.map((r) => releaseClosedItemNode(repo.key, r.id)));
    }
  };
  const walk = (nodes: readonly ReleaseNode[]) => {
    for (const node of nodes) {
      if (node.kind === "repo") {
        repoNodes(node.repo);
        continue;
      }
      out.push(node.id);
      if (isOpen(node.id)) walk(node.children);
    }
  };
  walk(tree.nodes);
  return out;
}

/** What the panel hands the tree for planning (spec 10). */
type PlanActions = Pick<
  TreeContext,
  | "onAdd"
  | "onCut"
  | "onName"
  | "onFocus"
  | "workOf"
  | "focusSaving"
  | "pausedOf"
  | "onStart"
  | "manage"
  | "milestones"
  | "statusOf"
>;

/** The planning tree (exported for its render test). */
export function ReleaseTreeView({
  repos,
  onOpen,
  actions,
  batch,
}: {
  readonly repos: readonly ReleaseRepoView[];
  readonly onOpen: (open: ReleaseOpen) => void;
  readonly actions: PlanActions;
  readonly batch: TreeBatch;
}) {
  // The sidebar's structure, live from the shared workspace (#1484): a change there shows here at
  // once.
  const workspace = useWorkspace();
  const { model: groups, repos: sidebarRepos, accountLabels } = workspace;
  const favorites = workspace.prefs.favorites;
  const tree = useMemo(
    () => buildReleaseTree(repos, { groups, repos: sidebarRepos, favorites }),
    [repos, groups, sidebarRepos, favorites],
  );
  const [openState, setOpenState] = useState<ReleaseOpenState>(readOpenState);
  // A release chip of an issue opened this page at its release (#1530): that row gets the focus.
  const [active, setActive] = useState<string | null>(() => readReveal(Date.now()));
  const ref = useRef<HTMLUListElement>(null);
  useEffect(() => {
    const node = readReveal(Date.now());
    if (node === null || ref.current === null) return;
    const row = [...ref.current.querySelectorAll<HTMLElement>("[data-node]")].find(
      (el) => el.dataset["node"] === node,
    );
    row?.scrollIntoView({ block: "center" });
    row?.focus({ preventScroll: true });
  }, []);

  // With a search every node with a match opens; what is closed then is forgotten with it (#1707).
  const [searchClosed, setSearchClosed] = useState<ReadonlySet<string>>(() => new Set());
  const narrowing = batch.narrowing;
  const [wasNarrowing, setWasNarrowing] = useState(narrowing);
  if (wasNarrowing !== narrowing) {
    setWasNarrowing(narrowing);
    setSearchClosed(new Set());
  }
  const isOpen = (id: string) =>
    narrowing ? !searchClosed.has(id) : releaseNodeOpen(id, openState);
  const setOpen = (id: string, open: boolean) => {
    if (narrowing) {
      setSearchClosed((all) => {
        const next = new Set(all);
        if (open) next.delete(id);
        else next.add(id);
        return next;
      });
      return;
    }
    const next = setReleaseOpen(openState, id, open);
    setOpenState(next);
    writeOpenState(next);
  };
  const visible = visibleNodes(tree, isOpen, batch, actions.manage.runsOf);
  const tabStop = active !== null && visible.includes(active) ? active : (visible[0] ?? null);
  const ctx: TreeContext = {
    isOpen,
    accountName: (account) => accountLabels.get(account) ?? account,
    toggle: (id) => {
      setActive(id);
      setOpen(id, !isOpen(id));
    },
    tabStop,
    onOpen,
    ...actions,
    batch,
  };

  const onKeyDown = (event: KeyboardEvent<HTMLUListElement>) => {
    // Cmd/Ctrl+A selects every shown issue, Esc clears the selection (#1707).
    if ((event.metaKey || event.ctrlKey) && !event.altKey && event.key.toLowerCase() === "a") {
      event.preventDefault();
      batch.onSelectAll();
      return;
    }
    if (event.key === "Escape" && batch.onClear()) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    if (event.altKey || event.ctrlKey || event.metaKey || ref.current === null) return;
    const target = event.target as HTMLElement;
    const elements = [...ref.current.querySelectorAll<HTMLElement>("[data-node]")];
    const index = elements.indexOf(target);
    if (index === -1) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      target.click();
      return;
    }
    const nodes: TreeKeyNode[] = elements.map((el) => {
      const expanded = el.getAttribute("aria-expanded");
      return {
        id: el.dataset["node"] ?? "",
        level: Number(el.dataset["level"] ?? "1"),
        expanded: expanded === null ? null : expanded === "true",
      };
    });
    const rtl = getComputedStyle(ref.current).direction === "rtl";
    const move = treeKeyStep(event.key, nodes, index, rtl);
    if (move === null) return;
    event.preventDefault();
    if ("focus" in move) elements[move.focus]?.focus();
    else setOpen(move.toggle, move.open);
  };

  const size = tree.nodes.length;
  const selectHintId = "release-tree-select-hint";
  return (
    <>
      <p className="visually-hidden" id={selectHintId}>
        {t("releaseBatch.selectHint", { mod: MOD_KEY })}
      </p>
      {(narrowing || batch.scoped) && repos.length === 0 && (
        <p className="release__no-match" data-testid="release-no-match">
          {t("releaseBatch.noneFound")}
        </p>
      )}
      {!narrowing && !(batch.scoped && repos.length === 0) && tree.planned === 0 && (
        <EmptyState className="release__none" data-testid="release-none-planned">
          <span className="release__none-title">{t("releasePlan.emptyTitle")}</span>
          <span className="release__none-text">{t("releasePlan.emptyText")}</span>
          {repos[0] !== undefined && (
            <span className="release__none-actions">
              <Button
                variant="primary"
                className="release__none-action"
                onClick={() => {
                  if (repos[0] !== undefined) actions.onAdd(repos[0]);
                }}
                data-testid="release-none-add"
              >
                <Icon name="plus" />
                {t("releasePlan.add")}
              </Button>
              <Button
                variant="secondary"
                className="release__none-action"
                aria-haspopup="dialog"
                onClick={() => {
                  if (repos[0] !== undefined) actions.manage.onCreate(repos[0]);
                }}
                data-testid="release-none-new"
              >
                <Icon name="layers" />
                {t("releasePlan.newRelease")}
              </Button>
            </span>
          )}
        </EmptyState>
      )}
      <ul
        ref={ref}
        role="tree"
        className="release-tree"
        aria-label={t("board.releaseTree")}
        aria-multiselectable="true"
        aria-describedby={selectHintId}
        data-testid="release-repos"
        onKeyDown={onKeyDown}
        onFocus={(event) => {
          const id = (event.target as HTMLElement).dataset["node"];
          if (id !== undefined) setActive(id);
        }}
      >
        {tree.nodes.map((node, i) => (
          <TreeNode
            key={node.kind === "repo" ? node.repo.key : node.id}
            node={node}
            level={1}
            index={i + 1}
            size={size}
            ctx={ctx}
          />
        ))}
      </ul>
    </>
  );
}

const MOD_KEY =
  typeof navigator !== "undefined" && navigator.userAgent.includes("Mac") ? "⌘" : "Ctrl";

/** How long a planning confirmation ("gitoodo: release v1.4.0 created.") stays. */
const NOTE_MS = 8000;

/** How long "Kopiert." stays. */
const COPIED_MS = 2400;

/**
 * "Zusammenfassung kopieren" (#712): the plan as Markdown to the clipboard, with the Gitoodo link
 * only when the checkbox is on (off by default). Disabled while the plan is empty.
 */
function SummaryCopy({ repos }: { readonly repos: readonly ReleaseRepoView[] }) {
  const [attach, setAttach] = useState(false);
  const [status, setStatus] = useState<"idle" | "copied" | "failed">("idle");
  const timer = useRef<number | undefined>(undefined);
  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
    },
    [],
  );
  const empty = !hasReleaseSummary(repos);
  const copy = async () => {
    const text = formatReleaseSummary(
      repos,
      {
        title: t("board.releaseSummaryTitle"),
        state: {
          open: t(RELEASE_STATE_LABEL.open),
          "in-progress": t(RELEASE_STATE_LABEL["in-progress"]),
          merged: t(RELEASE_STATE_LABEL.merged),
          closed: t(RELEASE_STATE_LABEL.closed),
        },
        progress: (done, total) => t("dashboard.releaseProgress", { done, total }),
        via: t("board.releaseSummaryVia"),
      },
      attach ? projectUrl : null,
    );
    const ok = await copyText(text);
    setStatus(ok ? "copied" : "failed");
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      setStatus("idle");
    }, COPIED_MS);
  };
  return (
    <div className="release__summary">
      <Button
        variant="secondary"
        disabled={empty}
        onClick={() => {
          void copy();
        }}
        data-testid="release-summary-copy"
      >
        <Icon name={status === "copied" ? "check" : "copy"} />
        {t("board.releaseSummaryCopy")}
      </Button>
      <label className="release__summary-link">
        <input
          type="checkbox"
          checked={attach}
          onChange={(event) => {
            setAttach(event.target.checked);
          }}
          data-testid="release-summary-link"
        />
        {t("board.releaseSummaryLink")}
      </label>
      <span
        className="release__summary-status"
        role="status"
        aria-live="polite"
        data-testid="release-summary-status"
      >
        {status === "copied" && t("board.releaseSummaryCopied")}
        {status === "failed" && t("board.releaseSummaryFailed")}
      </span>
    </div>
  );
}

/** The release section's content; mounted only while the section is open, so it fetches then. */
/** The dialog the panel shows, if any. */
type PlanDialog =
  | {
      readonly kind: "add";
      readonly key: string;
      /** The release to start at; absent for the next one (#1683). */
      readonly release?: number;
      /** A release just created from the dialog, until the report lists it. */
      readonly created?: PlannedRelease;
    }
  | { readonly kind: "cut"; readonly repo: ReleaseRepoView }
  | {
      readonly kind: "name";
      readonly repo: ReleaseRepoView;
      readonly fresh: boolean;
      /** Opened from "Issues hinzufügen": back there with the new release (#1683). */
      readonly add?: boolean;
    }
  | {
      readonly kind: "move";
      readonly repo: ReleaseRepoView;
      readonly item: ReleaseItem;
      readonly release: ItemHome;
    }
  | { readonly kind: "complete"; readonly repo: ReleaseRepoView; readonly release: ReleaseRef }
  | { readonly kind: "session"; readonly repo: ReleaseRepoView; readonly release: ReleaseRef }
  | {
      readonly kind: "remove";
      readonly repo: ReleaseRepoView;
      readonly release: ReleaseRef;
      /** "Schließen …": the sheet starts at closing. */
      readonly closing?: boolean;
    }
  | {
      readonly kind: "edit";
      readonly repo: ReleaseRepoView;
      readonly release: PlannedRelease;
      readonly moveDate: boolean;
      readonly suggestedDate: string | undefined;
    }
  | { readonly kind: "settings"; readonly repo: ReleaseRepoView }
  | { readonly kind: "suggestions"; readonly repo: ReleaseRepoView }
  | { readonly kind: "run"; readonly run: ReleaseRun };

/**
 * The first release planned after the next one of `repo`, from the report itself: even while the
 * later releases are not shown yet, closing the release must not offer another next release.
 */
/**
 * The releases "Issues hinzufügen" offers for the repo `key` (#1683): its open releases and one
 * just created from the dialog that the report does not list yet.
 */
function addReleasesOf(
  repos: readonly ReleaseRepoView[],
  key: string,
  dialog: { readonly key: string; readonly created?: PlannedRelease },
): readonly PlannedRelease[] {
  const releases = repos.find((r) => r.key === key)?.releases ?? [];
  const created = dialog.key === key ? dialog.created : undefined;
  if (created === undefined || releases.some((r) => r.id === created.id)) return releases;
  // A new release is the next one only while there was none; otherwise it comes last.
  return created.next === true
    ? [created, ...releases.map((r) => ({ ...r, next: false }))]
    : [...releases, created];
}

function laterOf(view: ReleaseViewState, repo: ReleaseRepoView): string | null {
  if (view.kind !== "ready") return null;
  const found = view.repos.find((r) => r.key === repo.key) ?? repo;
  return laterReleases(found)[0]?.title ?? null;
}

/**
 * An issue as it shows in its new place (#1817): a member of the release it was put into; a
 * release with a version holds it by milestone, the next one without a version by its label.
 */
function moved(
  item: ReleaseItem,
  to: PendingTarget,
  releases?: readonly PlannedRelease[],
): ReleaseItem {
  if (to === null) return item;
  const versioned = to !== "next" || releases?.some((r) => r.next === true) === true;
  // No longer pulled in by another member: `via` goes.
  return {
    number: item.number,
    title: item.title,
    html_url: item.html_url,
    state: item.state,
    reason: versioned ? "milestone" : "label",
    ...(item.blockers === undefined ? {} : { blockers: item.blockers }),
    ...(item.labels === undefined ? {} : { labels: item.labels }),
    ...(item.queue === undefined ? {} : { queue: item.queue }),
  };
}

/**
 * `repo` with its autopilot as stored (`stored`; a switch shows before the next poll has it), else
 * as the report has it. Without autopilot the repo keeps its releases and issues but not the
 * autopilot's focus, so no "▷", "aktiv" mark or focus note shows; nothing switches it on.
 */
export function withAutopilot(
  repo: ReleaseRepoView,
  stored: RepoState | undefined,
): ReleaseRepoView {
  if (stored === undefined) return repo;
  const off = stored !== "active" && stored !== "paused";
  const paused = stored === "paused";
  const rest: { -readonly [K in keyof ReleaseRepoView]?: ReleaseRepoView[K] } = { ...repo };
  if (off) {
    if (
      repo.autopilotOff === true &&
      repo.autopilotPaused === undefined &&
      repo.focus === undefined
    ) {
      return repo;
    }
    delete rest.focus;
    delete rest.autopilotPaused;
    return { ...(rest as ReleaseRepoView), autopilotOff: true };
  }
  if (paused) {
    if (repo.autopilotOff === undefined && repo.autopilotPaused === true) return repo;
    delete rest.autopilotOff;
    return { ...(rest as ReleaseRepoView), autopilotPaused: true };
  }
  if (repo.autopilotOff === undefined && repo.autopilotPaused === undefined) return repo;
  delete rest.autopilotOff;
  delete rest.autopilotPaused;
  return rest as ReleaseRepoView;
}

/** Live autopilot and background-activity strip above the release tree (#2412). */
export function ReleaseActivityBar({
  background,
  onSessions,
  onStatus,
}: {
  readonly background: ReleaseBackground;
  readonly onSessions: () => void;
  readonly onStatus: (() => void) | null;
}) {
  return (
    <section
      className="release-activity"
      aria-label={t("releasePlan.activityLabel")}
      data-testid="release-activity"
    >
      <div className="release-activity__head">
        <span
          className={`release-activity__headline release-activity__tone--${background.tone}`}
          data-testid="release-activity-headline"
        >
          {background.headline}
        </span>
        {background.machines.length > 0 && (
          <ul className="release-activity__machines" data-testid="release-activity-machines">
            {background.machines.map((m) => (
              <li
                key={m.name}
                className={`release-activity__machine release-activity__tone--${m.tone}`}
              >
                {m.text}
              </li>
            ))}
          </ul>
        )}
        <span className="release-activity__links">
          <button
            type="button"
            className="release-activity__link"
            onClick={onSessions}
            data-testid="release-activity-sessions"
          >
            {t("releasePlan.bgOpenSessions")}
          </button>
          {background.needsStatus && onStatus !== null && (
            <button
              type="button"
              className="release-activity__link"
              onClick={onStatus}
              data-testid="release-activity-status"
            >
              {t("releasePlan.bgOpenStatus")}
            </button>
          )}
        </span>
      </div>
      {background.items.length > 0 && (
        <ul className="release-activity__items" data-testid="release-activity-items">
          {background.items.map((item) => (
            <li
              key={item.id}
              className={`release-activity__item release-activity__tone--${item.tone}`}
              title={item.title}
              data-testid={`release-activity-item-${item.id}`}
            >
              {item.text}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function targetOf(repo: ReleaseRepoView): ReleaseTarget {
  return { key: repo.key, accountId: repo.accountId, fullName: repo.fullName };
}

const EMPTY_MODEL_REPOS: readonly RepoModel[] = [];
const EMPTY_WORKERS: readonly DispatcherWorker[] = [];
const EMPTY_SNAPSHOTS: readonly SnapshotEvent[] = [];

export function ReleasePanel({
  onOpen,
  viewFailure = null,
  issuesOf: boardIssuesOf = () => null,
  modelRepos = EMPTY_MODEL_REPOS,
  workers = EMPTY_WORKERS,
  snapshots = EMPTY_SNAPSHOTS,
  controlState = null,
  onPolled,
}: {
  readonly onOpen: (open: ReleaseOpen) => void;
  /** The board's own failure: the same cause is shown there once, not again here (#337). */
  readonly viewFailure?: OrchestratorFailure | null;
  /** Open issues of a repo (`account/owner/name`) from the board, for "Issues hinzufügen". */
  readonly issuesOf?: (key: string) => readonly IssueModel[] | null;
  /** Live read-model repositories for per-issue status and queue position (#2412). */
  readonly modelRepos?: readonly RepoModel[];
  /** Currently running dispatcher workers (#2412). */
  readonly workers?: readonly DispatcherWorker[];
  /** Synced forge snapshots for open pull request check/conflict status (#2412). */
  readonly snapshots?: readonly SnapshotEvent[];
  /** Global control state (halt + merge gates, #2412). */
  readonly controlState?: ControlState | null;
  /**
   * The poll each report comes from, so the board behind `issuesOf` reads it too (#1849): an
   * issue put into a release since is offered no more.
   */
  readonly onPolled?: (polledAt: string | null) => void;
}) {
  const [freshView, setFreshView] = useState<ReleaseViewState>({ kind: "loading" });
  // Until this session's first report shows, the releases from earlier stand in (#1694).
  const earlierReleases = useEarlierReleases();
  const { view, earlierAt } = useMemo(
    () => shownReleases(freshView, earlierReleases),
    [freshView, earlierReleases],
  );
  // The board's open issues; for a repo without autopilot, which the board does not show, the
  // report's (only such a repo has them in the report).
  const reportIssues = useMemo(
    () =>
      new Map(
        view.kind === "ready"
          ? view.repos.flatMap((r) => (r.issues === undefined ? [] : [[r.key, r.issues] as const]))
          : [],
      ),
    [view],
  );
  const issuesOf = useCallback(
    (key: string) => reportIssues.get(key) ?? boardIssuesOf(key),
    [boardIssuesOf, reportIssues],
  );
  const shownAt = useNow();
  const [failure, setFailure] = useState<OrchestratorFailure | null>(null);
  const [busy, setBusy] = useState(true);
  // Counts the answers, so every busy answer schedules the next try (#337).
  const [answers, setAnswers] = useState(0);
  // When the last report came in; pending planning changes are measured against it.
  const [clock, setClock] = useState(0);
  // Planning (spec 10): changes show at once, in the release they went to, and stay until the
  // report has them (#1817).
  const [pending, setPending] = useState<ReleasePending>(NO_PENDING);
  const live = useRef(true);
  // Only the latest request may set the state, so a slow earlier answer cannot undo a newer one.
  const latest = useRef(0);
  const polledRef = useRef(onPolled);
  useEffect(() => {
    polledRef.current = onPolled;
  });

  // Only sets state once the answer is in, so the effect may call it directly. The timeout makes
  // sure the button and the loading line always come back (#337).
  const fetchReport = useCallback(() => {
    latest.current += 1;
    const request = latest.current;
    const current = () => live.current && request === latest.current;
    withTimeout(releaseStatus()).then(
      (report) => {
        if (!current()) return;
        const state = releaseViewState(report);
        const now = Date.now();
        polledRef.current?.(report.polled_at ?? null);
        if (state.kind === "ready" || state.kind === "empty") rememberReleases(report, now);
        setFreshView(state);
        setClock(now);
        if (state.kind === "ready") {
          const polled = state.polledAt === null ? NaN : Date.parse(state.polledAt);
          setPending((p) =>
            settlePending(p, state.repos, Number.isNaN(polled) ? null : polled, now),
          );
        }
        setFailure(null);
        setBusy(false);
        setAnswers((n) => n + 1);
      },
      (err: unknown) => {
        if (!current()) return;
        setFailure(releaseFailure(err));
        setBusy(false);
        setAnswers((n) => n + 1);
      },
    );
  }, []);

  const [milestones, setMilestones] = useState(0);
  // "Aktualisieren" reads the milestones again too, so a failed read gets its retry here as well
  // (#1104); the half-minute poll leaves them alone.
  const load = useCallback(() => {
    setBusy(true);
    setMilestones((m) => m + 1);
    fetchReport();
  }, [fetchReport]);

  useEffect(() => {
    live.current = true;
    fetchReport();
    const timer = setInterval(fetchReport, REFRESH_MS);
    return () => {
      live.current = false;
      clearInterval(timer);
    };
  }, [fetchReport]);

  // Once the board's services answer again, load at once instead of waiting for the next tick.
  const lastViewFailure = useRef(viewFailure);
  useEffect(() => {
    if (lastViewFailure.current !== null && viewFailure === null) fetchReport();
    lastViewFailure.current = viewFailure;
  }, [viewFailure, fetchReport]);

  // Services still coming up during the start are asked again; "loading" meanwhile (#1692).
  const retrying = useRetryGrace(retriedAtStart(failure) ? ["release"] : [], fetchReport).size > 0;
  // Releases from earlier stand in for the loading and busy lines; the retry still runs (#1694).
  const notice = releaseNotice(view, failure, viewFailure, retrying);
  // While the classifier is busy, ask again soon instead of at the next half-minute tick.
  const waiting = releaseNotice(freshView, failure, viewFailure, retrying) === "busy" && !busy;
  useEffect(() => {
    if (!waiting) return undefined;
    const timer = setTimeout(fetchReport, ORCH_BUSY_RETRY_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [waiting, answers, fetchReport]);

  const polled = view.kind === "ready" || view.kind === "empty" ? polledText(view.polledAt) : null;

  // Pulled-in issues being taken into their release (#1530), as `key#n`.
  const [dialog, setDialog] = useState<PlanDialog | null>(null);
  const [note, setNote] = useState<string | null>(null);
  // "Wieder öffnen" right after closing a release from its menu (#1499), gone with the note.
  const [reopen, setReopen] = useState<{
    readonly note: string;
    readonly repo: ReleaseRepoView;
    readonly release: ReleaseRef;
    /** The release as it was, shown again at once when reopened (#1512). */
    readonly snapshot: PlannedRelease | null;
    readonly moved: readonly number[];
    readonly busy?: boolean;
  } | null>(null);
  // "Wieder öffnen" of a closed release that makes another release the next one (#1419): the
  // warning in the note, with "Trotzdem wieder öffnen".
  const [reopenAsk, setReopenAsk] = useState<{
    readonly note: string;
    readonly repo: ReleaseRepoView;
    readonly release: ClosedRelease;
  } | null>(null);
  // Removals, closings and reopenings that run now, by overlay key (#1512).
  const [work, setWork] = useState<ReadonlyMap<string, RowWork>>(() => new Map());
  // The autopilot choices made here, until the report has them (#1512).
  const [focuses, setFocuses] = useState<ReadonlyMap<string, FocusOverlay>>(() => new Map());
  // Edits of releases that show before the forge answers and the report catches up (#1499).
  const [overlays, setOverlays] = useState<ReadonlyMap<string, ReleaseOverlay>>(() => new Map());
  // A confirmation, not a state: it goes once read (#1484), the board itself shows the result.
  useEffect(() => {
    if (note === null) return;
    const timer = setTimeout(() => {
      setNote(null);
    }, NOTE_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [note]);
  // A release changed: this page reads its releases again, and the board its findings (two
  // releases tied after an edit, #1218).
  const milestonesChanged = () => {
    setMilestones((m) => m + 1);
    announceRepoPoll();
  };
  const router = useRouter();
  const statusAccess = useStatusAccess();
  const { orchestrator, reply: dispatcher } = useDispatcherStatus();
  const triage = useTriageStatus();
  const globalHalted = isHalted(useControlState());
  const halted = controlState?.paused === true || globalHalted;
  const classifierPass = useClassifierPass(orchestrator === true);
  // Release management (rules 10, 11): the runs and the release sessions, read with the report.
  const [runs, setRuns] = useState<readonly ReleaseRun[]>([]);
  const [sessions, setSessions] = useState<readonly OwnSession[]>([]);
  const [suggestions, setSuggestions] = useState<readonly RepoSuggestions[]>([]);
  const [manageTick, setManageTick] = useState(0);
  // Every run, newest first (`runs` keeps only those still worth a row), for what a completion
  // left behind: the autopilot it paused.
  const [allRuns, setAllRuns] = useState<readonly ReleaseRun[]>([]);
  // The stored autopilot states by repo key, read with the runs and after every switch.
  const [states, setStates] = useState<ReadonlyMap<string, RepoState>>(() => new Map());
  // Repos whose autopilot is being switched on from "Mit 1.6.0 starten".
  const [starting, setStarting] = useState<ReadonlySet<string>>(() => new Set());
  // The run statuses of the last read, to see a run end; `null` before the first read.
  const statuses = useRef<RunStatuses | null>(null);
  // Counts the runs that ended: each one reads the report and the milestones again.
  const [ended, setEnded] = useState(0);
  useRepoWorkChanged(() => {
    setManageTick((n) => n + 1);
  });
  const repos = useMemo(() => {
    if (view.kind !== "ready") return [];
    // A release whose run closed its milestone goes at once, before the report has it closed.
    const shownOverlays = runOverlays(runs, overlays);
    // "Ohne Release": the board's open issues no release holds, after the pending moves, so search,
    // selection and moves reach them like any other row.
    return withFocus(
      withPending(withOverlays(view.repos, shownOverlays, clock), pending, clock),
      focuses,
      clock,
    ).map((repo) => withLoose(withAutopilot(repo, states.get(repo.key)), issuesOf(repo.key)));
  }, [view, pending, clock, overlays, runs, focuses, issuesOf, states]);
  const paused = useMemo(() => pausedAfter(allRuns, states), [allRuns, states]);
  const repoStates = useMemo(() => {
    const map = new Map<string, RepoState>();
    for (const r of modelRepos) map.set(`${r.account_id}/${r.full_name}`, r.state);
    for (const [key, st] of states) map.set(key, st);
    return map;
  }, [modelRepos, states]);
  const issueByKey = useMemo(() => {
    const map = new Map<string, IssueModel>();
    for (const [repoKey, list] of reportIssues) {
      for (const issue of list) map.set(`${repoKey}#${String(issue.number)}`, issue);
    }
    for (const repo of modelRepos) {
      const prefix = `${repo.account_id}/${repo.full_name}#`;
      for (const issue of repo.issues) map.set(`${prefix}${String(issue.number)}`, issue);
    }
    return map;
  }, [modelRepos, reportIssues]);
  const workerByKey = useMemo(() => new Map(workers.map((w) => [w.issue, w])), [workers]);
  const pulls = useMemo(() => {
    const byIssue = new Map<string, PullStatus>();
    const byPr = new Map<string, PullStatus>();
    for (const snap of snapshots) {
      for (const row of snap.dashboard) {
        const prefix = `${snap.account}/${row.full_name}#`;
        for (const pull of row.pulls) {
          byPr.set(`${prefix}${String(pull.number)}`, pull);
          for (const n of pull.linked_issues) {
            const key = `${prefix}${String(n)}`;
            const existing = byIssue.get(key);
            if (
              existing === undefined ||
              (existing.checks !== "failure" && pull.checks === "failure")
            ) {
              byIssue.set(key, pull);
            }
          }
        }
      }
    }
    return { byIssue, byPr };
  }, [snapshots]);
  const queuePositions = useMemo(() => repoQueuePositions(modelRepos), [modelRepos]);
  const background = useMemo(() => {
    const pass: PassProgress | null =
      classifierPass !== null && classifierPass !== undefined && !classifierPass.complete
        ? {
            running: true,
            read: classifierPass.done,
            planned: classifierPass.total,
            finishing: classifierPass.finishing,
          }
        : null;
    return releaseBackground({
      orchestrator: orchestrator === true,
      dispatcher,
      workers,
      repoStates,
      halted,
      triage,
      pass,
      now: shownAt,
    });
  }, [orchestrator, dispatcher, workers, repoStates, halted, triage, classifierPass, shownAt]);
  // A run that ended: the classifier was asked for a poll, so its report has the release closed
  // a moment later; the milestone lines and the board read again too.
  useEffect(() => {
    if (ended === 0) return undefined;
    const timer = setTimeout(() => {
      fetchReport();
      setMilestones((m) => m + 1);
      announceRepoPoll();
    }, RUN_END_READ_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [ended, fetchReport]);
  // Search and batch edits over what the tree shows (#1707).
  const names = usePriorityNames();
  const batch = useReleaseBatch({
    repos,
    names,
    onNote: setNote,
    onReport: fetchReport,
    onMoved: (repo, items, to) => {
      const at = Date.now();
      const target = pendingTarget(to, repo.releases);
      setPending((p) =>
        movePending(
          p,
          repo.key,
          items.map((i) => moved(i, target, repo.releases)),
          target,
          at,
          at,
        ),
      );
    },
  });

  // "Issues hinzufügen" offers the repos the repo filter leaves; all of them when it leaves none.
  const targets = batch.scope.length > 0 ? batch.scope : repos;

  const repoKeys = repos.map((r) => `${r.accountId}\n${r.fullName}`).join("\t");
  const running = runs.some((r) => r.status === "running" || r.status === "pending");
  useEffect(() => {
    let live = true;
    const read = () => {
      releaseRuns().then(
        (all) => {
          if (!live) return;
          const before = statuses.current;
          statuses.current = runStatuses(all);
          if (before !== null && runEnded(before, all)) setEnded((n) => n + 1);
          setAllRuns(all);
          setRuns(activeRuns(all, Date.now(), RUN_DONE_MS));
        },
        () => undefined,
      );
      releaseSuggestions().then(
        (all) => {
          if (live) setSuggestions(all);
        },
        () => undefined,
      );
      const pairs = repoKeys === "" ? [] : repoKeys.split("\t").map((k) => k.split("\n"));
      storedRepoStates(pairs.map(([account = ""]) => account)).then(
        (read) => {
          if (live) setStates(read);
        },
        () => undefined,
      );
      Promise.all(
        pairs.map(([account = "", repo = ""]) =>
          ownSessionList(account, repo).catch((): OwnSession[] => []),
        ),
      ).then(
        (lists) => {
          if (live) setSessions(lists.flat().filter((s) => s.release != null && !s.ended));
        },
        () => undefined,
      );
    };
    read();
    const timer = setInterval(read, running ? RUN_POLL_MS : REFRESH_MS);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [repoKeys, running, manageTick, clock]);

  const actions: PlanActions = {
    pausedOf: (repo) => {
      const after = paused.get(repo.key);
      return after === undefined ? null : { ...after, busy: starting.has(repo.key) };
    },
    onStart: (repo) => {
      const key = repo.key;
      if (starting.has(key)) return;
      setStarting((all) => new Set(all).add(key));
      const done = () => {
        setStarting((all) => {
          const rest = new Set(all);
          rest.delete(key);
          return rest;
        });
      };
      // The same switch as the sidebar's: it stores the state, tells every view and the toast,
      // and sets the repo up on the forge again.
      switchRepoWork(repo.accountId, repo.fullName, "paused").then(
        () => {
          setStates((all) => new Map(all).set(key, "active"));
          done();
        },
        () => {
          done();
          setNote(t("releaseRun.startFailed"));
        },
      );
    },
    onAdd: (repo, release) => {
      setDialog(
        release === undefined
          ? { kind: "add", key: repo.key }
          : { kind: "add", key: repo.key, release },
      );
    },
    onCut: (repo) => {
      setDialog({ kind: "cut", repo });
    },
    onName: (repo) => {
      setDialog({ kind: "name", repo, fresh: false });
    },
    onFocus: (repo, choice, label) => {
      // The row and the menu read the one focus of the repo: shown at once, marked while it is
      // saved, back as it was when it fails (#1512).
      const key = repo.key;
      setFocuses((all) => new Map(all).set(key, { choice }));
      setReleaseFocus(repo.accountId, repo.fullName, choice).then(
        (stored) => {
          const at = Date.now();
          setFocuses((all) => new Map(all).set(key, { choice: stored, saved: at }));
          setNote(t("releaseFocus.saved", { repo: repo.fullName, what: label }));
          fetchReport();
        },
        () => {
          setFocuses((all) => {
            const rest = new Map(all);
            rest.delete(key);
            return rest;
          });
          setNote(t("releaseFocus.failed"));
        },
      );
    },
    workOf: (repo, release) => work.get(overlayKey(repo.key, release)) ?? null,
    focusSaving: (repo) => {
      const o = focuses.get(repo.key);
      return o !== undefined && o.saved === undefined;
    },
    manage: {
      onCreate: (repo) => {
        setDialog({ kind: "name", repo, fresh: true });
      },
      onBring: async (repo, number, release) => {
        try {
          await bringBlocker(repo.accountId, repo.fullName, number, release);
          const blocker = [
            ...repo.items,
            ...laterReleases(repo).flatMap((r) => r.items),
            ...(repo.loose ?? []),
          ].find((i) => i.repo === undefined && i.number === number);
          if (blocker !== undefined) {
            const to = release === null || release.next === true ? "next" : release.id;
            const at = Date.now();
            setPending((p) =>
              movePending(p, repo.key, [moved(blocker, to, repo.releases)], to, at, at),
            );
          }
          milestonesChanged();
        } catch {
          setNote(t("releasePlan.addFailed"));
        }
        fetchReport();
      },
      onMove: (repo, item, release) => {
        setDialog({ kind: "move", repo, item, release });
      },
      onComplete: (repo, release) => {
        setDialog({ kind: "complete", repo, release });
      },
      onSession: (repo, release) => {
        setDialog({ kind: "session", repo, release });
      },
      onRemove: (repo, release) => {
        if (work.has(overlayKey(repo.key, release.id))) return;
        setDialog({ kind: "remove", repo, release });
      },
      onEdit: (repo, release, moveDate) => {
        // "Datum verschieben" suggests a week from today.
        const suggestedDate = moveDate ? isoDay(new Date(), 7) : undefined;
        setDialog({ kind: "edit", repo, release, moveDate, suggestedDate });
      },
      onCloseRelease: (repo, release) => {
        if (work.has(overlayKey(repo.key, release.id))) return;
        setDialog({ kind: "remove", repo, release, closing: true });
      },
      onReopenClosed: (repo, release) => {
        runReopenClosed(repo, release, false);
      },
      onSettings: (repo) => {
        setDialog({ kind: "settings", repo });
      },
      sessionOf: (repo, release) =>
        sessions.find(
          (s) =>
            s.account === repo.accountId &&
            s.repo === repo.fullName &&
            s.release?.milestone === release,
        ) ?? null,
      onShowSession: (session) => {
        announceStarted(session);
        router.openRepo(`${session.account}/${session.repo}`);
      },
      runsOf: (repo) =>
        runs.filter((r) => r.event.account === repo.accountId && r.event.repo === repo.fullName),
      onRun: (run) => {
        setDialog({ kind: "run", run });
      },
      suggestionsOf: (repo) => suggestionsOf(suggestions, repo.accountId, repo.fullName),
      onSuggestions: (repo) => {
        setDialog({ kind: "suggestions", repo });
      },
    },
    milestones,
    statusOf: (repo, item, hasShownBlockers) => {
      if (orchestrator !== true) return null;
      const itemRepoFull = item.repo ?? repo.fullName;
      const itemRepoKey = `${repo.accountId}/${itemRepoFull}`;
      const key = `${itemRepoKey}#${String(item.number)}`;
      const issue = issueByKey.get(key);
      const worker = workerByKey.get(key);
      const prNumber = issue?.pull?.number;
      const pull =
        (prNumber === undefined
          ? undefined
          : pulls.byPr.get(`${itemRepoKey}#${String(prNumber)}`)) ?? pulls.byIssue.get(key);
      const mergeNumber = prNumber ?? pull?.number;
      const mergeGate =
        controlState !== null && mergeNumber !== undefined
          ? gateOf(controlState, pullKey(repo.accountId, itemRepoFull, mergeNumber))
          : undefined;
      const repoState =
        repoStates.get(itemRepoKey) ??
        (item.repo !== undefined
          ? undefined
          : repo.autopilotOff === true
            ? "observed"
            : repo.autopilotPaused === true
              ? "paused"
              : "active");
      const focusId = repo.focus?.release_id;
      const focusRelease =
        focusId === undefined
          ? repo.releases?.find((r) => r.next === true)
          : repo.releases?.find((r) => r.id === focusId);
      return releaseItemStatus({
        item,
        issue,
        worker,
        pull,
        mergeGate,
        repoState,
        repoFocusTitle: focusRelease?.title ?? null,
        hasShownBlockers,
        queuePosition: queuePositions.get(key) ?? null,
        dispatcher,
        halted,
        triage,
        repoScope: { account: repo.accountId, repo: itemRepoFull },
        now: shownAt,
      });
    },
  };

  const finish = (key: string) => {
    setWork((all) => endWork(all, key));
  };

  // The sheet closes at once; the row shows the removal and goes once the forge confirmed it,
  // without waiting for the classifier's next poll (#1512).
  const runRemoval = (
    repo: ReleaseRepoView,
    release: ReleaseRef,
    request: ReleaseRemoveRequest,
    preview: ReleaseRemovePreview,
  ) => {
    setDialog(null);
    const key = overlayKey(repo.key, release.id);
    const snapshot = repo.releases?.find((r) => r.id === release.id) ?? null;
    const kind = request.mode === "close" ? "close" : "remove";
    let last: ReleaseRemoveProgress | null = null;
    const started = Date.now();
    setWork((all) => startWork(all, key, kind, started));
    removeRelease(repo.accountId, repo.fullName, request, (step) => {
      last = step;
      setWork((all) => stepWork(all, key, step));
    }).then(
      (removal) => {
        finish(key);
        if (removal.outcome !== "done") {
          setNote(refusalText(removal.refusal, preview.title));
          return;
        }
        setOverlays((all) => new Map(all).set(key, removedOverlay(removal, request, Date.now())));
        milestonesChanged();
        const text = removalNote(removal, request.open_to.kind === "next");
        if (removal.mode === "close") {
          setNote(text);
          setReopen({
            note: text,
            repo,
            release: { id: release.id, title: removal.title },
            snapshot,
            moved: removal.moved,
          });
        } else {
          announceRepoNote(text);
        }
        fetchReport();
      },
      () => {
        finish(key);
        setNote(removalFailedText(preview.title, request.mode, last));
        // Issues that moved before the failure stay where they went: read them again.
        if (last !== null) fetchReport();
      },
    );
  };

  const runReopen = () => {
    if (reopen === null || reopen.busy === true) return;
    const { repo, release, snapshot, moved } = reopen;
    const key = overlayKey(repo.key, release.id);
    setReopen({ ...reopen, busy: true });
    editRelease(repo.accountId, repo.fullName, {
      milestone: release.id,
      open: true,
      trigger: "reopen",
    }).then(
      (edited) => {
        setReopen(null);
        if (edited.outcome !== "done") {
          setNote(t("releaseMenu.reopenFailed"));
          return;
        }
        setOverlays((all) => {
          const rest = new Map(all);
          if (snapshot === null) rest.delete(key);
          else rest.set(key, reopenedOverlay(snapshot, moved, Date.now()));
          return rest;
        });
        setNote(t("releaseMenu.reopened", { title: edited.title }));
        milestonesChanged();
        fetchReport();
      },
      () => {
        setReopen(null);
        setNote(t("releaseMenu.reopenFailed"));
      },
    );
  };

  // "Wieder öffnen" under "N abgeschlossen" (#1419): it asks first when another release would
  // become the next one, then shows the release among the open ones at once.
  const runReopenClosed = (repo: ReleaseRepoView, release: ClosedRelease, confirmed: boolean) => {
    const key = overlayKey(repo.key, release.id);
    if (work.has(key)) return;
    setReopenAsk(null);
    setWork((all) => startWork(all, key, "reopen", Date.now()));
    editRelease(repo.accountId, repo.fullName, {
      milestone: release.id,
      open: true,
      trigger: "reopen_closed",
      confirmed,
    }).then(
      (edited) => {
        finish(key);
        if (edited.outcome === "confirm") {
          const text = edited.warnings.map(editWarningText).join(" ");
          setNote(text);
          setReopenAsk({ note: text, repo, release });
          return;
        }
        if (edited.outcome !== "done") {
          setNote(t("releaseMenu.reopenFailed"));
          return;
        }
        const restore: PlannedRelease = {
          id: release.id,
          title: edited.title,
          ...(edited.due === null ? {} : { due: edited.due }),
          items: [],
        };
        setOverlays((all) => new Map(all).set(key, { restore, saved: Date.now() }));
        setNote(t("releaseMenu.reopened", { title: edited.title }));
        milestonesChanged();
        fetchReport();
      },
      () => {
        finish(key);
        setNote(t("releaseMenu.reopenFailed"));
      },
    );
  };

  const afterMove = (repo: ReleaseRepoView, item: ReleaseItem, chosen: ReleaseChosen) => {
    setDialog(null);
    const label = `${repo.fullName} #${String(item.number)}`;
    const { option } = chosen;
    // Saved already: it shows where it went until the report has it (#1817).
    const to = pendingTarget(option.destination, repo.releases);
    const at = Date.now();
    setPending((p) => movePending(p, repo.key, [moved(item, to, repo.releases)], to, at, at));
    setNote(
      option.key === "none"
        ? t("releasePlan.removed", { item: label })
        : option.title === null
          ? t("releasePlan.boardAdded", { item: label })
          : t("releasePlan.moved", { item: label, title: option.title }),
    );
    fetchReport();
  };

  const afterCut = (repo: ReleaseRepoView, outcome: ReleaseCutOutcome) => {
    setDialog(null);
    setPending((p) => clearPending(p, repo.key));
    milestonesChanged();
    const parts = [t("releasePlan.cutDone", { repo: repo.fullName })];
    if (outcome.milestone_kept !== null) {
      parts.push(t("releasePlan.cutKept", { title: outcome.milestone_kept }));
    }
    if (outcome.started !== null) parts.push(t("releasePlan.named", { title: outcome.started }));
    setNote(parts.join(" "));
    fetchReport();
  };

  return (
    <div className="release" aria-busy={busy} data-testid="release">
      <div className="release__bar">
        {/* Only the time of the last poll; loading, busy and errors show once below (#337). */}
        {earlierAt === null ? (
          <p className="release__polled" data-testid="release-polled">
            {polled}
          </p>
        ) : (
          // The releases still are the ones from earlier; fresh ones replace them (#1694).
          <p
            className="release__polled release__earlier"
            title={t("startup.releasesEarlierHint", { time: formatDateTime(earlierAt) })}
            data-testid="release-earlier"
          >
            {t("startup.earlier", { time: formatEarlier(earlierAt, shownAt) })}
          </p>
        )}
        {targets[0] !== undefined && (
          <Button
            variant="secondary"
            className="release__add"
            // Planning needs the releases of the repos: it waits for the plan (#1692).
            locked={
              view.kind === "ready" || view.kind === "empty" ? null : t("startDialog.lockedRelease")
            }
            onClick={() => {
              // With exactly one repo chosen it is the one the dialog starts on (#1844).
              if (targets[0] !== undefined) setDialog({ kind: "add", key: targets[0].key });
            }}
            data-testid="release-add"
          >
            <Icon name="plus" />
            {t("releasePlan.add")}
          </Button>
        )}
        <Button
          variant="secondary"
          className="release__refresh"
          onClick={load}
          busy={busy}
          data-testid="release-refresh"
        >
          <Icon name="sync" />
          {t(busy ? "dashboard.releaseRefreshing" : "dashboard.releaseRefresh")}
        </Button>
      </div>
      <SummaryCopy repos={batch.scope} />

      {notice === "unavailable" && (
        <p className="orch-status" role="status" data-testid="release-unavailable">
          {t("dashboard.releaseUnavailable")}
        </p>
      )}
      {notice === "error" && failure !== null && (
        <div className="orch-error">
          <ErrorBar
            testId="release-error"
            message={t(FAILURE_TEXT[failure])}
            actionLabel={t("dashboard.orchRetry")}
            onAction={load}
          />
          {view.kind === "loading" && <p className="orch-status">{t("dashboard.orchErrorHint")}</p>}
        </div>
      )}
      {notice === "busy" && (
        <p className="orch-status" role="status" data-testid="release-busy">
          {t("dashboard.releaseBusy")}
        </p>
      )}
      {notice === "loading" && (
        <div className="release__loading" data-testid="release-loading">
          <LoadLine what="release" pending />
        </div>
      )}
      {view.kind === "empty" && (
        <Notice
          testId="release-empty"
          title={t("dashboard.releaseEmptyTitle")}
          text={t("dashboard.releaseEmptyText")}
        />
      )}
      {background !== null && (
        <ReleaseActivityBar
          background={background}
          onSessions={() => {
            router.showBoard("sessions");
          }}
          onStatus={statusAccess === null ? null : statusAccess.open}
        />
      )}
      {view.kind === "ready" && batch.bar}
      {view.kind === "ready" && (
        <ReleaseTreeView repos={batch.repos} onOpen={onOpen} actions={actions} batch={batch.tree} />
      )}
      <p className="release__note" role="status" aria-live="polite" data-testid="release-note">
        {note ?? ""}
        {note !== null && reopen !== null && reopen.note === note && (
          <>
            {" "}
            {reopen.busy === true ? (
              <span className="release-row__work" data-testid="release-reopen-busy">
                <WorkingMark />
                {t("releaseRemove.reopening")}
              </span>
            ) : (
              <button
                type="button"
                className="release__note-action"
                aria-label={t("releaseMenu.reopenFor", { title: reopen.release.title })}
                onClick={runReopen}
                data-testid="release-reopen"
              >
                {t("releaseMenu.reopen")}
              </button>
            )}
          </>
        )}
        {note !== null && reopenAsk !== null && reopenAsk.note === note && (
          <>
            {" "}
            <button
              type="button"
              className="release__note-action"
              aria-label={t("releaseMenu.reopenAnywayFor", { title: reopenAsk.release.title })}
              onClick={() => {
                runReopenClosed(reopenAsk.repo, reopenAsk.release, true);
              }}
              data-testid="release-reopen-anyway"
            >
              {t("releaseMenu.reopenAnyway")}
            </button>
          </>
        )}
      </p>
      {dialog?.kind === "add" && (
        <ReleaseAddDialog
          targets={targets.map(targetOf)}
          initial={dialog.key}
          issuesOf={issuesOf}
          // Its own issues only: a dependency of another repo listed under a member (`repo`)
          // has a number of that repo and must not hide the same number here.
          membersOf={(key) =>
            new Set(
              repos
                .find((r) => r.key === key)
                ?.items.filter((i) => i.repo === undefined)
                .map((i) => i.number) ?? [],
            )
          }
          releasesOf={(key) => addReleasesOf(repos, key, dialog)}
          initialRelease={dialog.release ?? null}
          onCreate={(target) => {
            const repo = repos.find((r) => r.key === target.key);
            if (repo !== undefined) setDialog({ kind: "name", repo, fresh: true, add: true });
          }}
          onDone={(target, items, release, saving) => {
            // The issues show in the chosen release at once, the next one or a later one; a
            // failed save takes them back with a note (#1817).
            setDialog(null);
            const releases = repos.find((r) => r.key === target.key)?.releases;
            const to = pendingTarget(release.destination, releases);
            const at = Date.now();
            const shown = items.map((i) => moved(i, to, releases));
            const numbers = items.map((i) => i.number);
            setPending((p) => movePending(p, target.key, shown, to, at));
            saving.then(
              () => {
                setPending((p) => savedPending(p, target.key, numbers, at, Date.now()));
                setNote(
                  release.next || release.title === null
                    ? tp("releasePlan.added", items.length)
                    : tp("releaseMembers.taken", items.length, { title: release.title }),
                );
                fetchReport();
              },
              () => {
                setPending((p) => dropPending(p, target.key, numbers, at));
                setNote(t("releasePlan.addFailed"));
                fetchReport();
              },
            );
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "cut" && (
        <ReleaseCutDialog
          target={targetOf(dialog.repo)}
          count={dialog.repo.progress.total}
          later={laterOf(view, dialog.repo)}
          onDone={(outcome) => {
            afterCut(dialog.repo, outcome);
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "name" && (
        <ReleaseNameDialog
          target={targetOf(dialog.repo)}
          fresh={dialog.fresh}
          onDone={(created) => {
            if (!created.next) {
              // Shown at once, so issues added to it right away have their place (#1817).
              const key = overlayKey(dialog.repo.key, created.id);
              const shell: PlannedRelease = { id: created.id, title: created.title, items: [] };
              setOverlays((all) => new Map(all).set(key, { restore: shell, saved: Date.now() }));
            }
            setDialog(
              dialog.add === true
                ? {
                    kind: "add",
                    key: dialog.repo.key,
                    release: created.id,
                    created: {
                      id: created.id,
                      title: created.title,
                      items: [],
                      ...(created.next ? { next: true } : {}),
                    },
                  }
                : null,
            );
            milestonesChanged();
            setNote(
              t(dialog.fresh ? "releasePlan.created" : "releasePlan.namedIn", {
                repo: dialog.repo.fullName,
                title: created.title,
              }),
            );
            fetchReport();
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "remove" && (
        <ReleaseRemoveDialog
          target={targetOf(dialog.repo)}
          release={dialog.release}
          closing={dialog.closing === true}
          onConfirm={(request, preview) => {
            runRemoval(dialog.repo, dialog.release, request, preview);
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "edit" && (
        <ReleaseEditDialog
          target={targetOf(dialog.repo)}
          release={{ id: dialog.release.id, title: dialog.release.title }}
          moveDate={dialog.moveDate}
          suggestedDate={dialog.suggestedDate}
          onSaving={(saved) => {
            const key = overlayKey(dialog.repo.key, dialog.release.id);
            setOverlays((all) => new Map(all).set(key, { title: saved.title, due: saved.due }));
          }}
          onDone={(done) => {
            const key = overlayKey(dialog.repo.key, dialog.release.id);
            const at = Date.now();
            setOverlays((all) => {
              const o = all.get(key);
              return o === undefined ? all : new Map(all).set(key, { ...o, saved: at });
            });
            setDialog(null);
            milestonesChanged();
            setNote(t("releaseMenu.saved", { title: done.title }));
            fetchReport();
          }}
          onFailed={() => {
            const key = overlayKey(dialog.repo.key, dialog.release.id);
            setOverlays((all) => {
              const rest = new Map(all);
              rest.delete(key);
              return rest;
            });
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "complete" && (
        <ReleaseCompleteDialog
          target={targetOf(dialog.repo)}
          release={dialog.release}
          autopilot={autopilotOf(states.get(dialog.repo.key))}
          next={nextAfter(dialog.repo.releases ?? [], dialog.release.id)?.title ?? null}
          onStarted={(run) => {
            const key = dialog.repo.key;
            setPending((p) => clearPending(p, key));
            milestonesChanged();
            // Its end is seen even when it ends before the next read of the runs.
            statuses.current = new Map(statuses.current ?? []).set(run.id, run.status);
            setRuns((all) => [run, ...all.filter((r) => r.id !== run.id)]);
            setAllRuns((all) => [run, ...all.filter((r) => r.id !== run.id)]);
            if (run.event.paused_autopilot === true) {
              setStates((all) => new Map(all).set(key, "paused"));
              // The sidebar, the board and the toast learn of the pause like of any other.
              announceRepoWork(dialog.repo.fullName, "pause");
            }
            setDialog({ kind: "run", run });
            fetchReport();
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "run" && (
        <ReleaseRunDialog
          run={dialog.run}
          onChanged={() => {
            setManageTick((n) => n + 1);
          }}
          onDiscarded={(gone) => {
            setRuns((all) => all.filter((r) => r.id !== gone.id));
            setAllRuns((all) => all.filter((r) => r.id !== gone.id));
            setDialog(null);
            milestonesChanged();
            setManageTick((n) => n + 1);
            fetchReport();
          }}
          onClose={() => {
            setDialog(null);
            setManageTick((n) => n + 1);
            fetchReport();
          }}
        />
      )}
      {dialog?.kind === "suggestions" && (
        <ReleaseSuggestionsDialog
          target={targetOf(dialog.repo)}
          suggestions={suggestionsOf(suggestions, dialog.repo.accountId, dialog.repo.fullName)}
          onChanged={(text) => {
            setNote(text);
            setManageTick((n) => n + 1);
            fetchReport();
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "settings" && (
        <ReleaseSettingsDialog
          target={targetOf(dialog.repo)}
          onSaved={() => {
            setDialog(null);
            setNote(t("releaseRun.saved", { repo: dialog.repo.fullName }));
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "session" && (
        <ReleaseSessionDialog
          target={targetOf(dialog.repo)}
          release={dialog.release}
          onStarted={(session) => {
            setDialog(null);
            setSessions((all) => [...all.filter((s) => s.id !== session.id), session]);
            setNote(t("releaseRun.sessionStarted", { title: dialog.release.title }));
            announceStarted(session);
            router.openRepo(`${session.account}/${session.repo}`);
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
      {batch.dialogs}
      {dialog?.kind === "move" && (
        <ReleaseChoiceDialog
          target={{
            ...targetOf(dialog.repo),
            number: dialog.item.number,
            item: `${dialog.repo.fullName} #${String(dialog.item.number)}`,
            title:
              dialog.release === null || dialog.release === "none"
                ? undefined
                : dialog.release.title,
            inNext: dialog.release === null,
            dependency: dialog.item.reason === "dependency",
          }}
          releases={dialog.repo.releases ?? []}
          nextItems={dialog.repo.items}
          onDone={(chosen) => {
            afterMove(dialog.repo, dialog.item, chosen);
          }}
          onClose={() => {
            setDialog(null);
          }}
        />
      )}
    </div>
  );
}
