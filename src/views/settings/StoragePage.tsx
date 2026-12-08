// Settings › Storage (#971): first the disk, with the warning while it runs low and what fills it
// (#970, "other programs" named in parts), then the automatic cleanup in one line, the build
// output of the working copies (removed on request, per copy who uses it), large folders of the
// user's own as suggestions (only after a confirmation), those of each worker machine (#1680,
// removed there after a confirmation here), the cleanup's leftovers with unsaved work (#771,
// formerly on the status page), and per coding agent what Gitoodo's
// runs still keep on this computer. The dispatcher
// measures in the background; the page only reads the result. Free space and size are the
// dispatcher's live reading, the same one behind the warning and the worker gate.

import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import {
  autocleanAct,
  autocleanReveal,
  autocleanRepoBuildWhenShort,
  autocleanSafeWorktrees,
  autocleanSetRepoBuildWhenShort,
  autocleanSetSafeWorktrees,
  hygieneRequest,
  openUrl,
  storageOverview,
} from "../../core/api";
import { AGENT_NAME } from "../../core/aiModels";
import type {
  AgentStorage,
  BuildBudget,
  CopyUsage,
  AutoClean,
  AutoCleanBreakdown,
  AutoCleanPart,
  CleanupAdvice,
  CleanupSuggestion,
  DiskUsage,
  HistoryFacts,
  HostOffer,
  HostRemoval,
  RepoBuild,
  StorageFreed,
  StorageOverview,
  WorktreeFacts,
} from "../../core/types";
import {
  formatAge,
  formatBytes,
  formatCount,
  t,
  tp,
  type MessageKey,
  type PluralKey,
} from "../../i18n";
import { freeSplit, gbFigure, needSplit, type FreeSplit } from "./cleanupLimits";
import { AgentIcon } from "../../ui/AgentIcon";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { EmptyState } from "../../ui/EmptyState";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import { SectionHeader } from "../../ui/SectionHeader";
import { Page, Switch, type FocusSection } from "./GeneralPages";
import { StorageLimits } from "./StorageLimits";
import {
  buildNames,
  buildPhase,
  copyState,
  diskLayout,
  diskMarks,
  type DiskMarks,
  liveUsage,
  offerBytes,
  pickedBytes,
  preselected,
  pullFact,
  safeTrees,
  shortPath,
  treeFacts,
  shownAgents,
  type BuildPhase,
  type DiskPart,
  type OtherPart,
  autoLine,
  partNotes,
  type PartNote,
  cleaningNow,
  repoBuild,
  repoPhase,
  type RepoPhase,
  hostOffers,
  refusalKey,
  type HostOffers,
  type KeptKey,
} from "./storage";
import "../dashboard/LabelDialog.css";
import { diskAlert, diskBody, diskNeedsYou, diskTitle, type DiskAlert } from "../shell/disk";
import { useDispatcherStatus } from "../shell/useDispatcherStatus";
import { LeftoverSection } from "../status/Leftovers";
import { useHygiene } from "../status/useHygiene";
import { useNow } from "../../state/sync";
import { errorMessage } from "../quit/model";
import "./StoragePage.css";

const PAGE = "settings-storage";
/** The request id of "Remove your repositories' build output" (`service::REPO_BUILD`). */
const REPO_BUILD = "repo_build";

/** "Last cleaned 2 days ago: 14 items, 97 MB". */
function freedText(key: PluralKey, freed: StorageFreed, now: number): string {
  return tp(key, freed.items, {
    age: formatAge(Math.max(0, now - freed.at * 1000)),
    size: formatBytes(freed.bytes),
  });
}

function AgentRow({ row, now }: { readonly row: AgentStorage; readonly now: number }) {
  const name = AGENT_NAME[row.agent];
  return (
    <li className="list-row storage-agent" data-testid={`${PAGE}-agent-${row.agent}`}>
      <AgentIcon agent={row.agent} model={null} decorative />
      <span className="storage-agent__text">
        <span className="list-row__text">
          <span className="list-row__label">{name}</span>
          <span className="list-row__value list-row__value--fixed">
            {row.runs > 0 || row.bytes > 0
              ? tp("storage.held", row.runs, { size: formatBytes(row.bytes) })
              : t("storage.nothingHeld")}
          </span>
        </span>
        {row.last !== null && (
          <span className="settings-switch__hint">
            {freedText("storage.lastCleaned", row.last, now)}
          </span>
        )}
      </span>
    </li>
  );
}

const PART_LABEL: Record<DiskPart["id"], MessageKey> = {
  worktrees: "storage.partWorktrees",
  build: "storage.partBuild",
  agents: "storage.partAgents",
  own: "storage.partOwn",
  repos: "storage.partRepos",
  other: "storage.partOther",
  free: "storage.partFree",
};

const WAITING_TEXT: Record<Extract<BuildPhase, { kind: "waiting" }>["why"], MessageKey> = {
  queued: "storage.buildQueued",
  behind: "storage.buildWaitingBehind",
  offline: "storage.buildWaitingOffline",
};

/**
 * Where a removal of build output stands, next to the button that started it: waiting for the
 * dispatcher, the bytes removed so far, then what it freed or why not everything went.
 */
function BuildStatus({ phase }: { readonly phase: BuildPhase }) {
  const id = `${PAGE}-build-status`;
  switch (phase.kind) {
    case "idle":
      return null;
    case "waiting":
      return (
        <p className="settings-switch__hint" role="status" data-testid={id}>
          {t(WAITING_TEXT[phase.why])}
        </p>
      );
    case "running":
      return (
        <p className="settings-switch__hint" role="status" data-testid={id}>
          {t(phase.run.auto ? "storage.buildRunningAuto" : "storage.buildRunning", {
            size: formatBytes(phase.run.bytes),
          })}
        </p>
      );
    case "done": {
      const { run } = phase;
      return (
        <>
          <p
            className={run.folders > 0 ? "storage-result" : "settings-switch__hint"}
            role="status"
            data-testid={id}
          >
            {run.folders > 0
              ? t("storage.buildDone", { size: formatBytes(run.bytes) })
              : t("storage.buildNothing")}
          </p>
          {run.failed > 0 && (
            <ErrorBar
              message={t("storage.buildPartly", { message: run.error ?? "" })}
              testId={`${PAGE}-build-partly`}
            />
          )}
        </>
      );
    }
  }
}

/**
 * The build output of the user's own repositories (#1418): it goes by itself when space is short
 * (#1804); the button takes it now. It asks first and lists every folder that goes; once
 * confirmed it says the removal waits, then runs with what went so far, then what it freed. While
 * it waits or runs, the button stays and says so instead of asking again.
 */
export function RepoBuildAction({
  items,
  bytes,
  phase,
  onConfirm,
  testId,
}: {
  readonly items: readonly RepoBuild[];
  readonly bytes: number;
  readonly phase: RepoPhase;
  readonly onConfirm: () => void;
  readonly testId: string;
}) {
  const [asking, setAsking] = useState(false);
  const busy = phase.kind === "queued" || phase.kind === "running";
  const line =
    phase.kind === "queued"
      ? t("storage.repoBuildQueued")
      : phase.kind === "running"
        ? t("storage.repoBuildRunning", { size: formatBytes(phase.freed) })
        : phase.kind === "done"
          ? t("storage.repoBuildDone", { size: formatBytes(phase.freed) })
          : null;
  if (items.length === 0 && line === null) return null;
  return (
    <>
      {line !== null && (
        <p
          className="settings-switch__hint"
          role="status"
          aria-live="polite"
          data-testid={`${testId}-${phase.kind}`}
        >
          {line}
        </p>
      )}
      {items.length > 0 && !busy && (
        <p className="settings-switch__hint" data-testid={`${testId}-hint`}>
          {t("storage.repoBuildHint", { size: formatBytes(bytes) })}
        </p>
      )}
      {(items.length > 0 || busy) && (
        <div className="wizard-actions wizard-actions--start">
          <Button
            variant="secondary"
            disabled={busy}
            busy={busy}
            onClick={() => {
              setAsking(true);
            }}
            data-testid={testId}
          >
            {busy
              ? t("storage.repoBuildAlready")
              : t("storage.repoBuildAct", { size: formatBytes(bytes) })}
          </Button>
        </div>
      )}
      {asking && !busy && (
        <ConfirmRemove
          title={t("storage.repoBuildConfirmTitle")}
          text={t("storage.repoBuildConfirmText", { size: formatBytes(bytes) })}
          list={items.map((i) => `${shortPath(i.path)} · ${formatBytes(i.bytes)}`)}
          onConfirm={() => {
            setAsking(false);
            onConfirm();
          }}
          onCancel={() => {
            setAsking(false);
          }}
        />
      )}
    </>
  );
}

/** What the user's repositories hold, where a requested removal stands, and how to ask for it. */
interface RepoOffer {
  readonly items: readonly RepoBuild[];
  readonly bytes: number;
  readonly phase: RepoPhase;
  readonly onConfirm: () => void;
}

/**
 * The warning while the disk runs low: what Gitoodo did and what the user can do – the button
 * for Gitoodo's own build output and the confirmed removal of the user's repositories' build
 * output (#1418).
 */
function DiskWarning({
  alert,
  usage,
  busy,
  onRemove,
  status,
  repo,
}: {
  readonly alert: DiskAlert;
  readonly usage: DiskUsage | null;
  readonly busy: boolean;
  readonly onRemove: () => void;
  /** The removal's progress, shown here instead of under the build section. */
  readonly status: ReactNode;
  /** Build output in the user's own repositories: goes when short, or now on request. */
  readonly repo: RepoOffer;
}) {
  // Only this computer's build output is in reach; a worker machine frees space there.
  const here = alert.host === null;
  const removable = here ? (usage?.build_bytes ?? 0) : 0;
  const offerRepo =
    here && alert.cleaning !== true && (repo.items.length > 0 || repo.phase.kind !== "idle");
  return (
    <div
      className="storage-warning"
      data-level={alert.level}
      role="status"
      data-testid={`${PAGE}-warning`}
    >
      <p className="storage-warning__title">{diskTitle(alert)}</p>
      <p className="storage-warning__text">{diskBody(alert, true)}</p>
      {here &&
        alert.cleaning !== true &&
        (removable > 0 ? (
          <div className="wizard-actions wizard-actions--start">
            <Button
              variant="primary"
              onClick={onRemove}
              busy={busy}
              data-testid={`${PAGE}-warning-remove`}
            >
              {t("storage.diskRemoveBuild", { size: formatBytes(removable) })}
            </Button>
          </div>
        ) : (
          status === null &&
          !offerRepo && <p className="storage-warning__text">{t("storage.diskNoBuild")}</p>
        ))}
      {offerRepo && (
        <RepoBuildAction
          items={repo.items}
          bytes={repo.bytes}
          phase={repo.phase}
          onConfirm={repo.onConfirm}
          testId={`${PAGE}-warning-repo`}
        />
      )}
      {status}
    </div>
  );
}

const OTHER_LABEL: Record<OtherPart["key"], MessageKey> = {
  build: "storage.otherBuild",
  projects: "storage.otherProjects",
  temp: "storage.otherTemp",
  caches: "storage.otherCaches",
  xcode: "storage.otherXcode",
  agents: "storage.otherAgents",
  apps: "storage.otherApps",
  rest: "storage.otherRest",
};

/** Below "Your repositories" the parts need no "of your repositories" (#1809). */
const REPO_LABEL: Record<OtherPart["key"], MessageKey> = {
  ...OTHER_LABEL,
  build: "storage.reposBuild",
  projects: "storage.reposCode",
};

/** "12 GB", or "at least 12 GB" when the walk ran out of time. */
function sizeText(bytes: number, complete: boolean): string {
  return complete ? formatBytes(bytes) : t("storage.atLeast", { size: formatBytes(bytes) });
}

const KEPT_LABEL: Record<KeptKey, MessageKey> = {
  recent: "storage.keptRecent",
  in_use: "storage.keptInUse",
  protected: "storage.keptProtected",
  unknown: "storage.keptUnknown",
};

/** One quiet line of what the cleanup did in a part ([`partNotes`]). */
function partNoteText(note: PartNote): string {
  switch (note.kind) {
    case "auto":
      return t("storage.otherFreed", { size: formatBytes(note.bytes) });
    case "confirmed":
      return t("storage.otherConfirmed", { size: formatBytes(note.bytes) });
    case "offer":
      return t("storage.otherOffer", { size: formatBytes(note.bytes) });
    case "kept":
      return t("storage.otherKept", {
        reasons: note.reasons.map(([k, n]) => t(KEPT_LABEL[k], { count: String(n) })).join(", "),
      });
  }
}

/**
 * What "other programs" are made of, below their row, with what the cleanup did there in the
 * last 24 hours, and when the parts were measured (the survey is older than the free space).
 * Each part is one row: its label and size on the first line, its notes below the label, so a
 * size never lands next to the wrong label.
 */
function OtherParts({
  parts,
  group,
  accounts,
  repoBytes,
  measuredAt,
  now,
}: {
  readonly parts: readonly OtherPart[];
  /** Whose parts: the user's repositories (#1809) or the other programs. */
  readonly group: "repos" | "other";
  readonly accounts: readonly AutoCleanPart[];
  /** What the confirmed removal of the user's repositories' build output takes now. */
  readonly repoBytes: number;
  /** Unix seconds of the survey; 0: unknown or said elsewhere. */
  readonly measuredAt: number;
  readonly now: number;
}) {
  const labels = group === "repos" ? REPO_LABEL : OTHER_LABEL;
  return (
    <div className="storage-sub" data-testid={`${PAGE}-${group}-parts`}>
      <ul className="storage-sub__list">
        {parts.map((p) => {
          const notes = partNotes(
            accounts.find((a) => a.key === p.key),
            p.key === "build" ? repoBytes : 0,
          ).map(partNoteText);
          return (
            <li key={p.key} className="storage-sub__item" data-testid={`${PAGE}-${group}-${p.key}`}>
              <span className="storage-sub__label">{t(labels[p.key])}</span>
              <span className="storage-sub__value">{sizeText(p.bytes, p.complete)}</span>
              {notes.length > 0 && (
                <span className="storage-sub__note" data-testid={`${PAGE}-${group}-${p.key}-note`}>
                  {notes.join(" · ")}
                </span>
              )}
            </li>
          );
        })}
      </ul>
      {measuredAt > 0 && now > 0 && (
        <span className="storage-sub__note" data-testid={`${PAGE}-other-measured`}>
          {t("storage.otherMeasured", {
            age: formatAge(Math.max(0, now - measuredAt * 1000)),
          })}
        </span>
      )}
    </div>
  );
}

/** A share of the disk as a CSS length along the bar. */
function pct(share: number): string {
  return `${String(Math.round(share * 10_000) / 100)}%`;
}

/**
 * The free space's own rows (#1809): what of it stays free for the user (the hatched end of the
 * bar) and the build a waiting worker needs (the dashed frame from the end of the used space)
 * with what is missing for it, and between them what is left for builds. Every figure in the GB
 * of the "Free" total, rounded before it is subtracted (`freeSplit`), so free − kept free = left
 * and build − left = missing as written.
 */
export function FreeParts({
  marks,
  split,
}: {
  readonly marks: DiskMarks;
  readonly split: FreeSplit;
}) {
  const { need } = marks;
  if (marks.reserveAt === null && need === null) return null;
  const shown = need === null ? null : needSplit(split, need.bytes, need.short);
  const gb = (value: number) => t("storage.gbValue", { gb: gbFigure(value) });
  return (
    <div className="storage-sub" data-testid={`${PAGE}-free-parts`}>
      <ul className="storage-sub__list">
        {marks.reserveAt !== null && (
          <li className="storage-sub__item" data-testid={`${PAGE}-free-reserve`}>
            <span className="storage-sub__label storage-sub__label--mark">
              <span className="storage-swatch" data-part="reserve" aria-hidden="true" />
              {t("storage.partReserve")}
            </span>
            <span className="storage-sub__value">{gb(split.keep)}</span>
          </li>
        )}
        <li className="storage-sub__item" data-testid={`${PAGE}-free-room`}>
          <span className="storage-sub__label storage-sub__label--mark">
            <span className="storage-swatch" data-part="room" aria-hidden="true" />
            {t(split.cap ? "storage.partRoomCap" : "storage.partRoom")}
          </span>
          <span className="storage-sub__value">{gb(split.room)}</span>
        </li>
        {need !== null && shown !== null && (
          <li className="storage-sub__item" data-testid={`${PAGE}-free-need`}>
            <span className="storage-sub__label storage-sub__label--mark">
              <span className="storage-swatch" data-part="need" aria-hidden="true" />
              {t("storage.partNeed", { repo: need.repo })}
            </span>
            <span className="storage-sub__value">{gb(shown.need)}</span>
            <span className="storage-sub__note storage-sub__note--short">
              {t("storage.partNeedShort", { short: gbFigure(shown.short) })}
              {need.more > 0 &&
                ` ${t("storage.keepFreeHeldMore", { count: formatCount(need.more) })}`}
            </span>
          </li>
        )}
      </ul>
    </div>
  );
}

/**
 * The bar: the parts that fill the disk, the free space as an open track, the space kept free for
 * the user hatched at its end behind a line, and the build a waiting worker needs as a dashed
 * frame laid from the end of the used space, so how far it reaches into the hatching is the gap.
 */
function DiskBar({
  parts,
  marks,
}: {
  readonly parts: readonly DiskPart[];
  readonly marks: DiskMarks;
}) {
  const { need } = marks;
  const reserveAt = marks.reserveAt;
  return (
    <div className="storage-bar" aria-hidden="true" data-testid={`${PAGE}-bar`}>
      {parts.map((part) => (
        <span
          key={part.id}
          className="storage-bar__part"
          data-part={part.id}
          style={{ flexGrow: part.share }}
        />
      ))}
      {reserveAt !== null && (
        <span
          className="storage-bar__reserve"
          style={{ insetInlineStart: pct(reserveAt) }}
          data-testid={`${PAGE}-bar-reserve`}
        />
      )}
      {need !== null && (
        <span
          className="storage-bar__need"
          data-short={need.short > 0}
          style={{ insetInlineStart: pct(need.from), width: pct(need.to - need.from) }}
          data-testid={`${PAGE}-bar-need`}
        />
      )}
    </div>
  );
}

/** What fills the disk: one bar, then the parts with their size. */
function DiskBreakdown({
  usage,
  breakdown,
  budget,
  accounts,
  repoBytes,
  now,
}: {
  readonly usage: DiskUsage;
  readonly breakdown: AutoCleanBreakdown | null | undefined;
  readonly budget: BuildBudget | null | undefined;
  readonly accounts: readonly AutoCleanPart[];
  readonly repoBytes: number;
  readonly now: number;
}) {
  const { parts, repos, other } = diskLayout(usage, breakdown);
  const marks = diskMarks(usage, budget);
  const split = freeSplit(usage.free_bytes, budget);
  // The free space's rows subtract from this figure, so it is written the way they are.
  const freeShown = marks.reserveAt !== null || marks.need !== null;
  // When the survey was made: once, below the last list of measured parts.
  const measuredAt = breakdown?.at ?? 0;
  return (
    <>
      <DiskBar parts={parts} marks={marks} />
      <Card as="ul">
        {parts.map((part) => (
          <li
            key={part.id}
            className="list-row storage-agent"
            data-testid={`${PAGE}-part-${part.id}`}
          >
            <span className="storage-swatch" data-part={part.id} aria-hidden="true" />
            <span className="storage-agent__text">
              <span className="list-row__text">
                <span className="list-row__label">{t(PART_LABEL[part.id])}</span>
                <span className="list-row__value list-row__value--fixed">
                  {part.id === "worktrees"
                    ? tp("storage.partWorktreesValue", usage.worktrees, {
                        size: formatBytes(part.bytes),
                      })
                    : part.id === "free" && freeShown
                      ? t("storage.gbValue", { gb: gbFigure(split.free) })
                      : formatBytes(part.bytes)}
                </span>
              </span>
              {part.id === "worktrees" && (usage.busy_build_bytes ?? 0) > 0 && (
                <span className="settings-switch__hint" data-testid={`${PAGE}-part-busy`}>
                  {t("storage.partBusy", { size: formatBytes(usage.busy_build_bytes ?? 0) })}
                </span>
              )}
              {part.id === "worktrees" && usage.kept > 0 && (
                <span className="settings-switch__hint" data-testid={`${PAGE}-part-kept`}>
                  {tp("storage.partKept", usage.kept, { size: formatBytes(usage.kept_bytes) })}
                </span>
              )}
              {part.id === "repos" && repos.length > 0 && (
                <OtherParts
                  parts={repos}
                  group="repos"
                  accounts={accounts}
                  repoBytes={repoBytes}
                  measuredAt={other.length > 0 ? 0 : measuredAt}
                  now={now}
                />
              )}
              {part.id === "other" && other.length > 0 && (
                <OtherParts
                  parts={other}
                  group="other"
                  accounts={accounts}
                  repoBytes={repoBytes}
                  measuredAt={measuredAt}
                  now={now}
                />
              )}
              {part.id === "free" && <FreeParts marks={marks} split={split} />}
            </span>
          </li>
        ))}
      </Card>
    </>
  );
}

/** "In use – worker reminded 5 minutes ago" and the like ([`copyState`]). */
function copyText(copy: CopyUsage, now: number): string {
  const state = copyState(copy);
  const age = (at: number) => formatAge(Math.max(0, now - at * 1000));
  switch (state.kind) {
    case "free":
      return t("storage.copyFree");
    case "worker":
      return t("storage.copyWorker");
    case "pending":
      return t("storage.copyPending");
    case "held":
      return t("storage.copyHeld");
    case "reminded":
      return t("storage.copyReminded", { age: age(state.at) });
    case "cleared":
      return t("storage.copyCleared", { age: age(state.at), size: formatBytes(state.bytes) });
  }
}

/**
 * The working copies holding build output (#970), largest first: which ones the button removes
 * and which a worker still uses, so the gap between the disk's build output and what the button
 * frees explains itself.
 */
function CopyList({
  copies,
  now,
}: {
  readonly copies: readonly CopyUsage[];
  readonly now: number;
}) {
  return (
    <>
      <h3 className="storage-copies__title" id={`${PAGE}-copies-title`}>
        {t("storage.copiesTitle")}
      </h3>
      <Card as="ul" aria-labelledby={`${PAGE}-copies-title`} data-testid={`${PAGE}-copies`}>
        {copies.map((copy) => {
          const more = copy.build_folders - copy.folders.length;
          const folders = copy.folders.join(", ");
          return (
            <li
              key={`${copy.repo}#${copy.number}`}
              className="list-row storage-agent"
              data-use={copy.use}
              data-testid={`${PAGE}-copy-${copy.number}`}
            >
              <span className="storage-agent__text">
                <span className="list-row__text">
                  <span className="list-row__label">
                    {copy.repo === "" ? `#${copy.number}` : `${copy.repo} #${copy.number}`}
                  </span>
                  <span className="list-row__value list-row__value--fixed">
                    {formatBytes(copy.build_bytes)}
                  </span>
                </span>
                <span className="settings-switch__hint">{copyText(copy, now)}</span>
                {folders !== "" && (
                  <span className="settings-switch__hint storage-copies__folders" title={folders}>
                    {more > 0 ? tp("storage.copyMore", more, { folders }) : folders}
                  </span>
                )}
              </span>
            </li>
          );
        })}
      </Card>
    </>
  );
}

/**
 * The automatic cleanup: what it freed and when, or that it runs. While the warning above says
 * that Gitoodo frees space for the low disk, this line keeps its last state instead of saying it
 * twice.
 */
export function AutoCleanup({
  auto,
  loaded,
  now,
  quiet,
  trees,
  onTrees,
  repoBuild,
  onRepoBuild,
  disk,
  budget,
}: {
  readonly auto: AutoClean | null;
  /** Whether the storage overview is read; its limits and switches show before. */
  readonly loaded: boolean;
  readonly now: number;
  readonly quiet: boolean;
  /** Whether finished worktrees go by themselves; `null` while unknown. */
  readonly trees: boolean | null;
  readonly onTrees: (on: boolean) => void;
  /**
   * Whether the build output of the user's repositories goes by itself when space is short
   * (#1804, off by default); `null` while unknown.
   */
  readonly repoBuild: boolean | null;
  readonly onRepoBuild: (on: boolean) => void;
  /**
   * The measurement brought up to the live reading (`liveUsage`), for the status line under
   * "Für dich frei halten" (#1809): the same free space as the header.
   */
  readonly disk: DiskUsage | null;
  readonly budget: BuildBudget | null;
}) {
  const line = autoLine(auto, now, quiet);
  const done = auto?.auto_worktrees;
  const pending = trees === true ? safeTrees(auto?.suggestions ?? []).items : [];
  return (
    <section
      className="settings-section"
      aria-labelledby={`${PAGE}-auto-title`}
      data-testid={`${PAGE}-auto`}
    >
      <SectionHeader title={t("storage.autoTitle")} id={`${PAGE}-auto-title`} />
      {loaded && (
        <p className="storage-auto" role="status" data-testid={`${PAGE}-auto-line`}>
          {line.kind === "running"
            ? t("storage.autoRunning")
            : line.kind === "freed"
              ? t("storage.autoFreed", {
                  size: formatBytes(line.bytes),
                  age: formatAge(Math.max(0, now - line.at * 1000)),
                })
              : t("storage.autoNothing")}
        </p>
      )}
      <p className="settings-switch__hint">{t("storage.autoHint")}</p>
      <StorageLimits
        disk={disk}
        budget={budget}
        trees={
          trees === null && repoBuild === null ? null : (
            <>
              {trees !== null && (
                <li className="list-row">
                  <Switch
                    testId={`${PAGE}-auto-trees`}
                    label={t("storage.autoTrees")}
                    hint={t("storage.autoTreesHint")}
                    checked={trees}
                    disabled={false}
                    onChange={onTrees}
                  />
                </li>
              )}
              {pending.map((item) => (
                <li
                  key={item.id}
                  className="list-row storage-agent"
                  data-testid={`${PAGE}-auto-tree-${item.id}`}
                >
                  <span className="storage-agent__text">
                    <span className="list-row__text">
                      <span className="list-row__label storage-suggestion__path" title={item.path}>
                        {shortPath(item.path)}
                      </span>
                      <span className="list-row__value list-row__value--fixed">
                        {formatBytes(item.bytes)}
                      </span>
                    </span>
                    <span className="settings-switch__hint">{t("storage.autoTreesPending")}</span>
                  </span>
                </li>
              ))}
              {repoBuild !== null && (
                <li className="list-row">
                  <Switch
                    testId={`${PAGE}-auto-repo-build`}
                    label={t("storage.autoRepoBuild")}
                    hint={t("storage.autoRepoBuildHint")}
                    checked={repoBuild}
                    disabled={false}
                    onChange={onRepoBuild}
                  />
                </li>
              )}
            </>
          )
        }
      />
      {done !== undefined && done.count > 0 && (
        <p className="settings-switch__hint" data-testid={`${PAGE}-auto-trees-done`}>
          {t("storage.autoTreesDone", { count: done.count, size: formatBytes(done.freed) })}
        </p>
      )}
    </section>
  );
}

const KIND_LABEL: Record<CleanupSuggestion["kind"], MessageKey> = {
  build_elsewhere: "storage.kindBuildElsewhere",
  worktree: "storage.kindWorktree",
  xcode_archives: "storage.kindXcodeArchives",
  device_support: "storage.kindDeviceSupport",
  android_sdk: "storage.kindAndroidSdk",
  package_store: "storage.kindPackageStore",
  models: "storage.kindModels",
  agent_history: "storage.kindAgentHistory",
  transcripts: "storage.kindTranscripts",
  handoffs: "storage.kindHandoffs",
  unknown_cache: "storage.kindUnknownCache",
};

const ADVICE_LABEL: Record<CleanupAdvice, MessageKey> = {
  safe: "storage.adviceSafe",
  build_only: "storage.adviceBuildOnly",
  likely: "storage.adviceLikely",
  check: "storage.adviceCheck",
  keep: "storage.adviceKeep",
};

const BAND_LABEL: Record<number, MessageKey> = {
  90: "storage.band90",
  30: "storage.band30",
  7: "storage.band7",
  0: "storage.band0",
};

/** Why a worktree stays as it is, in one sentence. */
function keepText(why: string | undefined): string {
  if (why === "in_use") return t("storage.keepInUse");
  if (why === "unknown") return t("storage.keepUnknown");
  if (why === "unpushed") return t("storage.keepUnpushed");
  if (why === "pr_open") return t("storage.keepPrOpen");
  if (why === "pr_unknown") return t("storage.keepPrUnknown");
  return t("storage.keepNothing");
}

/** What a worktree's offer removes and what stays, or why it stays. */
function offerText(item: CleanupSuggestion): string {
  if (item.act.kind === "worktree") {
    return t("storage.offerWorktree", { size: formatBytes(item.bytes) });
  }
  if (item.act.kind === "build_output") {
    return t("storage.offerBuild", {
      size: formatBytes(offerBytes(item)),
      folders: buildNames(item),
    });
  }
  return keepText(item.why);
}

/** The facts behind a worktree's advice: first its pull request (a link to it), then the rest. */
function TreeFactsLine({
  tree,
  now,
  testId,
}: {
  readonly tree: WorktreeFacts;
  readonly now: number;
  readonly testId: string;
}) {
  const pull = pullFact(tree);
  const rest = treeFacts(tree, now).join(" · ");
  if (pull === null) return <>{rest}</>;
  const number = tree.pull !== undefined && "number" in tree.pull ? tree.pull.number : 0;
  const url = pull.url;
  return (
    <>
      {url === null ? (
        <span data-testid={`${testId}-pr`}>{pull.text}</span>
      ) : (
        <button
          type="button"
          className="storage-pr-link"
          title={t("storage.factPrOpenLink", { number })}
          onClick={() => {
            openUrl(url).catch(() => undefined);
          }}
          data-testid={`${testId}-pr`}
        >
          {pull.text}
        </button>
      )}
      {` · ${rest}`}
    </>
  );
}

/** The facts of a history group: last change, an agent at work in the project, pieces in use. */
function historyFactsText(history: HistoryFacts, now: number): string {
  const facts: string[] = [];
  if (history.changed !== null) {
    facts.push(
      t("storage.factChanged", { age: formatAge(Math.max(0, now - history.changed * 1000)) }),
    );
  }
  if (history.active !== null) facts.push(t("storage.factActive"));
  if (history.in_use > 0) facts.push(t("storage.factHistoryInUse", { count: history.in_use }));
  return facts.join(" · ");
}

/** What the user is asked to confirm. */
type Asking =
  | { readonly kind: "one"; readonly item: CleanupSuggestion }
  | { readonly kind: "history"; readonly item: CleanupSuggestion; readonly days: readonly number[] }
  | { readonly kind: "all"; readonly items: readonly CleanupSuggestion[] };

/** The title, text and list of what goes, for the confirmation. */
function askingText(
  asking: Asking,
  picked: number,
): {
  readonly title: string;
  readonly text: string;
  readonly list: readonly string[];
} {
  if (asking.kind === "all") {
    return {
      title: t("storage.confirmAllTitle"),
      text: t("storage.confirmAllText"),
      list: asking.items.map((i) => `${shortPath(i.path)} · ${formatBytes(i.bytes)}`),
    };
  }
  const item = asking.item;
  if (asking.kind === "history") {
    return {
      title: t("storage.confirmHistoryTitle"),
      text: t("storage.confirmHistoryText", {
        path: shortPath(item.path),
        size: formatBytes(picked),
      }),
      list: [],
    };
  }
  if (item.act.kind === "worktree") {
    return {
      title: t("storage.confirmTreeTitle"),
      text: t("storage.confirmTreeText", {
        path: shortPath(item.path),
        size: formatBytes(item.bytes),
        branch: item.tree?.branch ?? "",
      }),
      list: [],
    };
  }
  if (item.act.kind === "build_output") {
    return {
      title: t("storage.confirmBuildTitle"),
      text: t("storage.confirmBuildText", {
        folders: buildNames(item),
        path: shortPath(item.path),
        size: formatBytes(offerBytes(item)),
      }),
      list: [],
    };
  }
  return {
    title: t("storage.confirmTitle"),
    text: t("storage.confirmText", {
      path: shortPath(item.path),
      size: sizeText(item.bytes, item.complete),
    }),
    list: [],
  };
}

/** Asks before anything suggested goes: it is the user's own or a program's. */
function ConfirmRemove({
  title,
  text,
  list,
  onConfirm,
  onCancel,
}: {
  readonly title: string;
  readonly text: string;
  readonly list: readonly string[];
  readonly onConfirm: () => void;
  readonly onCancel: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);
  return (
    <dialog
      ref={dialog}
      className="label-dialog"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-text`}
      onCancel={(event) => {
        event.preventDefault();
        onCancel();
      }}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        event.preventDefault();
        event.stopPropagation();
        onCancel();
      }}
      data-testid={`${PAGE}-confirm`}
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {title}
      </h2>
      <p className="label-dialog__hint storage-confirm__text" id={`${ids}-text`}>
        {text}
      </p>
      {list.length > 0 && (
        <ul className="storage-confirm__list" data-testid={`${PAGE}-confirm-list`}>
          {list.map((line) => (
            <li key={line}>{line}</li>
          ))}
        </ul>
      )}
      <div className="label-dialog__actions">
        <Button
          variant="secondary"
          onClick={onCancel}
          autoFocus
          data-testid={`${PAGE}-confirm-cancel`}
        >
          {t("storage.confirmCancel")}
        </Button>
        <Button variant="primary" onClick={onConfirm} data-testid={`${PAGE}-confirm-remove`}>
          {t("storage.confirmRemove")}
        </Button>
      </div>
    </dialog>
  );
}

/** The age bands of a history group, each one picked or not; the newest can never be picked. */
function Bands({
  item,
  history,
  picked,
  disabled,
  onToggle,
}: {
  readonly item: CleanupSuggestion;
  readonly history: HistoryFacts;
  readonly picked: ReadonlySet<number>;
  readonly disabled: boolean;
  readonly onToggle: (days: number) => void;
}) {
  const many = item.kind === "handoffs" ? "storage.bandHandoffs" : "storage.bandSessions";
  return (
    <span className="storage-bands" data-testid={`${PAGE}-suggestion-${item.id}-bands`}>
      {history.bands.map((band) => {
        const keep = band.advice === "keep";
        return (
          <label key={band.days} className="storage-band">
            <input
              type="checkbox"
              checked={!keep && picked.has(band.days)}
              disabled={keep || disabled}
              onChange={() => {
                onToggle(band.days);
              }}
              data-testid={`${PAGE}-suggestion-${item.id}-band-${String(band.days)}`}
            />
            <span>
              {tp(many, band.count, {
                range: t(BAND_LABEL[band.days] ?? "storage.band0"),
                size: formatBytes(band.bytes),
              })}
              <span className={`storage-advice storage-advice--${band.advice}`}>
                {t(ADVICE_LABEL[band.advice])}
              </span>
            </span>
          </label>
        );
      })}
    </span>
  );
}

/**
 * Large folders only the user decides on. Each row says what goes and what stays, the facts
 * behind it and a recommendation; the button removes exactly that after a confirmation.
 */
function Suggestions({
  items,
  now,
}: {
  readonly items: readonly CleanupSuggestion[];
  readonly now: number;
}) {
  const [asking, setAsking] = useState<Asking | null>(null);
  const [queued, setQueued] = useState<ReadonlySet<string>>(() => new Set());
  const [failed, setFailed] = useState<string | null>(null);
  const [picks, setPicks] = useState<Readonly<Record<string, ReadonlySet<number>>>>({});
  const pickedOf = (item: CleanupSuggestion) => picks[item.id] ?? preselected(item);
  const carryOut = (asked: Asking) => {
    setAsking(null);
    setFailed(null);
    const jobs =
      asked.kind === "all"
        ? asked.items.map((i) => ({ id: i.id, days: [] as readonly number[] }))
        : [{ id: asked.item.id, days: asked.kind === "history" ? asked.days : [] }];
    for (const job of jobs) {
      autocleanAct(job.id, job.days).then(
        () => {
          setQueued((q) => new Set(q).add(job.id));
        },
        (err: unknown) => {
          setFailed(errorMessage(err));
        },
      );
    }
  };
  const safe = safeTrees(items.filter((i) => !queued.has(i.id)));
  const confirm =
    asking === null
      ? null
      : askingText(
          asking,
          asking.kind === "history" ? pickedBytes(asking.item, new Set(asking.days)) : 0,
        );
  return (
    <section
      className="settings-section"
      aria-labelledby={`${PAGE}-suggest-title`}
      data-testid={`${PAGE}-suggest`}
    >
      <SectionHeader title={t("storage.suggestTitle")} id={`${PAGE}-suggest-title`} />
      <p className="settings-switch__hint">
        {t("storage.suggestHint")} {t("storage.suggestTimes")}
      </p>
      {safe.items.length > 1 && (
        <div className="wizard-actions wizard-actions--start">
          <Button
            variant="secondary"
            onClick={() => {
              setAsking({ kind: "all", items: safe.items });
            }}
            data-testid={`${PAGE}-suggest-all`}
          >
            {t("storage.safeAll", {
              count: safe.items.length,
              size: formatBytes(safe.bytes),
            })}
          </Button>
        </div>
      )}
      <Card as="ul">
        {items.map((item) => {
          const label = t(KIND_LABEL[item.kind]);
          const waiting = queued.has(item.id);
          const picked = pickedOf(item);
          const history = item.history;
          const historyBytes = pickedBytes(item, picked);
          const offer =
            item.act.kind === "worktree"
              ? t("storage.actWorktree", { size: formatBytes(item.bytes) })
              : item.act.kind === "build_output"
                ? t("storage.actBuild", { size: formatBytes(offerBytes(item)) })
                : null;
          return (
            <li
              key={item.id}
              className="list-row storage-agent storage-suggestion"
              data-testid={`${PAGE}-suggestion-${item.id}`}
            >
              <span className="storage-agent__text">
                <span className="list-row__text">
                  <span className="list-row__label">
                    {label}
                    {item.advice !== undefined && (
                      <span
                        className={`storage-advice storage-advice--${item.advice}`}
                        data-testid={`${PAGE}-suggestion-${item.id}-advice`}
                      >
                        {t(ADVICE_LABEL[item.advice])}
                      </span>
                    )}
                  </span>
                  <span className="list-row__value list-row__value--fixed">
                    {sizeText(item.bytes, item.complete)}
                  </span>
                </span>
                <span className="settings-switch__hint storage-suggestion__path" title={item.path}>
                  {waiting ? t("storage.suggestQueued") : shortPath(history?.project ?? item.path)}
                </span>
                {item.tree !== undefined && !waiting && (
                  <>
                    <span
                      className="settings-switch__hint"
                      data-testid={`${PAGE}-suggestion-${item.id}-offer`}
                    >
                      {offerText(item)}
                    </span>
                    <span
                      className="settings-switch__hint"
                      data-testid={`${PAGE}-suggestion-${item.id}-facts`}
                    >
                      <TreeFactsLine
                        tree={item.tree}
                        now={now}
                        testId={`${PAGE}-suggestion-${item.id}-facts`}
                      />
                    </span>
                  </>
                )}
                {history !== undefined && !waiting && (
                  <>
                    <span
                      className="settings-switch__hint"
                      data-testid={`${PAGE}-suggestion-${item.id}-facts`}
                    >
                      {historyFactsText(history, now)}
                    </span>
                    <Bands
                      item={item}
                      history={history}
                      picked={picked}
                      disabled={waiting}
                      onToggle={(days) => {
                        const next = new Set(picked);
                        if (next.has(days)) next.delete(days);
                        else next.add(days);
                        setPicks((p) => ({ ...p, [item.id]: next }));
                      }}
                    />
                  </>
                )}
                {!waiting && (offer !== null || history !== undefined) && (
                  <span className="wizard-actions wizard-actions--start">
                    {offer !== null ? (
                      <Button
                        variant="secondary"
                        onClick={() => {
                          setAsking({ kind: "one", item });
                        }}
                        data-testid={`${PAGE}-suggestion-${item.id}-act`}
                      >
                        {offer}
                      </Button>
                    ) : (
                      <Button
                        variant="secondary"
                        disabled={historyBytes === 0}
                        onClick={() => {
                          setAsking({ kind: "history", item, days: [...picked] });
                        }}
                        data-testid={`${PAGE}-suggestion-${item.id}-act`}
                      >
                        {t("storage.actHistory", { size: formatBytes(historyBytes) })}
                      </Button>
                    )}
                  </span>
                )}
              </span>
              <span className="storage-suggestion__actions">
                <button
                  type="button"
                  className="icon-button"
                  aria-label={`${t("storage.suggestReveal")}: ${label}`}
                  title={t("storage.suggestReveal")}
                  onClick={() => {
                    autocleanReveal(item.id).catch(() => undefined);
                  }}
                  data-testid={`${PAGE}-suggestion-${item.id}-reveal`}
                >
                  <Icon name="folder" />
                </button>
                {item.act.kind === "remove" && (
                  <button
                    type="button"
                    className="icon-button"
                    aria-label={`${t("storage.suggestRemove")} ${label}`}
                    title={t("storage.suggestRemove")}
                    disabled={waiting}
                    onClick={() => {
                      setAsking({ kind: "one", item });
                    }}
                    data-testid={`${PAGE}-suggestion-${item.id}-remove`}
                  >
                    <Icon name="remove" />
                  </button>
                )}
              </span>
            </li>
          );
        })}
      </Card>
      {failed !== null && (
        <ErrorBar
          message={t("storage.suggestFailed", { message: failed })}
          testId={`${PAGE}-suggest-error`}
        />
      )}
      {asking !== null && confirm !== null && (
        <ConfirmRemove
          title={confirm.title}
          text={confirm.text}
          list={confirm.list}
          onConfirm={() => {
            carryOut(asking);
          }}
          onCancel={() => {
            setAsking(null);
          }}
        />
      )}
    </section>
  );
}

/**
 * A worker machine's suggestions (#1680): build output of projects Gitoodo does not manage there.
 * The rows look like this computer's; the remove button asks first, then the machine checks the
 * folder once more and removes it, and its next reports bring what it freed.
 */
function HostSuggestions({ entry, now }: { readonly entry: HostOffers; readonly now: number }) {
  const { host, offers, ended, removals } = entry;
  const [asking, setAsking] = useState<HostOffer | null>(null);
  // Asked here, until the machine's report shows the removal: by id, the time of the removal
  // the report showed when it was asked (a refusal of an earlier try), so only a new one counts.
  const [asked, setAsked] = useState<ReadonlyMap<string, number | null>>(() => new Map());
  const forget = (id: string) => {
    setAsked((a) => {
      const next = new Map(a);
      next.delete(id);
      return next;
    });
  };
  const [failed, setFailed] = useState<string | null>(null);
  const testId = `${PAGE}-host-${host}`;
  const carryOut = (offer: HostOffer) => {
    setAsking(null);
    setFailed(null);
    const before = removals[offer.id]?.at ?? null;
    setAsked((a) => new Map(a).set(offer.id, before));
    hygieneRequest("suggestion", offer.id, host).catch((err: unknown) => {
      forget(offer.id);
      setFailed(errorMessage(err));
    });
  };
  // A newer machine may name a kind this build does not know yet.
  const labels: Partial<Record<string, MessageKey>> = KIND_LABEL;
  const label = (kind: string) => t(labels[kind] ?? "storage.kindBuildElsewhere");
  const outcome = (r: HostRemoval | undefined): string | null =>
    r === undefined
      ? null
      : r.state === "running"
        ? t("storage.suggestQueued")
        : r.state === "done"
          ? t("storage.hostRemoved", { size: formatBytes(r.bytes) })
          : t("storage.hostRemoveFailed", { reason: t(refusalKey(r.reason), { host }) });
  return (
    <section
      className="settings-section"
      aria-labelledby={`${testId}-title`}
      data-testid={`${testId}-suggest`}
    >
      <SectionHeader title={t("storage.hostSuggestTitle", { host })} id={`${testId}-title`} />
      <p className="settings-switch__hint">
        {t("storage.hostSuggestHint", { host })} {t("storage.suggestTimes")}
      </p>
      <Card as="ul">
        {offers.map((offer) => {
          const kind = label(offer.kind);
          const removal = removals[offer.id];
          // A refusal stays shown until the person asks again.
          const waiting =
            asked.has(offer.id) && (removal === undefined || removal.at === asked.get(offer.id));
          const note = waiting ? t("storage.suggestQueued") : outcome(removal);
          return (
            <li
              key={offer.id}
              className="list-row storage-agent storage-suggestion"
              data-testid={`${testId}-suggestion-${offer.id}`}
            >
              <span className="storage-agent__text">
                <span className="list-row__text">
                  <span className="list-row__label">{kind}</span>
                  <span className="list-row__value list-row__value--fixed">
                    {sizeText(offer.bytes, offer.complete)}
                  </span>
                </span>
                <span className="settings-switch__hint storage-suggestion__path" title={offer.path}>
                  {shortPath(offer.path)}
                </span>
                {offer.changed !== undefined && now > 0 && (
                  <span className="settings-switch__hint">
                    {t("storage.factChanged", {
                      age: formatAge(Math.max(0, now - offer.changed * 1000)),
                    })}
                  </span>
                )}
                {note !== null && (
                  <span
                    className="settings-switch__hint"
                    role="status"
                    data-testid={`${testId}-suggestion-${offer.id}-state`}
                  >
                    {note}
                  </span>
                )}
              </span>
              <span className="storage-suggestion__actions">
                <button
                  type="button"
                  className="icon-button"
                  aria-label={`${t("storage.suggestRemove")} ${kind}`}
                  title={t("storage.suggestRemove")}
                  disabled={waiting}
                  onClick={() => {
                    setAsking(offer);
                  }}
                  data-testid={`${testId}-suggestion-${offer.id}-remove`}
                >
                  <Icon name="remove" />
                </button>
              </span>
            </li>
          );
        })}
        {ended.map((r) => (
          <li
            key={r.id}
            className="list-row storage-agent storage-suggestion"
            data-testid={`${testId}-removal-${r.id}`}
          >
            <span className="storage-agent__text">
              <span className="list-row__text">
                <span className="list-row__label">{shortPath(r.path)}</span>
              </span>
              <span className="settings-switch__hint" role="status">
                {outcome(r)}
              </span>
            </span>
          </li>
        ))}
      </Card>
      {failed !== null && (
        <ErrorBar
          message={t("storage.suggestFailed", { message: failed })}
          testId={`${testId}-error`}
        />
      )}
      {asking !== null && (
        <ConfirmRemove
          title={t("storage.confirmTitle")}
          text={t("storage.hostConfirmText", {
            host,
            path: shortPath(asking.path),
            size: sizeText(asking.bytes, asking.complete),
          })}
          list={[]}
          onConfirm={() => {
            carryOut(asking);
          }}
          onCancel={() => {
            setAsking(null);
          }}
        />
      )}
    </section>
  );
}

/** What a link to a part of the page lands on, and whether it takes focus there. */
const FOCUS_TARGET: Record<StorageFocus, { readonly selector: string; readonly focus: boolean }> = {
  disk: { selector: `[data-testid="${PAGE}-disk"]`, focus: false },
  reserve: { selector: `#${PAGE}-keep-free-gb-input`, focus: true },
  // In the warning while the disk runs low, else under the build output.
  "repo-build": {
    selector: `[data-testid="${PAGE}-warning-repo"], [data-testid="${PAGE}-repo-build"]`,
    focus: true,
  },
};

type StorageFocus = "disk" | "reserve" | "repo-build";

/** How long a link waits for its part, which shows once the figures or the settings loaded. */
const FOCUS_WAIT_MS = 3000;

/**
 * Scrolls to the part of the page a link names (#1809), once it shows: the disk bar, the "Für
 * dich frei halten" field or the removal of the user's build output (both focused).
 */
function useFocusPart(section: FocusSection | undefined) {
  useEffect(() => {
    if (section !== "disk" && section !== "reserve" && section !== "repo-build") return undefined;
    const target = FOCUS_TARGET[section];
    const land = (): boolean => {
      const el = document.querySelector<HTMLElement>(target.selector);
      if (el === null) return false;
      el.scrollIntoView({ block: section === "disk" ? "start" : "center" });
      if (target.focus) el.focus({ preventScroll: true });
      return true;
    };
    if (land()) return undefined;
    const observer = new MutationObserver(() => {
      if (land()) stop();
    });
    const timer = window.setTimeout(() => {
      stop();
    }, FOCUS_WAIT_MS);
    const stop = () => {
      observer.disconnect();
      window.clearTimeout(timer);
    };
    observer.observe(document.body, { childList: true, subtree: true });
    return stop;
  }, [section]);
}

export function StoragePage({
  onBack,
  focusSection,
}: {
  readonly onBack: () => void;
  /** The part a link opens the page at (#1809). */
  readonly focusSection?: FocusSection | undefined;
}) {
  useFocusPart(focusSection);
  // The overview with the time it was read, so ages stay stable between reads.
  const [loaded, setLoaded] = useState<{
    readonly overview: StorageOverview;
    readonly now: number;
  } | null>(null);
  const overview = loaded?.overview ?? null;
  const now = loaded?.now ?? 0;
  // The user's request: sending it, the Unix second it was queued, or why it could not be.
  const [sending, setSending] = useState(false);
  const [askedAt, setAskedAt] = useState<number | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  // The removal of the build output of the user's repositories on request (#1418): where the
  // service says it stands; this page's own click (Unix seconds) shows it waiting at once.
  const [repoAskedAt, setRepoAskedAt] = useState<number | null>(null);
  const repoNow = repoPhase(overview?.auto?.repo_job, repoAskedAt, Math.floor(now / 1000));
  // A request still queued when the page opens (asked elsewhere, or before a reload) waits too.
  const asked = askedAt ?? (overview?.build_pending === true ? Math.floor(now / 1000) : null);
  // Whether a request waits or runs does not depend on why it waits.
  const early = buildPhase(overview?.build_run, asked, { running: null, cleaning: false });
  // The removal of the repositories' build output the user asked for waits or runs: the figures
  // follow every second, so the freed bytes grow while it runs.
  const repoBusy = repoNow.kind === "queued" || repoNow.kind === "running";
  const active = sending || repoBusy || early.kind === "waiting" || early.kind === "running";
  // Re-reads the figures at once when a clean-up pass ends, not up to 15 seconds later.
  const reread = useRef<() => void>(() => undefined);

  useEffect(() => {
    let live = true;
    const load = () => {
      storageOverview().then(
        (next) => {
          if (live) setLoaded({ overview: next, now: Date.now() });
        },
        () => undefined,
      );
    };
    load();
    reread.current = load;
    // The dispatcher's next round brings new numbers; a quiet re-read keeps the page current,
    // every second while a removal is asked for or runs.
    const timer = window.setInterval(load, active ? 1_000 : 15_000);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [active]);

  const removeBuildOutput = () => {
    setSending(true);
    setFailed(null);
    const at = Math.floor(Date.now() / 1000);
    hygieneRequest("build_output").then(
      () => {
        setAskedAt(at);
        setSending(false);
      },
      (err: unknown) => {
        setFailed(errorMessage(err));
        setSending(false);
      },
    );
  };

  // Whether finished worktrees go by themselves (opt-in); `null` until read.
  const [safeWorktrees, setSafeWorktrees] = useState<boolean | null>(null);
  useEffect(() => {
    let live = true;
    autocleanSafeWorktrees().then(
      (on) => {
        if (live) setSafeWorktrees(on);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);
  const switchSafeWorktrees = (on: boolean) => {
    setSafeWorktrees(on);
    autocleanSetSafeWorktrees(on).catch(() => {
      setSafeWorktrees(!on);
    });
  };
  // Whether the repositories' build output goes by itself when space is short (#1804, opt-in);
  // `null` until read.
  const [repoBuildWhenShort, setRepoBuildWhenShort] = useState<boolean | null>(null);
  useEffect(() => {
    let live = true;
    autocleanRepoBuildWhenShort().then(
      (on) => {
        if (live) setRepoBuildWhenShort(on);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);
  const switchRepoBuildWhenShort = (on: boolean) => {
    setRepoBuildWhenShort(on);
    autocleanSetRepoBuildWhenShort(on).catch(() => {
      setRepoBuildWhenShort(!on);
    });
  };
  // With the switch on, the safe worktrees show under the automatic cleanup instead.
  const suggestions = (overview?.auto?.suggestions ?? []).filter(
    (s) => safeWorktrees !== true || s.act.kind !== "worktree",
  );

  const repoList = repoBuild(overview?.auto);
  const repo: RepoOffer = {
    items: repoList.items,
    bytes: repoList.bytes,
    phase: repoNow,
    onConfirm: () => {
      // Waiting at once: a second click finds the button saying it runs already.
      setRepoAskedAt(Math.floor(Date.now() / 1000));
      setFailed(null);
      autocleanAct(REPO_BUILD).then(
        () => {
          reread.current();
        },
        (err: unknown) => {
          setRepoAskedAt(null);
          setFailed(errorMessage(err));
        },
      );
    },
  };

  const agents = overview === null ? [] : shownAgents(overview);
  // While a removal runs and shortly after, the free space follows every second: the
  // dispatcher reads the disk right after the removal, and the warning should go with it.
  const freeing =
    active || repoBusy || (early.kind === "done" && now - early.run.finished_at * 1000 < 20_000);
  // The live reading every few seconds while the page is open: the free space, the warning and
  // the figures below come from the same moment.
  const reply = useDispatcherStatus(freeing ? 1_000 : 5_000).reply;
  const status = reply?.status;
  const passEnded = status?.disk?.cleanup?.at ?? 0;
  useEffect(() => {
    if (passEnded > 0) reread.current();
  }, [passEnded]);
  // Why a request waits, from the dispatcher's real state (#1418).
  const phase = buildPhase(overview?.build_run, asked, {
    running:
      reply == null
        ? null
        : reply.state === "running"
          ? true
          : reply.state === "offline"
            ? false
            : null,
    cleaning: cleaningNow(status?.disk, overview?.auto),
  });
  // What the cleanup left because it holds unsaved work or is held open.
  const hygiene = useHygiene();
  const alert = diskAlert(status, hygiene.status);
  const usage = liveUsage(overview?.disk ?? null, status?.disk, overview?.build_run);
  // The progress shows next to the button that was there to press: in the warning while it
  // offers the removal, else under the build output.
  const inWarning = diskNeedsYou(alert) && alert.host === null;
  const shownProgress = phase.kind === "idle" ? null : <BuildStatus phase={phase} />;
  const clock = useNow();
  return (
    <Page page="storage" title={t("storage.row")} hint={t("storage.hint")} onBack={onBack}>
      {(alert !== null || usage !== null) && (
        <section
          className="settings-section"
          aria-labelledby={`${PAGE}-disk-title`}
          data-testid={`${PAGE}-disk`}
        >
          <SectionHeader title={t("storage.diskTitle")} id={`${PAGE}-disk-title`}>
            {usage !== null && (
              <span className="section-header__meta" data-testid={`${PAGE}-disk-free`}>
                {t("storage.diskFree", {
                  free: formatBytes(usage.free_bytes),
                  total: formatBytes(usage.total_bytes),
                })}
              </span>
            )}
          </SectionHeader>
          {alert !== null && !diskNeedsYou(alert) && (
            <div className="storage-note" role="status" data-testid={`${PAGE}-copes`}>
              <p className="storage-note__title">{diskTitle(alert)}</p>
              <p>{diskBody(alert, true, clock)}</p>
            </div>
          )}
          {diskNeedsYou(alert) && (
            <DiskWarning
              alert={alert}
              usage={usage}
              busy={active}
              onRemove={removeBuildOutput}
              status={inWarning ? shownProgress : null}
              repo={repo}
            />
          )}
          {inWarning && failed !== null && (
            <ErrorBar
              message={t("storage.buildFailed", { message: failed })}
              testId={`${PAGE}-warning-error`}
            />
          )}
          {usage !== null && (
            <DiskBreakdown
              usage={usage}
              breakdown={overview?.auto?.breakdown}
              budget={overview?.budget}
              accounts={overview?.auto?.parts ?? []}
              repoBytes={repo.bytes}
              now={now}
            />
          )}
        </section>
      )}
      <AutoCleanup
        auto={overview?.auto ?? null}
        loaded={overview !== null}
        now={now}
        quiet={alert?.host === null && alert.cleaning === true}
        trees={safeWorktrees}
        onTrees={switchSafeWorktrees}
        repoBuild={repoBuildWhenShort}
        onRepoBuild={switchRepoBuildWhenShort}
        disk={overview?.disk == null ? null : usage}
        budget={overview?.budget ?? null}
      />
      <LeftoverSection
        leftovers={hygiene.status?.leftovers ?? []}
        now={clock}
        onChanged={hygiene.refresh}
      />
      <section
        className="settings-section"
        aria-labelledby={`${PAGE}-build-title`}
        data-testid={`${PAGE}-build`}
      >
        <SectionHeader title={t("storage.buildTitle")} id={`${PAGE}-build-title`} />
        <p className="settings-switch__hint" id={`${PAGE}-build-hint`}>
          {t("storage.buildHint")}
        </p>
        <div className="wizard-actions wizard-actions--start">
          <Button
            variant="secondary"
            onClick={removeBuildOutput}
            disabled={active}
            aria-describedby={`${PAGE}-build-hint`}
            data-testid={`${PAGE}-build-remove`}
          >
            {t("storage.buildRemove")}
          </Button>
        </div>
        {!inWarning && shownProgress}
        {!inWarning && failed !== null && (
          <ErrorBar
            message={t("storage.buildFailed", { message: failed })}
            testId={`${PAGE}-build-error`}
          />
        )}
        {overview?.build_output != null && phase.kind === "idle" && (
          <p className="settings-switch__hint" data-testid={`${PAGE}-build-last`}>
            {freedText("storage.buildLast", overview.build_output, now)}
          </p>
        )}
        {overview?.copies != null && overview.copies.length > 0 && (
          <CopyList copies={overview.copies} now={now} />
        )}
        {!inWarning && (
          <RepoBuildAction
            items={repo.items}
            bytes={repo.bytes}
            phase={repo.phase}
            onConfirm={repo.onConfirm}
            testId={`${PAGE}-repo-build`}
          />
        )}
      </section>
      {suggestions.length > 0 && <Suggestions items={suggestions} now={now} />}
      {hostOffers(status?.disk_hosts).map((entry) => (
        <HostSuggestions key={entry.host} entry={entry} now={now} />
      ))}
      <section
        className="settings-section"
        aria-labelledby={`${PAGE}-agents-title`}
        data-testid={`${PAGE}-agents`}
      >
        <SectionHeader title={t("storage.agentsTitle")} id={`${PAGE}-agents-title`}>
          {overview !== null && overview.measured_at > 0 && (
            <span className="section-header__meta" data-testid={`${PAGE}-measured`}>
              {t("storage.measured", {
                age: formatAge(Math.max(0, now - overview.measured_at * 1000)),
              })}
            </span>
          )}
        </SectionHeader>
        {overview === null ? null : overview.measured_at === 0 ? (
          <EmptyState data-testid={`${PAGE}-unmeasured`}>{t("storage.notMeasured")}</EmptyState>
        ) : agents.length === 0 ? (
          <EmptyState data-testid={`${PAGE}-empty`}>{t("storage.noAgentData")}</EmptyState>
        ) : (
          <Card as="ul">
            {agents.map((row) => (
              <AgentRow key={row.agent} row={row} now={now} />
            ))}
          </Card>
        )}
      </section>
    </Page>
  );
}
