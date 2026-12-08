// Live autopilot and per-issue status for the release view (#2412): explains why the autopilot
// is not working more actively, what else runs in the background (slots, machines, active or
// winding-down workers, usage limits, disk cleanup, triage, resolver, classifier sync) and why
// each open or in-progress issue is waiting or what its worker is doing. Pure, so every case is
// tested without the UI.

import { AGENT_NAME } from "../../core/aiModels";
import { agentGates, usageGates, type AgentGateView } from "../../core/agentUsage";
import type { RepoState } from "../../core/api";
import { LOCAL_HOST, leaseElsewhere } from "../../core/lease";
import { triageLine } from "../../core/triage";
import type {
  DispatcherStatusReply,
  DispatcherWorker,
  IssueModel,
  MergeGate,
  PassProgress,
  PullStatus,
  ReleaseItem,
  RepoModel,
  StepStatus,
} from "../../core/types";
import { formatCount, formatDate, formatElapsed, formatSoon, t, tp } from "../../i18n";
import { resolverReason, stallReason, type Text } from "../questions/needsModel";
import { triageText } from "../shell/triageText";
import { workerCount } from "../shell/workerPlaces";
import {
  approvalHintKey,
  approvalWait,
  buildCleaningCount,
  desktopWaitMessage,
  desktopWaitNote,
  hostWaitTarget,
  waitMessage,
  waitNeedsUser,
} from "./control";
import { overlapWaitHint } from "./overlapWait";
import { parseWorkerKey, partitionQueue, repoQueue, SILENT_MS } from "./workerGrid";

/** Semantic tone matching Gitoodo's colour tokens (`src/ui/tokens.css`). */
type ActivityTone = "muted" | "active" | "waiting" | "danger" | "triage" | "resolver";

/** One fact inside the release view's background strip. */
interface BackgroundItem {
  readonly id: string;
  readonly text: string;
  readonly tone: ActivityTone;
  readonly title?: string;
}

/** What the release view's background strip shows above the tree. */
export interface ReleaseBackground {
  readonly headline: string;
  readonly tone: ActivityTone;
  readonly machines: readonly {
    readonly name: string;
    readonly text: string;
    readonly tone: ActivityTone;
  }[];
  readonly items: readonly BackgroundItem[];
  /** A system problem (disk, fault, offline machine) makes a link to Status useful. */
  readonly needsStatus: boolean;
}

/** One open or in-progress issue's live status/wait line under its title. */
export interface ReleaseItemReason {
  readonly text: string;
  readonly tone: ActivityTone;
  readonly title?: string;
}

/** How many running workers are named explicitly before "+N more". */
const SHOWN_WORKERS = 4;

/** Show elapsed runtime once a worker has been running for at least one minute. */
const MIN_ELAPSED_MS = 60_000;

function renderText(text: Text): string {
  return "plural" in text ? tp(text.plural, text.count, text.values) : t(text.key, text.values);
}

/** Pure version of `gateText` (keeps this module free of `.tsx` / CSS imports). */
function formatGate(view: AgentGateView, now: number): string {
  const { gate, name: agent } = view;
  switch (gate.kind) {
    case "checking":
      return t("workers.gateChecking", { agent });
    case "not_signed_in":
      return t("workers.gateNotSignedIn", { agent });
    case "not_installed":
      return t("workers.gateNotInstalled", { agent });
    case "budget":
      return t("workers.gateBudget", { agent, date: formatDate(new Date(gate.until)) });
    case "limit": {
      const time = gate.until === null ? null : formatSoon(gate.until, now);
      if (gate.window === "week") {
        return time === null
          ? t("workers.gateWeek", { agent })
          : t("workers.gateWeekUntil", { agent, time });
      }
      if (gate.window === "five_hour") {
        return time === null
          ? t("workers.gateFiveHour", { agent })
          : t("workers.gateFiveHourUntil", { agent, time });
      }
      return time === null
        ? t("workers.gateLimit", { agent })
        : t("workers.gateLimitUntil", { agent, time });
    }
  }
}

/** Short label for `owner/name` -> `name` unless two repos share the same basename. */
function shortRepoName(fullName: string, ambiguous: ReadonlySet<string>): string {
  const slash = fullName.lastIndexOf("/");
  const base = slash < 0 ? fullName : fullName.slice(slash + 1);
  return ambiguous.has(base) ? fullName : base;
}

/** Short label for an issue key `account/owner/name#n` -> `name #n`. */
function shortIssueKey(key: string): string {
  const parsed = parseWorkerKey(key);
  if (parsed === null) return key;
  const slash = parsed.repo.lastIndexOf("/");
  const name = slash < 0 ? parsed.repo : parsed.repo.slice(slash + 1);
  return `${name} #${String(parsed.number)}`;
}

function formatWorkerList(
  workers: readonly DispatcherWorker[],
  ambiguous: ReadonlySet<string>,
): string {
  const shown = workers.slice(0, SHOWN_WORKERS).map((w) => {
    const parsed = parseWorkerKey(w.issue);
    const label =
      parsed === null
        ? w.issue
        : `${shortRepoName(parsed.repo, ambiguous)} #${String(parsed.number)}`;
    return w.host !== "" && w.host !== LOCAL_HOST ? `${label} (${w.host})` : label;
  });
  const rest = workers.length - shown.length;
  const list = shown.join(", ");
  return rest > 0 ? `${list} ${t("workers.queueMore", { count: rest })}` : list;
}

/**
 * Derives the live autopilot and background-activity strip for the Release view.
 * Returns `null` outside orchestrator mode or before any live status is available.
 */
export function releaseBackground(input: {
  readonly orchestrator: boolean;
  readonly dispatcher: DispatcherStatusReply | null;
  readonly workers: readonly DispatcherWorker[];
  readonly repoStates: ReadonlyMap<string, RepoState>;
  readonly halted: boolean;
  readonly triage: StepStatus | null;
  readonly pass: PassProgress | null;
  readonly now: number;
}): ReleaseBackground | null {
  const { orchestrator, dispatcher, workers, repoStates, halted, triage, pass, now } = input;
  if (!orchestrator) return null;
  const count = workerCount(dispatcher, true, halted);
  const status = dispatcher?.state === "running" ? dispatcher.status : null;
  const triageInfo = triageLine(triage, null);
  const polling = pass?.running === true;
  if (count.kind === "hidden" && triageInfo === null && !polling && !halted) return null;

  let headline = "";
  let tone: ActivityTone = "muted";
  let needsStatus = false;
  const machines: { readonly name: string; readonly text: string; readonly tone: ActivityTone }[] =
    [];

  switch (count.kind) {
    case "hidden":
      headline = halted ? t("workerBar.halted") : t("releasePlan.bgClassifierPolling");
      tone = halted ? "waiting" : "muted";
      break;
    case "offline":
      headline = t("workers.offline");
      tone = "waiting";
      needsStatus = true;
      break;
    case "stopped": {
      const lead = t(count.reason === "halted" ? "workerBar.halted" : "workerBar.paused");
      headline = count.running > 0 ? `${lead} · ${tp("workerBar.windDown", count.running)}` : lead;
      tone = count.reason === "halted" ? "waiting" : "muted";
      break;
    }
    case "counting": {
      const values = {
        running: formatCount(count.running),
        places: formatCount(count.places),
      };
      if (count.running === 0) {
        if (count.free > 0) {
          headline = `${t("workerBar.idle")} · ${tp("workerBar.free", count.free)}`;
          tone = "muted";
        } else {
          headline = t("workerBar.noPlace");
          tone = "waiting";
          needsStatus = true;
        }
      } else if (count.free > 0) {
        headline = `${t("workerBar.lead", values)} · ${tp("workerBar.free", count.free)}`;
        tone = "active";
      } else {
        headline = `${t("workerBar.lead", values)} · ${t("workerBar.full")}`;
        tone = "muted";
      }
      const showMachines =
        count.machines.length > 1 || count.machines.some((m) => !m.online || m.paused === true);
      if (showMachines) {
        for (const m of count.machines) {
          const mv = {
            name: m.name,
            running: formatCount(m.running),
            places: formatCount(m.places),
          };
          if (!m.online) {
            machines.push({
              name: m.name,
              text: t("workerBar.machineOffline", mv),
              tone: "waiting",
            });
            needsStatus = true;
          } else if (m.paused === true) {
            machines.push({
              name: m.name,
              text: t("workerBar.machinePaused", mv),
              tone: "waiting",
            });
            needsStatus = true;
          } else {
            machines.push({
              name: m.name,
              text: t("workerBar.machine", mv),
              tone: "muted",
            });
          }
        }
      }
      break;
    }
  }

  const items: BackgroundItem[] = [];

  // Running workers (split into active-repo workers vs winding-down workers in paused/off repos).
  if (workers.length > 0) {
    const basenames = new Map<string, Set<string>>();
    for (const w of workers) {
      const parsed = parseWorkerKey(w.issue);
      if (parsed === null) continue;
      const slash = parsed.repo.lastIndexOf("/");
      const base = slash < 0 ? parsed.repo : parsed.repo.slice(slash + 1);
      const set = basenames.get(base) ?? new Set<string>();
      set.add(parsed.repo);
      basenames.set(base, set);
    }
    const ambiguous = new Set(
      [...basenames.entries()].filter(([, repos]) => repos.size > 1).map(([base]) => base),
    );
    const active: DispatcherWorker[] = [];
    const windingDown: DispatcherWorker[] = [];
    for (const w of workers) {
      const parsed = parseWorkerKey(w.issue);
      const repoKey = parsed === null ? null : `${parsed.account}/${parsed.repo}`;
      const state = repoKey === null ? undefined : repoStates.get(repoKey);
      if (state === "paused" || state === "observed" || state === "off") windingDown.push(w);
      else active.push(w);
    }
    if (active.length > 0) {
      items.push({
        id: "workers-active",
        text: t("releasePlan.bgRunning", { list: formatWorkerList(active, ambiguous) }),
        tone: "active",
      });
    }
    if (windingDown.length > 0) {
      items.push({
        id: "workers-winding-down",
        text: t("releasePlan.bgWindingDown", { list: formatWorkerList(windingDown, ambiguous) }),
        tone: "muted",
      });
    }
  }

  // Usage gates: all worker agents gated, fallback throttle/lock, or partial agent limitation.
  const allGates = usageGates(dispatcher, now);
  if (allGates !== null) {
    const onlyChecking = allGates.every((g) => g.gate.kind === "checking");
    items.push({
      id: "usage-gate",
      text: `${t("workers.gateTitle")} ${allGates.map((g) => formatGate(g, now)).join(" · ")}`,
      tone: onlyChecking ? "muted" : "waiting",
    });
  } else if (status !== null) {
    const lockedUntil =
      status.locked_until !== null && status.locked_until * 1000 > now
        ? status.locked_until * 1000
        : null;
    if (status.throttled || lockedUntil !== null) {
      const agentName = status.usage_agent ? AGENT_NAME[status.usage_agent] : "";
      const detail =
        lockedUntil !== null
          ? t("workers.gateLimitUntil", {
              agent: agentName || t("workers.agentUnknown"),
              time: formatSoon(lockedUntil, now),
            })
          : t("workers.gateLimit", { agent: agentName || t("workers.agentUnknown") });
      items.push({
        id: "usage-throttled",
        text: `${t("workers.gateTitle")} ${detail}`,
        tone: "waiting",
      });
    } else {
      const workerAgents = (status.providers ?? []).filter(
        (p) => p.share === undefined || p.share > 0,
      );
      const partial = agentGates(dispatcher, now).filter(
        (g) =>
          workerAgents.some((p) => p.agent === g.id) &&
          (g.gate.kind === "limit" || g.gate.kind === "budget"),
      );
      if (partial.length > 0) {
        items.push({
          id: "usage-partial",
          text: t("releasePlan.bgLimited", {
            list: partial.map((g) => formatGate(g, now)).join(" · "),
          }),
          tone: "muted",
        });
      }
    }
  }

  // Disk / build budget cleanup.
  if (status !== null) {
    if (status.disk?.level === "critical") {
      items.push({ id: "disk", text: t("releasePlan.bgDiskCritical"), tone: "waiting" });
      needsStatus = true;
    } else if (status.disk?.cleanup?.running === true || buildCleaningCount(status) > 0) {
      items.push({ id: "disk", text: t("releasePlan.bgDiskCleaning"), tone: "muted" });
    } else if (status.disk_low === true) {
      items.push({ id: "disk", text: t("releasePlan.bgDiskLow"), tone: "waiting" });
      needsStatus = true;
    }

    for (const fault of status.machine_faults ?? []) {
      items.push({
        id: `fault-${fault.host}`,
        text: t("releasePlan.bgMachinePaused", { host: fault.host }),
        tone: "waiting",
      });
      needsStatus = true;
    }
    for (const upd of status.machine_updates ?? []) {
      if (upd.phase === "updating") {
        items.push({
          id: `update-${upd.host}`,
          text: t("releasePlan.bgMachineUpdating", { host: upd.host }),
          tone: "muted",
        });
      }
    }

    const res = status.resolver;
    if (res !== undefined && res !== null) {
      if (res.current !== undefined && res.current !== null && res.current !== "") {
        const issue = shortIssueKey(res.current);
        items.push({
          id: "resolver",
          text:
            res.current_host !== undefined && res.current_host !== null && res.current_host !== ""
              ? t("releasePlan.bgResolverRunningOn", { issue, host: res.current_host })
              : t("releasePlan.bgResolverRunning", { issue }),
          tone: "resolver",
        });
      } else if (res.waiting > 0) {
        items.push({
          id: "resolver",
          text: tp("releasePlan.bgResolverWaiting", res.waiting),
          tone: "resolver",
        });
      }
    }
  }

  if (triageInfo !== null) {
    items.push({
      id: "triage",
      text: `${t("workers.kindTriage")}: ${triageText(triageInfo, true, now)}`,
      tone: triageInfo.kind === "waiting" ? "waiting" : "triage",
    });
  }

  if (pass?.running === true && count.kind !== "hidden") {
    const planned = pass.planned ?? 0;
    items.push({
      id: "classifier-poll",
      text:
        planned > 0
          ? t("releasePlan.bgClassifierProgress", {
              read: formatCount(pass.read ?? 0),
              planned: formatCount(planned),
            })
          : t("releasePlan.bgClassifierPolling"),
      tone: "muted",
    });
  }

  return { headline, tone, machines, items, needsStatus };
}

/**
 * 1-based queue position per ready startable issue key (`account/owner/name#n`) within its
 * repository's worker queue, following the dispatcher's exact order (`repoQueue`).
 */
export function repoQueuePositions(repos: readonly RepoModel[]): ReadonlyMap<string, number> {
  const out = new Map<string, number>();
  for (const repo of repos) {
    const scope = { account: repo.account_id, repo: repo.full_name };
    const entries = partitionQueue(repoQueue([repo], scope)).next.filter(
      (entry) => entry.kind === "worker",
    );
    entries.forEach((entry, index) => {
      out.set(`${repo.account_id}/${repo.full_name}#${String(entry.number)}`, index + 1);
    });
  }
  return out;
}

/**
 * Live status or waiting/blocking reason for one open or in-progress release item.
 * Returns `null` for done items or when existing dependency blockers already explain the wait.
 */
export function releaseItemStatus(input: {
  readonly item: ReleaseItem;
  readonly issue: IssueModel | undefined;
  readonly worker: DispatcherWorker | undefined;
  readonly pull: PullStatus | undefined;
  readonly mergeGate: MergeGate | undefined;
  readonly repoState: RepoState | undefined;
  readonly repoFocusTitle: string | null;
  readonly hasShownBlockers: boolean;
  readonly queuePosition: number | null;
  readonly dispatcher: DispatcherStatusReply | null;
  readonly halted: boolean;
  readonly triage: StepStatus | null;
  readonly repoScope: { readonly account: string; readonly repo: string };
  readonly now: number;
}): ReleaseItemReason | null {
  const {
    item,
    issue,
    worker,
    pull,
    mergeGate,
    repoState,
    repoFocusTitle,
    hasShownBlockers,
    queuePosition,
    dispatcher,
    halted,
    triage,
    repoScope,
    now,
  } = input;

  if (item.state === "merged" || item.state === "closed") return null;

  // 1. Live worker running on this issue right now.
  if (worker !== undefined) {
    if (worker.disk_paused === true) {
      return { text: t("releasePlan.itemWorkerDiskPaused"), tone: "waiting" };
    }
    if (worker.held === true) {
      return { text: t("workers.stateHeld"), tone: "muted" };
    }
    if (worker.limited === true) {
      const until =
        typeof worker.limited_until === "number" && worker.limited_until * 1000 > now
          ? worker.limited_until * 1000
          : null;
      return {
        text:
          until === null
            ? t("workers.stateLimit")
            : t("workers.stateLimitUntil", { time: formatSoon(until, now) }),
        tone: "waiting",
      };
    }
    if (issue?.desktop_wait !== undefined) {
      const msg = desktopWaitMessage(issue.desktop_wait);
      const note = desktopWaitNote(issue.desktop_wait);
      const text =
        note === null
          ? t(`control.${msg.key}`, msg.values)
          : `${t(`control.${msg.key}`, msg.values)} ${t(`control.${note}`)}`;
      const title =
        issue.desktop_wait.holder === undefined
          ? undefined
          : t("control.waitDesktopHolder", { holder: issue.desktop_wait.holder });
      return {
        text,
        tone: issue.desktop_wait.reason === "permission" ? "waiting" : "muted",
        ...(title === undefined ? {} : { title }),
      };
    }
    if (worker.live?.state === "needs_you") {
      return { text: t("releasePlan.itemWorkerNeedsYou"), tone: "waiting" };
    }
    if (worker.live?.state === "dialog") {
      return { text: t("workers.stateDialog"), tone: "waiting" };
    }
    if (worker.idle === true) {
      return { text: t("workers.idleLine"), tone: "waiting" };
    }
    if (worker.live?.state === "working" && now - worker.live.signal_at * 1000 >= SILENT_MS) {
      return {
        text: t("workers.stateSilent", {
          time: formatElapsed(now - worker.live.signal_at * 1000),
        }),
        tone: "waiting",
      };
    }
    const agent = worker.agent ? AGENT_NAME[worker.agent] : t("workers.agentUnknown");
    const host = worker.host;
    const base =
      host === "" || host === LOCAL_HOST
        ? t("releasePlan.itemWorkerHere", { agent })
        : t("releasePlan.itemWorkerOn", { agent, host });
    const startedMs =
      typeof worker.started_at === "number" && worker.started_at > 0
        ? worker.started_at * 1000
        : null;
    const elapsed =
      startedMs !== null && now - startedMs >= MIN_ELAPSED_MS
        ? t("releasePlan.itemWorkerDuration", { base, time: formatElapsed(now - startedMs) })
        : base;
    const resolving = issue?.resolver?.state === "running";
    return {
      text: resolving ? `${t("workers.stateResolver")} · ${elapsed}` : elapsed,
      tone: resolving ? "resolver" : "active",
    };
  }

  if (issue === undefined) return null;

  // 2. Open pull request in review.
  if (issue.readiness === "in-review") {
    const prNumber = issue.pull?.number ?? pull?.number;
    const label = (state: string) =>
      prNumber === undefined ? state : t("dashboard.itemPull", { number: prNumber, state });
    if (mergeGate === "vetoed") {
      return { text: label(t("control.gateVetoed")), tone: "waiting" };
    }
    if (mergeGate === "held") {
      return { text: label(t("control.gateHeld")), tone: "waiting" };
    }
    if (pull?.checks === "failure") {
      return { text: label(t("dashboard.checksFailure")), tone: "danger" };
    }
    if (pull?.mergeable === "conflict") {
      return { text: label(t("dashboard.mergeConflict")), tone: "waiting" };
    }
    if (pull?.checks === "pending") {
      return { text: label(t("dashboard.checksPending")), tone: "muted" };
    }
    if (prNumber !== undefined) {
      return { text: label(t("releasePlan.itemReviewReady")), tone: "muted" };
    }
    return { text: t("dashboard.orchInReview"), tone: "muted" };
  }

  // 3. Labelled in-progress without a live worker on this dispatcher.
  if (issue.readiness === "in-progress") {
    const elsewhere = leaseElsewhere(issue.lease, now);
    if (elsewhere !== null) {
      return { text: t("overview.reasonClaimed", { host: elsewhere }), tone: "active" };
    }
    return { text: t("overview.reasonOrphaned"), tone: "muted" };
  }

  // 4. Waiting for triage assessment before a worker may take it.
  if (issue.triage_waiting !== undefined) {
    const repoTriage = triageLine(triage, repoScope);
    if (repoTriage?.kind === "waiting") {
      return {
        text: t("releasePlan.itemTriagePaused", { reason: triageText(repoTriage, false, now) }),
        tone: "waiting",
      };
    }
    return {
      text:
        issue.triage_waiting === 0
          ? t("releasePlan.itemTriageNext")
          : t("releasePlan.itemTriagePlace", { place: formatCount(issue.triage_waiting + 1) }),
      tone: "triage",
    };
  }

  // 5. Waiting for the human (approval, clarification, question).
  if (
    issue.readiness === "needs-approval" ||
    issue.readiness === "needs-clarification" ||
    issue.readiness === "needs-human"
  ) {
    const approval = approvalWait(issue);
    if (approval !== null) {
      return {
        text: t(
          approval.kind === "followUp" ? "control.reasonFollowUp" : "control.reasonUntrusted",
        ),
        title: t(`control.${approvalHintKey(approval)}`, { author: approval.author }),
        tone: "waiting",
      };
    }
    if (issue.cycle) {
      return {
        text: `${t("dashboard.orchCycle")} · ${t("dashboard.orchNeedsClarification")}`,
        title: t("dashboard.orchCycleHint"),
        tone: "waiting",
      };
    }
    if (issue.reason === "incomplete") {
      return { text: t("control.reasonIncomplete"), tone: "waiting" };
    }
    if (issue.readiness === "needs-approval") {
      return { text: t("dashboard.orchNeedsApproval"), tone: "waiting" };
    }
    if (issue.readiness === "needs-clarification") {
      return { text: t("dashboard.orchNeedsClarification"), tone: "waiting" };
    }
    return { text: t("releasePlan.itemWaitsAnswer"), tone: "waiting" };
  }

  // 6. Stalled (autopilot gave up, or resolver takes over).
  if (issue.readiness === "stalled") {
    if (issue.resolver !== undefined) {
      const cause = renderText(stallReason(issue.stall));
      return {
        text: renderText(resolverReason(issue.resolver, cause, now)),
        tone: issue.resolver.usage !== undefined ? "waiting" : "resolver",
      };
    }
    if (issue.passing === true) {
      return { text: t("releasePlan.itemStalledPassing"), tone: "muted" };
    }
    const cause = renderText(stallReason(issue.stall));
    return {
      text: t("releasePlan.itemStalled", { cause }),
      tone: "waiting",
    };
  }

  // 7. Held (`extern` or pre-activation backlog).
  if (issue.readiness === "held") {
    return {
      text: issue.reason === "backlog" ? t("control.reasonBacklog") : t("releasePlan.itemHeld"),
      tone: "muted",
    };
  }

  // 8. Blocked (skip if same-repo dependency blockers are already rendered under the title).
  if (issue.readiness === "blocked") {
    if (hasShownBlockers) return null;
    if (issue.host_wait !== undefined) {
      const msg = waitMessage(issue.host_wait);
      return {
        text:
          msg !== null
            ? t(`control.${msg.key}`, msg.values)
            : t("control.reasonHostWait", { target: hostWaitTarget(issue.host_wait) }),
        tone: waitNeedsUser(issue.host_wait.reason) === true ? "waiting" : "muted",
      };
    }
    if (issue.dependencies.length > 0) {
      return {
        text: t("releasePlan.waitsFor", { list: issue.dependencies.join(", ") }),
        tone: "muted",
      };
    }
    if (issue.cycle) {
      return {
        text: t("dashboard.orchCycle"),
        title: t("dashboard.orchCycleHint"),
        tone: "waiting",
      };
    }
    return { text: t("releasePlan.itemBlockedLabel"), tone: "muted" };
  }

  // 9. Ready: why has the autopilot not started it yet?
  if (repoState === "observed" || repoState === "off") return null;

  if (issue.outside_focus === true) {
    return {
      text: t("releasePlan.itemOutsideFocus", {
        title: repoFocusTitle ?? t("releaseFocus.shortNext"),
      }),
      tone: "muted",
    };
  }

  if (issue.overlap_wait !== undefined) {
    const text = overlapWaitHint(issue.overlap_wait);
    if (text !== undefined) return { text, title: text, tone: "muted" };
  }

  if (issue.host_wait !== undefined) {
    const msg = waitMessage(issue.host_wait);
    return {
      text:
        msg !== null
          ? t(`control.${msg.key}`, msg.values)
          : t("control.reasonHostWait", { target: hostWaitTarget(issue.host_wait) }),
      tone: waitNeedsUser(issue.host_wait.reason) === true ? "waiting" : "muted",
    };
  }

  if (repoState === "paused") {
    return { text: t("releasePlan.itemRepoPaused"), tone: "muted" };
  }

  if (halted) {
    return { text: t("releasePlan.itemHalted"), tone: "waiting" };
  }

  if (dispatcher?.state === "offline") {
    return { text: t("releasePlan.itemOffline"), tone: "waiting" };
  }

  const allGates = usageGates(dispatcher, now);
  if (allGates !== null) {
    const detail = allGates.map((g) => formatGate(g, now)).join(" · ");
    return {
      text: t("releasePlan.itemUsageLimited", { detail }),
      tone: allGates.every((g) => g.gate.kind === "checking") ? "muted" : "waiting",
    };
  }

  const status = dispatcher?.state === "running" ? dispatcher.status : null;
  if (status !== null) {
    const lockedUntil =
      status.locked_until !== null && status.locked_until * 1000 > now
        ? status.locked_until * 1000
        : null;
    if (status.throttled || lockedUntil !== null) {
      const agentName = status.usage_agent ? AGENT_NAME[status.usage_agent] : "";
      const detail =
        lockedUntil !== null
          ? t("workers.gateLimitUntil", {
              agent: agentName || t("workers.agentUnknown"),
              time: formatSoon(lockedUntil, now),
            })
          : t("workers.gateLimit", { agent: agentName || t("workers.agentUnknown") });
      return { text: t("releasePlan.itemUsageLimited", { detail }), tone: "waiting" };
    }
    const otherOnline = (status.places ?? []).some(
      (m) => m.local !== true && m.online && m.paused !== true,
    );
    if (!otherOnline) {
      if (status.disk?.level === "critical") {
        return { text: t("releasePlan.bgDiskCritical"), tone: "waiting" };
      }
      if (status.disk_low === true) {
        return {
          text:
            status.disk?.cleanup?.running === true
              ? t("releasePlan.bgDiskCleaning")
              : t("releasePlan.bgDiskLow"),
          tone: status.disk?.cleanup?.running === true ? "muted" : "waiting",
        };
      }
    }
  }

  const count = workerCount(dispatcher, true, halted);
  if (count.kind === "counting") {
    if (count.places === 0) {
      return { text: t("releasePlan.itemNoMachine"), tone: "waiting" };
    }
    if (count.free === 0) {
      return {
        text:
          queuePosition !== null && queuePosition > 1
            ? t("releasePlan.itemWaitsSlotPlace", {
                place: formatCount(queuePosition),
                running: formatCount(count.running),
                places: formatCount(count.places),
              })
            : t("releasePlan.itemWaitsSlot", {
                running: formatCount(count.running),
                places: formatCount(count.places),
              }),
        tone: "muted",
      };
    }
    return {
      text:
        queuePosition !== null && queuePosition > 1
          ? t("releasePlan.itemReadyQueue", { place: formatCount(queuePosition) })
          : t("releasePlan.itemReadyNext"),
      tone: "muted",
    };
  }

  if (queuePosition !== null) {
    return {
      text:
        queuePosition > 1
          ? t("releasePlan.itemReadyQueue", { place: formatCount(queuePosition) })
          : t("releasePlan.itemReadyNext"),
      tone: "muted",
    };
  }

  return null;
}
