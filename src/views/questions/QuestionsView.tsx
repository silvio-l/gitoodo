import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { LoadLine } from "../shell/LoadLine";
import { isOverdue } from "../../core/listFilter";
import type { Counts } from "../../core/types";
import {
  formatAge,
  formatDateTime,
  formatEarlier,
  formatSoon,
  t,
  tp,
  type MessageKey,
} from "../../i18n";
import { useAnswered } from "../../state/answered";
import { questionKey } from "../../state/seen";
import { useViewPrefs } from "../../state/listPrefs";
import { sameItem, useRouter } from "../../state/router";
import { useNow, useSync } from "../../state/sync";
import { useSeen, type Seen } from "../../state/useSeen";
import { showFirstSyncSkeleton } from "../../state/syncStatus";
import { Bar } from "../../ui/Bar";
import { CounterPill } from "../../ui/CounterPill";
import { FilterBar, FilterEmpty, accountOptions } from "../../ui/FilterBar";
import { clearAll, headCount, repoOptions, tallyRepos } from "../../ui/filterBarModel";
import { moveFocus } from "../../ui/listNav";
import { ShareActions } from "../../ui/ShareActions";
import { EmptyTray } from "../../ui/Logo";
import { UnseenDot } from "../../ui/UnseenDot";
import {
  ageStep,
  countQuestions,
  groupQuestions,
  questionsEmpty,
  shownQuestions,
  type QuestionItem,
  type RepoGroup,
} from "./model";
import { openUrl, skillCatalog, type SkillTarget } from "../../core/api";
import { QUESTION_FORMAT_URL } from "../../question/specUrl";
import { workerSeesSkill } from "../settings/setup";
import { Button } from "../../ui/Button";
import { Icon, type IconName } from "../../ui/Icon";
import {
  markQuestionRead,
  openQuestion,
  snoozeQuestionFor,
  unsnoozeQuestionOf,
} from "../../shell/trayActions";
import { focusWhenShown, rowAfter } from "./snoozeFocus";
import { SnoozedList } from "./SnoozedList";
import { IntakeBundle } from "./IntakeBundle";
import { BudgetStops } from "./BudgetStops";
import { MergeBlocks } from "./MergeBlocks";
import { ReplyReminders } from "./ReplyReminders";
import { useWaitingBlocks } from "./mergeBlockStore";
import { MemoryCards } from "./MemoryCards";
import { FullDiskHint } from "./FullDiskHint";
import { useWaitingMemory } from "./memoryInboxStore";
import { HostNeeds } from "./HostNeeds";
import { StalledIssues } from "./StalledIssues";
import { repoNeeds, resolverTakes } from "../sidebar/repoActivity";
import { useWorkspace } from "../sidebar/workspace";
import { Attention } from "../status/Attention";
import { useStatusAccess } from "../status/statusAccess";
import { countedParts } from "../shell/overall";
import { intakeItems } from "./intake";
import { isApprovalItem } from "./landing";
import { filteredHeadParts, headParts, isTask, type WaitKind } from "./tasks";
import { questionRowName } from "./rowName";
import { ForwardDialog } from "./ForwardDialog";
import { autopilotScope, repoGroups, splitByScope } from "./scope";
import { repoNamer } from "../../core/repoNames";
import { RepoName } from "../../ui/RepoName";
import { useReleaseAssign } from "../dashboard/ReleaseAssign";
import { forwardableCount } from "./forwardModel";
import type { SnoozePreset } from "../../state/snooze";
import "./QuestionsView.css";

interface RowAction {
  readonly id: string;
  readonly icon: IconName;
  /** Accessible name with the question title. */
  readonly label: MessageKey;
  /** Short visible text and tooltip. */
  readonly hint: MessageKey;
  /** Shows its text next to the icon: only the main action of the row. */
  readonly text: boolean;
  /** Gets the pressed button. */
  readonly run: (button: HTMLButtonElement) => void;
}

/**
 * Quick actions of a row, answer first; acting never leaves the list (#491). One more action is
 * one more entry here. `read` is `null` while the question has nothing unread. Snooze opens its
 * presets in place (see `SnoozePresets`).
 */
function rowActions(run: {
  /** A task for the human: the main action reads "Erledigen" instead of "Antworten". */
  readonly task: boolean;
  readonly answer: () => void;
  readonly open: () => void;
  readonly read: ((button: HTMLButtonElement) => void) | null;
  readonly snooze: () => void;
  /** `null` unless a card asks me (only those can be forwarded, #704). */
  readonly forward: (() => void) | null;
  /** `null` unless the issue can go into a release (planning on, #1439). */
  readonly release: (() => void) | null;
}): readonly RowAction[] {
  const actions: RowAction[] = [
    {
      id: "answer",
      icon: run.task ? "check" : "chat",
      label: run.task ? "tasks.actionDoOf" : "questions.actionAnswerOf",
      hint: run.task ? "tasks.actionDo" : "questions.actionAnswer",
      text: true,
      run: run.answer,
    },
    {
      id: "open",
      icon: "external",
      label: "questions.actionOpenOf",
      hint: "questions.actionOpen",
      text: false,
      run: run.open,
    },
  ];
  if (run.read !== null) {
    actions.push({
      id: "read",
      icon: "read",
      label: "questions.actionReadOf",
      hint: "questions.actionRead",
      text: false,
      run: run.read,
    });
  }
  actions.push({
    id: "snooze",
    icon: "clock",
    label: "questions.actionSnoozeOf",
    hint: "questions.actionSnooze",
    text: false,
    run: run.snooze,
  });
  if (run.forward !== null) {
    actions.push({
      id: "forward",
      icon: "forward",
      label: "questions.actionForwardOf",
      hint: "questions.actionForward",
      text: false,
      run: run.forward,
    });
  }
  if (run.release !== null) {
    actions.push({
      id: "release",
      icon: "flag",
      label: "releasePick.assignOf",
      hint: "releasePick.assign",
      text: false,
      run: run.release,
    });
  }
  return actions;
}

const SNOOZE_PRESETS: readonly { preset: SnoozePreset; label: MessageKey }[] = [
  { preset: "hour", label: "questions.snoozeHour" },
  { preset: "tomorrow", label: "questions.snoozeTomorrow" },
  { preset: "week", label: "questions.snoozeWeek" },
];

/**
 * The snooze presets, shown in place of the row actions while snooze is open: three plain buttons
 * in tab order, Escape goes back. No popup, so nothing can be cut off at narrow widths.
 */
function SnoozePresets({
  id,
  title,
  onPick,
  onClose,
}: {
  readonly id: string;
  readonly title: string;
  readonly onPick: (preset: SnoozePreset) => void;
  readonly onClose: () => void;
}) {
  return (
    <span
      className="question-snooze"
      role="group"
      aria-label={t("questions.snoozeMenu")}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.stopPropagation();
          onClose();
        }
      }}
      data-testid={`questions-snooze-menu-${id}`}
    >
      <span className="question-snooze__label" aria-hidden="true">
        {t("questions.snoozeMenu")}
      </span>
      {SNOOZE_PRESETS.map(({ preset, label }) => (
        <button
          key={preset}
          type="button"
          className="question-snooze__preset"
          aria-label={`${t("questions.actionSnoozeOf", { title })}: ${t(label)}`}
          onClick={() => {
            onPick(preset);
          }}
          data-testid={`questions-snooze-${preset}-${id}`}
        >
          {t(label)}
        </button>
      ))}
      <button
        type="button"
        className="question-action"
        aria-label={t("questions.snoozeCancel")}
        title={t("questions.snoozeCancel")}
        onClick={onClose}
        data-testid={`questions-snooze-cancel-${id}`}
      >
        <Icon name="close" />
      </button>
    </span>
  );
}

function Row({
  item,
  now,
  seen,
}: {
  readonly item: QuestionItem;
  readonly now: number;
  readonly seen: Seen;
}) {
  const { selected, openDetail } = useRouter();
  const { isAnswered, markAnswered, notify } = useAnswered();
  const { accounts } = useSync();
  const { account, entry, since } = item;
  const me = accounts.find((a) => a.id === account)?.login;
  const [forwarding, setForwarding] = useState(false);
  const forwardToggle = useRef<HTMLButtonElement>(null);
  const ref = { account, repo: entry.repo, number: entry.number };
  const releaseAssign = useReleaseAssign();
  const known = since > 0;
  const age = known ? formatAge(Math.max(0, now - since)) : "";
  const isSelected = sameItem(selected, ref);
  const key = questionKey(entry.repo, entry.number);
  const isNew = seen.dot(account, key);
  const task = isTask(entry);
  const overdue = isOverdue(entry, now) && !isAnswered(account, entry);
  const label = questionRowName({
    repo: entry.repo,
    number: entry.number,
    title: entry.title,
    unseen: isNew,
    task,
    overdue,
    age,
  });
  const id = `${account}-${entry.repo}-${String(entry.number)}`;
  const [snoozing, setSnoozing] = useState(false);
  const snoozeToggle = useRef<HTMLButtonElement>(null);
  const closeSnooze = () => {
    setSnoozing(false);
    requestAnimationFrame(() => snoozeToggle.current?.focus());
  };
  // Escape hides the hover bar while the pointer rests on the row (WCAG 1.4.13, #1069).
  const [hovered, setHovered] = useState(false);
  const [dismissed, setDismissed] = useState(false);
  useEffect(() => {
    if (!hovered) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) setDismissed(true);
    };
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("keydown", onKey);
    };
  }, [hovered]);
  return (
    <li
      className="question-item"
      data-actions-dismissed={dismissed ? "" : undefined}
      onMouseEnter={() => {
        setHovered(true);
      }}
      onMouseLeave={() => {
        setHovered(false);
        setDismissed(false);
      }}
      {...seen.seenAttrs(account, key)}
    >
      <button
        type="button"
        data-row=""
        className={`question-row${isSelected ? " question-row--selected" : ""}`}
        aria-current={isSelected ? "true" : undefined}
        aria-label={label}
        onClick={() => {
          openDetail(ref);
        }}
        data-testid={`questions-row-${id}`}
      >
        <Bar
          tone={isAnswered(account, entry) ? "handled" : "waiting"}
          step={known ? ageStep(now - since) : 3}
        />
        <span className="question-row__title" dir="auto">
          {entry.title}
        </span>
        {task && (
          <span className="question-row__tag" data-testid={`questions-task-${id}`}>
            {t("tasks.title")}
          </span>
        )}
        {isNew && <UnseenDot testId={`questions-unseen-${id}`} />}
        {overdue && (
          <span className="question-row__overdue" data-testid={`questions-overdue-${id}`}>
            {t("reminder.overdue")}
          </span>
        )}
        <span className="question-row__meta">
          #{entry.number}
          {known && ` · ${age}`}
        </span>
      </button>
      <span
        className="question-actions"
        role="group"
        aria-label={t("questions.actions", { title: entry.title })}
        data-selected={isSelected || snoozing ? "" : undefined}
        data-testid={`questions-actions-${id}`}
      >
        {snoozing ? (
          <SnoozePresets
            id={id}
            title={entry.title}
            onPick={(preset) => {
              setSnoozing(false);
              // The row leaves the list with the next snapshot: the focus goes on to the next
              // row now, so Tab continues there and not at the top of the page (#1065).
              const row = document.querySelector(`[data-testid="questions-row-${id}"]`);
              const next =
                row === null ? null : rowAfter(row.closest(".questions-view") ?? document, row);
              if (next === null) closeSnooze();
              else next.focus();
              snoozeQuestionFor(account, entry, preset).then(
                (until) => {
                  notify(
                    t("questions.snoozedToast", { time: formatSoon(until * 1000, Date.now()) }),
                    {
                      label: t("questions.snoozeUndo"),
                      ariaLabel: t("questions.snoozeUndoOf", { title: entry.title }),
                      testId: "questions-snooze-undo",
                      run: () => {
                        unsnoozeQuestionOf(account, entry).then(
                          () => {
                            notify(t("questions.unsnoozed"));
                            focusWhenShown(() =>
                              document.querySelector<HTMLElement>(
                                `[data-testid="questions-row-${id}"]`,
                              ),
                            );
                          },
                          () => {
                            notify(t("questions.unsnoozeFailed"));
                          },
                        );
                      },
                    },
                  );
                },
                () => {
                  // Nothing was snoozed: the row stays, and so does the place in the list.
                  notify(t("questions.snoozeFailed"));
                  focusWhenShown(() => snoozeToggle.current);
                },
              );
            }}
            onClose={closeSnooze}
          />
        ) : (
          <>
            {rowActions({
              task: isTask(entry),
              answer: () => {
                openDetail(ref);
              },
              open: () => {
                void openQuestion(entry).catch(() => undefined);
              },
              read: isNew
                ? (button: HTMLButtonElement) => {
                    // The button leaves the row once the question is read; a keyboard focus on it
                    // goes on to snooze, which takes its place, not to the page (#1163).
                    const focused = document.activeElement === button;
                    const row = button.closest("li");
                    void markQuestionRead(account, entry).then(
                      () => {
                        seen.release(account, key);
                        if (!focused) return;
                        requestAnimationFrame(() => {
                          row
                            ?.querySelector<HTMLButtonElement>(
                              `[data-testid="questions-snooze-${id}"]`,
                            )
                            ?.focus();
                        });
                      },
                      () => undefined,
                    );
                  }
                : null,
              forward:
                !isTask(entry) && forwardableCount(entry, me) > 0
                  ? () => {
                      setForwarding(true);
                    }
                  : null,
              release:
                entry.kind === "issue" && releaseAssign.offer(ref) === "choose"
                  ? () => {
                      releaseAssign.open(ref);
                    }
                  : null,
              snooze: () => {
                setSnoozing(true);
                requestAnimationFrame(() => {
                  document
                    .querySelector<HTMLButtonElement>(`[data-testid="questions-snooze-hour-${id}"]`)
                    ?.focus();
                });
              },
            }).map((action) => (
              <button
                key={action.id}
                ref={
                  action.id === "snooze"
                    ? snoozeToggle
                    : action.id === "forward"
                      ? forwardToggle
                      : undefined
                }
                type="button"
                className={`question-action${action.text ? " question-action--text" : ""}`}
                aria-label={t(action.label, { title: entry.title })}
                title={t(action.hint)}
                onClick={(event) => {
                  action.run(event.currentTarget);
                }}
                data-testid={`questions-${action.id}-${id}`}
              >
                <Icon name={action.icon} />
                {action.text && <span className="question-action__text">{t(action.hint)}</span>}
              </button>
            ))}
            <ShareActions
              url={entry.url}
              title={entry.title}
              source="question"
              testIdBase={["questions", id]}
            />
          </>
        )}
      </span>
      {forwarding && (
        <ForwardDialog
          target={{ account, repo: entry.repo, number: entry.number, kind: entry.kind }}
          title={entry.title}
          me={me}
          onDone={(result) => {
            setForwarding(false);
            markAnswered(ref, result.comment.created_at);
          }}
          onClose={() => {
            setForwarding(false);
            requestAnimationFrame(() => forwardToggle.current?.focus());
          }}
        />
      )}
    </li>
  );
}

function Group({
  group,
  now,
  seen,
  deferOffscreen,
  repoName,
}: {
  readonly deferOffscreen: boolean;
  readonly group: RepoGroup;
  /**
   * Short repo name for the group header, or the full "owner/name" where another listed repo
   * shares the short name (#1165); the full name always stays in the tooltip.
   */
  readonly repoName: (repo: string) => string;
  readonly now: number;
  readonly seen: Seen;
}) {
  const prefix = "questions";
  const headingId = `group-${group.key.replace(/\W/g, "-")}`;
  const { isAnswered } = useAnswered();
  const open = group.items.filter((item) => !isAnswered(item.account, item.entry)).length;
  return (
    <section
      className={`question-group${deferOffscreen ? " question-group--defer-offscreen" : ""}`}
      style={
        deferOffscreen
          ? ({ "--question-row-count": group.items.length } as CSSProperties)
          : undefined
      }
      aria-labelledby={headingId}
      data-testid={`${prefix}-group-${group.account}-${group.repo}`}
    >
      <h3
        className="question-group__header"
        id={headingId}
        title={group.repo}
        data-testid={`${prefix}-group-${group.account}-${group.repo}-title`}
      >
        <span className="question-group__name">
          <RepoName name={repoName(group.repo)} />
        </span>
        <span className="visually-hidden">
          {t("questions.groupCount", { count: open, repo: group.repo })}
        </span>
        <span aria-hidden="true">
          <CounterPill count={open} />
        </span>
      </h3>
      <ul className="question-group__rows">
        {group.items.map((item) => (
          <Row key={item.entry.number} item={item} now={now} seen={seen} />
        ))}
      </ul>
    </section>
  );
}

/** First sync: final layout in grey, empty pills, no numbers; a calm shimmer says it loads. */
function Skeleton() {
  const groups = [
    {
      id: "a",
      rows: [
        { id: "a1", step: 1, width: 52 },
        { id: "a2", step: 2, width: 61 },
      ],
    },
    {
      id: "b",
      rows: [
        { id: "b1", step: 2, width: 52 },
        { id: "b2", step: 3, width: 61 },
        { id: "b3", step: 1, width: 70 },
      ],
    },
  ] as const;
  return (
    <div className="questions-skeleton" aria-busy="true" data-testid="questions-skeleton">
      {/* What loads and how far (#1421); the rows below are only the list's shape. */}
      <LoadLine what="questions" pending />
      <div className="questions-skeleton__heading shimmer" aria-hidden="true" />
      {groups.map((group) => (
        <div className="question-group" key={group.id} aria-hidden="true">
          <div className="question-group__header">
            <span className="question-group__name">
              <span className="questions-skeleton__line questions-skeleton__line--group shimmer" />
            </span>
            <CounterPill count={null} />
          </div>
          {group.rows.map((row) => (
            <div className="question-row question-row--skeleton" key={row.id}>
              <Bar tone="skeleton" step={row.step} />
              <span
                className="questions-skeleton__line shimmer"
                style={{ width: `${String(row.width)}%` }}
              />
              <span className="questions-skeleton__line questions-skeleton__line--meta shimmer" />
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}

/** Under the list while an account has not answered yet (#940): more may come. */
function MoreLoading() {
  return (
    <div className="questions-more" aria-busy="true" data-testid="questions-more">
      <LoadLine what="questions" />
      {[48, 64].map((width) => (
        <div className="question-row question-row--skeleton" key={width} aria-hidden="true">
          <Bar tone="skeleton" step={1} />
          <span
            className="questions-skeleton__line shimmer"
            style={{ width: `${String(width)}%` }}
          />
        </div>
      ))}
    </div>
  );
}

interface NoticeAction {
  readonly label: string;
  readonly onClick: () => void;
  readonly testId: string;
}

function Notice({
  testId,
  title,
  text,
  action,
  secondary,
}: {
  readonly testId: string;
  readonly title: string;
  readonly text: string;
  readonly action?: NoticeAction;
  readonly secondary?: NoticeAction;
}) {
  return (
    <div className="questions-notice" data-testid={testId}>
      <EmptyTray />
      <h2
        className="questions-notice__title"
        data-sheet-return=""
        data-testid="questions-notice-title"
      >
        {title}
      </h2>
      <p className="questions-notice__text">{text}</p>
      {action !== undefined && (
        <Button variant="primary" onClick={action.onClick} data-testid={action.testId}>
          {action.label}
        </Button>
      )}
      {secondary !== undefined && (
        <Button variant="secondary" onClick={secondary.onClick} data-testid={secondary.testId}>
          {secondary.label}
        </Button>
      )}
    </div>
  );
}

/** Reads the agent skill folders once while the list is empty (#714); `null` while reading. */
function useSkillFound(active: boolean): readonly (boolean | null)[] | null {
  const [found, setFound] = useState<readonly (boolean | null)[] | null>(null);
  useEffect(() => {
    if (!active) return undefined;
    let live = true;
    const targets: readonly SkillTarget[] = ["claude", "shared"];
    void Promise.all(
      targets.map((target) =>
        skillCatalog(target).then(
          (catalog) => workerSeesSkill(catalog),
          () => null,
        ),
      ),
    ).then((result) => {
      if (live) setFound(result);
    });
    return () => {
      live = false;
    };
  }, [active]);
  return found;
}

const HEAD_KEYS: Readonly<
  Record<WaitKind, "tasks.headQuestions" | "tasks.headTasks" | "tasks.headApprovals">
> = {
  question: "tasks.headQuestions",
  task: "tasks.headTasks",
  approval: "tasks.headApprovals",
};

/** Whether the newest card of `item` is the approval of a foreign contribution (#705). */
/** "Fragen an mich": open question issues of all accounts, grouped by repo. */
export function QuestionsView() {
  const { loaded, snapshots, counts, accounts, neverSynced, progress, earlier } = useSync();
  const savedAt = earlier?.savedAt ?? null;
  const { openSettings, openSkill } = useRouter();
  const now = useNow();
  const listRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<HTMLDivElement>(null);
  const seen = useSeen(viewRef);
  const { prefs, setPrefs, ctx, known } = useViewPrefs("questions", accounts, snapshots, now);
  const every = useMemo(() => groupQuestions(snapshots).flatMap((g) => g.items), [snapshots]);
  // Approvals of foreign contributions are answered in their own bundle, not in the list (#705).
  const all = useMemo(() => every.filter((item) => !isApprovalItem(item)), [every]);
  const { isAnswered } = useAnswered();
  const shown = useMemo(
    () =>
      shownQuestions(snapshots, prefs, ctx, (item) => !isAnswered(item.account, item.entry)).filter(
        (item) => !isApprovalItem(item),
      ),
    [snapshots, prefs, ctx, isAnswered],
  );
  // Only repos with the autopilot on at first (#897); the rest waits behind a note at the end.
  const scope = useMemo(() => autopilotScope(snapshots), [snapshots]);
  const [showOthers, setShowOthers] = useState(false);
  const { inside, outside } = useMemo(() => splitByScope(shown, scope), [shown, scope]);
  // One group per repo: its questions first, then its tasks (blocked items without a block).
  const groups = useMemo(() => repoGroups(inside), [inside]);
  const otherGroups = useMemo(() => repoGroups(outside), [outside]);
  const repoName = useMemo(
    () => repoNamer([...groups, ...otherGroups].map((g) => g.repo)),
    [groups, otherGroups],
  );
  // Approvals across every account and filter (#705): foreign contributions, and follow-ups the
  // repositories' own workers proposed, each in its own bundle (#950). Like the questions, only
  // those of repos with the autopilot on lead; the others wait behind the same note (#919).
  const approvalScope = useMemo(() => splitByScope(every, scope), [every, scope]);
  const approvals = useMemo(
    () => intakeItems(approvalScope.inside, (item) => !isAnswered(item.account, item.entry)),
    [approvalScope, isAnswered],
  );
  const otherApprovals = useMemo(
    () => intakeItems(approvalScope.outside, (item) => !isAnswered(item.account, item.entry)),
    [approvalScope, isAnswered],
  );
  // What else "needs you" counts and this page lists above the questions (#919): refused merges
  // and the parts of the status only the user can fix.
  const access = useStatusAccess();
  const blocks = useWaitingBlocks();
  // Proposals of the workers for the memory (#2236): local cards, counted, never notified.
  const memoryCards = useWaitingMemory();
  // Stalled issues and issues waiting for a machine only the user can provide, of autopilot
  // repos: the same lists the repos' marks count.
  const workspace = useWorkspace();
  const { stalled, hosts } = useMemo(() => repoNeeds(workspace.activity), [workspace.activity]);
  // Stuck issues the resolver still takes: in no count, behind one quiet line under the stuck ones.
  const taken = useMemo(() => resolverTakes(workspace.readModel), [workspace.readModel]);
  const cards =
    blocks +
    memoryCards +
    stalled.length +
    hosts.length +
    (access === null ? 0 : countedParts(access.health).length);
  const othersCount = outside.length + otherApprovals.length;
  const otherIntake = otherApprovals.filter((item) => item.parent === null);
  const otherFollowUps = otherApprovals.filter((item) => item.parent !== null);
  const intake = useMemo(() => approvals.filter((item) => item.parent === null), [approvals]);
  const followUps = useMemo(() => approvals.filter((item) => item.parent !== null), [approvals]);
  // At 34px per row, 100 rows already span 3400px before headers. Keep ordinary lists
  // uncontained; multiple groups let the engine skip work without removing any rows.
  const deferOffscreen = shown.length > 100 && groups.length > 1;
  const repos = useMemo(
    () =>
      repoOptions(
        known,
        tallyRepos(all, (i) => ({ account_id: i.account, full_name: i.entry.repo })),
        prefs.filter.repos,
      ),
    [known, all, prefs.filter.repos],
  );
  const total = countQuestions(snapshots);
  // Without counts yet (still loading, #940) what is in scope so far stands in, never a "0".
  const headCounts = useMemo((): Counts => {
    if (counts !== null) return counts;
    const open = splitByScope(all, scope).inside.filter((i) => !isAnswered(i.account, i.entry));
    const tasks = open.filter((i) => isTask(i.entry)).length;
    return {
      questions: open.length - tasks,
      tasks,
      approvals: 0,
      total: open.length,
      unseen: 0,
    };
  }, [counts, all, scope, isAnswered]);
  const count = headCounts.questions;
  // "6 Fragen · 3 Aufgaben · 161 Freigaben" once anything but questions waits.
  const parts = headParts(headCounts);
  const split = parts.some((part) => part.kind !== "question");
  // Under a filter the head shows "open shown of open total"; otherwise the core count as before.
  const head = headCount(
    "questions",
    prefs.filter,
    splitByScope(all, scope).inside,
    inside,
    (item) => {
      return !isAnswered(item.account, item.entry);
    },
  );
  const filteredParts = filteredHeadParts(
    splitByScope(all, scope)
      .inside.filter((i) => !isAnswered(i.account, i.entry))
      .map((i) => i.entry),
    inside.filter((i) => !isAnswered(i.account, i.entry)).map((i) => i.entry),
  );
  const empty = questionsEmpty(useSkillFound(total === 0 && accounts.length > 0));
  const firstSync = showFirstSyncSkeleton({
    loaded,
    complete: progress.complete,
    hasAccounts: accounts.length > 0,
    hasData: total > 0,
    neverSynced,
    anySnapshotSynced: snapshots.some((s) => s.synced),
  });

  let body;
  if (firstSync) {
    body = <Skeleton />;
  } else if (accounts.length === 0) {
    body = (
      <Notice
        testId="questions-no-account"
        title={t("questions.noAccountTitle")}
        text={t("questions.noAccountText")}
        action={{
          label: t("questions.addAccount"),
          onClick: () => {
            openSettings();
          },
          testId: "questions-add-account",
        }}
      />
    );
  } else if (total === 0 && empty === "teach") {
    // No agent knows the question format yet: an empty list is not "all done" (#714).
    body = (
      <Notice
        testId="questions-empty-teach"
        title={t("questions.emptyTeachTitle")}
        text={t("questions.emptyTeachText")}
        action={{
          label: t("questions.emptyTeachSkill"),
          onClick: openSkill,
          testId: "questions-empty-skill",
        }}
        secondary={{
          label: t("questions.emptyTeachFormat"),
          onClick: () => {
            void openUrl(QUESTION_FORMAT_URL).catch(() => undefined);
          },
          testId: "questions-empty-format",
        }}
      />
    );
  } else if (total === 0 && cards > 0) {
    // The cards above are what needs the user: no "nothing needs you" below them (#919).
    body = null;
  } else if (total === 0) {
    body = (
      <Notice
        testId="questions-empty"
        title={t("questions.emptyTitle")}
        text={t("questions.emptyText")}
      />
    );
  } else {
    body = (
      <>
        <div className="questions-intro">
          <h2 className="questions-heading" data-sheet-return="" data-testid="questions-heading">
            <span
              data-testid="questions-count"
              data-filtered={head.kind === "filtered"}
              title={t("questions.subtitle")}
            >
              {head.kind === "filtered"
                ? filteredParts.some((part) => part.kind === "task")
                  ? filteredParts
                      .map((part) =>
                        tp(
                          part.kind === "task" ? "tasks.headTasksOf" : "tasks.headQuestionsOf",
                          part.total,
                          { shown: part.shown, total: part.total },
                        ),
                      )
                      .join(" · ")
                  : tp("questions.headingFiltered", head.total, head)
                : split
                  ? parts.map((part) => tp(HEAD_KEYS[part.kind], part.count)).join(" · ")
                  : count === 0
                    ? t("questions.headingNone")
                    : tp("questions.heading", count)}
            </span>
            {progress.fromEarlier && (
              // Some questions still show the state from earlier (#940).
              <span
                className="questions-earlier"
                title={t("startup.earlierHint", {
                  time: savedAt === null ? "" : formatDateTime(savedAt),
                })}
                data-testid="questions-earlier"
              >
                {t("startup.earlier", {
                  time: savedAt === null ? "" : formatEarlier(savedAt, now),
                })}
              </span>
            )}
          </h2>
        </div>
        {followUps.length > 0 && <IntakeBundle items={followUps} now={now} variant="followUp" />}
        {intake.length > 0 && <IntakeBundle items={intake} now={now} />}
        {/* Only approvals wait: nothing for the filter to narrow. */}
        {all.length > 0 && (
          <FilterBar
            view="questions"
            prefs={prefs}
            onChange={setPrefs}
            repos={repos}
            accounts={accountOptions(accounts)}
          />
        )}
        {all.length === 0 ? null : shown.length === 0 ? (
          <FilterEmpty
            view="questions"
            onReset={() => {
              setPrefs({ ...prefs, filter: clearAll() });
            }}
          />
        ) : (
          <div
            ref={listRef}
            className="questions-list"
            onKeyDown={(event) => {
              moveFocus(event, listRef.current);
            }}
            data-testid="questions-list"
          >
            {groups.map((group) => (
              <Group
                key={group.key}
                group={group}
                now={now}
                seen={seen}
                deferOffscreen={deferOffscreen}
                repoName={repoName}
              />
            ))}
            {othersCount > 0 && (
              <section
                className="questions-others"
                aria-label={t("questions.othersTitle")}
                data-testid="questions-others"
              >
                {groups.length === 0 && cards === 0 && approvals.length === 0 && (
                  <p className="questions-others__none" data-testid="questions-others-none">
                    {t("questions.othersNone")}
                  </p>
                )}
                <button
                  type="button"
                  className="questions-others__toggle"
                  aria-expanded={showOthers}
                  onClick={() => {
                    setShowOthers((v) => !v);
                  }}
                  data-testid="questions-others-toggle"
                >
                  <Icon name="chevron" />
                  {showOthers ? t("questions.othersHide") : tp("questions.othersShow", othersCount)}
                </button>
                {showOthers && otherFollowUps.length > 0 && (
                  <IntakeBundle items={otherFollowUps} now={now} variant="followUp" />
                )}
                {showOthers && otherIntake.length > 0 && (
                  <IntakeBundle items={otherIntake} now={now} />
                )}
                {showOthers &&
                  otherGroups.map((group) => (
                    <Group
                      key={group.key}
                      group={group}
                      now={now}
                      seen={seen}
                      deferOffscreen={false}
                      repoName={repoName}
                    />
                  ))}
              </section>
            )}
          </div>
        )}
        {!progress.complete && <MoreLoading />}
      </>
    );
  }

  return (
    <div ref={viewRef} className="questions-view" data-testid="questions-view">
      <Attention account={null} counted testId="questions-attention" />
      <FullDiskHint />
      {/* Questions, tasks and approvals first: they are what the user acts on; the issues the
          autopilot is stuck on follow below them. */}
      {body}
      {!firstSync && accounts.length > 0 && <SnoozedList snapshots={snapshots} now={now} />}
      <BudgetStops />
      <MergeBlocks />
      <MemoryCards />
      <ReplyReminders />
      <StalledIssues stalled={stalled} taken={taken} readModel={workspace.readModel} />
      <HostNeeds hosts={hosts} readModel={workspace.readModel} />
    </div>
  );
}
