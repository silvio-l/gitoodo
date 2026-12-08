// The start page: the overview as a statistics dashboard (#736, #933). Today's throughput against
// the daily average of the last seven full days, the throughput of the running week with its
// trend (merged, closed, answered, failing-checks rate), the utilisation of the worker slots,
// the queue, the autopilot repos and the agent limit, then the weekly bars, the heat
// map and calm achievements. It names no single issue or repo: a tile leads at most to a filtered
// list, which makes the page the way into the app. What only the user can fix (an expired sign-in,
// a worker machine that could not take its copy, a token the services cannot read) shows above
// the figures, as on "All repos". The autopilot figures count only repos with the autopilot on. It
// follows the sidebar filters through the shared workspace and reuses the live sync data; the
// daily activity comes from the Rust core (`activity_metrics`).

import { rowsLoading } from "../../state/loading";
import { useRetryGrace } from "../../state/useRetryGrace";
import { LoadLine } from "../shell/LoadLine";
import { Fragment, useId, useMemo, type ReactNode } from "react";
import type { AgentKind, QuestionEntry } from "../../core/types";
import { AGENT_NAME } from "../../core/aiModels";
import { formatCount, formatPercent, formatSoon, formatSpan, t, tp, useLanguage } from "../../i18n";
import { useAnswered } from "../../state/answered";
import type { BoardLink, BoardPage } from "../../state/router";
import { useNow, useSync } from "../../state/sync";
import { AgentIcon } from "../../ui/AgentIcon";
import { Button } from "../../ui/Button";
import { HelpTip } from "../../ui/HelpTip";
import { Icon } from "../../ui/Icon";
import { Notice } from "../../ui/Notice";
import { TokenAccessStatus } from "../settings/TokenAccess";
import { Attention } from "../status/Attention";
import type { RepoWorkspace } from "../sidebar/useRepoWorkspace";
import { useControl } from "../dashboard/ControlPanel";
import { BOARD_PAGE_LABEL, boardWorkers, shownBoardPage } from "../dashboard/boardPages";
import { runningKeys } from "../dashboard/terminal";
import { useDispatcherStatus } from "../shell/useDispatcherStatus";
import { useStatusAccess } from "../status/statusAccess";
import { ActivityPanel } from "./ActivityPanel";
import { TodayStrip } from "./TodayStrip";
import { UsageWeeks } from "./UsageWeeks";
import { useWeekStartDay } from "../../ui/useWeekStart";
import { usageHistory } from "./usageHistory";
import {
  ACTIVITY_WEEKS,
  achievementsOf,
  checksRate,
  countKpi,
  questionsOf,
  queueWaitKpi,
  reposHint,
  reposKpi,
  tileTarget,
  usageKpi,
  forecastKpi,
  leadAgent,
  type ForecastKpi,
  type UsageKpi,
  workersKpi,
  type Achievements,
  type BoardTile,
  type QueueWaitKpi,
  type CountKpi,
  type Tone,
  type WorkersKpi,
} from "./dashboardModel";
import { buildOverview } from "./overviewModel";
import { useActivity } from "./useActivity";
import { useQueueWaits } from "./useQueueWaits";
import { useApiBudgets } from "./useApiBudgets";
import { onMachines, usageSpendFigure, usageSpendSentence } from "./budgetText";
import {
  DASH,
  figureText,
  forecastSentence,
  forecastShort,
  freeText,
  leadFigure,
  leadNote,
  plainFigure,
  type Figure,
} from "./forecastText";
import "./OverviewView.css";

export interface OverviewViewProps {
  readonly workspace: RepoWorkspace;
  /** Opens a board subpage (#729) behind a tile, Work with a filter where `link` says so. */
  readonly onShowBoard: (page: BoardPage, link?: BoardLink) => void;
  /** Opens the repo list; only where no sidebar shows it (compact, medium). */
  readonly onShowRepos?: (() => void) | undefined;
  /** Opens the settings to connect an account; shown while none is connected. */
  readonly onAddAccount: () => void;
}

const DAY = 86_400_000;

export function OverviewView({
  workspace,
  onShowBoard,
  onShowRepos,
  onAddAccount,
}: OverviewViewProps) {
  useLanguage();
  const { snapshots, accounts } = useSync();
  const { isAnswered } = useAnswered();
  const now = useNow();
  const uid = useId();
  const status = useStatusAccess();
  const dispatcher = useDispatcherStatus();
  // The pause switch, so the slots tile reads paused / offline as the header does (#740).
  const control = useControl();

  const answeredFn = useMemo(
    () => (account: string, entry: QuestionEntry) => isAnswered(account, entry),
    [isAnswered],
  );
  // Only for the answer streak: a question waiting over a day holds today open. No list shows.
  const { attention } = useMemo(
    () => buildOverview(snapshots, answeredFn, workspace.visible, now),
    [snapshots, answeredFn, workspace.visible, now],
  );
  const liveLeft = useMemo(
    () =>
      questionsOf(attention).filter(
        (q) => q.kind === "overdue" || (q.since > 0 && now - q.since >= DAY),
      ).length,
    [attention, now],
  );
  const directMode = dispatcher.orchestrator === false;
  const firstDay = useWeekStartDay();
  const history = usageHistory(
    dispatcher.orchestrator === true,
    dispatcher.reply,
    now,
    firstDay,
    new Set(Array.from(workspace.workers.seen.values(), (w) => w.agent).filter((a) => a !== null)),
  );
  const scope = useMemo(() => new Set(workspace.visible.map((r) => r.key)), [workspace.visible]);
  const rate = useMemo(() => checksRate(snapshots, scope), [snapshots, scope]);
  const activity = useActivity(workspace.visible, workspace.loaded, now);
  const achievements = useMemo(
    () =>
      activity.load.state === "ready"
        ? achievementsOf(activity.days, activity.load.data.days)
        : null,
    [activity.days, activity.load],
  );

  const { tree } = workspace;
  const mode = directMode ? "direct" : "orchestrator";
  // Deep links into the board subpages (#729); a page the mode does not have falls back.
  const target = (tile: BoardTile) => {
    const { page: want, link } = tileTarget(tile);
    const shown = shownBoardPage(want, mode);
    return {
      place: `${t("shell.tabDashboard")}, ${t(BOARD_PAGE_LABEL[shown])}`,
      onOpen: () => {
        onShowBoard(shown, link);
      },
    };
  };

  return (
    <section className="overview" aria-labelledby={`${uid}-title`} data-testid="overview">
      <header className="overview__head" data-testid="overview-head">
        {/* The header's h1 names the app; the start page is a section of it, like every view. */}
        <h2 className="overview__title" id={`${uid}-title`} data-testid="overview-title">
          {t("overview.title")}
        </h2>
        <div className="overview__head-end">
          {tree.filtersActive && !tree.empty && (
            <p className="overview__meta" data-testid="overview-filtered">
              {t("overview.filteredMeta", { shown: tree.shown, total: tree.total })}
            </p>
          )}
          {onShowRepos !== undefined && (
            <Button variant="secondary" onClick={onShowRepos} data-testid="overview-repos">
              {t("overview.side")}
              <Icon name="chevron" />
            </Button>
          )}
        </div>
      </header>

      {/* What only the user can fix, from every repo and machine (#885), as on "All repos"; the
          services' token rows only where services run (orchestrator mode). */}
      <Attention account={null} testId="overview-attention" />
      {dispatcher.orchestrator === true && (
        <TokenAccessStatus testId="overview-token" show="problems" />
      )}

      {!workspace.loaded ? (
        <div className="overview__loading" data-testid="overview-loading">
          <LoadLine what="repos" pending />
        </div>
      ) : accounts.length === 0 ? (
        // Without an account nothing can arrive: say so instead of empty figures (#337), as the
        // questions list and the board do.
        <Notice
          testId="overview-no-account"
          title={t("dashboard.noAccountTitle")}
          text={t("dashboard.noAccountText")}
          action={{
            label: t("dashboard.addAccount"),
            onClick: onAddAccount,
            testId: "overview-add-account",
          }}
        />
      ) : tree.empty ? (
        <div className="overview__nomatch" data-testid="overview-no-match">
          <p className="overview__nomatch-title">{t("overview.noMatch")}</p>
          <Button
            variant="primary"
            onClick={workspace.clearFilters}
            data-testid="overview-clear-filters"
          >
            {t("overview.clearFilters")}
          </Button>
        </div>
      ) : (
        <>
          {/* Today against the daily average of the last full week, above the week itself. */}
          <TodayStrip load={activity.load} />
          <ul className="kpis" aria-label={t("kpi.strip")} data-testid="overview-kpis">
            <CountTile
              id="merged"
              label={t("kpi.merged")}
              kpi={countKpi(activity.load, "mergedPulls")}
            />
            <CountTile
              id="closed"
              label={t("kpi.closed")}
              kpi={countKpi(activity.load, "closedIssues")}
            />
            <CountTile
              id="answered"
              label={t("kpi.answered")}
              kpi={countKpi(activity.load, "answered")}
              // The answer time is the figure that matters about answers; the trend follows.
              note={
                activity.load.state === "ready" &&
                activity.load.data.answered > 0 &&
                activity.load.data.medianAnswerSecs !== null
                  ? t("kpi.answeredMedian", {
                      span: formatSpan(activity.load.data.medianAnswerSecs),
                    })
                  : null
              }
            />
            <Tile
              id="checks"
              label={t("kpi.checks")}
              // Rows still loading in this run: no rate from part of the pull requests.
              value={
                rowsLoading(snapshots) || rate.percent === null ? DASH : formatPercent(rate.percent)
              }
              hint={
                rowsLoading(snapshots)
                  ? t("kpi.loading")
                  : rate.judged === 0
                    ? t("kpi.checksNoneJudged")
                    : rate.failing === 0
                      ? t("kpi.checksNone")
                      : tp("kpi.checksOfPulls", rate.judged, { failing: rate.failing })
              }
              help={t("kpi.checksHelp")}
              tone={rowsLoading(snapshots) ? "neutral" : rate.tone}
              // Work, filtered to the issues whose pull request fails its checks (both modes).
              {...target("checks")}
            />
          </ul>

          {!directMode && (
            <Utilisation
              workspace={workspace}
              dispatcher={dispatcher}
              workers={status?.workers ?? null}
              paused={control.state === null ? null : control.state.paused}
              onOpenStatus={status?.open ?? null}
              now={now}
              target={target}
            />
          )}

          <div className="overview__body">
            <ActivityPanel
              days={activity.days}
              load={activity.load}
              yearDays={activity.yearDays}
              year={activity.year}
              onRetry={activity.retry}
              liveLeftWaiting={liveLeft}
            />
            {achievements !== null && <AchievementList achievements={achievements} />}
          </div>

          {/* Every agent's weekly usage in one compact table (#1811, #2411): the activity above is read more often. */}
          {history.state === "ready" && <UsageWeeks agents={history.agents} />}
        </>
      )}
    </section>
  );
}

interface TileProps {
  readonly id: string;
  readonly label: string;
  readonly value: string;
  /** Small text right after the value, e.g. "of 4". */
  readonly unit?: string | undefined;
  /**
   * The agent the figure is of, its icon beside the figure (#1874), and the small words around
   * the figure that say what it is ("used up in", `figure.before` / `figure.after`).
   */
  readonly agent?: AgentKind | null;
  readonly figure?: Figure;
  /** The figure's full sentence on hover (#1874). */
  readonly valueTitle?: string | undefined;
  readonly hint?: string | null | undefined;
  /** Shown before the hint (the agents' icons); the hint keeps the accessible text. */
  readonly lead?: ReactNode;
  /** What the figure means, behind a question mark beside the label (#1847). */
  readonly help?: string | undefined;
  readonly tone?: Tone;
  /** Where a click leads, for the accessible name; no click without it. */
  readonly place: string | null;
  readonly onOpen: (() => void) | null;
}

function Tile({
  id,
  label,
  value,
  unit,
  hint,
  lead = null,
  agent = null,
  figure: words = plainFigure(value),
  valueTitle,
  help,
  tone = "neutral",
  place,
  onOpen,
}: TileProps) {
  const figure = [
    agent === null ? "" : AGENT_NAME[agent],
    figureText({ ...words, value: `${value}${unit === undefined ? "" : ` ${unit}`}` }),
  ]
    .filter((part) => part !== "")
    .join(" ");
  const name = [`${label}: ${figure}`, hint]
    .filter((part) => part !== null && part !== undefined && part !== "")
    .join(", ");
  const linked = onOpen !== null && place !== null;
  // A tile that leads somewhere is one button over the whole cell, drawn behind the texts; the
  // texts are its name (`aria-label`), so they are hidden from screen readers there. The question
  // mark sits above that button, beside it in the markup, never inside it (#1847).
  const quiet = linked ? true : undefined;
  return (
    <li className="kpi" data-tone={tone} data-linked={linked ? "" : undefined}>
      <div
        className="kpi__body"
        data-testid={linked ? undefined : `overview-kpi-${id}`}
        {...(linked || lead === null ? {} : { role: "group", "aria-label": name })}
      >
        <span className="kpi__label">
          <span className="kpi__label-text" aria-hidden={quiet}>
            {label}
          </span>
          {help !== undefined && (
            <HelpTip text={help} label={label} testId={`overview-help-${id}`} />
          )}
          {/* A figure that leads somewhere says so before the hover does. */}
          {linked && (
            <span className="kpi__go" aria-hidden="true">
              <Icon name="chevron" />
            </span>
          )}
        </span>
        <span
          className="kpi__value"
          aria-hidden={quiet}
          title={valueTitle}
          data-agent={agent ?? undefined}
          data-testid={agent === null ? undefined : `overview-kpi-${id}-lead`}
        >
          {words.before !== "" && (
            <span className="kpi__words kpi__words--before">{words.before}</span>
          )}
          {agent !== null && (
            <span className="kpi__lead">
              <AgentIcon agent={agent} size={20} decorative />
            </span>
          )}
          <bdi>{value}</bdi>
          {words.after !== "" && <span className="kpi__words">{words.after}</span>}
          {unit !== undefined && <span className="kpi__unit">{unit}</span>}
        </span>
        {/* A tile without a hint keeps the empty line, so its figure stays level with the others.
            A lead (the agents' icons) is the visible hint; `hint` then only names the tile. */}
        {lead === null ? (
          <span className="kpi__hint" aria-hidden={quiet}>
            {hint ?? " "}
          </span>
        ) : (
          <span className="kpi__hint kpi__hint--lead" aria-hidden="true">
            {lead}
          </span>
        )}
      </div>
      {linked && (
        <button
          type="button"
          className="kpi__open"
          aria-label={`${name}, ${t("kpi.opens", { place })}`}
          onClick={onOpen}
          data-testid={`overview-kpi-${id}`}
        />
      )}
    </li>
  );
}

/** The trend line of a throughput figure: against last week by the same weekday, else today. */
function trendOf(kpi: Extract<CountKpi, { state: "ready" }>): string {
  if (kpi.lastWeek !== null) return t("kpi.mergedLastWeek", { count: kpi.lastWeek });
  if (kpi.delta === null) return t("kpi.mergedToday", { count: kpi.today });
  if (kpi.delta > 0) return t("kpi.trendUp", { count: formatCount(kpi.delta) });
  if (kpi.delta < 0) return t("kpi.trendDown", { count: formatCount(-kpi.delta) });
  return t("kpi.trendSame");
}

/** One throughput tile (merged, closed, answered) of the running week; no click, no list. */
function CountTile({
  id,
  label,
  kpi,
  note = null,
}: {
  readonly id: string;
  readonly label: string;
  readonly kpi: CountKpi;
  /** Replaces the trend line where a better fact exists (the answer time). */
  readonly note?: string | null;
}) {
  let value = DASH;
  let hint: string;
  if (kpi.state === "ready") {
    value = formatCount(kpi.week);
    hint = note ?? trendOf(kpi);
  } else if (kpi.state === "loading") {
    hint = t("kpi.loading");
  } else if (kpi.state === "none") {
    hint = t("kpi.mergedNone");
  } else {
    hint = t("kpi.notLoaded");
  }
  return <Tile id={id} label={label} value={value} hint={hint} place={null} onOpen={null} />;
}

/**
 * The second line of the slots tile: where the workers run once not all run here ("0 here ·
 * 2 on pc840"), the issues other orchestrators hold, then paused or idle.
 */
function workersHintOf(w: Extract<WorkersKpi, { state: "ready" }>): string[] {
  const parts: string[] = [];
  if (w.over && w.max !== null) parts.push(t("kpi.workersOver", { max: w.max }));
  if (w.machines.length > 0) {
    parts.push(t("kpi.workersHere", { count: w.here }));
    for (const m of w.machines) parts.push(t("kpi.workersOn", { count: m.count, host: m.host }));
  }
  if (w.elsewhere > 0) parts.push(tp("kpi.workersElsewhere", w.elsewhere));
  if (w.run === "paused") parts.push(t("kpi.workersPaused"));
  else if (w.running === 0 && w.elsewhere === 0) parts.push(t("kpi.workersIdle"));
  return parts;
}

/**
 * Utilisation (#933): the worker slots in use with the agents they run on, the queue, the
 * autopilot repos and the agent limit. Only repos with the autopilot on count.
 */
function Utilisation({
  workspace,
  dispatcher,
  workers,
  paused,
  onOpenStatus,
  now,
  target,
}: {
  readonly workspace: RepoWorkspace;
  readonly dispatcher: ReturnType<typeof useDispatcherStatus>;
  readonly workers: Parameters<typeof workersKpi>[1];
  readonly paused: boolean | null;
  readonly onOpenStatus: (() => void) | null;
  readonly now: number;
  readonly target: (tile: BoardTile) => { place: string; onOpen: () => void };
}) {
  const id = useId();
  const statusPlace = t("health.title");
  const autopilot = useMemo(
    () => new Set(workspace.visible.filter((r) => r.state === "active").map((r) => r.key)),
    [workspace.visible],
  );
  // Leases other orchestrators hold in autopilot repos count as in progress too, not in this pool.
  const elsewhere = useMemo(
    () =>
      boardWorkers(
        workspace.readModel.filter((r) => autopilot.has(`${r.account_id}/${r.full_name}`)),
        workers === null ? new Map<string, string>() : runningKeys(workers),
        now,
      ).working.filter((x) => !x.live).length,
    [workspace.readModel, autopilot, workers, now],
  );
  const read = workersKpi(
    dispatcher.orchestrator,
    workers,
    dispatcher.reply,
    paused,
    elsewhere,
    autopilot,
  );
  // A dispatcher that is not up yet during the start is asked again by its poll: the tile says
  // "loading" for the retry grace, not "not reachable" (#1692).
  const workersRetrying = useRetryGrace(read.state === "off" ? ["workers"] : []).size > 0;
  const w: typeof read = workersRetrying ? { state: "loading" } : read;
  // Hidden repos only count while no filter narrows the list: they are outside it either way.
  const r = reposKpi(
    workspace.visible,
    workspace.visible.length === workspace.repos.length ? workspace.hiddenRepos : 0,
  );
  // Agents billed by API key: their month's cost and budget instead of limits (#1713).
  const budgets = useApiBudgets(now, dispatcher.orchestrator === true);
  // Both tiles lead with the agent work goes on with (#1874), so the forecast comes first.
  const f = forecastKpi(dispatcher.orchestrator === true, dispatcher.reply, now, budgets);
  const u = usageKpi(dispatcher.orchestrator === true, dispatcher.reply, now, budgets, f);
  const waits = queueWaitKpi(useQueueWaits(now, dispatcher.orchestrator === true));

  let slotsValue = DASH;
  let slotsUnit: string | undefined;
  let slotsHint: string;
  let agents: ReactNode = null;
  let queued: number | null = null;
  switch (w.state) {
    case "loading":
      slotsHint = t("kpi.loading");
      break;
    case "direct":
      slotsHint = t("kpi.workersDirect");
      break;
    case "off":
      slotsHint = t("kpi.workersOff");
      break;
    case "unsupported":
      slotsHint = t("kpi.workersUnsupported");
      break;
    case "ready": {
      slotsValue = formatCount(w.running);
      // "n of m" only while n fits: above a lowered limit the hint says what happens instead.
      slotsUnit = w.max === null || w.over ? undefined : t("kpi.workersOf", { max: w.max });
      queued = w.queued;
      const rest = workersHintOf(w);
      const perAgent = w.agents.map((a) =>
        t("kpi.slotsAgent", {
          agent: a.agent === null ? t("kpi.slotsOther") : AGENT_NAME[a.agent],
          count: a.count,
        }),
      );
      slotsHint = [...perAgent, ...rest].join(" · ");
      if (w.agents.length > 0) {
        // The agents as icons with their count (the name on hover), then the rest on a line of
        // its own once it does not fit beside them: never cut, never run into each other. A line
        // breaks only between two parts, and the dot stays at the end of the first: a no-break
        // space ties it to the part's last word, so a part wider than the cell never leaves the
        // dot alone on a line (#1060).
        agents = (
          <>
            <span className="kpi__agents" data-testid="overview-kpi-slots-agents">
              {w.agents.map((a, i) => (
                <span key={String(a.agent)} className="kpi__agent" title={perAgent[i]}>
                  <AgentIcon agent={a.agent} decorative />
                  <bdi>{formatCount(a.count)}</bdi>
                </span>
              ))}
            </span>
            {rest.length > 0 && (
              <span className="kpi__rest" data-testid="overview-kpi-slots-rest">
                {rest.map((part, i) => (
                  <Fragment key={part}>
                    {i > 0 && " "}
                    <span className="kpi__part">
                      {part}
                      {i < rest.length - 1 && "\u00a0·"}
                    </span>
                  </Fragment>
                ))}
              </span>
            )}
          </>
        );
      }
      break;
    }
  }

  const usage = usageTile(u, now);
  const forecast = forecastTile(f, now);

  return (
    <section
      className="overview__section"
      aria-labelledby={`${id}-title`}
      data-testid="overview-utilisation"
    >
      <h2 className="overview__section-title" id={`${id}-title`}>
        {t("kpi.utilisation")}
      </h2>
      <ul
        className="kpis kpis--five"
        aria-labelledby={`${id}-title`}
        data-testid="overview-utilisation-kpis"
      >
        <Tile
          id="slots"
          label={t("kpi.slots")}
          value={slotsValue}
          unit={slotsUnit}
          hint={slotsHint}
          lead={agents}
          help={t("kpi.slotsHelp")}
          // The sessions page names the running work; without a pool the status page says why.
          {...(w.state === "ready"
            ? target("workers")
            : { place: statusPlace, onOpen: onOpenStatus })}
        />
        <Tile
          id="queue"
          label={t("kpi.queue")}
          value={queued === null ? DASH : formatCount(queued)}
          hint={queueWaitHint(waits)}
          help={t("kpi.queueHelp")}
          {...target("queue")}
        />
        <Tile
          id="repos"
          label={t("kpi.repos")}
          value={formatCount(r.active)}
          unit={t("kpi.reposOf", { total: r.enabled })}
          hint={reposHint(r)}
          help={t("kpi.reposHelp")}
          {...target("repos")}
        />
        <Tile
          id="usage"
          label={t("kpi.usage")}
          value={usage.figure.value}
          figure={usage.figure}
          agent={usage.agent}
          valueTitle={usage.title}
          hint={usage.hint}
          lead={usage.lead}
          help={t("kpi.usageHelp")}
          place={statusPlace}
          onOpen={onOpenStatus}
        />
        <Tile
          id="forecast"
          label={t("kpi.forecast")}
          value={forecast.figure.value}
          figure={forecast.figure}
          agent={forecast.agent}
          valueTitle={forecast.title}
          hint={forecast.hint}
          lead={forecast.lead}
          help={t("kpi.forecastHelp")}
          place={statusPlace}
          onOpen={onOpenStatus}
        />
      </ul>
    </section>
  );
}

/** What a usage tile shows: the figure with its agent, the line below, the sentence on hover. */
interface UsageTile {
  readonly figure: Figure;
  readonly agent: AgentKind | null;
  readonly title: string | undefined;
  readonly hint: string | null;
  readonly lead: ReactNode;
}

const NO_TILE: UsageTile = {
  figure: plainFigure(DASH),
  agent: null,
  title: undefined,
  hint: null,
  lead: null,
};

/**
 * The agent-limit tile (#1713, #1874): the figure is the weekly percent of the agent work goes on
 * with (the forecast tile's lead), its icon beside it; the others on the line below, an agent at
 * its limit with when it is free again ("Codex 100 % · frei Di 14:39"); an agent billed by API
 * key with its month's cost; agents without limits named.
 */
function usageTile(u: UsageKpi, now: number): UsageTile {
  if (u.state === "hidden") return NO_TILE;
  if (u.state === "off") return { ...NO_TILE, hint: t("kpi.usageOff") };
  if (u.unsupported) return { ...NO_TILE, hint: t("kpi.usageNone", { agent: u.name }) };
  const free = u.freeAt === null ? null : freeText(u.freeAt, now);
  const leadSpend = u.leadSpend;
  const value =
    leadSpend !== null
      ? usageSpendFigure(leadSpend)
      : u.week === null
        ? DASH
        : formatPercent(u.week);
  // What the line adds about the leading agent itself, by its own state, not another agent's.
  const tone = u.agents.find((a) => a.id === u.lead)?.tone ?? u.tone;
  let note: string | null;
  if (leadSpend !== null) note = free;
  else if (u.week === null) note = u.spends.length > 0 ? null : t("kpi.unknown");
  else if (tone === "locked" || free !== null) {
    note = [t("kpi.usageLocked"), free].filter((p) => p !== null).join(" · ");
  } else if (tone === "throttled") note = t("kpi.usageThrottled");
  else if (u.stale) note = t("kpi.usageStale");
  else
    note =
      u.fiveHour === null ? null : t("kpi.usageFiveHour", { percent: formatPercent(u.fiveHour) });
  const title =
    leadSpend !== null
      ? usageSpendSentence(leadSpend)
      : u.freeAt !== null && u.week !== null
        ? t("kpi.usageAgentFree", {
            agent: u.name,
            percent: formatPercent(u.week),
            when: formatSoon(u.freeAt, now),
          })
        : t("kpi.usageAgent", { agent: u.name, percent: value });
  // The others: every agent with limits but the lead, then those billed by API key.
  const others = u.agents.filter((a) => a.id !== u.lead);
  const spends = u.spends.filter((b) => b !== leadSpend);
  const figures = [
    ...others.map((a) => {
      const percent = a.week === null ? DASH : formatPercent(a.week);
      return {
        agent: a.id,
        text: a.freeAt === null ? percent : `${percent} · ${freeText(a.freeAt, now)}`,
        title:
          a.freeAt === null
            ? t("kpi.usageAgent", {
                agent: a.name,
                percent: a.week === null ? t("kpi.unknown") : percent,
              })
            : t("kpi.usageAgentFree", {
                agent: a.name,
                percent,
                when: formatSoon(a.freeAt, now),
              }),
      };
    }),
    ...spends.map((b) => ({
      agent: b.agent,
      text:
        b.freeAt === null
          ? onMachines(b, usageSpendFigure(b))
          : `${onMachines(b, usageSpendFigure(b))} · ${freeText(b.freeAt, now)}`,
      title: usageSpendSentence(b),
    })),
  ];
  const rest = u.noLimits.map((agent) => t("kpi.usageNone", { agent }));
  // Worker machines on an older build report no spend: their runs are missing (#1859).
  if (u.spends.length > 0 && u.unreported.length > 0) {
    rest.push(t("kpi.spendUnreported", { machines: u.unreported.join(", ") }));
  }
  const hint = [note, ...figures.map((f) => f.title), ...rest].filter((p) => p !== null);
  return {
    figure: plainFigure(value),
    agent: u.lead,
    title: u.lead === null ? undefined : title,
    hint: hint.length === 0 ? null : hint.join(" · "),
    lead:
      figures.length === 0 && rest.length === 0 ? null : (
        <AgentFigures
          testId="overview-kpi-usage-agents"
          note={note}
          figures={figures}
          rest={rest}
        />
      ),
  };
}

/** Agents as icons with a short figure each (the full sentence on hover), then the rest. */
function AgentFigures({
  note = null,
  figures,
  rest,
  testId,
}: {
  /** What the line says about the leading agent, before the others. */
  readonly note?: string | null;
  readonly figures: readonly { agent: AgentKind; text: string; title: string }[];
  readonly rest: readonly string[];
  readonly testId: string;
}) {
  return (
    <>
      {note !== null && (
        // Each part ("used up Wed 09:27", "resets Sun 10:43") stays whole; the line wraps between.
        <span>
          {note.split(" · ").map((part, i) => (
            <Fragment key={part}>
              {i > 0 && " · "}
              <span className="kpi__part">{part}</span>
            </Fragment>
          ))}
        </span>
      )}
      {figures.length > 0 && (
        <span className="kpi__agents" data-testid={testId}>
          {figures.map((f) => (
            // An agent can show twice (#1859): its limits here and its cost on a worker machine.
            <span key={`${f.agent}:${f.title}`} className="kpi__agent" title={f.title}>
              <AgentIcon agent={f.agent} decorative />
              <bdi>{f.text}</bdi>
            </span>
          ))}
        </span>
      )}
      {rest.length > 0 && <span className="kpi__rest">{rest.join(" · ")}</span>}
    </>
  );
}

/**
 * The forecast tile (#1713, #1874): label, small words and figure read as one phrase ("Quota
 * lasts 1d 17h" / "Quota lasts to the reset 5d 19h"), for the agent whose quota lasts
 * longest, the same agent the agent-limit tile leads with, its icon beside it; "used up" only
 * once every agent is, then the one free first. The other agents on the line below, the most
 * urgent first; the sentences on hover give the checkable basis.
 */
function forecastTile(f: ForecastKpi, now: number): UsageTile {
  switch (f.state) {
    case "hidden":
      return NO_TILE;
    case "off":
      return { ...NO_TILE, hint: t("kpi.usageOff") };
    case "none":
      return { ...NO_TILE, hint: t("kpi.forecastNone") };
    case "ready": {
      const first = leadAgent(f);
      if (first === undefined) return NO_TILE;
      const others = f.agents.filter((a) => a !== first);
      const title = forecastSentence(first, now);
      const sentences = others.map((a) => forecastSentence(a, now));
      const note = leadNote(first, now);
      return {
        figure: leadFigure(first, now),
        agent: first.agent,
        title,
        hint: [title, ...sentences].join(" · "),
        lead: (
          <AgentFigures
            testId="overview-kpi-forecast-agents"
            note={note}
            figures={others.map((a, i) => ({
              agent: a.agent,
              text: onMachines(a.budget, forecastShort(a, now)),
              title: sentences[i] ?? a.name,
            }))}
            rest={[]}
          />
        ),
      };
    }
  }
}

/**
 * The queue tile's second line (#483): the median wait of the running week and the week before,
 * or why there is no figure. Never a zero for a week without data.
 */
function queueWaitHint(w: QueueWaitKpi): string {
  switch (w.state) {
    case "loading":
      return t("kpi.queueHint");
    case "noData":
      return t("kpi.queueWaitNoData");
    case "unsupported":
      return t("kpi.queueWaitUnsupported");
    case "ready": {
      const parts = [
        w.medianSecs === null
          ? t("kpi.queueWaitNone")
          : t("kpi.queueWait", { span: formatSpan(w.medianSecs) }),
      ];
      if (w.lastWeekSecs !== null) {
        parts.push(t("kpi.queueWaitLastWeek", { span: formatSpan(w.lastWeekSecs) }));
      }
      return parts.join(" · ");
    }
  }
}

/**
 * Calm achievements (#933): only what was reached shows, as small facts, without fanfare; with
 * nothing merged in the weeks read the block stays away.
 */
function AchievementList({ achievements: a }: { readonly achievements: Achievements }) {
  const id = useId();
  // `help`: what needs explaining behind a question mark (#1847); `title`: a short note on hover.
  const facts: { key: string; label: string; value: string; title?: string; help?: string }[] = [];
  if (a.mergeStreak.days > 0) {
    facts.push({
      key: "streak",
      label: t("kpi.mergeStreak"),
      value: a.mergeStreak.capped
        ? tp("kpi.streakAtLeast", a.mergeStreak.days)
        : tp("kpi.streakDays", a.mergeStreak.days),
      help: t("kpi.mergeStreakHint"),
    });
  }
  if (a.bestWeek.count > 0) {
    facts.push({
      key: "week",
      label: t("kpi.bestWeek"),
      value: a.bestWeek.current
        ? t("kpi.recordNow", { value: tp("kpi.merges", a.bestWeek.count) })
        : tp("kpi.merges", a.bestWeek.count),
      title: t("kpi.bestHint", { weeks: ACTIVITY_WEEKS }),
    });
  }
  if (a.bestDay.count > 0) {
    facts.push({
      key: "day",
      label: t("kpi.bestDay"),
      value: a.bestDay.today
        ? t("kpi.recordToday", { value: tp("kpi.merges", a.bestDay.count) })
        : tp("kpi.merges", a.bestDay.count),
      title: t("kpi.bestHint", { weeks: ACTIVITY_WEEKS }),
    });
  }
  if (a.milestone !== null) {
    facts.push({
      key: "milestone",
      label: t("kpi.milestone"),
      value: t("kpi.milestoneValue", { count: formatCount(a.milestone) }),
      help: t("kpi.milestoneHint", { count: formatCount(a.merged), weeks: ACTIVITY_WEEKS }),
    });
  }
  if (facts.length === 0) return null;
  return (
    <section
      className="overview__section achievements"
      aria-labelledby={`${id}-title`}
      data-testid="overview-achievements"
    >
      <h2 className="overview__section-title" id={`${id}-title`}>
        {t("kpi.achievements")}
      </h2>
      <dl className="achievements__list">
        {facts.map((f) => (
          <div key={f.key} title={f.title} data-testid={`overview-achievement-${f.key}`}>
            <dt>
              {f.label}
              {f.help !== undefined && (
                <HelpTip text={f.help} label={f.label} testId={`overview-help-${f.key}`} />
              )}
            </dt>
            <dd>{f.value}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}
