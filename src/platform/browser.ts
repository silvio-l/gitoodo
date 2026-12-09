// Browser adapter (#490): serves the whole `Platform` surface from invented demo data, so the UI
// runs in a plain browser without the desktop runtime. Loaded lazily, never in the desktop bundle.

import { CHANGE_COMMANDS, noteChange } from "../core/changes";
import { TRIAGE_RULES_MAX } from "../core/triage";
import { applyDemoFinding, withDemoFinding } from "./demo/findings";
import { demoPollNow, demoPollTimes } from "./demo/pollClock";
import { copiesHandlers } from "./demo/copies";
import { promptHandlers } from "./demo/prompts";
import { memoryHandlers } from "./demo/memory";
import { wakeDevicesHandlers } from "./demo/wakeDevices";
import { mergeBlockHandlers } from "./demo/mergeBlocks";
import { houseRulesHandlers } from "./demo/houseRules";
import { demoPullLabels, pullCareHandlers } from "./demo/pullCare";
import { promisesHandlers } from "./demo/promises";
import { approvalPolicyHandlers } from "./demo/approvalPolicy";
import { agentModelsHandlers, demoWorkerModelRules } from "./demo/agentModels";
import { agentSpendHandlers, demoAgentBilling } from "./demo/agentSpend";
import { readinessHandlers } from "./demo/readiness";
import { releaseHandlers, releaseStreams } from "./demo/release";
import { releaseRunHandlers } from "./demo/releaseRun";
import { releaseSetupHandlers } from "./demo/releaseSetup";
import { repoRemoveHandlers } from "./demo/repoRemove";
import { fileHandlers } from "./demo/files";
import { demoFilesStatus, satelliteFilesHandlers } from "./demo/satelliteFiles";
import { demoAutomations } from "./demo/automations";
import {
  demoDesktopAccessOverview,
  demoDesktopRecord,
  demoDesktopRequest,
  demoDesktopStatus,
  demoHostDesktopPermissions,
  demoSetDesktopUse,
  demoSkillsOverview,
  demoDesktopUse,
} from "./demo/desktop";
import { demoClosed, demoDone, demoThread } from "./demo/items";
import {
  demoReplyContext,
  demoReplyDrafted,
  demoReplyPosted,
  demoReplyReminders,
  demoReplyTarget,
  demoSettleReminder,
} from "./demo/reply";
import {
  demoInquiryDrafted,
  demoInquiryPosted,
  demoInquiryRead,
  demoInquiryTranslated,
} from "./demo/inquiry";
import {
  demoAttach,
  demoDetach,
  demoGone,
  demoInput,
  demoResize,
  demoStill,
} from "./demo/terminals";
import {
  demoOwnSessionCleanup,
  demoOwnSessionClose,
  demoOwnSessionList,
  demoOwnSessionLive,
  demoOwnSessionReconnect,
  demoOwnSessionStart,
  demoSessionOptions,
  demoStallSessionStart,
  demoOwnTerminalStart,
  demoIssueTerminalStart,
} from "./demo/ownSessions";
import { createStagger, staggerStep, staggerTrouble } from "./demo/stagger";
import { demoPass, demoPassProgress, demoStart } from "./demo/startServices";
import type { CommandArgs, Platform } from "./platform";
import { LANGS } from "../i18n/define";
import type { CleanupAction } from "../core/agentSession";
import type {
  BugReport,
  HourCounts,
  InterviewFile,
  InterviewStep,
  InterviewTurn,
  PriorityMoved,
  RepoPrReview,
  RepoWeight,
  PrReviewOverview,
  ServiceHistory,
} from "../core/api";
import type { DraftRequest, InquiryRequest } from "../core/replyApi";
import { demoBugBody, demoSortBugReport } from "./demo/bugReport";
import { demoInterviewRound } from "./demo/ideaInterview";
import {
  DEFAULT_PRIORITY_NAMES,
  DEFAULT_PRIORITY_WEIGHTS,
  priorityOf,
  priorityOfLabel,
  rescored,
  swapPriority,
} from "../core/priority";
import {
  ACCOUNTS,
  REPOS,
  defaultSettings,
  demoChecklist,
  demoTriageStatus,
  followUpDemoRepos,
  forgeWrites,
  readModel,
  snapshots,
} from "./demo/data";
import type {
  ActiveRepo,
  NotifyTarget,
  SetupStatus,
  SkillCatalog,
  SkillTarget,
  SkillPackageId,
} from "../core/api";
import type {
  AskTo,
  Comment,
  ControlState,
  BuildRun,
  CopyUsage,
  DiskLevel,
  DiskReport,
  DispatcherStatusReply,
  MachinePlaces,
  DispatcherWorkers,
  ForgeLanguage,
  RightNeed,
  StepStatus,
  RightName,
  Settings,
  SnapshotEvent,
} from "../core/types";

type Handler = (args: CommandArgs) => unknown;

type Listener = (payload: unknown) => void;
const listeners = new Map<string, Set<Listener>>();

/** Delivers an event to the handlers registered through `listen`. */
function emit(event: string, payload: unknown): void {
  listeners.get(event)?.forEach((handler) => {
    handler(payload);
  });
}

/**
 * The demo starts in the language chosen before (the app keeps the choice across a restart the
 * same way, `gitoodo.language`), else in the demo's own; a reload no longer falls back to English.
 */
function demoLanguage(fallback: Settings["language"]): Settings["language"] {
  try {
    const stored = localStorage.getItem("gitoodo.language");
    return LANGS.find((l) => l === stored) ?? fallback;
  } catch {
    return fallback;
  }
}

const initialSettings = defaultSettings();
let settings: Settings = {
  ...initialSettings,
  language: demoLanguage(initialSettings.language),
  // Gemini CLI signs in with an API key and has a monthly budget (#1713).
  agent_billing: demoAgentBilling(),
};
/** `?hiddenRepos=N`: the first account has N repos hidden in Settings → Repos. */
const demoHidden = Number(
  new URLSearchParams((globalThis.location as Location | undefined)?.search ?? "").get(
    "hiddenRepos",
  ) ?? 0,
);
const snaps: SnapshotEvent[] = snapshots().map((snap, i) =>
  i === 0 && demoHidden > 0 ? { ...snap, hidden: demoHidden } : snap,
);
const PAGE_OPENED = Math.floor(Date.now() / 1000);

/** The kinds of notification target the demo can simulate a click on (#939). */
const TARGET_KINDS = ["question", "item", "questions", "hosts", "status"] as const;
type DemoTargetKind = (typeof TARGET_KINDS)[number];

/**
 * A demo target of `kind`: "question" the first waiting question, "item" the first blocked issue
 * (as after a stalled worker), opened on its repository's page.
 */
function demoTarget(kind: DemoTargetKind): NotifyTarget | null {
  if (kind === "question") {
    const snap = snaps.find((s) => s.questions.length > 0);
    const q = snap?.questions[0];
    if (snap === undefined || q === undefined) return null;
    return { kind, account: snap.account, repo: q.repo, number: q.number };
  }
  if (kind !== "item") return { kind };
  const issues = snaps.flatMap((s) =>
    s.dashboard.flatMap((row) =>
      (row.issues ?? []).map((issue) => ({ account: s.account, repo: row.full_name, issue })),
    ),
  );
  const picked = issues.find((i) => i.issue.status.status === "blocked") ?? issues[0];
  if (picked === undefined) return null;
  return { kind, account: picked.account, repo: picked.repo, number: picked.issue.number };
}

function isTargetKind(value: string | null): value is DemoTargetKind {
  return TARGET_KINDS.some((k) => k === value);
}

/**
 * The target of the last simulated click on a notification. `?notification=<kind>` starts the
 * demo as if a click on such a notification had opened the app.
 */
let pendingTarget: NotifyTarget | null = (() => {
  const kind = new URLSearchParams((globalThis.location as Location | undefined)?.search ?? "").get(
    "notification",
  );
  return isTargetKind(kind) ? demoTarget(kind) : null;
})();

/**
 * Simulates a click on a notification of `kind` while the demo runs (#939), as the core does: it
 * keeps the target and tells the window. Reachable as `gitoodoDemoNotificationClick("question")`.
 */
export function demoNotificationClick(kind: string): boolean {
  if (!isTargetKind(kind)) return false;
  pendingTarget = demoTarget(kind);
  emit("notification-open", null);
  return true;
}
Object.assign(globalThis, { gitoodoDemoNotificationClick: demoNotificationClick });

/** Repos created and deleted "on the forge" while the demo runs, per account. */
const createdOnForge = new Map<string, string[]>();
const deletedOnForge = new Map<string, string[]>();
/** Changes no sync has reported yet, per account. */
const unreported = new Map<string, { added: string[]; removed: string[] }>();

/** Every repo the demo forge lists for `account`, sorted as the core sorts them. */
function demoListing(account: string): string[] {
  const deleted = deletedOnForge.get(account) ?? [];
  return [
    ...REPOS.filter((r) => r.account === account).map((r) => r.fullName),
    ...(createdOnForge.get(account) ?? []),
  ]
    .filter((name) => !deleted.includes(name))
    .sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()));
}

function noteUnreported(account: string, kind: "added" | "removed", fullName: string): void {
  const change = unreported.get(account) ?? { added: [], removed: [] };
  change[kind].push(fullName);
  unreported.set(account, change);
}

/**
 * Simulates a repo created (or deleted) on the forge outside the app: the next sync (the header's
 * button) lists it and reports it as new (or gone), as the core does. Reachable as
 * `gitoodoDemoRepoCreated("demo-forgejo", "acme/new-service")` and `gitoodoDemoRepoDeleted(...)`.
 */
function demoRepoCreated(account: string, fullName: string): void {
  createdOnForge.set(account, [...(createdOnForge.get(account) ?? []), fullName]);
  noteUnreported(account, "added", fullName);
}
function demoRepoDeleted(account: string, fullName: string): void {
  deletedOnForge.set(account, [...(deletedOnForge.get(account) ?? []), fullName]);
  noteUnreported(account, "removed", fullName);
}
Object.assign(globalThis, {
  // A change of the user as the app records it (the screenshots of the next sync).
  gitoodoDemoChange: () => {
    noteChange();
    demoPollNow();
  },
  gitoodoDemoRepoCreated: demoRepoCreated,
  gitoodoDemoRepoDeleted: demoRepoDeleted,
});

/** The sync button in the demo: forge changes made meanwhile arrive as the core reports them. */
function demoSync(): void {
  for (const [account, change] of unreported) {
    emit("repo-list", { account, repos: demoListing(account), ...change });
  }
  unreported.clear();
  // Every poll ends with the account's snapshot; it ends "Synchronisiere" in the header.
  demoRepublish();
}

/**
 * How many demo workers run: two by default, `?workers=<n>` (up to 24) for the worker dashboard
 * (#306), whose tiles must stay cheap with many workers.
 */
function demoWorkerCount(): number {
  const param = new URLSearchParams(globalThis.location.search).get("workers");
  const asked = param === null || param === "" ? Number.NaN : Number(param);
  return Number.isInteger(asked) && asked >= 0 ? Math.min(asked, 24) : 2;
}

/**
 * `?carryLeaving=1` (#1416): a machine removed while it was unreachable still holds this
 * computer's setup, so the settings list it under "Removed machines".
 */
function demoCarryLeaving(): { name: string; since: number }[] {
  return new URLSearchParams(globalThis.location.search).get("carryLeaving") === "1"
    ? [{ name: "hpbox", since: 1_795_000_000 }]
    : [];
}

/**
 * `?loginItems=1` (#594): the services are installed but macOS waits for the user to allow them
 * under Login Items, so the setup assistant and `/doctor` show that state in the browser demo.
 */
function demoLoginItemsWait(): boolean {
  return new URLSearchParams(globalThis.location.search).get("loginItems") === "1";
}

/**
 * `?needsYou=report` (#919): the situation of the report behind one "needs you": no repo has the
 * autopilot on, so every question waits behind the "more" note, no merge is refused, and two parts
 * of the status need the user (a keychain approval and ready issues waiting for a machine).
 */
function demoNeedsYouReport(): boolean {
  const search = (globalThis.location as Location | undefined)?.search ?? "";
  return new URLSearchParams(search).get("needsYou") === "report";
}

function loginItemsWaitStatus(): SetupStatus {
  return {
    cli: "/usr/local/bin/gitoodo",
    service: "installed",
    classifier: null,
    active_repos: demoActiveRepos(),
    ready_label: "status/open",
    dispatcher_supported: true,
    services_supported: true,
    dispatcher_service: "installed",
    dispatcher_running: false,
    installed_cli: "/usr/local/bin/gitoodo",
    app_version: "0.0.0-demo",
    installed_cli_version: "0.0.0-demo",
    version_state: "match",
    token_access: [],
    login_items_approval: true,
  };
}

/** Worker machines of the demo beyond this one (`local`). */
const DEMO_HOSTS = ["local", "local", "mac-mini", "local", "winpc"];

/**
 * Two demo workers (#723): the first two in-progress issues of the demo read model, one started
 * 12 minutes before the page opened, one 3 minutes. Taken from the read model, so the board's
 * "Running workers", the sidebar and the status bar name the same work (#740). With more
 * (`?workers=`), further issues follow, some on worker machines.
 */
/**
 * Repo states switched in this session (#337: sidebar, board, onboarding), over the demo's own.
 * `?fresh=1` starts like a first run: every repo only read, none worked in yet.
 */
const demoStates = new Map<string, "observed" | "paused" | "active">();
const demoFresh = (): boolean =>
  new URLSearchParams((globalThis.location as Location | undefined)?.search ?? "").has("fresh");
const stateKey = (account: string, repo: string) => `${account}\n${repo}`;

/**
 * `?repoProblem=worker_access`: the first active repo cannot be reached by the worker account
 * (a repository created after its setup) until "Grant access" was clicked.
 */
const demoRepoProblem = (): boolean =>
  new URLSearchParams((globalThis.location as Location | undefined)?.search ?? "").get(
    "repoProblem",
  ) === "worker_access";
let demoAccessGranted = false;
/** `?prepare=no_admin`: the own account has no admin rights in the repos it switches on. */
const demoPrepare = (): string | null =>
  new URLSearchParams((globalThis.location as Location | undefined)?.search ?? "").get("prepare");

function demoModel(
  model: ReturnType<typeof readModel> = readModel(),
): ReturnType<typeof readModel> {
  const resolved = resolvedModel(model);
  // The first repo that is switched on as `repo_states` reports it, so the views show it active.
  const broken =
    demoRepoProblem() && !demoAccessGranted
      ? REPOS.find(
          (r) =>
            demoRepoState(
              r.account,
              r.fullName,
              REPOS.filter((o) => o.account === r.account).indexOf(r),
            ) === "active",
        )?.fullName
      : undefined;
  return {
    ...resolved,
    repos: resolved.repos.map((plain, index) => {
      const repo = withDemoFinding(plain, index === 0);
      return {
        ...repo,
        state:
          demoStates.get(stateKey(repo.account_id, repo.full_name)) ??
          (demoFresh() ? "observed" : repo.state),
        ...(repo.full_name === broken
          ? {
              poll_error: "not found (404)",
              poll_problem: {
                kind: "worker_access" as const,
                account_id: DEMO_BOT.id,
                login: DEMO_BOT.login,
              },
            }
          : {}),
      };
    }),
  };
}

/**
 * Issues moved on from "Asked of me" in this session (#919), by `account/repo#n`: put back they
 * wait outside the queue, every other way out puts them back into it.
 */
const demoResolved = new Map<string, "held" | "ready">();

/** Priority steps of this session, by `account/repo#n`: the labels the issue carries now. */
const demoPriority = new Map<string, readonly string[]>();

/** A priority step in the demo: the snapshot and the read model follow, as after a poll. */
function demoSetPriority(args: CommandArgs): PriorityMoved {
  const account = str(args, "account");
  const repo = str(args, "repo");
  const number = Number(args["number"]);
  const key = `${account}/${repo}#${String(number)}`;
  const row = snaps.find((s) => s.account === account)?.dashboard.find((r) => r.full_name === repo);
  const shown = row?.issues?.find((i) => i.number === number);
  const modelled = readModel()
    .repos.find((r) => r.account_id === account && r.full_name === repo)
    ?.issues.find((i) => i.number === number);
  const labels = demoPriority.get(key) ?? shown?.labels ?? modelled?.labels ?? [];
  const names = DEFAULT_PRIORITY_NAMES;
  const weights = DEFAULT_PRIORITY_WEIGHTS;
  const swap = swapPriority(labels, args["step"] === "down" ? "down" : "up", names);
  if (swap === null) {
    const p = priorityOf(labels, names);
    return { from: p, to: p, label: names[p] ?? "", change: { add: [], remove: [] }, weights };
  }
  const label = names[swap.to] ?? "";
  demoPriority.set(key, swap.labels);
  if (shown !== undefined) (shown as { labels?: readonly string[] }).labels = swap.labels;
  demoRepublish();
  return {
    from: swap.from,
    to: swap.to,
    label,
    change: { add: [label], remove: labels.filter((l) => priorityOfLabel(l, names) !== null) },
    weights,
  };
}

function resolvedModel(model: ReturnType<typeof readModel>): ReturnType<typeof readModel> {
  if (demoResolved.size === 0 && demoPriority.size === 0) return model;
  return {
    ...model,
    repos: model.repos.map((repo) => ({
      ...repo,
      issues: repo.issues.map((original) => {
        const key = `${repo.account_id}/${repo.full_name}#${String(original.number)}`;
        const labels = demoPriority.get(key);
        const issue =
          labels === undefined
            ? original
            : {
                ...original,
                labels,
                score: rescored(
                  original.score,
                  priorityOf(original.labels, DEFAULT_PRIORITY_NAMES),
                  priorityOf(labels, DEFAULT_PRIORITY_NAMES),
                  DEFAULT_PRIORITY_WEIGHTS,
                ),
              };
        const now = demoResolved.get(key);
        if (now === undefined) return issue;
        const rest = { ...issue, readiness: now };
        delete rest.stall;
        delete rest.host_wait;
        return rest;
      }),
    })),
  };
}

const demoSetState = (state: "observed" | "paused" | "active") => (args: CommandArgs) => {
  demoStates.set(stateKey(str(args, "account"), str(args, "repo")), state);
};

/** Dispatcher settings changed in this session (the onboarding's worker count, #337). */
let demoDispatcherForm: Record<string, unknown> | null = null;

function demoDispatcherSettings() {
  const base = {
    form: {
      max_workers: "8",
      clone_root: "",
      worktree_root: "",
      merge_method: "fast-forward",
      repo_merge_methods: [],
      claude_code_program: "",
      codex_program: "",
      antigravity_program: "",
      gemini_program: "",
      opencode_program: "",
      pi_program: "",
      acp_program: "",
      acp_args: "",
      acp_guarded: "",
      trusted_authors: "alex, old-agent",
      usage_threshold_percent: "80",
      keep_free_gb: "",
      leftover_expiry_days: "0",
      remote_branch_grace_hours: "24",
      projects_folders: [],
      follow_up_approval: false,
      resolver: true,
      replace_rebased: true,
    },
    merge_methods: ["fast-forward", "squash", "merge", "rebase"],
    auto_trusted: [
      { login: "alex", role: "own" },
      { login: "gitoodo-worker", role: "worker" },
    ],
  };
  return demoDispatcherForm === null
    ? base
    : { ...base, form: { ...base.form, ...demoDispatcherForm } };
}

/** The demo's trusted authors as a list (the form keeps them comma-separated). */
function demoTrusted(): string[] {
  const text = demoDispatcherSettings().form.trusted_authors;
  return text
    .split(",")
    .map((l) => l.trim())
    .filter((l) => l !== "");
}

/** "Trust this author" in the demo (#916): adds the login once, like `labels::trust_author`. */
function demoTrustAuthor(login: string): boolean {
  const list = demoTrusted();
  const auto = demoDispatcherSettings().auto_trusted.map((a) => a.login.toLowerCase());
  const value = login.toLowerCase();
  if (list.some((l) => l.toLowerCase() === value) || auto.includes(value)) return false;
  demoDispatcherForm = { ...demoDispatcherForm, trusted_authors: [...list, login].join(", ") };
  return true;
}

/** The undo of {@link demoTrustAuthor}. */
function demoUntrustAuthor(login: string): boolean {
  const list = demoTrusted();
  const kept = list.filter((l) => l.toLowerCase() !== login.toLowerCase());
  if (kept.length === list.length) return false;
  demoDispatcherForm = { ...demoDispatcherForm, trusted_authors: kept.join(", ") };
  return true;
}

/** The demo workers' agents in turn: with `?workers=3` and more every agent runs (#966). */
const DEMO_AGENTS = ["claude_code", "codex", "gemini"] as const;

/**
 * The programs of the demo machine (#963): Claude Code and Codex found, Gemini CLI not, unless a
 * path was entered for it in this session. The chats run the same programs as the workers.
 */
function demoWorkerRows() {
  const path = demoDispatcherForm?.["gemini_program"];
  const gemini = typeof path === "string" && path.trim() !== "";
  // Every agent, so the coding agents page (#2206) shows its cards, the Google card with Gemini
  // CLI's ended subscription sign-in, and the agents still to add.
  return [
    { kind: "claude_code", state: "ready", version: "2.1.3", fix: null },
    { kind: "codex", state: "ready", version: "0.80.0", fix: null },
    { kind: "antigravity", state: "ready", version: "1.2.0", fix: null },
    gemini
      ? { kind: "gemini", state: "ready", version: "0.9.0", fix: null }
      : {
          kind: "gemini",
          state: "ready",
          version: "0.9.0",
          fix: null,
          notice: "subscription_ended",
        },
    { kind: "opencode", state: "not_logged_in", version: "1.0.4", fix: "opencode auth login" },
    {
      kind: "pi",
      state: "not_installed",
      version: null,
      fix: "npm install -g @earendil-works/pi-coding-agent",
    },
    { kind: "acp", state: "not_installed", version: null, fix: null },
  ];
}

function demoWorkers(): DispatcherWorkers {
  // Workers run only where the autopilot is on, as `repo_states` reports it, so the overview's
  // worker slots count the same sessions the Sessions page shows.
  const autopilot = new Set(
    REPOS.filter(
      (r) =>
        demoRepoState(
          r.account,
          r.fullName,
          REPOS.filter((o) => o.account === r.account).indexOf(r),
        ) === "active",
    ).map((r) => stateKey(r.account, r.fullName)),
  );
  const all = demoModel().repos.flatMap((repo) =>
    repo.state === "active" && autopilot.has(stateKey(repo.account_id, repo.full_name))
      ? repo.issues.map((issue) => ({ account: repo.account_id, repo: repo.full_name, issue }))
      : [],
  );
  // The resolver's run on a stuck issue first, so its session shows beside a worker's.
  const resolving = (p: (typeof all)[number]) => p.issue.resolver?.state === "running";
  const picks = [
    ...all.filter(resolving),
    ...all.filter((p) => !resolving(p) && p.issue.readiness === "in-progress"),
    ...all.filter((p) => !resolving(p) && p.issue.readiness !== "in-progress"),
  ].slice(0, demoWorkerCount());
  // `?tiles=states`: the first tile is paused at its usage limit, the second idle after its turn,
  // the third's worker is gone; the others work.
  const states = new URLSearchParams(globalThis.location.search).get("tiles") === "states";
  const key = (p: (typeof picks)[number]) => `${p.account}/${p.repo}#${String(p.issue.number)}`;
  if (states) {
    for (const [i, p] of picks.entries()) {
      if (i < 2) demoStill.add(key(p));
      if (i === 2) demoGone.add(key(p));
    }
  }
  return {
    state: "running",
    workers: picks.map((p, i) => ({
      issue: key(p),
      worker: `demo-${String(i + 1)}`,
      host: i < 2 ? "local" : (DEMO_HOSTS[i % DEMO_HOSTS.length] ?? "local"),
      restarts: i === 4 ? 1 : 0,
      // Mixed agents (#966); the sixth runs an own worker program the dispatcher names no agent for.
      ...(i === 5 ? {} : { agent: DEMO_AGENTS[i % DEMO_AGENTS.length] ?? "claude_code" }),
      started_at: PAGE_OPENED - (i === 0 ? 12 : i === 1 ? 3 : 40 - i * 3) * 60,
      // `?disk=critical` (#970): the local workers wait for space.
      ...(i < 2 && demoDiskLevel() === "critical" ? { disk_paused: true } : {}),
      ...(states && i === 0 ? { limited: true, limited_until: PAGE_OPENED + 2 * 3600 + 900 } : {}),
      ...(states && i === 1 ? { idle: true } : {}),
      ...(states && i === 2 ? { network_lost: true } : {}),
    })),
  };
}

/**
 * `?disk=low|critical` (#970): this computer's disk runs low, or is almost full with the local
 * workers paused, for the status bar, the notification and Settings › Storage. Without it the
 * disk is fine.
 */
function demoDiskLevel(): DiskLevel {
  const asked = new URLSearchParams(globalThis.location.search).get("disk");
  return asked === "low" || asked === "critical" ? asked : "ok";
}

const GB = 1_000_000_000;
/** Free bytes of the demo disk at each level, of 494 GB. */
const DEMO_FREE: Record<DiskLevel, number> = { ok: 61.4 * GB, low: 7.3 * GB, critical: 1.6 * GB };

/** Demo build output (#971): what a removal asked for on the Storage page takes away. */
const DEMO_BUILD = { bytes: 23.6 * GB, folders: 5, waitMs: 1_500, runMs: 6_000 };
/** Epoch ms of the demo's removal of build output; `null` before the first. */
let demoBuildAsked: number | null = null;

/** The demo's removal: the dispatcher takes it after a moment and removes folder by folder. */
function demoBuildRun(nowMs: number): BuildRun | null {
  if (demoBuildAsked === null) return null;
  const started = demoBuildAsked + DEMO_BUILD.waitMs;
  if (nowMs < started) return null;
  const done = Math.min(1, (nowMs - started) / DEMO_BUILD.runMs);
  const folders = Math.floor(done * DEMO_BUILD.folders);
  return {
    started_at: Math.floor(started / 1000),
    finished_at: done >= 1 ? Math.floor(nowMs / 1000) : 0,
    auto: false,
    folders,
    bytes: Math.round((DEMO_BUILD.bytes * folders) / DEMO_BUILD.folders),
    failed: 0,
    error: null,
  };
}

/** Bytes the demo's removal freed so far. */
const demoBuildFreed = () => demoBuildRun(Date.now())?.bytes ?? 0;

/**
 * `?cleanup=running` (#970): Gitoodo's own removal for the low disk still runs, so the warning
 * says so and no notification comes yet. Otherwise it is done and freed `DEMO_AUTO_FREED`.
 */
const demoCleaning = () =>
  new URLSearchParams(globalThis.location.search).get("cleanup") === "running";
/**
 * `?cleanup=stuck`: the last pass for the low disk freed nothing, so what is left goes only with
 * the user (their repositories' build output, other programs): a warning. Otherwise a low disk
 * whose clean-up runs or freed space is a calm line, no warning.
 */
const demoStuck = () => new URLSearchParams(globalThis.location.search).get("cleanup") === "stuck";
const DEMO_AUTO_FREED = 4.2 * GB;
/** The low disk's clean-up is done: the working copies without a worker hold no build output. */
const demoAutoDone = () => demoDiskLevel() !== "ok" && !demoCleaning();

/** The automatic removal for the low disk, while `?cleanup=running`. */
function demoAutoRun(now: number): BuildRun | null {
  if (!demoCleaning() || demoDiskLevel() === "ok") return null;
  return {
    started_at: now - 8,
    finished_at: 0,
    auto: true,
    folders: 2,
    bytes: 2.4 * GB,
    failed: 0,
    error: null,
  };
}

/** Build output of busy working copies (a worker or a lease holds them): only their workers remove it. */
const DEMO_BUSY_BUILD = 12.4 * GB + 6.8 * GB + 1.1 * GB;

/** The working copies holding build output (#970), largest first. */
function demoCopies(now: number): CopyUsage[] {
  const copy = (
    repo: string,
    number: number,
    bytes: number,
    folders: string[],
    count: number,
    use: CopyUsage["use"],
    extra: Partial<CopyUsage> = {},
  ): CopyUsage => ({
    repo,
    number,
    build_bytes: bytes,
    build_folders: count,
    folders,
    use,
    reminded_at: 0,
    reminder_pending: false,
    cleared_bytes: 0,
    cleared_at: 0,
    ...extra,
  });
  const freed = demoBuildFreed() > 0 || demoAutoDone();
  return [
    ...(freed ? [] : [copy("acme/shop", 214, 15.1 * GB, ["target", "frontend/dist"], 3, "free")]),
    copy("acme/shop", 231, 12.4 * GB, ["target", "node_modules/.cache", "coverage"], 4, "worker", {
      reminded_at: now - 6 * 60,
    }),
    ...(freed ? [] : [copy("acme/api", 198, 8.5 * GB, ["build"], 2, "free")]),
    copy("acme/api", 236, 6.8 * GB, ["build", ".gradle"], 2, "worker", {
      reminder_pending: true,
    }),
    copy("acme/docs", 240, 1.1 * GB, ["site/.cache"], 1, "held"),
    copy("acme/shop", 228, 0.2 * GB, ["target"], 1, "worker", {
      cleared_bytes: 3.3 * GB,
      cleared_at: now - 25 * 60,
    }),
  ];
}

function demoDisk(localWorkers: number): DiskReport {
  const free = DEMO_FREE[demoDiskLevel()] + demoBuildFreed();
  // Freed space ends the warning as the dispatcher's margin would.
  const level: DiskLevel = free < 2 * GB ? "critical" : free < 12 * GB ? demoDiskLevel() : "ok";
  const clear = level === "critical" ? 3.2 * GB : 12 * GB;
  const cleaning = demoCleaning() && level !== "ok";
  const freed = level === "ok" || cleaning || demoStuck() ? 0 : DEMO_AUTO_FREED;
  return {
    level,
    paused: level === "critical" ? localWorkers : 0,
    cleanup: {
      running: cleaning,
      done_for: cleaning ? "ok" : level,
      at: cleaning ? 0 : Math.floor(Date.now() / 1000) - 40,
      freed_bytes: freed,
    },
    // As `Report::attention_now` in disk.rs decides it.
    attention:
      level === "ok"
        ? "none"
        : level === "critical"
          ? "critical"
          : cleaning || freed > 0
            ? "info"
            : "warn",
    volumes: [
      {
        roles: ["worktrees", "app_data"],
        path: "/Users/demo",
        free_bytes: free,
        total_bytes: 494 * GB,
        low_bytes: DEMO_KEEP,
        critical_bytes: 2 * GB,
        level,
        free_up_bytes: level === "ok" ? 0 : Math.round(clear - free),
      },
    ],
  };
}

/** What fills the demo disk (#970); the parts add up to its size. */
const GIB = 1024 ** 3;

/** What stays free for the demo user: the automatic 15 GB (`disk::Guard`, in GiB). */
const DEMO_KEEP = 15 * GIB;

/**
 * `?storageHeld`: the next build of a big repository does not fit on this computer (#1809), so
 * three ready issues wait for it ("macstudio" in the status card, the bar on the Storage page).
 */
function demoStorageHeld(): boolean {
  const search = (globalThis.location as Location | undefined)?.search ?? "";
  return new URLSearchParams(search).has("storageHeld");
}

/**
 * Room for the builds under "Für dich frei halten" (#1809): automatic 15 GB stay free; with
 * `?storageHeld` a big repository's next build does not fit.
 */
function demoRoom(free: number) {
  const keep = DEMO_KEEP;
  const room = Math.max(0, free - keep);
  const held = demoStorageHeld();
  if (!held) return { bytes: 0, used: 41.5 * GB, keep_free: keep, room };
  return {
    bytes: 0,
    used: 41.5 * GB,
    keep_free: keep,
    room,
    held: [{ repo: "acme-labs/engine", need: room + 12 * GIB, short: 12 * GIB }],
  };
}

function demoDiskUsage(at: number) {
  const total = 494 * GB;
  const freed = demoBuildFreed();
  const free = DEMO_FREE[demoDiskLevel()] + freed;
  const parts = {
    worktree_bytes: 9.8 * GB + DEMO_BUSY_BUILD,
    build_bytes: demoAutoDone() ? 0 : DEMO_BUILD.bytes - freed,
    agent_bytes: 0.051 * GB,
    own_bytes: 0.34 * GB,
  };
  const used = Object.values(parts).reduce((sum, b) => sum + b, 0);
  return {
    at,
    total_bytes: total,
    free_bytes: free,
    worktrees: 7,
    kept: 1,
    kept_bytes: 2.1 * GB,
    build_folders: freed > 0 || demoAutoDone() ? 0 : DEMO_BUILD.folders,
    busy_build_bytes: DEMO_BUSY_BUILD,
    ...parts,
    other_bytes: Math.round(total - free - used),
  };
}

/** Suggestions the demo user confirmed: gone from the list. */
const demoCleanupDone = new Set<string>();

/**
 * Settings › Storage: the automatic cleanup freed space over the last days, the parts of "other
 * programs" and three folders only the user decides on.
 */
/** Whether the demo removes finished worktrees by itself. */
let demoSafeWorktrees = false;
let demoRepoBuildWhenShort = true;
/** When (ms) the demo user asked to remove their repositories' build output now; `null`: never. */
let demoRepoAskedAt: number | null = null;
/** The demo repositories' build output (the three folders below). */
const DEMO_REPO_BUILD = (24.6 + 8.9 + 4.7) * GB;

/**
 * Where the demo's removal of the repositories' build output stands: waiting a moment, running
 * for a few seconds with the freed bytes growing, then done.
 */
function demoRepoJob(nowMs: number) {
  if (demoRepoAskedAt === null) return { state: "idle" as const };
  const secs = (nowMs - demoRepoAskedAt) / 1000;
  const at = Math.floor(demoRepoAskedAt / 1000);
  if (secs < 1.5) return { state: "queued" as const, at };
  if (secs < 8) {
    const freed = Math.round((DEMO_REPO_BUILD * (secs - 1.5)) / 6.5);
    return { state: "running" as const, since: at + 1, freed };
  }
  return { state: "done" as const, at: at + 8, freed: DEMO_REPO_BUILD };
}

function demoAutoClean(now: number) {
  const tree = (over: Record<string, unknown>) => ({
    branch: "feat/search",
    base: "origin/dev",
    state: "merged",
    dirty: false,
    unpushed: 0,
    changed: now - 6 * 86_400,
    in_use: null,
    registered: true,
    build: ["/Users/demo/Developer/shop/.agents/worktrees/search/target"],
    build_bytes: 19.2 * GB,
    ...over,
  });
  const suggestions = [
    {
      id: "demo-tree-done",
      kind: "worktree",
      path: "/Users/demo/Developer/shop/.agents/worktrees/search",
      bytes: 22.4 * GB,
      complete: true,
      act: { kind: "worktree" },
      tree: tree({
        pull: {
          state: "merged",
          number: 38,
          url: "https://forgejo.demo.test/demo/shop/pulls/38",
          base: "dev",
        },
      }),
      advice: "safe",
      why: "safe",
    },
    {
      id: "demo-tree-done-2",
      kind: "worktree",
      path: "/Users/demo/Developer/shop/.agents/worktrees/filters",
      bytes: 11.3 * GB,
      complete: true,
      act: { kind: "worktree" },
      tree: tree({
        branch: "fix/filters",
        changed: now - 9 * 86_400,
        build: ["/Users/demo/Developer/shop/.agents/worktrees/filters/node_modules"],
        build_bytes: 9.8 * GB,
        pull: { state: "none" },
      }),
      advice: "safe",
      why: "safe",
    },
    {
      id: "demo-tree-open",
      kind: "worktree",
      path: "/Users/demo/Developer/shop/.agents/worktrees/checkout",
      bytes: 14.8 * GB,
      complete: true,
      act: { kind: "build_output" },
      tree: tree({
        branch: "feat/checkout",
        state: "pushed",
        dirty: true,
        changed: now - 2 * 86_400,
        build: [
          "/Users/demo/Developer/shop/.agents/worktrees/checkout/target",
          "/Users/demo/Developer/shop/.agents/worktrees/checkout/node_modules",
        ],
        build_bytes: 13.1 * GB,
        pull: { state: "open", number: 42, url: "https://forgejo.demo.test/demo/shop/pulls/42" },
      }),
      advice: "build_only",
      why: "pr_open",
    },
    {
      id: "demo-tree-local",
      kind: "worktree",
      path: "/Users/demo/Developer/shop/.agents/worktrees/payments",
      bytes: 9.6 * GB,
      complete: true,
      act: { kind: "reveal" },
      tree: tree({
        branch: "feat/payments",
        state: "local",
        unpushed: 3,
        changed: now - 3600,
        pull: { state: "none" },
      }),
      advice: "keep",
      why: "unpushed",
    },
    {
      id: "demo-history",
      kind: "transcripts",
      path: "/Users/demo/.claude/projects/-Users-demo-Developer-shop",
      bytes: 5.3 * GB,
      complete: true,
      act: {
        kind: "history",
        source: "claude",
        root: "/Users/demo/.claude/projects/-Users-demo-Developer-shop",
        project: "/Users/demo/Developer/shop",
      },
      history: {
        source: "claude",
        project: "/Users/demo/Developer/shop",
        changed: now - 600,
        active: null,
        in_use: 0,
        bands: [
          { days: 90, count: 412, bytes: 4.2 * GB, advice: "likely" },
          { days: 30, count: 96, bytes: 0.7 * GB, advice: "likely" },
          { days: 7, count: 41, bytes: 0.3 * GB, advice: "check" },
          { days: 0, count: 18, bytes: 0.1 * GB, advice: "keep" },
        ],
      },
      advice: "likely",
    },
    {
      id: "demo-archives",
      kind: "xcode_archives",
      path: "/Users/demo/Library/Developer/Xcode/Archives",
      bytes: 8.4 * GB,
      complete: true,
      act: { kind: "reveal" },
    },
    {
      id: "demo-build",
      kind: "build_elsewhere",
      path: "/Users/demo/Projects/old-prototype/target",
      bytes: 6.1 * GB,
      complete: true,
      act: { kind: "remove", scope: "/Users/demo/Projects/old-prototype" },
    },
    {
      id: "demo-models",
      kind: "models",
      path: "/Users/demo/.ollama/models",
      bytes: 19.7 * GB,
      complete: false,
      act: { kind: "reveal" },
    },
  ].filter((s) => !demoCleanupDone.has(s.id));
  return {
    running_since: null,
    total_freed: 307 * GB,
    last_run: { at: now - 3 * 3600, reason: { kind: "scheduled" }, freed: 1.9 * GB },
    // What went in the last 24 hours, never a total since the first pass.
    day: { auto: 9.4 * GB, auto_at: now - 3 * 60, confirmed: 0 },
    parts: [
      { key: "build", freed: 213 * GB, kept: {}, auto_day: 0, confirmed_day: 0 },
      { key: "caches", freed: 41 * GB, kept: { recent: 3, in_use: 1 }, auto_day: 2.1 * GB },
      { key: "temp", freed: 12 * GB, kept: { recent: 24 }, auto_day: 0.8 * GB },
      { key: "xcode", freed: 19 * GB, kept: { protected: 2 }, auto_day: 0 },
    ],
    breakdown: {
      at: now - 2 * 3600,
      parts: [
        { key: "build", bytes: 38.2 * GB, complete: true },
        { key: "projects", bytes: 21.4 * GB, complete: true },
        { key: "temp", bytes: 6.2 * GB, complete: true },
        { key: "caches", bytes: 74.5 * GB, complete: false },
        { key: "xcode", bytes: 41.3 * GB, complete: true },
        { key: "agents", bytes: 3.1 * GB, complete: true },
        { key: "apps", bytes: 52.8 * GB, complete: true },
      ],
    },
    suggestions,
    auto_worktrees: {
      count: demoSafeWorktrees ? 2 : 0,
      freed: demoSafeWorktrees ? 31 * GB : 0,
      at: now - 86_400,
    },
    // The build output of the user's own repositories: by itself when space is short, or now
    // on request (#1418, #1804).
    repo_job: demoRepoJob(Date.now()),
    repo_build:
      demoRepoJob(Date.now()).state === "done"
        ? []
        : [
            { path: "/Users/demo/Developer/shop/target", item: "B1", bytes: 24.6 * GB },
            { path: "/Users/demo/Developer/shop/web/node_modules", item: "B2", bytes: 8.9 * GB },
            { path: "/Users/demo/Developer/notes/target", item: "B1", bytes: 4.7 * GB },
          ],
  };
}

/** How long the demo Codex stays paused at its limit after the page opened. */
const DEMO_CODEX_PAUSE_SECS = 100 * 60;

/**
 * Recorded weekly peaks for the demo: the running window (resetting `hours` after the page opened)
 * and finished ones before it, the last value the most recent. Each finished week was last
 * reported an hour before its reset, so it counts towards the forecast (#1846).
 */
function demoWeeks(
  hours: number,
  peaks: readonly number[],
  current: number = hours > 80 ? 21 : 40,
): { resets_at: number; peak: number; last_seen: number }[] {
  const reset = PAGE_OPENED + hours * 3600;
  const week = 7 * 24 * 3600;
  return [
    ...peaks.map((peak, i) => {
      const resets = reset - (peaks.length - i) * week;
      return { resets_at: resets, peak, last_seen: resets - 3600 };
    }),
    { resets_at: reset, peak: current, last_seen: PAGE_OPENED },
  ];
}

/**
 * Claude Code's weekly percent in the demo: 21 %, which lasts to the reset; `?usage=heavy` 70 %,
 * which runs out before it, so both figures of the quota forecast can be seen (#1846).
 */
function demoClaudeWeek(): number {
  return new URLSearchParams(globalThis.location.search).get("usage") === "heavy" ? 70 : 21;
}

/**
 * `?usage=limit` (#1874): Codex used up its week and is paused for almost a day, Claude Code used
 * 41 % in the 29 hours since its week started, with no finished week to blend in, so at that
 * pace it is used up in about 41 hours, well before its reset. Both usage tiles lead with Claude
 * Code and name Codex with when it is free again. `?usage=out`: Claude Code's week is used up
 * too, so both tiles say "used up" and lead with Codex, the first free again.
 */
function demoAtLimit(): "limit" | "out" | null {
  const usage = new URLSearchParams(globalThis.location.search).get("usage");
  return usage === "limit" || usage === "out" ? usage : null;
}

/**
 * The demo machines' workers and places for the status bar's worker count: this computer (four
 * places, or its own maximum), two worker machines that answer and `ubu`, which does not. The
 * running workers are those of `demoWorkers` on each machine.
 */
function demoPlaces(running: readonly { readonly host: string }[]): MachinePlaces[] {
  const on = (host: string) => running.filter((w) => w.host === host).length;
  return [
    {
      name: demoLocal.name,
      local: true,
      online: true,
      ...(demoDiskLevel() === "ok" ? {} : { paused: true }),
      running: on("local"),
      places: Math.min(4, demoLocal.max_workers ?? 4),
    },
    { name: "mac-mini", online: true, running: on("mac-mini"), places: 2 },
    { name: "winpc", online: true, running: on("winpc"), places: 1 },
    { name: "ubu", online: false, running: 0, places: 2 },
  ];
}

/** The demo dispatcher runs: the same workers as `demoWorkers`, invented usage (#740). */
function demoStatus(): DispatcherStatusReply {
  const running = demoWorkers().workers;
  const workers = running.length;
  const window = (percent: number, hours: number) => ({
    percent,
    resets_at: PAGE_OPENED + hours * 3600,
  });
  const claude = {
    five_hour: window(34, 3),
    seven_day: window(demoClaudeWeek(), 90),
    models: {},
    updated_at: PAGE_OPENED,
    stale: false,
    source: "status_line",
    // Finished weeks for the weekly history and the forecast's past pace (#1713).
    weeks: demoWeeks(90, [48, 62, 55, 71]),
  } as const;
  // Codex is paused at its 5-hour limit, so the pause and "Resume now" can be seen; a check
  // (`dispatcher_recheck`) finds it still there.
  const atLimit = demoAtLimit();
  const limit = atLimit !== null;
  const codexReset = PAGE_OPENED + (limit ? 23.6 * 3600 : DEMO_CODEX_PAUSE_SECS);
  const codex = {
    ...claude,
    five_hour: limit ? window(0, 2) : { percent: 100, resets_at: codexReset },
    seven_day: limit ? { percent: 100, resets_at: codexReset } : window(40, 70),
    source: "codex_app_server",
    weeks: limit ? demoWeeks(23.6, [80, 95, 88], 100) : demoWeeks(70, [80, 95, 88]),
  } as const;
  // A week of 168 hours that started 29 hours ago resets in 139.
  const claudeNow = limit
    ? {
        ...claude,
        five_hour: window(12, 3),
        seven_day: window(atLimit === "out" ? 100 : 41, 139),
        weeks: demoWeeks(139, [], atLimit === "out" ? 100 : 41),
      }
    : claude;
  const provider = (
    agent: "claude_code" | "codex",
    usage: typeof claude | typeof codex,
    share: number,
    lockedUntil: number | null = null,
  ) => ({
    agent,
    ready: true,
    blocked: lockedUntil !== null,
    locked_until: lockedUntil,
    usage,
    share,
  });
  // Gemini CLI reports no usage limits: listed with that, never with made-up values (#963).
  const gemini = {
    agent: "gemini",
    ready: true,
    blocked: false,
    locked_until: null,
    usage: {
      five_hour: null,
      seven_day: null,
      models: {},
      updated_at: null,
      stale: false,
      source: null,
      problem: { kind: "unsupported" },
    },
    share: 20,
  } as const;
  return {
    state: "running",
    status: {
      usage_agent: "claude_code",
      // The demo workers mix both agents (#759: one section per agent).
      providers: [
        provider("claude_code", claudeNow, 50),
        provider("codex", codex, 30, codexReset),
        gemini,
      ],
      usage: claudeNow,
      threshold_percent: 80,
      throttled: false,
      locked_until: null,
      workers,
      max_workers: 8,
      queued: 3,
      host_waits: demoNeedsYouReport() || demoStorageHeld() ? 3 : 0,
      // Their build does not fit here (#1809): the reason and the machine, as the dispatcher
      // names them.
      ...(demoStorageHeld()
        ? {
            host_wait_reasons: { build_budget: 3 },
            host_wait_machines: { build_budget: { macstudio: 3 } },
          }
        : {}),
      disk_low: demoDiskLevel() !== "ok",
      disk: demoDisk(Math.min(workers, 2)),
      // This computer can hand on Claude Code's and Codex's sign-in; Gemini CLI's never (#1259).
      login_offer: [{ agent: "claude_code" }, { agent: "codex" }],
      resolver: demoResolver(),
      files: demoFilesStatus([...demoAdded.keys()], PAGE_OPENED - 95),
      places: demoPlaces(running),
      // Codex on the Windows machine is older and lacks the chosen model: its workers run
      // that machine's own recommendation (the note under Codex in the worker agents).
      machine_models: [
        {
          host: "winpc",
          agent: "codex",
          chosen: "gpt-6.2-astra",
          uses: "gpt-6-astra",
          why: "not_offered",
          version: "0.162.1",
        },
      ],
    },
  };
}

/** The resolver as the demo's stuck issues show it: one attempt runs, the backlog waits. */
function demoResolver(): StepStatus {
  const attempts = readModel().repos.flatMap((r) =>
    r.issues.flatMap((i) =>
      i.resolver === undefined
        ? []
        : [{ key: `${r.account_id}/${r.full_name}#${String(i.number)}`, ...i.resolver }],
    ),
  );
  const running = attempts.filter((a) => a.state === "running");
  return {
    on: true,
    last_issue: null,
    last_at: null,
    waiting: attempts.length - running.length,
    fault: null,
    current: running[0]?.key ?? null,
    current_host: running.length > 0 ? "hpbox" : null,
    current_since: running.length > 0 ? Math.floor(Date.now() / 1000) - 4 * 60 : null,
    held: demoDiskLevel() !== "ok",
    system: { total: 2, used: 1 },
  };
}

const DEMO_SCORE = {
  p0: 1000,
  p1: 300,
  p2: 100,
  p3: 30,
  age_per_hour: 1,
  boost: 500,
  release_bonus: 200,
  release_due_days: 14,
  release_far_percent: 25,
  boost_label: "boost",
};
/** Invented forge people of the demo (#728); no real accounts. */
const DEMO_PEOPLE: readonly { value: string; name: string; source: string }[] = [
  { value: "maik", name: "Maik Brandt", source: "collaborators" },
  { value: "eva", name: "Eva Lindqvist", source: "collaborators" },
  { value: "jonas-k", name: "Jonas Keller", source: "members" },
  { value: "priya", name: "Priya Raman", source: "members" },
  { value: "renovate-bot", name: "", source: "recent" },
  { value: "tom-w", name: "Tom Weber", source: "recent" },
];
const DEMO_LABELS: readonly [string, string][] = [
  ["bug", "d4c5f9"],
  ["boost", "fbca04"],
  ["documentation", "0075ca"],
  ["frontend", "c2e0c6"],
  ["status: ready", "0e8a16"],
  ["status: blocked", "5319e7"],
  ["needs-human", "b235b6"],
];

/** `forge_candidates` of the demo: invented people, labels, branches and owners. */
function demoCandidates(args: CommandArgs): unknown {
  const catalog = str(args, "catalog");
  const query = str(args, "query").trim().toLowerCase();
  const item = (
    value: string,
    source: string,
    name: string | null = null,
    color: string | null = null,
  ) => ({
    value,
    name: name === "" ? null : name,
    avatar_url: null,
    color,
    source,
  });
  const empty = { items: [], limited: [], missing_scope: null };
  switch (catalog) {
    case "people":
      if (query.length >= 2) {
        const hits = ["evan-m", "evelyn", "jonas-k", "maik", "priyanka"].filter((l) =>
          l.includes(query),
        );
        return { ...empty, items: hits.map((l) => item(l, "search")) };
      }
      return {
        ...empty,
        items: [
          ...(str(args, "repo") === "" ? [item("demo-user", "account", "Demo User")] : []),
          ...DEMO_PEOPLE.map((p) => item(p.value, p.source, p.name)),
        ],
      };
    case "labels":
      return {
        ...empty,
        items: DEMO_LABELS.map(([name, color]) => item(name, "forge", null, color)),
      };
    case "branches":
      return { ...empty, items: ["dev", "main", "release/1.4"].map((b) => item(b, "forge")) };
    case "milestones":
      return { ...empty, items: [item("v1.4.0", "forge", "2026-12-01")] };
    case "owners":
      return {
        ...empty,
        items: [item("demo-user", "account", "Demo User"), item("acme", "forge", "Acme GmbH")],
      };
    default:
      return empty;
  }
}

const posted = new Map<string, Comment[]>();
/** The review settings stored in the demo (#2134), per `account/repo`. */
const demoPrReview = new Map<string, RepoPrReview>();
/** The branch settings stored in the demo (#2715), per `account/repo`. */
const demoBranches = new Map<string, { integration: string | null; release: string | null }>();
/** Pull requests the demo asked to review again (#2386), per `account/repo#pull`. */
const demoPrReruns = new Set<string>();

/** What the demo's review used (#2386): three runs, one open pull request. */
function demoPrReviewOverview(account: string, repo: string): PrReviewOverview {
  const at = (hoursAgo: number) => PAGE_OPENED - hoursAgo * 3600;
  const spent = (input: number, output: number, calls: number, cost: number | null) => ({
    calls,
    input,
    output,
    cost_usd: cost,
    uncosted: cost === null ? calls : 0,
  });
  const run = (pull: number, hoursAgo: number, secs: number, s: ReturnType<typeof spent>) => ({
    key: `${account}/${repo}#${pull - 1}`,
    pull,
    at: at(hoursAgo),
    secs,
    head: `${pull}f3a9c2e1b7d4`,
    level: "standard" as const,
    spent: s,
  });
  const recent = [
    run(42, 2, 412, spent(184_200, 9_300, 9, 0.62)),
    run(40, 26, 655, spent(251_900, 14_100, 13, 0.88)),
    run(37, 75, 133, spent(61_400, 2_800, 2, null)),
  ];
  const last = recent[0];
  const rerun = demoPrReruns.has(`${account}/${repo}#42`) ? "wanted" : "none";
  return {
    totals: {
      reviews: recent.length,
      failed: 0,
      uncosted_reviews: 1,
      spent: {
        calls: 24,
        input: 497_500,
        output: 26_200,
        cost_usd: 1.5,
        uncosted: 2,
      },
      recent,
    },
    open: last
      ? [
          {
            issue: 41,
            pull: 42,
            head: last.head,
            at: last.at,
            reviewed: true,
            findings: 1,
            important: 0,
            last,
            rerun,
          },
        ]
      : [],
  };
}
/**
 * Tasks created in the demo (#882), per `repo#number`: their sheet shows title and description.
 * Numbers start above the demo's closed items (101 to 103).
 */
const demoTasks = new Map<string, { readonly title: string; readonly body: string }>();
const DEMO_TASK_FIRST = 120;
/** Routing rules saved in the demo, per account and repo. */
const demoRoutes = new Map<string, readonly { label: string; to: string }[]>();
/** Demo worker modes per `account\u0000repo` (release-gate review H1). */
const demoGuarded = new Map<string, "unattended" | "guarded">();
const demoFollowUpsOff = new Set<string>();
const demoTriageOff = new Set<string>();
const demoBacklogOff = new Set<string>();
/** Own triage rules per `account\u0000repo`, as the core stores them (trimmed). */
const demoTriageRules = new Map<string, string>();
const demoContextOff = new Set<string>();
const demoContextRequested = new Set<string>();
/** Demo repositories whose local context proposal was accepted or discarded (#2546). */
const demoProposalDecided = new Set<string>();
const DEMO_PROPOSAL_FILE = "GEMINI.md";
const DEMO_PROPOSAL_BEFORE = [
  "# Notes for agents",
  "",
  "- Run `make` in the root folder before you commit.",
  "- Always run `make` before committing.",
  "- The staging server moved to the new cluster in March.",
  "- Use the old deploy script `deploy.sh`.",
  "",
].join("\n");
const DEMO_PROPOSAL_AFTER = [
  "# Notes for agents",
  "",
  "- Run `make` in the root folder before you commit.",
  "- The staging server moved to the new cluster in March.",
  "",
].join("\n");
/**
 * The proposed change of a local context file in a demo repository without an open pull request
 * (#2546): a file only on this computer, with two checked changes.
 */
function demoContextProposals(account: string, repo: string, open: boolean) {
  if (open || demoProposalDecided.has(`${account}\u0000${repo}`)) return [];
  return [
    {
      id: `1764489600-${DEMO_PROPOSAL_FILE}`,
      account,
      repo,
      file: DEMO_PROPOSAL_FILE,
      path: `~/code/${repo}/${DEMO_PROPOSAL_FILE}`,
      before: DEMO_PROPOSAL_BEFORE,
      after: DEMO_PROPOSAL_AFTER,
      at: new Date(Date.now() - 2 * 3_600_000).toISOString(),
      tokens_before: 64,
      tokens_after: 38,
      changes: [
        {
          index: 1,
          op: "merge",
          file: DEMO_PROPOSAL_FILE,
          items: [1, 2],
          before:
            "- Run `make` in the root folder before you commit.\n- Always run `make` before committing.",
          after: "- Run `make` in the root folder before you commit.",
          reason: "Both items say the same.",
          notes: [],
          tokens_before: 22,
          tokens_after: 12,
        },
        {
          index: 2,
          op: "remove",
          file: DEMO_PROPOSAL_FILE,
          items: [4],
          before: "- Use the old deploy script `deploy.sh`.",
          after: null,
          reason: "The script was removed from the repository.",
          notes: [],
          tokens_before: 12,
          tokens_after: 0,
        },
      ],
    },
  ];
}
/** Decides the demo's local context proposal (#2546); accepting names a backup like the core's. */
function demoDecideProposal(args: CommandArgs, accept: boolean) {
  const account = str(args, "account");
  const repo = str(args, "repo");
  const key = `${account}\u0000${repo}`;
  const id = str(args, "id");
  if (demoProposalDecided.has(key) || id !== `1764489600-${DEMO_PROPOSAL_FILE}`) {
    return { outcome: "missing" };
  }
  demoProposalDecided.add(key);
  if (!accept) return { outcome: "discarded" };
  const safe = (text: string) => text.replace(/[^A-Za-z0-9._-]/g, "_");
  const stamp = new Date().toISOString().replace(/[-:]/g, "");
  return {
    outcome: "accepted",
    backup: `~/.gitoodo-state/context-backups/${safe(account)}/${safe(repo)}/${stamp}-${DEMO_PROPOSAL_FILE}`,
  };
}
/** Demo repositories whose duplicate context files were merged or kept apart (#2547). */
const demoMergeDecided = new Set<string>();
const DEMO_MERGE_RULES = [
  "# Rules for agents",
  "",
  "- Run `make` in the root folder before you commit.",
  "- Keep pull requests small, one topic each.",
  "- Answer the forge in the repository's language.",
  "",
].join("\n");
/**
 * Duplicate local context files in a demo repository without an open pull request (#2547):
 * `CLAUDE.md` changed last, an older `AGENTS.md` with one stale rule more.
 */
function demoContextMerges(account: string, repo: string, open: boolean) {
  if (open || demoMergeDecided.has(`${account}\u0000${repo}`)) return [];
  const agents = `${DEMO_MERGE_RULES}- Use the old deploy script \`deploy.sh\`.\n`;
  return [
    {
      id: "1764489600-merge",
      account,
      repo,
      folder: `~/code/${repo}`,
      files: [
        {
          name: "CLAUDE.md",
          content: DEMO_MERGE_RULES,
          modified: new Date(Date.now() - 26 * 3_600_000).toISOString(),
          tokens: 46,
        },
        {
          name: "AGENTS.md",
          content: agents,
          modified: new Date(Date.now() - 40 * 86_400_000).toISOString(),
          tokens: 58,
        },
      ],
      source: "CLAUDE.md",
      similarity: 100,
      at: new Date(Date.now() - 2 * 3_600_000).toISOString(),
    },
  ];
}
/** Decides the demo's merge proposal (#2547); merging names the backups' folder like the core. */
function demoDecideMerge(args: CommandArgs, accept: boolean) {
  const account = str(args, "account");
  const repo = str(args, "repo");
  const key = `${account}\u0000${repo}`;
  const source = str(args, "source");
  if (
    demoMergeDecided.has(key) ||
    str(args, "id") !== "1764489600-merge" ||
    (accept && source !== "CLAUDE.md" && source !== "AGENTS.md")
  ) {
    return { outcome: "missing" };
  }
  demoMergeDecided.add(key);
  if (!accept) return { outcome: "discarded" };
  const safe = (text: string) => text.replace(/[^A-Za-z0-9._-]/g, "_");
  return {
    outcome: "accepted",
    backup: `~/.gitoodo-state/context-backups/${safe(account)}/${safe(repo)}`,
  };
}
/** The context of a demo repository (#2241): sizes from its name, an open pull request in one. */
function demoRepoContext(args: CommandArgs) {
  const repo = str(args, "repo");
  const key = `${str(args, "account")}\u0000${repo}`;
  let seed = 0;
  for (let i = 0; i < repo.length; i += 1) seed += repo.charCodeAt(i);
  const claude = 1800 + (seed % 7) * 310;
  const agents = 420 + (seed % 5) * 95;
  const open = seed % 3 === 0;
  return {
    enabled: !demoContextOff.has(key),
    size: {
      at: new Date(Date.now() - 3 * 3_600_000).toISOString(),
      tokens: claude + agents,
      baseline: claude + agents - 160,
      files: [
        { path: "CLAUDE.md", tokens: claude },
        { path: "AGENTS.md", tokens: agents },
      ],
    },
    waiting_notes: open ? 0 : 1 + (seed % 4),
    last_run: {
      id: 1 + (seed % 9),
      at: new Date(Date.now() - (open ? 1 : 9) * 86_400_000).toISOString(),
      state: open ? "open" : "merged",
      // The core flattens the run's record into it.
      pull: 40 + (seed % 50),
      url: `https://forge.example/${repo}/pulls/${String(40 + (seed % 50))}`,
      tokens_before: claude + agents + (open ? 0 : 640),
      tokens_after: claude + agents - (open ? 640 : 0),
      changes: 5,
    },
    requested: demoContextRequested.has(key),
    proposals: demoContextProposals(str(args, "account"), repo, open),
    merges: demoContextMerges(str(args, "account"), repo, open),
  };
}
/** Each repository's own choice whether worker follow-ups wait for approval. */
const demoFollowUpApproval = new Map<string, boolean>();
/** Repositories whose workers may use sub-agents (#952); off everywhere else. */
const demoSubAgentsOn = new Set<string>();
/** The MCP servers each demo repository's workers may load; none everywhere else. */
const demoMcpServers = new Map<string, readonly string[]>();
/** The local files for every new worktree of each demo repository (#1583); none elsewhere. */
const demoWorktreeFiles = new Map<string, readonly string[]>();
/** The checkout files of each demo repository; the first repository starts with its `.env`. */
const demoCheckoutFiles = new Map<string, readonly { source: string; target: string }[]>();
/** The folder a demo repository's working copy would have: `~/code/<name>`. */
const demoCodeFolder = (repo: string) => `~/code/${repo.split("/").pop() ?? repo}`;
function demoCheckoutList(account: string, repo: string) {
  const stored = demoCheckoutFiles.get(`${account}\u0000${repo}`);
  if (stored !== undefined) return stored;
  const first = REPOS[0];
  return !demoFresh() && first?.account === account && first.fullName === repo
    ? [{ source: `${demoCodeFolder(repo)}/.env`, target: ".env" }]
    : [];
}
/**
 * What the demo working copy suggests (an `.env`, a linked admin file, the Android signing
 * settings) minus configured targets; a typed source the demo computer does not know is missing.
 */
function demoCheckoutSurvey(account: string, repo: string) {
  const folder = demoCodeFolder(repo);
  const name = repo.split("/").pop() ?? repo;
  const known = [
    { source: `${folder}/.env`, target: ".env", link: false },
    { source: `~/.config/${name}/checkout/admin.env`, target: "admin.env", link: true },
    { source: `${folder}/android/key.properties`, target: "android/key.properties", link: false },
  ];
  const files = demoCheckoutList(account, repo);
  const targets = new Set(files.map((file) => file.target));
  const sources = new Set(files.map((file) => file.source));
  return {
    proposals: known.filter((p) => !targets.has(p.target) && !sources.has(p.source)),
    missing: files
      .map((file) => file.source)
      .filter(
        (source) =>
          !known.some((p) => p.source === source || source.startsWith(`${p.source}/`)) &&
          !source.startsWith(`${folder}/`),
      ),
    copy: true,
  };
}
/** The demo repos' language on the forge (#980); absent follows the app setting. */
const demoForgeLanguage = new Map<string, ForgeLanguage>();
const FORGE_LANGUAGES: readonly ForgeLanguage[] = [
  "app",
  "issue",
  "en",
  "de",
  "es",
  "ar",
  "hi",
  "zh-Hans",
];
/** Human, release planning, spec link and own merge style per `account\u0000repo` (#926). */
const demoRepoExtra = new Map<
  string,
  {
    readonly human: string | null;
    readonly releases: boolean;
    readonly label_spec_link: boolean;
    readonly weight?: RepoWeight;
    readonly merge_method: string | null;
  }
>();
const DEMO_REPO_EXTRA = {
  human: null,
  releases: true,
  label_spec_link: false,
  merge_method: null,
};
/** Default demo weight for the `index`th repo of its account (#2364): showcases arrows and shares. */
function demoDefaultWeight(account: string, repo: string): RepoWeight {
  if (demoFresh()) return "normal";
  const inAccount = REPOS.filter((r) => r.account === account);
  const index = inAccount.findIndex((r) => r.fullName === repo);
  if (index === 0) return "high";
  if (index === 6) return "low";
  return "normal";
}

/** Effective demo weight of one repo: stored override, else its demo default. */
function demoRepoWeight(account: string, repo: string): RepoWeight {
  const key = `${account}\u0000${repo}`;
  return demoRepoExtra.get(key)?.weight ?? demoDefaultWeight(account, repo);
}

/** The options of one demo repository as the core returns them. */
function demoRepoOptions(args: CommandArgs) {
  const account = str(args, "account");
  const repo = str(args, "repo");
  const key = `${account}\u0000${repo}`;
  const stored = demoRepoExtra.get(key);
  return {
    ...(stored ?? DEMO_REPO_EXTRA),
    weight: stored?.weight ?? demoDefaultWeight(account, repo),
    routes: demoRoutes.get(key) ?? [],
    worker_permissions: demoGuarded.get(key) ?? "unattended",
    triage: !demoTriageOff.has(key),
    triage_backlog: !demoBacklogOff.has(key),
    triage_rules: demoTriageRules.get(key) ?? "",
    worker_follow_ups: !demoFollowUpsOff.has(key),
    // Off by default, like the core; the repos holding the demo's waiting follow-ups ask.
    follow_up_approval:
      demoFollowUpApproval.get(key) ??
      ((demoDispatcherSettings().form as { follow_up_approval?: boolean }).follow_up_approval ===
        true ||
        (str(args, "account") === "demo-forgejo" &&
          followUpDemoRepos().includes(str(args, "repo")))),
    worker_sub_agents: demoSubAgentsOn.has(key),
    worker_mcp_servers: demoMcpServers.get(key) ?? [],
    worktree_files: demoWorktreeFiles.get(key) ?? [],
    checkout_files: demoCheckoutList(account, repo),
    forge_language: demoForgeLanguage.get(key) ?? null,
    context_optimization: !demoContextOff.has(key),
  };
}
let supportState: unknown = null;
// The shared prompt cap (#712, #707): one prompt per session, like the Rust core (no 14-day ledger here).
let promptedThisSession = false;

const str = (args: CommandArgs, key: string): string => {
  const value = args[key];
  return typeof value === "string" ? value : "";
};

const strOrNull = (args: CommandArgs, key: string): string | null => {
  const value = str(args, key).trim();
  return value === "" ? null : value;
};

/**
 * The demo's task title (#923), like the core's fallback without an AI: the first line or
 * sentence, cut at a word to 72 characters with an ellipsis.
 */
export function demoTaskTitle(description: string): string {
  const line =
    description
      .split("\n")
      .map((l) =>
        l
          .replace(/[*`]/g, "")
          .replace(/^[\s#>+\-•]+/, "")
          .trim(),
      )
      .find((l) => l !== "") ?? "";
  const sentence = (line.split(/(?<=[.!?])\s|[。！？।]/)[0] ?? "").replace(/[.。]+$/, "").trim();
  if (sentence === "") return "New task";
  const chars = Array.from(sentence);
  if (chars.length <= 72) return sentence;
  const head = chars.slice(0, 71).join("");
  const space = head.lastIndexOf(" ");
  const cut = space >= 36 ? head.slice(0, space) : head;
  return `${cut.replace(/[\s,;:\-–]+$/, "")}…`;
}

/** Stored demo state of the `index`th repo of `account`, as `repo_states` answers it. */
function demoRepoState(account: string, repo: string, index: number) {
  return (
    demoStates.get(stateKey(account, repo)) ??
    (demoFresh() ? "observed" : index % 3 === 0 ? "active" : "observed")
  );
}

/** Repos with the autopilot on, as the core sends them (#897); `null` when every repo counts. */
function demoAutopilot(account: string): string[] | null {
  if (settings.app_mode !== "orchestrator" || settings.asked_all_repos === true) return null;
  if (demoNeedsYouReport()) return [];
  return REPOS.filter((r) => r.account === account)
    .filter((r, i) => demoRepoState(account, r.fullName, i) === "active")
    .map((r) => r.fullName);
}

/** `snap` with its autopilot repos, as the core's snapshot event carries them. */
function scoped(snap: SnapshotEvent): SnapshotEvent {
  const deleted = deletedOnForge.get(snap.account) ?? [];
  const created = createdOnForge.get(snap.account) ?? [];
  const repos =
    snap.repos === null
      ? null
      : [...snap.repos, ...created].filter((name) => !deleted.includes(name));
  // Snoozed questions of the account, earliest wake-up first, as the core lists them (#1065).
  const snoozed = [...snoozedDemo.values()]
    .filter((held) => held.snap.account === snap.account)
    .map((held) => ({ ...held.entry, until: held.until }))
    .sort((a, b) => a.until - b.until);
  return {
    ...snap,
    repos,
    autopilot: demoAutopilot(snap.account),
    ...(snoozed.length > 0 ? { snoozed } : {}),
  };
}

/** Counts and snapshots again after a switch that changes what counts (#897), as the core does. */
function demoRepublish() {
  emit("counts", demoCounts());
  for (const snap of snaps) emit("snapshot", scoped(snap));
}

/** What counts (#897): the questions of repos with the autopilot on, or all. */
function countedQuestions(): SnapshotEvent["questions"] {
  return snaps.flatMap((s) => {
    const repos = demoAutopilot(s.account);
    return repos === null ? s.questions : s.questions.filter((e) => repos.includes(e.repo));
  });
}

function newComment(body: string): Comment {
  return {
    id: Date.now(),
    author: "alex",
    body,
    created_at: new Date().toISOString(),
    html_url: "https://forgejo.demo.test/demo#comment",
  };
}

function removeQuestion(repo: string, number: number): void {
  for (const snap of snaps) {
    const index = snap.questions.findIndex((e) => e.repo === repo && e.number === number);
    if (index >= 0) (snap.questions as unknown[]).splice(index, 1);
  }
}

interface Snoozed {
  snap: SnapshotEvent;
  entry: SnapshotEvent["questions"][number];
  /** Wake-up time, unix seconds. */
  until: number;
  timer: ReturnType<typeof setTimeout>;
}
const snoozedDemo = new Map<string, Snoozed>();

/**
 * Counts as the core's `account_counts`: tasks (no question block) and approvals of foreign
 * contributions apart (#705).
 */
function demoCounts() {
  const all = countedQuestions();
  const approvals = all.filter((e) => e.blocks.at(-1)?.id.startsWith("intake-approval-")).length;
  const tasks = all.filter((e) => e.blocks.length === 0).length;
  return {
    questions: all.length - approvals - tasks,
    tasks,
    approvals,
    total: all.length,
    unseen: 0,
  };
}

/** Ticks item `index` of a demo task: rewrites its box in the body, as the core does. */
function tickDemoItem(repo: string, number: number, index: number, checked: boolean) {
  for (const snap of snaps) {
    const at = snap.questions.findIndex((e) => e.repo === repo && e.number === number);
    const entry = snap.questions[at];
    if (entry === undefined) continue;
    let seen = -1;
    const body = entry.body
      .split("\n")
      .map((line) => {
        if (demoChecklist(line).length === 0) return line;
        seen += 1;
        return seen === index ? line.replace(/\[[ xX]\]/, checked ? "[x]" : "[ ]") : line;
      })
      .join("\n");
    const next = { ...entry, body, checklist: demoChecklist(body) };
    (snap.questions as unknown[]).splice(at, 1, next);
    emit("snapshot", scoped(snap));
    return next.checklist;
  }
  return [];
}

function publishDemoCounts(snap: SnapshotEvent): void {
  emit("counts", demoCounts());
  emit("snapshot", scoped(snap));
}

/** Puts a snoozed demo question back into its list. */
function wakeDemo(id: string): void {
  const held = snoozedDemo.get(id);
  if (!held) return;
  clearTimeout(held.timer);
  snoozedDemo.delete(id);
  (held.snap.questions as unknown[]).push(held.entry);
  publishDemoCounts(held.snap);
}

const STAGGER_STEP = staggerStep((globalThis.location as Location | undefined)?.search ?? "");
/** `?stagger`: the forges answer slowly, account by account and repo by repo (#940). */
const stagger =
  STAGGER_STEP === null
    ? null
    : createStagger(
        STAGGER_STEP,
        ACCOUNTS.map((a) => a.id),
        {
          emit,
          snapshot: (account) => {
            const snap = snaps.find((s) => s.account === account);
            return snap === undefined ? undefined : scoped(snap);
          },
          counts: () => demoCounts(),
        },
        staggerTrouble((globalThis.location as Location | undefined)?.search ?? ""),
      );

/** `?stagger`: the background services start like after an update, for the start dialog (#1421). */
const STAGGER_OPENED = Date.now();
const startServices = () =>
  STAGGER_STEP === null
    ? null
    : demoStart(
        STAGGER_OPENED,
        Date.now() - STAGGER_OPENED,
        STAGGER_STEP,
        staggerTrouble((globalThis.location as Location | undefined)?.search ?? ""),
      );

/**
 * The services' last day for the status page: the classifier polls every minute, the dispatcher
 * starts a few workers an hour in the working hours and refused two starts; one network error
 * five hours ago. Fixed per hour, so a reload shows the same day.
 */
function demoServiceHistory(): ServiceHistory {
  const now = Math.floor(Date.now() / 1000);
  const current = Math.floor(now / 3600);
  const zero: HourCounts = {
    polls: 0,
    starts: 0,
    delivered: 0,
    refused: 0,
    errors: 0,
    restarts: 0,
  };
  const hours = (at: (ago: number, hour: number) => Partial<HourCounts>) =>
    Array.from({ length: 24 }, (_, index) => {
      const ago = 23 - index;
      return { ...zero, ...at(ago, (current - ago) % 24) };
    });
  return {
    first_hour: current - 23,
    classifier: {
      since: now - 26 * 3600,
      hours: hours((ago) => ({
        polls: 60,
        errors: ago === 5 ? 1 : 0,
        restarts: ago === 23 ? 1 : 0,
      })),
    },
    dispatcher: {
      since: now - 26 * 3600,
      hours: hours((ago, hour) => ({
        starts: hour >= 7 && hour <= 22 ? 2 + (hour % 3) : 0,
        delivered: hour >= 7 && hour <= 22 ? 1 : 0,
        refused: ago === 3 || ago === 9 ? 1 : 0,
        restarts: ago === 23 ? 1 : 0,
      })),
    },
  };
}

/** The dispatcher's status, with the worker machines and the first round of a slow start. */
function demoStartStatus(): DispatcherStatusReply {
  const reply = demoStatus();
  const start = startServices();
  if (start === null || reply.status === null) return reply;
  return {
    ...reply,
    status: {
      ...reply.status,
      machines: start.machines,
      ...(start.lastRound === undefined ? {} : { last_round: start.lastRound }),
    },
  };
}

const syncStatus = (account: string) =>
  stagger?.status(account) ?? {
    account,
    running: false,
    neverSynced: false,
    lastSuccessAt: Date.now() - 60_000,
    lastError: null,
  };

/** The demo's start view (#940): kept for this tab, shown again only with `?stagger`. */
const START_VIEW_KEY = "gitoodo-demo-start-view";

function demoLoadStartView(): unknown {
  if (stagger === null) return null;
  try {
    const raw = globalThis.sessionStorage.getItem(START_VIEW_KEY);
    return raw === null ? null : (JSON.parse(raw) as unknown);
  } catch {
    return null;
  }
}

function demoSaveStartView(args: CommandArgs): void {
  const view = args["view"];
  if (typeof view !== "object" || view === null) return;
  try {
    globalThis.sessionStorage.setItem(
      START_VIEW_KEY,
      JSON.stringify({ ...view, savedAt: Date.now() }),
    );
  } catch {
    // A full or blocked storage only costs the next start its first paint.
  }
}

/** Start stages the window measured (#940), kept for the measurement scripts. */
function demoLogStartTimings(args: CommandArgs): void {
  (globalThis as { gitoodoLoggedStartTimings?: unknown }).gitoodoLoggedStartTimings =
    args["timings"];
}

const steered = (action: string) => (args: CommandArgs) => ({
  action,
  target: str(args, "issue") || `${str(args, "account")}/${str(args, "repo")}`,
});

const nothing: Handler = () => undefined;
const empty: Handler = () => [];
const no: Handler = () => false;
/** Same `{ kind, message }` shape as the core's serialized `CmdError`. */
class DemoError extends Error {
  readonly kind = "unsupported";
}
/** A refused worker setup as the core sends it (`CmdError::WorkerSetup`). */
class DemoSetupError extends Error {
  readonly kind = "worker_setup";
  constructor(readonly reason: string) {
    super(reason);
  }
}
// The setup assistant's later steps (#337): what the demo user switched on and wrote, so
// the assistant can be walked to its last step. Lost on reload, like all demo changes.
const demoSetup = {
  active: new Set<string>(),
  agentsMd: new Set<string>(),
};
const demoKey = (args: CommandArgs) => `${str(args, "account")}\n${str(args, "repo")}`;
const demoActivate = (args: CommandArgs) => {
  if (str(args, "repoState") === "active") demoSetup.active.add(demoKey(args));
  else demoSetup.active.delete(demoKey(args));
};

function demoActiveRepos(): ActiveRepo[] {
  return [...demoSetup.active].map((key) => {
    const [account = "", repo = ""] = key.split("\n");
    return {
      account_id: account,
      full_name: repo,
      clone_path: `~/gitoodo/repos/${repo}`,
      // The demo copy panel reports every clone as present.
      clone: { state: "ready" },
      copy_source: "clone_root",
      local_path: null,
    };
  });
}

/** Label preview of a demo repo: legacy names, a fresh repo, or one that is all set (#591). */
function demoLabelPreview(repo: string) {
  const kind = repo.length % 3;
  const used = (names: readonly string[]) =>
    names.map((name) => ({ existing: name, catalog: name, rename: false }));
  if (kind === 0) {
    return {
      mapped: [
        { existing: "prio:1", catalog: "priority:p1", rename: true },
        { existing: "status:bereit", catalog: "ready", rename: true },
        { existing: "an:mensch", catalog: "needs-human", rename: true },
        ...used(["blocked", "in-progress"]),
      ],
      to_create: ["priority:p0", "in-review", "stalled", "needs-clarification"],
      untouched: ["typ:bug"],
    };
  }
  if (kind === 1) {
    return {
      mapped: [],
      to_create: ["ready", "blocked", "in-progress", "in-review", "needs-human", "priority:p1"],
      untouched: ["bug", "enhancement"],
    };
  }
  return {
    mapped: used(["ready", "blocked", "in-progress", "in-review", "needs-human"]),
    to_create: [],
    untouched: [],
  };
}

const unsupported: Handler = () => {
  throw new DemoError("Not available in the browser demo.");
};

/** A refused command as the core sends it: only the error kind, never the input. */
class DemoCmdError extends Error {
  constructor(readonly kind: string) {
    super(kind);
  }
}

/** The core's scope rule per forge (`forge::scopes`), for the demo's replace dialog. */
const DEMO_SCOPE: Readonly<Record<string, { sync: string; work: string }>> = {
  gitea: { sync: "read:issue", work: "write:repository" },
  github: { sync: "repo", work: "workflow" },
  gitlab: { sync: "read_api", work: "api" },
};

/**
 * "Token ersetzen …" in the demo: the pasted text picks the outcome, so every state of the
 * dialog can be seen. `other` belongs to another user, `offline` fails to reach the forge,
 * `readonly` lacks a scope the sync needs, `limited` one for working; anything else is saved. The
 * demo stores nothing.
 */
async function demoReplaceToken(args: CommandArgs): Promise<unknown> {
  const account = ACCOUNTS.find((a) => a.id === str(args, "id"));
  if (account === undefined) throw new DemoCmdError("unknown_account");
  const token = str(args, "token").trim();
  await new Promise((resolve) => setTimeout(resolve, 500));
  if (token === "") throw new DemoCmdError("empty_token");
  if (token === "offline") throw new DemoCmdError("forge_unreachable");
  const scope = DEMO_SCOPE[account.kind] ?? { sync: "repo", work: "repo" };
  const check = (missing: string[], need: "required" | "optional", feature: string) => ({
    login: account.login,
    display_name: null,
    avatar_url: null,
    missing_scopes: missing,
    missing: missing.map((s) => ({ scope: s, need, feature })),
  });
  if (token === "other") return { state: "other_user", login: "sam", expected: account.login };
  if (token === "readonly") {
    return { state: "refused", check: check([scope.sync], "required", "sync") };
  }
  if (token === "limited") {
    const partial = check([scope.work], "optional", "work");
    return args["acceptMissing"] === true
      ? { state: "saved", account, check: partial }
      : { state: "missing_scopes", check: partial };
  }
  return { state: "saved", account, check: check([], "optional", "work") };
}

/** The core's rights table (`forge::rights`), for the token wizard and the repo check (#567). */
function demoRights(forge: string, mode: string): RightNeed[] {
  const rights: RightName[] =
    mode === "direct"
      ? ["push", "issues"]
      : ["push", "merge", "repo_settings", "labels", "issues", "statuses"];
  // As in the core: creating and deleting repositories is optional, GitLab's `api` covers it.
  const optional: RightName[] =
    mode === "orchestrator" && forge !== "gitlab" ? ["manage_repos"] : [];
  const scopes = (right: RightName): string[] => {
    if (right === "manage_repos") {
      return forge === "github" ? ["delete_repo"] : ["write:organization"];
    }
    if (forge === "github") return right === "statuses" ? ["repo", "repo:status"] : ["repo"];
    if (forge === "gitlab") return ["api"];
    return right === "labels" || right === "issues" ? ["write:issue"] : ["write:repository"];
  };
  const fine: Record<RightName, string[]> = {
    push: ["Contents: Read and write"],
    merge: ["Contents: Read and write", "Pull requests: Read and write"],
    repo_settings: ["Administration: Read and write"],
    labels: ["Issues: Read and write", "Pull requests: Read and write"],
    issues: ["Issues: Read and write"],
    statuses: ["Commit statuses: Read and write"],
    manage_repos: ["Administration: Read and write"],
  };
  return [...rights, ...optional].map((right) => ({
    right,
    key: `rights.${right}`,
    scopes: scopes(right),
    permissions: forge === "github" ? fine[right] : [],
    role: right === "repo_settings" || right === "manage_repos" ? "admin" : "write",
    optional: optional.includes(right),
  }));
}

/** This machine and the `host:` labels that name no host, for Settings › Hosts (#750). */
const demoLocal = { name: "mac", aliases: [] as string[], max_workers: null as number | null };
/** The demo satellites' "workers at once" (#967), by name; absent = automatic. */
const demoMaxWorkers = new Map<string, number>();
/** The demo satellites' switched-off agents (#957), by name. */
const demoAgentsOff = new Map<string, string[]>();
/** Machines made test machines in the demo (`host_role_set`, `remote_connect`). */
const demoTestMachines = new Set<string>();
/** Makes a demo machine a worker or test machine; a new test machine's default desktop use becomes "any time". */
const demoSetRole = (name: string, role: unknown) => {
  if (role === "test") {
    demoTestMachines.add(name);
    const use = demoDesktopUse(name);
    if (use.mode === "when_idle" && use.idle_seconds === 120) {
      demoSetDesktopUse({ name, desktop: { mode: "always" } });
    }
  } else {
    demoTestMachines.delete(name);
  }
  return {
    role: demoTestMachines.has(name) ? "test" : "worker",
    desktop_use: demoDesktopUse(name),
  };
};
/** Satellites the "add machine" assistant saved in the demo, with their SSH target. */
const demoAdded = new Map<string, string>([["ubu", "dev@ubu.local"]]);
/** The demo satellites' stored ssh ports (#2550), by name; absent = the ssh config's. */
const demoPorts = new Map<string, number>();
/** The demo satellites' former names (#2551), by name. */
const demoAliases = new Map<string, string[]>();
/** Open demo issues per `host:` label value that names a machine by a former name. */
const demoAliasIssues = new Map<string, number>();
/** The demo assistant's machine (#957, #958): Windows, two agents ready, one not installed. */
const demoRemoteReport = () => ({
  os: "Windows x86_64",
  shell: "powershell",
  cores: 8,
  git: true,
  agents: [
    {
      agent: "claude",
      installed: true,
      login: "yes",
      version: "2.1.319 (Claude Code)",
      ready: true,
    },
    { agent: "codex", installed: true, login: "yes", version: "codex-cli 0.162.1", ready: true },
    { agent: "gemini", installed: false, login: "no", version: null, ready: false },
  ],
  missing: [],
});
/** The last agent check per demo satellite (#957): `ubu` (Linux) was checked two days ago. */
const demoChecks = new Map<string, { agents: unknown[]; checked_at: number }>([
  [
    "ubu",
    {
      agents: [
        { agent: "claude", installed: true, login: "yes", version: "2.1.300", ready: true },
        {
          agent: "codex",
          installed: true,
          login: "no",
          version: "codex-cli 0.160.0",
          ready: false,
        },
        { agent: "gemini", installed: true, login: "yes", version: "0.41.0", ready: true },
      ],
      checked_at: Math.floor(Date.now() / 1000) - 2 * 86_400,
    },
  ],
]);
const demoHostEntry = (name: string, ssh: string) => ({
  name,
  ssh,
  port: demoPorts.get(name) ?? null,
  aliases: demoAliases.get(name) ?? [],
  max_workers: demoMaxWorkers.get(name) ?? null,
  agents_off: demoAgentsOff.get(name) ?? [],
  checked: demoChecks.get(name) ?? null,
  desktop: demoDesktopRecord(name),
  desktop_use: demoDesktopUse(name),
  role: demoTestMachines.has(name) ? "test" : "worker",
});
let demoLabels = [
  { label: "host:studio", host: "studio", count: 3, repos: ["demo-org/app", "demo-org/site"] },
  { label: "host:build-box", host: "build-box", count: 1, repos: ["demo-org/app"] },
];
const demoLocalReply = () => ({
  ...demoLocal,
  aliases: [...demoLocal.aliases],
  os: "macos",
  auto_workers: 4,
  desktop_use: demoDesktopUse("local"),
});
const demoForget = (host: string) => {
  demoLabels = demoLabels.filter((l) => l.host !== host.toLowerCase());
};
/**
 * Worker accounts (#764): Forgejo still acts as the user (so the one-time hint shows), GitHub
 * acts as a connected worker account. Choices hold until the page reloads.
 */
const DEMO_BOT = { id: "demo-github-bot", label: "Gitoodo worker (github)", login: "alex-worker" };
const workerChoice = new Map<string, string | null>([["https://github.demo.test", DEMO_BOT.id]]);
let workerHint = true;
/** Worker accounts the demo's automatic setup created, per host. */
const createdWorkers = new Map<string, { id: string; label: string; login: string }>();
function workerOverview(): unknown {
  const hosts = ACCOUNTS.map((account) => {
    const host = account.base_url;
    const me = { id: account.id, label: account.label, login: account.login };
    const created = createdWorkers.get(host);
    const candidates =
      account.kind === "github" ? [me, DEMO_BOT] : created === undefined ? [me] : [me, created];
    const chosen = workerChoice.get(host) ?? null;
    const acting = candidates.find((c) => c.id === chosen) ?? me;
    return {
      host,
      base_url: host,
      kind: account.kind,
      people: [me],
      repos: REPOS.filter((r) => r.account === account.id).map((r) => r.fullName),
      acting,
      personal: acting.id === me.id,
      candidates,
    };
  });
  return { hosts, hint: workerHint && hosts.some((h) => h.personal) };
}
/**
 * The automatic setup (#764): Forgejo's demo account is an admin, GitLab's is not.
 * `?workerPlan=elevate`: Forgejo's admin token lacks the admin scope (the password card);
 * `?workerPlan=member`: no administrator there (the guide). `?workerOtp=1`: the password
 * confirmation asks for a one-time code first.
 */
function demoWorkerPlan(): "auto" | "elevate" | "member" {
  const asked = new URLSearchParams(globalThis.location.search).get("workerPlan");
  return asked === "elevate" || asked === "member" ? asked : "auto";
}
function demoCreatePlan(args: CommandArgs): unknown {
  const host = str(args, "host");
  const account = ACCOUNTS.find((a) => a.base_url === host) ?? ACCOUNTS[0];
  const kind = account?.kind ?? "gitea";
  const login = account?.login ?? "alex";
  return {
    host,
    kind,
    admin: login,
    admin_id: account?.id ?? "demo-forgejo",
    unavailable:
      kind === "github"
        ? "forge"
        : kind === "gitlab" || demoWorkerPlan() === "member"
          ? "not_admin"
          : demoWorkerPlan() === "elevate"
            ? "no_admin_scope"
            : null,
    login: "gitoodo-worker",
    email: `${login}+gitoodo@example.org`,
    repos: REPOS.filter((r) => r.account === account?.id).map((r) => r.fullName),
    scopes: kind === "gitlab" ? ["api"] : ["read:user", "write:repository", "write:issue"],
  };
}
function demoCreateStep(args: CommandArgs): unknown {
  const host = str(args, "host");
  const step = str(args, "step");
  const account = ACCOUNTS.find((a) => a.base_url === host);
  const repos = REPOS.filter((r) => r.account === account?.id).map((r) => r.fullName);
  if (step === "token") {
    const created = {
      id: `demo-worker-${host}`,
      label: str(args, "label"),
      login: str(args, "login"),
    };
    createdWorkers.set(host, created);
    workerChoice.set(host, created.id);
    workerHint = false;
  }
  const results =
    step === "access"
      ? repos.map((repo) => ({ repo, status: "done", detail: "write" }))
      : step === "merge"
        ? repos.map((repo, i) => ({
            repo,
            status: i === 0 ? "done" : "unchanged",
            detail: i === 0 ? "merge" : null,
          }))
        : [];
  return {
    repos: results,
    created: step === "user",
    overview: step === "token" ? workerOverview() : null,
  };
}
const DEMO_STEPS = ["user", "access", "merge", "token"] as const;
/** One demo run (#764): every step from `from` on, each reported; a wrong password or a missing
 * one-time code is refused before any step, like the core does. */
async function demoCreateRun(
  args: CommandArgs,
  onEvent: (event: unknown) => void,
): Promise<unknown> {
  const elevation = args["elevation"] as {
    kind: string;
    password?: string;
    otp?: string | null;
  } | null;
  if (elevation?.kind === "password") {
    if (elevation.password === "wrong") {
      throw new DemoSetupError("wrong_password");
    }
    const otpWanted = new URLSearchParams(globalThis.location.search).get("workerOtp") === "1";
    if (otpWanted && (elevation.otp ?? null) === null) {
      throw new DemoSetupError("otp_required");
    }
  }
  const from = DEMO_STEPS.indexOf(str(args, "from") as (typeof DEMO_STEPS)[number]);
  let overview: unknown = null;
  for (const step of DEMO_STEPS.slice(Math.max(from, 0))) {
    onEvent({ event: "started", step });
    await new Promise((resolve) => setTimeout(resolve, 400));
    const result = demoCreateStep({ ...args, step }) as { overview: unknown };
    if (result.overview !== null) overview = result.overview;
    onEvent({ event: "finished", step, result });
  }
  return { complete: true, token_left: null, overview };
}
function demoWorkerCheck(args: CommandArgs): unknown {
  const account = str(args, "account");
  const owner = ACCOUNTS.find((a) => a.id === account);
  const repos = REPOS.filter((r) => r.account === (owner?.id ?? "demo-github")).slice(0, 4);
  return {
    login: account === DEMO_BOT.id ? DEMO_BOT.login : (owner?.login ?? "alex"),
    missing_scopes: [],
    repos: repos.map((r, i) => ({
      repo: r.fullName,
      visible: i !== 3,
      missing:
        i === 3
          ? demoRights("github", "orchestrator").filter(
              (n) => n.right !== "repo_settings" && !n.optional,
            )
          : [],
    })),
  };
}

const installedSkills = new Set<string>();
function demoSkillTarget(args: CommandArgs): SkillTarget {
  const target = str(args, "target");
  if (target === "claude" || target === "codex" || target === "shared" || target === "gemini")
    return target;
  throw new DemoError("Unknown skill destination.");
}
function demoSkillId(args: CommandArgs): SkillPackageId {
  const id = str(args, "packageId");
  if (id === "questions") return id;
  throw new DemoError("Unknown skill package.");
}
function demoSkillCatalog(args: CommandArgs): SkillCatalog {
  const target = demoSkillTarget(args);
  const skillsDir = `/demo/.${target === "shared" ? "agents" : target}/skills`;
  return {
    target,
    skills_dir: skillsDir,
    access_required: false,
    packages: (["questions"] as const).map((id) => {
      const name = "gitoodo-questions";
      const installed = installedSkills.has(`${target}:${id}`);
      return {
        id,
        name,
        path: `${skillsDir}/${name}`,
        state: installed ? "current" : "missing",
        managed: installed,
        linked: false,
      };
    }),
  };
}

/** Human control (#568) in the demo: switches in memory, changes announced like the core does. */
/** The first in-review pull request the forge does not merge by itself starts held, so the row shows it. */
const firstHeld = readModel()
  .repos.flatMap((r) =>
    r.issues.flatMap((i) =>
      i.pull === undefined || i.pull.auto_merge
        ? []
        : [`${r.account_id}/${r.full_name}#${String(i.pull.number)}`],
    ),
  )
  .slice(0, 1);
let control: ControlState = {
  paused: false,
  held: firstHeld,
  vetoed: [],
  max_workers: 8,
};
function setControl(next: ControlState): ControlState {
  control = next;
  emit("control-changed", control);
  return control;
}
function demoMergeGate(args: CommandArgs): ControlState {
  const key = `${str(args, "accountId")}/${str(args, "repo")}#${String(args["number"])}`;
  const gate = str(args, "gate");
  const held = control.held.filter((k) => k !== key);
  const vetoed = control.vetoed.filter((k) => k !== key);
  if (gate === "held") held.push(key);
  else if (gate === "vetoed") vetoed.push(key);
  else if (gate !== "open") throw new DemoError("Unknown merge gate.");
  return setControl({ ...control, held, vetoed });
}

/** One entry per command the frontend calls (`src/core/*.ts`); the contract test keeps it complete. */
/** `ask_to_list` of the demo: every account asks its own login unless the user chose another. */
function demoAskTo(): AskTo[] {
  return ACCOUNTS.map((a) => {
    const chosen = settings.ask_to?.[a.id];
    return {
      account_id: a.id,
      login: chosen ?? a.login,
      own: a.login,
      chosen: chosen !== undefined,
      unsure: false,
    };
  });
}

/**
 * Phone access in the demo: off, nothing paired; pairing needs the desktop app. `?phones=2` lists
 * that many paired phones (#1836), so the top bar and the status bar show their paired state.
 */
/** The demo's access on the go (#2127): the switch and the relay the settings name. */
let demoRemote: { enabled: boolean; relay: string | null } = { enabled: true, relay: null };

function demoMobile() {
  const search = typeof location === "undefined" ? "" : location.search;
  const count = Math.min(Math.max(Number(new URLSearchParams(search).get("phones") ?? "0"), 0), 10);
  const devices = Array.from({ length: Number.isFinite(count) ? count : 0 }, (_, i) => ({
    id: `demo-phone-${String(i + 1)}`,
    name: i === 0 ? "iPhone" : `Pixel ${String(i + 6)}`,
    paired_at: 1_790_000_000 + i * 86_400,
    last_seen: 1_790_500_000 + i * 3_600,
    push: i === 0 ? ("apns" as const) : null,
    push_enabled: true,
    push_preview: true,
  }));
  const running = devices.length > 0;
  return {
    running,
    port: running ? 47823 : null,
    urls: running ? ["http://192.168.1.20:47823/"] : [],
    devices,
    pairing: null,
    push_relay: null,
    default_relay: "https://push.gitoodo.com",
    remote: {
      ...demoRemote,
      default_relay: "https://relay.gitoodo.com",
      state: running && demoRemote.enabled ? ("connected" as const) : ("off" as const),
    },
  };
}

const demoInterviewRounds = new Set<number>();

export const handlers: Readonly<Record<string, Handler>> = {
  // Reads of the main views.
  get_settings: () => settings,
  get_worker_model_rules: () => demoWorkerModelRules(settings.ai),
  default_settings: () => defaultSettings(),
  save_settings: (args) => {
    settings = args["settings"] as Settings;
    demoRepublish();
    return settings;
  },
  list_accounts: () => ACCOUNTS,
  ask_to_list: () => demoAskTo(),
  set_ask_to: (args) => {
    const id = str(args, "accountId");
    if (!ACCOUNTS.some((a) => a.id === id)) throw new DemoCmdError("unknown_account");
    const raw = args["login"];
    const login = typeof raw === "string" ? raw.trim().replace(/^@/, "").trim() : "";
    if (/\s/.test(login) || ["human", "x", "user"].includes(login.toLowerCase())) {
      throw new DemoCmdError("invalid_login");
    }
    const own = ACCOUNTS.find((a) => a.id === id)?.login ?? "";
    const reset = login === "" || login.toLowerCase() === own.toLowerCase();
    const next = Object.fromEntries(
      Object.entries(settings.ask_to ?? {}).filter(([account]) => account !== id),
    );
    settings = { ...settings, ask_to: reset ? next : { ...next, [id]: login } };
    return demoAskTo();
  },
  get_snapshots: () => {
    stagger?.start();
    return snaps.map((snap) =>
      stagger === null || stagger.done(snap.account)
        ? scoped(snap)
        : stagger.pending(snap.account, scoped(snap).autopilot ?? null),
    );
  },
  // The demo has no tray and no Dock.
  set_needs_you: nothing,
  get_counts: () =>
    stagger === null || ACCOUNTS.every((a) => stagger.done(a.id))
      ? demoCounts()
      : { questions: 0, tasks: 0, approvals: 0, total: 0, unseen: 0 },
  load_start_view: demoLoadStartView,
  save_start_view: demoSaveStartView,
  log_start_timings: demoLogStartTimings,
  get_unseen: () => ({}),
  get_sync_state: () => ({
    accounts: ACCOUNTS.map((a) => syncStatus(a.id)),
    overall: syncStatus("all"),
  }),
  get_permissions: () => ACCOUNTS.map((a) => ({ account: a.id, missing: [], blocks_sync: false })),
  recheck_permissions: () => null,
  control_get: () => control,
  control_set_paused: (args) => setControl({ ...control, paused: args["paused"] === true }),
  control_set_merge_gate: demoMergeGate,
  activity_forge_writes: () => forgeWrites(),
  // Triage checks an issue, two more wait and the older issues are half done (#1471).
  triage_status: demoTriageStatus,
  // The demo dispatcher cleaned up a minute ago (#771): it removed what nothing would miss and
  // left orphan folders with files saved nowhere and an ended worker's unsaved commits, which it
  // saves within the hour (one folded line on the status page, #1812), and one that was never a
  // git folder, which stays with its reason; it saved one leftover by itself earlier (#873).
  hygiene_status: () => ({
    checked_at: Math.floor(Date.now() / 1000) - 60,
    removed: 2,
    remote_deleted: 0,
    leftovers: [
      {
        id: "~/.gitoodo/worktrees/delta-web/31",
        host: "local",
        repo: "delta-web",
        number: 31,
        path: "~/.gitoodo/worktrees/delta-web/31",
        checkout: "~/.gitoodo/clones/delta-web",
        reason: "orphan",
        commits: 0,
        dirty: false,
        since: Math.floor(Date.now() / 1000) - 20 * 60,
        can_backup: true,
        bytes: 1_240_000_000,
        unsaved_files: 3,
      },
      {
        id: "~/.gitoodo/worktrees/atlas-api/18",
        host: "local",
        repo: "atlas-api",
        number: 18,
        path: "~/.gitoodo/worktrees/atlas-api/18",
        checkout: "~/.gitoodo/clones/atlas-api",
        branch: "gitoodo/18-retry-backoff",
        reason: "unsaved",
        commits: 2,
        dirty: true,
        since: Math.floor(Date.now() / 1000) - 35 * 60,
        can_backup: true,
        bytes: 4_200_000,
      },
      {
        id: "~/.gitoodo/worktrees/quartz-docs/9",
        host: "local",
        repo: "quartz-docs",
        number: 9,
        path: "~/.gitoodo/worktrees/quartz-docs/9",
        checkout: "~/.gitoodo/clones/quartz-docs",
        reason: "orphan",
        commits: 0,
        dirty: false,
        since: Math.floor(Date.now() / 1000) - 5 * 60,
        can_backup: true,
        bytes: 96_000,
        unsaved_files: 2,
      },
      {
        id: "~/.gitoodo/worktrees/delta-web/27",
        host: "local",
        repo: "delta-web",
        number: 27,
        path: "~/.gitoodo/worktrees/delta-web/27",
        checkout: "~/.gitoodo/worktrees/delta-web/27",
        reason: "orphan",
        commits: 0,
        dirty: false,
        since: Math.floor(Date.now() / 1000) - 2 * 86_400,
        can_backup: false,
        blocked: "not_git",
        bytes: 18_400,
        unsaved_files: 1,
      },
    ],
    disk: null,
    errors: [],
    saved: [
      {
        issue: "homelab/delta-web#12",
        branch: "gitoodo-backup/issue-12-20261117-0814",
        at: Math.floor(Date.now() / 1000) - 3 * 3600,
      },
    ],
  }),
  hygiene_request: (args) => {
    if (args["action"] === "build_output" && demoBuildRun(Date.now())?.finished_at !== 0) {
      demoBuildAsked = Date.now();
    }
    return null;
  },
  // Settings › Storage (#971): two agents keep data of the runs still open; earlier rounds
  // removed what finished runs left behind.
  storage_overview: () => {
    const now = Math.floor(Date.now() / 1000);
    return {
      measured_at: now - 60,
      agents: [
        {
          agent: "claude_code",
          runs: 3,
          bytes: 48_600_000,
          last: { at: now - 2 * 3600, items: 14, bytes: 97_100_000 },
        },
        { agent: "codex", runs: 1, bytes: 2_300_000, last: null },
        { agent: "gemini", runs: 0, bytes: 0, last: null },
      ],
      build_output: { at: now - 3 * 86_400, items: 6, bytes: 1_840_000_000 },
      build_run: demoAutoRun(now) ?? demoBuildRun(Date.now()),
      disk: demoDiskUsage(now - 60),
      copies: demoCopies(now),
      auto: demoAutoClean(now),
      budget: demoRoom(demoDiskUsage(now - 60).free_bytes),
    };
  },
  autoclean_act: (args) => {
    const id = str(args, "id");
    if (id === "repo_build") {
      // A second click while it waits or runs adds nothing, as in the service.
      const state = demoRepoJob(Date.now()).state;
      if (state !== "queued" && state !== "running") demoRepoAskedAt = Date.now();
      return null;
    }
    demoCleanupDone.add(id);
    return null;
  },
  autoclean_safe_worktrees: () => demoSafeWorktrees,
  autoclean_set_safe_worktrees: (args) => {
    demoSafeWorktrees = args["on"] === true;
    return null;
  },
  autoclean_repo_build_when_short: () => demoRepoBuildWhenShort,
  autoclean_set_repo_build_when_short: (args) => {
    demoRepoBuildWhenShort = args["on"] === true;
    return null;
  },
  autoclean_reveal: nothing,
  // How far the classifier's first pass is: with `?stagger` it reads the repositories one by
  // one against the total it planned, then stores its picture (#1421).
  classifier_pass: (args) =>
    STAGGER_STEP === null
      ? {}
      : demoPassProgress(
          (releaseHandlers["orchestrator_read_model"]?.(args) as ReturnType<typeof readModel>).repos
            .length,
          Date.now() - STAGGER_OPENED,
          STAGGER_STEP,
        ),
  // The demo starts without errors.
  get_startup_errors: () => [],
  // The demo window hears every step of its staggered polls; nothing ran before it.
  get_repo_progress: () => [],
  classifier_poll_now: () => {
    demoPollNow();
    return null;
  },
  classifier_poll_times: () => demoPollTimes(),
  // Read only (#591): some demo repos still carry old German label names, some are empty.
  activation_preview: (args) => demoLabelPreview(str(args, "repo")),
  list_repos: (args) => demoListing(str(args, "id")),
  repo_states: (args) =>
    Object.fromEntries(
      REPOS.filter((r) => r.account === str(args, "account")).map((r, i) => [
        r.fullName,
        demoRepoState(r.account, r.fullName, i),
      ]),
    ),
  repo_rules: () => ({}),
  repo_weights: (args) => {
    const account = str(args, "account");
    const out = new Map<string, RepoWeight>();
    for (const r of REPOS) {
      if (r.account !== account) continue;
      const w = demoRepoWeight(account, r.fullName);
      if (w !== "normal") out.set(r.fullName, w);
    }
    for (const [key, extra] of demoRepoExtra) {
      if (extra.weight === undefined) continue;
      const sep = key.indexOf("\u0000");
      if (sep < 0 || key.slice(0, sep) !== account) continue;
      const repo = key.slice(sep + 1);
      if (extra.weight === "normal") out.delete(repo);
      else out.set(repo, extra.weight);
    }
    return Object.fromEntries(out);
  },
  repo_options: demoRepoOptions,
  forward_candidates: () => ({
    candidates: ["maik", "eva"],
    cap: 10,
    excluded: ["demo-user", "gitoodo-worker"],
  }),
  // An earlier agent account of the demo no longer acts (#943).
  quiet_trusted_authors: (args) =>
    (Array.isArray(args["logins"]) ? (args["logins"] as unknown[]) : []).filter(
      (l): l is string => typeof l === "string" && l.toLowerCase() === "old-agent",
    ),
  forge_candidates: demoCandidates,
  repo_policy: () => ({ score: null, global_score: DEMO_SCORE, required_checks: [] }),
  repo_pr_review: (args) =>
    demoPrReview.get(`${str(args, "account")}/${str(args, "repo")}`) ?? {
      mode: "report",
      level: "standard",
      agent: null,
      model: null,
    },
  issue_comments: (args) => {
    const key = `${str(args, "repo")}#${String(args["number"])}`;
    return posted.get(key) ?? [];
  },
  issue_thread: (args) => {
    const key = `${str(args, "repo")}#${String(args["number"])}`;
    const task = demoTasks.get(key);
    if (task !== undefined)
      return {
        issue: {
          repo: str(args, "repo"),
          number: Number(args["number"]),
          kind: "issue",
          title: task.title,
          body: task.body,
          labels: ["ready"],
          assignees: [],
          author: "demo",
          last_commenter: null,
          comments: posted.get(key)?.length ?? 0,
          open: true,
          updated_at: new Date().toISOString(),
          html_url: `https://forgejo.demo.test/${key.replace("#", "/issues/")}`,
        },
        comments: posted.get(key) ?? [],
      };
    const read = demoThread(
      snaps,
      str(args, "account"),
      str(args, "repo"),
      Number(args["number"]),
      str(args, "kind") === "pull" ? "pull" : "issue",
      posted.get(key) ?? [],
    );
    // A pull request's care labels follow the care controls (#2378).
    return read.issue.kind === "pull"
      ? {
          ...read,
          issue: {
            ...read.issue,
            labels: [
              ...demoPullLabels(
                str(args, "account"),
                str(args, "repo"),
                read.issue.number,
                read.issue.labels,
              ),
            ],
          },
        }
      : read;
  },
  closed_items: (args) => demoClosed(str(args, "repo"), Number(args["page"])),
  done_issues: (args) => demoDone(str(args, "repo"), Number(args["pages"]), Date.now()),
  // The repo's labels are the ones its demo issues carry (#1707: the batch label dialog).
  issue_labels: (args) => {
    const repo = readModel().repos.find(
      (r) => r.account_id === str(args, "account") && r.full_name === str(args, "repo"),
    );
    const names = [...new Set(repo?.issues.flatMap((i) => i.labels) ?? [])].sort();
    const current = repo?.issues.find((i) => i.number === Number(args["number"]))?.labels ?? [];
    return {
      current: [...current],
      available: names.map((name) => ({ name, color: "8b8b8b", status: null })),
    };
  },
  overview_metrics: (args) => {
    const weeks = Array.isArray(args["weeks"]) ? (args["weeks"] as string[]) : [];
    return {
      weeks: weeks.slice(0, -1).map((start, i) => ({ start, closed: 3 + ((i * 5) % 7) })),
      closed: 24,
      medianLeadSecs: 86_400,
    };
  },
  loop_metrics: (args) => {
    const days = Array.isArray(args["days"]) ? (args["days"] as number[]) : [];
    return {
      windows: days.map((d) => {
        const scale = Math.max(1, Math.round(d / 7));
        return {
          days: d,
          answered: 6 * scale,
          medianAnswerSecs: 5_400,
          fromApp: 4 * scale,
          addressees: [{ addressee: "demo", answered: 6 * scale, medianSecs: 5_400 }],
          answerers: [{ repo: "demo/app", answerers: 2 }],
          foreignIssues: 2 * scale,
          foreignReacted: 2 * scale - 1,
          medianFirstReactionSecs: 14_400,
          mergedPulls: 3 * scale,
          closedIssues: 5 * scale,
        };
      }),
      approvals: { waiting: 1, medianAgeSecs: 86_400, oldestAgeSecs: 86_400 },
    };
  },
  // A plausible rhythm: quieter weekends, a busier recent stretch, one day left waiting.
  // Each day's numbers follow from its date, not its place in the list, so the weekly review's
  // own read of last week matches the overview's bars for it (#1388).
  activity_metrics: (args) => {
    const days = Array.isArray(args["days"]) ? (args["days"] as string[]) : [];
    const today = Math.floor(Date.now() / 86_400_000);
    return {
      days: days.map((start) => {
        const date = new Date(start);
        const i = Math.floor((date.getTime() + 43_200_000) / 86_400_000);
        const weekday = date.getDay();
        const rest = weekday === 0 || weekday === 6;
        const wave = (i * 7 + 3) % 5;
        const busy = i > today - 21 ? 1 : 0;
        const mergedPulls = rest ? 0 : ((i * 3) % 4 === 0 ? 2 : (i % 3) % 2) + busy;
        const answered = rest ? (i % 5 === 0 ? 1 : 0) : 1 + (wave % 2) + busy;
        return {
          closedIssues: rest ? (i % 4 === 0 ? 1 : 0) : (wave % 3) + busy,
          mergedPulls,
          answered,
          leftWaiting: i === today - 9 ? 1 : 0,
          // Lead time on days with a merge (#1811): a few hours to two days.
          ...(mergedPulls === 0 ? {} : { medianLeadSecs: 3_600 * (4 + ((i * 5) % 44)) }),
          // Answers within half an hour to a few hours (#1388).
          ...(answered === 0
            ? {}
            : {
                answerSecs: Array.from(
                  { length: answered },
                  (_, k) => 1_800 * (1 + ((i * 3 + k * 5) % 9)),
                ),
              }),
        };
      }),
      answered: 96,
      medianAnswerSecs: 5_400,
      medianLeadWeekSecs: 18 * 3_600,
      progress: { repos: 1, ready: 1, pending: 0, failed: [] },
    };
  },
  // A dispatcher that ran every week: a few minutes' wait now, longer the week before.
  queue_wait_metrics: (args) => {
    const weeks = Array.isArray(args["weeks"]) ? (args["weeks"] as string[]) : [];
    const last = weeks.length - 1;
    return {
      state: "running",
      waits: {
        weeks: weeks.map((start, i) => ({
          start,
          covered: true,
          runs: i === last ? 9 : 14,
          medianSecs: i === last ? 420 : 1_080,
          longestSecs: i === last ? 2_700 : 5_400,
        })),
      },
    };
  },
  // Shaped like a real build, so the status bar and the About page show what users see.
  build_identity: () => ({
    version: "0.0.0-demo",
    commit: "0d3e5f7a9",
    commit_full: "0d3e5f7a9b1c2d4e6f8a0b2c4d6e8f0a1b3c5d7e",
    dirty: false,
    built_at: "2026-11-18T09:41:07Z",
    variant: "direct",
    test_access: false,
    os: "macos",
    arch: "aarch64",
  }),
  build_variant: () => ({ store: false, os: "other" }),
  full_disk_access_status: () => ({
    supported: false,
    app: null,
    classifier: null,
    dispatcher: null,
    needed: false,
  }),
  get_window_mode: () => "detached",
  notification_permission: () => "unknown",
  notification_status: () => "unknown",
  notify_attention: () => undefined,
  take_notification_target: () => {
    const target = pendingTarget;
    pendingTarget = null;
    return target;
  },
  rating_status: () => ({ available: false, declined: true, review_store: null }),
  claim_support_ask: () => {
    if (promptedThisSession) return false;
    promptedThisSession = true;
    return true;
  },
  claim_review: (args) => {
    if (promptedThisSession) return null;
    promptedThisSession = true;
    return args["carryAsk"] === true;
  },
  get_support_state: () => supportState,
  save_support_state: (args) => {
    supportState = args["state"] ?? null;
  },
  get_chat_status: () => ({ configured: false }),
  // The demo has no phone: no answer marks from another client (#1873).
  get_answer_marks: () => [],

  // Writes that change what the demo shows.
  forward_question: (args) => {
    const to = str(args, "to").trim().replace(/^@/, "");
    const comment = newComment(`@${to}`);
    removeQuestion(str(args, "repo"), Number(args["number"]));
    emit("snapshot", snaps[0] && scoped(snaps[0]));
    // The core drops the answered question from the counts at once (#941); the demo too.
    emit("counts", demoCounts());
    return { comment, to, cards: 1, assigned: true };
  },
  answer_question: (args) => {
    // Files get a demo address after the note, like the core links them (#2196).
    const files = Array.isArray(args["files"])
      ? (args["files"] as { id: string; name: string }[])
      : [];
    const links = files.map((f) => `[${f.name}](https://forgejo.demo.test/attachments/${f.id})`);
    const text = [str(args, "freeText"), ...links].filter((part) => part !== "").join("\n");
    const comment = newComment(text || "Answered in the demo.");
    removeQuestion(str(args, "repo"), Number(args["number"]));
    emit("snapshot", snaps[0] && scoped(snaps[0]));
    // The core drops the answered question from the counts at once (#941); the demo too.
    emit("counts", demoCounts());
    return comment;
  },
  post_comment: (args) => {
    const comment = newComment(str(args, "body"));
    const key = `${str(args, "repo")}#${String(args["number"])}`;
    posted.set(key, [...(posted.get(key) ?? []), comment]);
    return comment;
  },
  close_issue: () => null,
  reopen_issue: () => null,
  // Replying to an external reporter (#1853): found in the demo issue's text, posted to memory.
  reply_target: (args) => demoReplyTarget(str(args, "body")),
  reply_context: (args) => {
    const { issue } = demoThread(
      snaps,
      str(args, "account"),
      str(args, "repo"),
      Number(args["number"]),
      "issue",
      [],
    );
    const target = demoReplyTarget(issue.body);
    if (target === null) throw new DemoCmdError("reply");
    return demoReplyContext(target, issue.body);
  },
  reply_draft: async (args) => {
    // The demo has no AI: the live steps a real draft shows, then a fixed draft.
    const draft = typeof args["draft"] === "number" ? args["draft"] : null;
    const steps: readonly InterviewStep[] = [
      { kind: "issue" },
      { kind: "fixes" },
      { kind: "changes", detail: "#9" },
      { kind: "start" },
      { kind: "read", detail: "src/settings.ts" },
      { kind: "write" },
    ];
    for (const step of steps) {
      emit("reply-progress", { draft, step });
      await new Promise((resolve) => setTimeout(resolve, 300));
    }
    return demoReplyDrafted(args["request"] as DraftRequest);
  },
  reply_post: (args) => {
    const done = demoReplyPosted(str(args, "originUrl"));
    const key = `${str(args, "repo")}#${String(args["number"])}`;
    const note = newComment(
      `Replied on the original issue: ${done.url}\n\n<!-- gitoodo:reply -->\n<!-- gitoodo:auto -->`,
    );
    posted.set(key, [...(posted.get(key) ?? []), note]);
    demoSettleReminder(str(args, "account"), str(args, "repo"), Number(args["number"]));
    return done;
  },
  // The e-mail reply and the reminder at the end (#2066): opening the mail program does nothing.
  reply_open_mail: nothing,
  reply_mail_sent: (args) => {
    const key = `${str(args, "repo")}#${String(args["number"])}`;
    const note = newComment(
      "Replied to the reporter by e-mail.\n\n<!-- gitoodo:reply -->\n<!-- gitoodo:auto -->",
    );
    posted.set(key, [...(posted.get(key) ?? []), note]);
    demoSettleReminder(str(args, "account"), str(args, "repo"), Number(args["number"]));
    return null;
  },
  // A reply to any inquiry (#2368): the pasted text read, the research steps live, a fixed draft.
  inquiry_read: (args) => demoInquiryRead(str(args, "input")),
  inquiry_draft: async (args) => {
    const draft = typeof args["draft"] === "number" ? args["draft"] : null;
    const steps: readonly InterviewStep[] = [
      { kind: "profile" },
      { kind: "related", detail: "hotkey, language, space" },
      { kind: "issue" },
      { kind: "fixes" },
      { kind: "plan" },
      { kind: "history" },
      { kind: "start" },
      { kind: "read", detail: "src/hotkeys.ts" },
      { kind: "search", detail: "leading space" },
      { kind: "write" },
    ];
    for (const step of steps) {
      emit("reply-progress", { draft, step });
      await new Promise((resolve) => setTimeout(resolve, 300));
    }
    return demoInquiryDrafted(args["request"] as InquiryRequest);
  },
  inquiry_post: (args) => demoInquiryPosted(str(args, "originUrl")),
  // The translation to read (#2368): canned German for the sample, a marked stand-in otherwise.
  inquiry_translate: async (args) => {
    await new Promise((resolve) => setTimeout(resolve, 700));
    return demoInquiryTranslated(str(args, "text"), str(args, "target"));
  },
  reply_reminders: () => {
    const first = REPOS[0];
    return first === undefined ? [] : demoReplyReminders(first.account, first.fullName);
  },
  reply_dismiss: (args) => {
    demoSettleReminder(str(args, "account"), str(args, "repo"), Number(args["number"]));
    return null;
  },
  set_task_item: (args) =>
    tickDemoItem(
      str(args, "repo"),
      Number(args["number"]),
      Number(args["index"]),
      args["checked"] === true,
    ),
  finish_task: (args) => {
    const remark = str(args, "remark");
    const note = str(args, "note");
    const comment = newComment(
      remark === "" ? note : `${note}\n\n**${str(args, "remarkLabel")}:**\n\n${remark}`,
    );
    removeQuestion(str(args, "repo"), Number(args["number"]));
    for (const snap of snaps) publishDemoCounts(snap);
    return comment;
  },
  mark_seen: nothing,
  snooze_question: (args) => {
    const account = str(args, "account");
    const key = str(args, "key");
    const id = `${account}\u0000${key}`;
    wakeDemo(id);
    for (const snap of snaps) {
      if (snap.account !== account) continue;
      const index = snap.questions.findIndex((e) => `q:${e.repo}#${String(e.number)}` === key);
      const entry = snap.questions[index];
      if (!entry) continue;
      (snap.questions as unknown[]).splice(index, 1);
      const until = Number(args["until"]);
      const wait = Math.max(0, until * 1000 - Date.now());
      const timer = setTimeout(() => {
        wakeDemo(id);
      }, wait);
      snoozedDemo.set(id, { snap, entry, until, timer });
      publishDemoCounts(snap);
    }
    return undefined;
  },
  unsnooze_question: (args) => {
    wakeDemo(`${str(args, "account")}\u0000${str(args, "key")}`);
    return undefined;
  },

  // Dispatcher, agents, hosts, setup: an idle, unconfigured desktop.
  dispatcher_workers: () => {
    // `?workers=fail`: the worker page's error state (#337).
    if (new URLSearchParams(globalThis.location.search).get("workers") === "fail") {
      throw new DemoError("The dispatcher did not answer.");
    }
    return demoWorkers();
  },
  dispatcher_status: () => demoStartStatus(),
  dispatcher_recheck: () => demoStatus(),
  dispatcher_recheck_tools: () => null,
  // This computer's sign-ins for worker machines (#1259): the demo sends none.
  host_login_transfer_set: (args) => args["on"] === true,
  host_login_transfer_now: () => demoStatus(),
  limit_open_pending: () => false,
  service_activity: () => startServices()?.activity ?? { classifier: [], dispatcher: [] },
  // The browser's own languages count (#1121).
  system_languages: () => [],
  service_history: demoServiceHistory,
  // The app's service step (#1421): over at once, unless `?stagger` restarts the services.
  launch_state: () => {
    const start = startServices();
    return (
      start?.launch ?? { started_at: STAGGER_OPENED, done_at: STAGGER_OPENED, restarted_at: null }
    );
  },
  dispatcher_settings: () => demoDispatcherSettings(),
  // `?ai=ready`: an agent is ready, so the AI drafts of the demo can be seen (#1853).
  agent_status: () =>
    new URLSearchParams(globalThis.location.search).get("ai") === "ready"
      ? { state: "available", kind: "claude_code", version: "2.1.300" }
      : { state: "not_installed", kind: "claude_code" },
  agent_list: () => ({ store_build: false, agents: demoWorkerRows(), workers: demoWorkerRows() }),
  hosts_list: () => ({
    supported: true,
    app_version: "0.0.0-demo",
    hosts: [...demoAdded].map(([name, ssh]) => demoHostEntry(name, ssh)),
    local: demoLocalReply(),
    cores_per_worker: 2,
    carry_leaving: demoCarryLeaving(),
  }),
  host_max_workers_set: (args) => {
    const name = str(args, "name");
    const raw = args["max"];
    const max = typeof raw === "number" && raw >= 1 ? raw : null;
    if (name === "local") demoLocal.max_workers = max;
    else if (max === null) demoMaxWorkers.delete(name);
    else demoMaxWorkers.set(name, max);
    return max;
  },
  host_desktop_use_set: demoSetDesktopUse,
  host_role_set: (args) => demoSetRole(str(args, "name"), args["role"]),
  // A machine as CI runner needs ssh and a forge: the demo has no machine to set up.
  host_ci_runner_plan: unsupported,
  host_ci_runner_install: unsupported,
  host_ci_runner_status: unsupported,
  host_ci_runner_remove: unsupported,
  // Taking this computer's setup along: the demo has nothing to carry and saves nothing.
  host_carry_list: () => ({
    files: [],
    git_hooks: [],
    agents: [],
    credentials: [],
    skipped: [],
    programs: [],
  }),
  host_carry_set: () => null,
  host_carry_leaving: () => demoCarryLeaving(),
  host_agents_set: (args) => {
    const raw = args["off"];
    const off = Array.isArray(raw) ? raw.filter((a): a is string => typeof a === "string") : [];
    const stored = [...new Set(off)].sort();
    demoAgentsOff.set(str(args, "name"), stored);
    return stored;
  },
  host_agents_check: (args) => {
    const name = str(args, "name");
    const checked = {
      agents: demoChecks.get(name)?.agents ?? demoRemoteReport().agents,
      checked_at: Math.floor(Date.now() / 1000),
    };
    demoChecks.set(name, checked);
    return checked;
  },
  remote_scan: () => ({
    algorithm: "ssh-ed25519",
    fingerprint: "SHA256:demo0Gitoodo0host0key0fingerprint0only0for0demo",
    state: "unknown",
    alias: null,
    resolved: null,
  }),
  remote_key_test: () => ({ result: "works", message: "" }),
  remote_connect: (args) => {
    const request = args["request"] as {
      name?: unknown;
      host?: unknown;
      user?: unknown;
      role?: unknown;
    };
    const name = typeof request.name === "string" ? request.name : "pc";
    const host = typeof request.host === "string" ? request.host : name;
    const user = typeof request.user === "string" && request.user !== "" ? `${request.user}@` : "";
    demoAdded.set(name, `${user}${host}`);
    if (request.role !== undefined) demoSetRole(name, request.role);
    const report = demoRemoteReport();
    demoChecks.set(name, { agents: report.agents, checked_at: Math.floor(Date.now() / 1000) });
    return report;
  },
  host_version: () => ({
    local: "0.0.0-demo",
    remote: "0.0.0-demo",
    status: "same",
    system: "Windows x86_64",
    source: "release",
    triple: "x86_64-pc-windows-msvc",
    other_build: false,
  }),
  host_rename: (args) => {
    const old = str(args, "name");
    const name = str(args, "newName").trim().toLowerCase();
    if (!/^[a-z0-9][a-z0-9-]{0,31}$/.test(name) || name === "local" || name.endsWith("-")) {
      throw Object.assign(new DemoError(`invalid host name: ${name}`), {
        kind: "host",
        reason: "invalid_name",
      });
    }
    const owner = [...demoAdded.keys()].find(
      (h) => h === name || (demoAliases.get(h) ?? []).includes(name),
    );
    if (owner !== undefined && owner !== old) {
      throw Object.assign(new DemoError(`the remote machine ${owner} is already called ${name}`), {
        kind: "host",
        reason: "duplicate",
      });
    }
    if (name === demoLocal.name || demoLocal.aliases.includes(name)) {
      throw Object.assign(new DemoError(`${name} is this machine's name`), {
        kind: "host",
        reason: "local_name",
      });
    }
    const ssh = demoAdded.get(old);
    if (ssh === undefined || name === old) return name;
    const move = <T>(map: Map<string, T>) => {
      const value = map.get(old);
      map.delete(old);
      if (value !== undefined) map.set(name, value);
    };
    demoAdded.set(name, ssh);
    demoAdded.delete(old);
    for (const map of [demoPorts, demoMaxWorkers, demoAgentsOff, demoChecks]) {
      move(map as Map<string, unknown>);
    }
    const aliases = (demoAliases.get(old) ?? []).filter((a) => a !== name);
    demoAliases.delete(old);
    demoAliases.set(name, [...aliases, old]);
    // The demo's `ubu` issues keep their label: the former name stays until they move.
    if (old === "ubu") demoAliasIssues.set(old, 2);
    return name;
  },
  host_target_set: (args) => {
    const name = str(args, "name");
    const ssh = str(args, "ssh").trim();
    if (ssh === "" || /\s/.test(ssh) || ssh.startsWith("-")) {
      throw Object.assign(new DemoError(`invalid ssh target: ${ssh}`), {
        kind: "host",
        reason: "invalid_target",
      });
    }
    if (ssh.includes("unreachable")) {
      throw Object.assign(new DemoError(`ssh: Could not resolve hostname ${ssh}`), {
        kind: "host",
        reason: "unreachable",
      });
    }
    demoAdded.set(name, ssh);
    const port = args["port"];
    if (typeof port === "number") demoPorts.set(name, port);
    else demoPorts.delete(name);
    return {
      state: "online",
      version: "0.0.0-demo",
      os: "linux",
      cores: 8,
      free_memory_mb: 12288,
      workers: 1,
    };
  },
  host_alias_labels: () =>
    [...demoAliases].flatMap(([host, aliases]) =>
      aliases.flatMap((alias) => {
        const count = demoAliasIssues.get(alias) ?? 0;
        return count === 0
          ? []
          : [{ label: `host:${alias}`, alias, host, count, repos: ["demo-org/app"] }];
      }),
    ),
  host_alias_relabel: (args) => {
    const alias = str(args, "label").replace(/^host:/, "");
    const count = demoAliasIssues.get(alias) ?? 0;
    demoAliasIssues.delete(alias);
    for (const [host, aliases] of demoAliases) {
      demoAliases.set(
        host,
        aliases.filter((a) => a !== alias),
      );
    }
    return { removed: count, failed: [] };
  },
  host_labels_scan: () => demoLabels.filter((l) => !demoLocal.aliases.includes(l.host)),
  local_host_rename: (args) => {
    const name = str(args, "name").trim().toLowerCase();
    if (!/^[a-z0-9][a-z0-9-]{0,31}$/.test(name) || name === "local") {
      throw Object.assign(new DemoError(`invalid host name: ${name}`), {
        kind: "host",
        reason: "invalid_name",
      });
    }
    if (name === "ubu") {
      throw Object.assign(new DemoError(`host ${name} already exists`), {
        kind: "host",
        reason: "duplicate",
      });
    }
    demoLocal.name = name;
    demoForget(name);
    return demoLocalReply();
  },
  local_host_alias_add: (args) => {
    const alias = str(args, "alias").trim().toLowerCase();
    if (!demoLocal.aliases.includes(alias)) demoLocal.aliases.push(alias);
    demoForget(alias);
    return demoLocalReply();
  },
  local_host_alias_remove: (args) => {
    demoLocal.aliases = demoLocal.aliases.filter((a) => a !== str(args, "alias"));
    return demoLocalReply();
  },
  host_label_remove: (args) => {
    const hit = demoLabels.find((l) => l.label === str(args, "label"));
    demoLabels = demoLabels.filter((l) => l !== hit);
    return { removed: hit?.count ?? 0, failed: [] };
  },
  hosts_wake: unsupported,
  host_probe: () => ({
    state: "online",
    version: "0.0.0-demo",
    os: "linux",
    cores: 8,
    free_memory_mb: 12288,
    workers: 1,
  }),
  ad_hoc_build: () => false,
  claude_login: empty,
  agent_login: empty,
  open_login_items: empty,
  setup_status: (): SetupStatus =>
    demoLoginItemsWait()
      ? loginItemsWaitStatus()
      : demoNeedsYouReport()
        ? {
            ...loginItemsWaitStatus(),
            dispatcher_running: true,
            login_items_approval: false,
            token_access: [{ account: "demo-forgejo", access: "needsPrompt" }],
          }
        : {
            cli: null,
            service: "unsupported",
            classifier: null,
            active_repos: demoActiveRepos(),
            ready_label: "status/open",
            dispatcher_supported: false,
            services_supported: false,
            dispatcher_service: "unsupported",
            dispatcher_running: false,
            installed_cli: null,
            app_version: "0.0.0-demo",
            installed_cli_version: null,
            version_state: "unknown",
            token_access: [],
            login_items_approval: false,
          },

  // Unmapped reads: harmless empty answers.
  accounts_needing_token: empty,
  discovery_known: empty,
  delete_leftover_labels: empty,
  leftover_label_usage: empty,
  token_rights_required: (args) => demoRights(str(args, "forge"), str(args, "mode")),
  // The demo token is an ordinary member: it may not change repository settings.
  worker_accounts: () => workerOverview(),
  set_worker_account: (args) => {
    const account = args["account"];
    workerChoice.set(str(args, "host"), typeof account === "string" ? account : null);
    workerHint = false;
    return workerOverview();
  },
  dismiss_worker_hint: () => {
    workerHint = false;
  },
  // The demo computer keeps no other git login.
  worker_stored_git_login: () => null,
  check_worker_account: demoWorkerCheck,
  worker_create_plan: demoCreatePlan,
  worker_create_review: () => ({ login: "free", connected: false }),
  worker_create_run: (args) => demoCreateRun(args, () => undefined),
  // Switching the autopilot on sets the repo up: `?prepare=no_admin` shows the way out when the
  // own account may not give access; otherwise the worker gets access and three labels follow.
  prepare_repo: () => {
    const login = DEMO_BOT.login;
    if (demoPrepare() === "no_admin")
      return { access: { kind: "no_admin", login }, labels: { kind: "present" } };
    return { access: { kind: "granted", login }, labels: { kind: "created", count: 3 } };
  },
  grant_worker_access: (args) => {
    if (typeof args["repo"] === "string") {
      if (demoPrepare() === "no_admin")
        return { repos: [{ repo: args["repo"], status: "manual", detail: "no_admin" }] };
      demoAccessGranted = true;
      return { repos: [{ repo: args["repo"], status: "done", detail: "write" }] };
    }
    const owner = ACCOUNTS.find((a) => a.id === str(args, "account"));
    const repos = REPOS.filter((r) => r.account === (owner?.id ?? "demo-github")).slice(0, 4);
    return {
      repos: repos.map((r) => ({ repo: r.fullName, status: "unchanged", detail: "write" })),
    };
  },
  // One repo shows the rights gap and its fix (#567); the others pass, so the setup assistant can
  // be walked to its last step in the demo (#337).
  repo_rights_check: (args) => ({
    mode: str(args, "mode"),
    missing: str(args, "repo").endsWith("/atlas-api")
      ? demoRights("gitea", str(args, "mode")).filter((n) => n.right === "repo_settings")
      : [],
  }),
  repo_setup_apply: empty,
  migrate_labels: empty,
  setup_install_service: empty,
  setup_service_action: empty,
  // The demo has no background services (no quit question, no services section), except while
  // `?stagger` shows a slow start (#1421).
  service_processes: () => startServices()?.services ?? [],
  quit_app: nothing,
  quit_saved: nothing,
  quit_hold: nothing,
  quit_stay: nothing,
  local_network_hint: no,
  skill_folder_known: no,
  skill_status: no,
  skill_catalog: demoSkillCatalog,
  desktop_status: demoDesktopStatus,
  desktop_install: demoDesktopStatus,
  desktop_access_check: demoDesktopStatus,
  desktop_permission_request: demoDesktopRequest,
  desktop_access_overview: demoDesktopAccessOverview,
  skills_overview: demoSkillsOverview,
  skills_refresh: demoSkillsOverview,
  host_desktop_permissions: demoHostDesktopPermissions,
  install_skill_package: (args) => {
    installedSkills.add(`${demoSkillTarget(args)}:${demoSkillId(args)}`);
  },
  choose_skill_target: () => ({ status: "cancelled" }),
  feedback_diagnostics: () => null,
  settings_backup_time: () => null,
  choose_settings_export_file: () => null,
  choose_settings_import_file: () => null,
  agent_chat_start: () => null,
  agent_parse_draft: () => null,
  agent_session_default_template: () => "",
  agent_session_agents: () => ["claude_code", "codex", "antigravity"],
  agent_session_options: demoSessionOptions,
  own_session_list: (args) => demoOwnSessionList(str(args, "account"), str(args, "repo")),
  own_session_live: demoOwnSessionLive,
  own_session_start: (args) =>
    demoOwnSessionStart(
      str(args, "account"),
      str(args, "repo"),
      args["workspace"] === "worktree" ? "worktree" : "local_copy",
      args["agent"] === "codex" ||
        args["agent"] === "antigravity" ||
        args["agent"] === "gemini" ||
        args["agent"] === "opencode" ||
        args["agent"] === "pi"
        ? args["agent"]
        : "claude_code",
      typeof args["issue"] === "number" ? args["issue"] : null,
    ),
  stall_session_start: (args) =>
    demoStallSessionStart(
      str(args, "account"),
      str(args, "repo"),
      typeof args["number"] === "number" ? args["number"] : 0,
    ),
  own_terminal_start: (args) =>
    demoOwnTerminalStart(
      str(args, "account"),
      str(args, "repo"),
      args["workspace"] === "worktree" ? "worktree" : "local_copy",
    ),
  issue_terminal_start: (args) =>
    demoIssueTerminalStart(
      str(args, "account"),
      str(args, "repo"),
      typeof args["number"] === "number" ? args["number"] : 0,
    ),
  own_session_close: (args) => demoOwnSessionClose(str(args, "id"), args["confirmed"] === true),
  own_session_reconnect: (args) => demoOwnSessionReconnect(str(args, "id")),
  own_session_cleanup: (args) =>
    demoOwnSessionCleanup(str(args, "id"), str(args, "action") as CleanupAction),
  agents_md_section: () => "",
  skill_install_command: () => "",
  suggested_shortcut: () => "",
  resolve_base_url: (args) => str(args, "baseUrl"),
  check_for_updates: () => ({ kind: "upToDate" }),
  // The demo never replaces itself.
  self_update_state: () => ({ supported: false, phase: { kind: "idle" } }),
  install_update: () => ({ kind: "failed", reason: "location" }),
  label_cleanup_access: () => ({ allowed: false, denial: "role", scopes: [] }),
  service_token_access: () => "readable",
  service_token_grant: () => "readable",
  unlock_keychain: () => "available",
  doctor_forges: () => [],

  // Everything that needs the desktop (accounts, files, windows, services) is refused or ignored.
  add_account: unsupported,
  replace_token: demoReplaceToken,
  check_token: unsupported,
  import_settings: unsupported,
  preview_settings_import: unsupported,
  restore_settings_backup: unsupported,
  // The backlog choice of the setup assistant and the repo page (#598), with figures that fit the
  // demo repos, so the demo can turn a repo on (#337).
  adoption_preview: (args) => ({
    open_issues: 14 + (str(args, "repo").length % 9),
    classified: 9,
    ready: 4,
    approval_questions: 2,
    clarification_questions: 1,
    labelled: 6,
    labels_defined: 11,
    milestones_set: 3,
    addressee: "alex",
    per_run: 10,
  }),
  repo_setup_plan: unsupported,
  project_folder_check: unsupported,
  // The new project's suggested folder (#1653), like the core's `<clone folder>/<owner>/<name>`.
  project_folder_suggest: (args) => `~/Projects/${str(args, "repo")}`,
  host_install: unsupported,
  choose_claude_dir: unsupported,
  choose_folder: unsupported,
  setup_create_labels: () => 0,
  apply_finding: (args) => {
    const moved = applyDemoFinding(args);
    demoRepublish();
    return moved;
  },
  change_issue_labels: (args) => args["change"],
  priority_labels: () => DEFAULT_PRIORITY_NAMES,
  set_issue_priority: demoSetPriority,
  // A way out of "Asked of me" (#919): the issue leaves the list, like the forge's labels would.
  resolve_need: (args) => {
    const action = args["action"] as { kind?: string } | undefined;
    const key = `${str(args, "account")}/${str(args, "repo")}#${String(args["number"])}`;
    demoResolved.set(key, action?.kind === "put_back" ? "held" : "ready");
    return { add: [], remove: [] };
  },
  create_issue: (args) => ({
    number: 101,
    html_url: `https://forgejo.demo.test/${str(args, "repo")}/issues/101`,
  }),
  create_task: (args) => {
    const number = DEMO_TASK_FIRST + demoTasks.size;
    const own = typeof args["title"] === "string" ? args["title"].trim() : "";
    const title = own === "" ? demoTaskTitle(str(args, "description")) : own;
    // Files get a demo address in place of `attachment:<id>`, like the core links them (#1459).
    const files = Array.isArray(args["files"]) ? (args["files"] as { id: string }[]) : [];
    // A bug report (#1852) becomes its body as the core writes it, here in English.
    const bug = args["bug"] as BugReport | null | undefined;
    const body = files.reduce(
      (text, f) =>
        text.replaceAll(
          `](attachment:${f.id})`,
          `](https://forgejo.demo.test/attachments/${f.id})`,
        ),
      bug === null || bug === undefined ? str(args, "description") : demoBugBody(bug),
    );
    demoTasks.set(`${str(args, "repo")}#${String(number)}`, { title, body });
    return {
      number,
      html_url: `https://forgejo.demo.test/${str(args, "repo")}/issues/${String(number)}`,
      title,
    };
  },
  sort_bug_report: async (args) => {
    // The demo has no AI: a short pause, then pattern matching.
    await new Promise((resolve) => setTimeout(resolve, 600));
    return demoSortBugReport(str(args, "text"));
  },
  idea_interview_cancel: (args) => {
    if (typeof args["round"] === "number") demoInterviewRounds.delete(args["round"]);
    return null;
  },
  idea_interview_round: async (args) => {
    // The demo has no AI: a few live steps as a real round shows them, then fixed questions.
    const round = typeof args["round"] === "number" ? args["round"] : null;
    if (round !== null) demoInterviewRounds.add(round);
    const finishing = args["finish"] === true;
    const steps: readonly InterviewStep[] = finishing
      ? [{ kind: "start" }, { kind: "think" }, { kind: "write" }]
      : [
          { kind: "profile" },
          { kind: "start" },
          { kind: "think" },
          { kind: "read", detail: "README.md" },
          { kind: "search", detail: "export function" },
          { kind: "web", detail: "best practice onboarding checklist" },
          { kind: "write" },
        ];
    for (const step of steps) {
      if (round !== null && !demoInterviewRounds.has(round)) return null;
      emit("interview-progress", { round, step });
      await new Promise((resolve) => setTimeout(resolve, 450));
    }
    if (round !== null && !demoInterviewRounds.delete(round)) return null;
    const scope = args["scope"] === "product" ? "product" : "feature";
    const turns = Array.isArray(args["turns"]) ? (args["turns"] as InterviewTurn[]) : [];
    const draft = typeof args["draft"] === "string" ? args["draft"] : null;
    const files = Array.isArray(args["files"]) ? (args["files"] as InterviewFile[]) : [];
    return demoInterviewRound(
      scope,
      str(args, "idea"),
      turns,
      args["finish"] === true,
      draft,
      files,
    );
  },
  set_issue_status: unsupported,
  park_worker: steered("park"),
  stop_worker: steered("stop"),
  restart_worker: steered("restart"),
  instruct_worker: steered("instruct"),
  hold_worker: steered("hold"),
  unhold_worker: steered("unhold"),
  cancel_worker: steered("cancel"),
  boost_issue: steered("boost"),
  unboost_issue: steered("unboost"),
  approve_issue: steered("approve"),
  // The demo writes nothing: each pick reads as put back into the queue.
  reset_orphans: (args) =>
    (args["items"] as readonly Record<string, unknown>[]).map((item) => ({
      ...item,
      outcome: "reset",
    })),
  pause_repo: (args) => {
    demoSetState("paused")(args);
    return steered("pause")(args);
  },
  resume_repo: (args) => {
    demoSetState("active")(args);
    return steered("resume")(args);
  },
  save_dispatcher_settings: (args) => {
    demoDispatcherForm = args["form"] as Record<string, unknown>;
    return { outcome: "saved", settings: demoDispatcherSettings() };
  },
  trust_author: (args) => demoTrustAuthor(str(args, "login")),
  untrust_author: (args) => demoUntrustAuthor(str(args, "login")),
  attach_window: nothing,
  onboarding_window: nothing,
  finish_onboarding_window: nothing,
  detach_window: nothing,
  reset_window_size: nothing,
  assistive_tech_active: no,
  set_ui_texts: nothing,
  set_help_menu: nothing,
  set_autostart: nothing,
  set_shortcut: nothing,
  suspend_shortcut: nothing,
  resume_shortcut: nothing,
  get_mobile_status: () => demoMobile(),
  set_mobile_status: nothing,
  start_mobile_pairing: () => {
    throw new DemoError("Not available in the browser demo.");
  },
  cancel_mobile_pairing: () => demoMobile(),
  remove_mobile_device: () => demoMobile(),
  set_mobile_push: () => demoMobile(),
  set_mobile_push_relay: () => demoMobile(),
  set_mobile_remote: (args) => {
    const relay = typeof args["relay"] === "string" ? args["relay"].trim() : "";
    demoRemote = { enabled: args["enabled"] === true, relay: relay === "" ? null : relay };
    return demoMobile();
  },
  set_chat_webhook: nothing,
  clear_chat_webhook: nothing,
  set_repo_state: (args) => {
    const state = str(args, "repoState");
    if (state === "observed" || state === "paused" || state === "active") demoSetState(state)(args);
    demoActivate(args);
    demoRepublish();
  },
  adopt_repo: (args) => {
    const state = str(args, "repoState");
    if (state === "paused" || state === "active") demoSetState(state)(args);
    demoActivate(args);
    demoRepublish();
  },
  set_repo_rule: nothing,
  set_repo_options: (args) => {
    const human = str(args, "human").trim().replace(/^@/, "");
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    demoRepoExtra.set(key, {
      ...(demoRepoExtra.get(key) ?? DEMO_REPO_EXTRA),
      human: human === "" ? null : human,
      releases: args["releases"] !== false,
      label_spec_link: args["labelSpecLink"] === true,
    });
    return { outcome: "saved", options: demoRepoOptions(args) };
  },
  set_repo_weight: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    const weight = args["weight"];
    if (weight !== "high" && weight !== "normal" && weight !== "low")
      throw new Error("Invalid repository weight");
    demoRepoExtra.set(key, {
      ...(demoRepoExtra.get(key) ?? DEMO_REPO_EXTRA),
      weight,
    });
    return demoRepoOptions(args);
  },
  set_repo_merge_method: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    const method = args["method"];
    demoRepoExtra.set(key, {
      ...(demoRepoExtra.get(key) ?? DEMO_REPO_EXTRA),
      merge_method: typeof method === "string" ? method : null,
    });
    return demoRepoOptions(args);
  },
  set_repo_worker_permissions: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    demoGuarded.set(key, args["permissions"] === "guarded" ? "guarded" : "unattended");
    return demoRepoOptions(args);
  },
  set_repo_follow_up_approval: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    demoFollowUpApproval.set(key, args["approve"] === true);
    return demoRepoOptions(args);
  },
  set_repo_triage: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    if (args["on"] === false) demoTriageOff.add(key);
    else demoTriageOff.delete(key);
    return demoRepoOptions(args);
  },
  set_repo_context_optimization: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    if (args["on"] === false) demoContextOff.add(key);
    else demoContextOff.delete(key);
    return demoRepoOptions(args);
  },
  repo_context: (args) => demoRepoContext(args),
  repository_instructions: (args) => {
    const repo = str(args, "repo");
    const account = str(args, "account");
    const branch = demoBranches.get(`${account}/${repo}`)?.integration;
    const sources =
      repo === REPOS[0]?.fullName && account === REPOS[0].account
        ? [
            {
              path: "AGENTS.md",
              text: branch
                ? `Run the contract suite before merging into ${branch}.`
                : "Run the contract suite before merging.",
              local: false,
            },
            { path: ".gitoodo/pr-care.md", text: "Required check: contracts / test", local: false },
          ]
        : [];
    return { sources, unreadable_local: [] };
  },
  request_repo_context: (args) => {
    demoContextRequested.add(`${str(args, "account")}\u0000${str(args, "repo")}`);
    return null;
  },
  accept_context_proposal: (args) => demoDecideProposal(args, true),
  discard_context_proposal: (args) => demoDecideProposal(args, false),
  accept_context_merge: (args) => demoDecideMerge(args, true),
  discard_context_merge: (args) => demoDecideMerge(args, false),
  set_repo_triage_backlog: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    if (args["on"] === false) demoBacklogOff.add(key);
    else demoBacklogOff.delete(key);
    return demoRepoOptions(args);
  },
  set_repo_triage_rules: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    const rules = str(args, "rules").replace(/\r\n?/g, "\n").trim();
    if (Array.from(rules).length > TRIAGE_RULES_MAX) {
      throw new Error("the triage rules are too long");
    }
    if (rules === "") demoTriageRules.delete(key);
    else demoTriageRules.set(key, rules);
    return demoRepoOptions(args);
  },
  set_repo_worker_follow_ups: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    if (args["allowed"] === false) demoFollowUpsOff.add(key);
    else demoFollowUpsOff.delete(key);
    return demoRepoOptions(args);
  },
  set_repo_forge_language: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    const language = FORGE_LANGUAGES.find((l) => l === args["language"]);
    if (language === undefined) demoForgeLanguage.delete(key);
    else demoForgeLanguage.set(key, language);
    return demoRepoOptions(args);
  },
  // The demo has no language detection: "issue" writes in the app language, as the core does with
  // an unclear text.
  forge_locale: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    const chosen = demoForgeLanguage.get(key) ?? settings.forge_language ?? "app";
    if (chosen !== "app" && chosen !== "issue") return chosen;
    return settings.language === "system" ? "en" : settings.language;
  },
  set_repo_worker_sub_agents: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    if (args["allowed"] === true) demoSubAgentsOn.add(key);
    else demoSubAgentsOn.delete(key);
    return demoRepoOptions(args);
  },
  // Checked like the core: letters, digits, `_ - .`, kept once, at most 20.
  set_repo_worker_mcp_servers: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    const raw = Array.isArray(args["servers"]) ? (args["servers"] as unknown[]) : [];
    const names = [
      ...new Set(raw.map((n) => (typeof n === "string" ? n.trim() : "")).filter((n) => n !== "")),
    ];
    const bad = names.find((n) => !/^[A-Za-z0-9_.-]{1,64}$/.test(n));
    if (bad !== undefined || names.length > 20) {
      throw new Error(`invalid answer: ${bad ?? "too many MCP servers"}`);
    }
    if (names.length === 0) demoMcpServers.delete(key);
    else demoMcpServers.set(key, names);
    return demoRepoOptions(args);
  },
  // Checked like the core: paths inside the repository, no glob, `./` and a trailing `/` dropped,
  // kept once, at most 32.
  set_repo_worktree_files: (args) => {
    const key = `${str(args, "account")}\u0000${str(args, "repo")}`;
    const raw = Array.isArray(args["paths"]) ? (args["paths"] as unknown[]) : [];
    const paths = [
      ...new Set(
        raw
          .map((p) => (typeof p === "string" ? p.trim() : ""))
          .filter((p) => p !== "")
          .map((p) => p.replace(/^\.\//, "").replace(/\/+$/, "")),
      ),
    ];
    const bad = paths.find(
      (p) =>
        p === "" ||
        /^[/~$\\-]/.test(p) ||
        /[\s*?[\]{}<>|"':\\#]/.test(p) ||
        p
          .split("/")
          .some(
            (part) => part === "" || part === "." || part === ".." || part.toLowerCase() === ".git",
          ),
    );
    if (bad !== undefined || paths.length > 32) {
      throw new Error(`invalid answer: ${bad ?? "too many paths"}`);
    }
    if (paths.length === 0) demoWorktreeFiles.delete(key);
    else demoWorktreeFiles.set(key, paths);
    return demoRepoOptions(args);
  },
  // The demo has no working copies, so there is nothing to compare the list with.
  repo_worktree_files_missing: () => null,
  repo_worktree_files_suggested: () => null,
  // Checked like the core: the source absolute or `~/…`, nothing climbing out with `..`, the
  // target inside the repository, at most 32.
  set_repo_checkout_files: (args) => {
    const account = str(args, "account");
    const repo = str(args, "repo");
    const raw = Array.isArray(args["files"]) ? (args["files"] as unknown[]) : [];
    const files = raw.map((entry) => {
      const file = (entry ?? {}) as { source?: unknown; target?: unknown };
      return {
        source: typeof file.source === "string" ? file.source.trim() : "",
        target:
          typeof file.target === "string"
            ? file.target
                .trim()
                .replace(/^(\.\/)+/, "")
                .replace(/\/+$/, "")
            : "",
      };
    });
    const climbs = (path: string) => path.split(/[\\/]/).includes("..");
    const bad = files.find(
      (file) =>
        !/^(\/|~\/|[A-Za-z]:[\\/])/.test(file.source) ||
        climbs(file.source) ||
        climbs(file.target) ||
        /^[/~$\\]|^[A-Za-z]:/.test(file.target),
    );
    if (bad !== undefined || files.length > 32) {
      throw new Error(`invalid answer: ${bad?.source ?? "too many checkout files"}`);
    }
    demoCheckoutFiles.set(`${account}\u0000${repo}`, files);
    return demoRepoOptions(args);
  },
  repo_checkout_files_survey: (args) => demoCheckoutSurvey(str(args, "account"), str(args, "repo")),
  set_repo_routes: (args) => {
    const raw = Array.isArray(args["routes"])
      ? (args["routes"] as { label: string; to: string }[])
      : [];
    const routes = raw
      .map((r) => ({ label: r.label.trim(), to: r.to.trim().replace(/^@/, "") }))
      .filter((r) => r.label !== "" || r.to !== "");
    demoRoutes.set(`${str(args, "account")}\u0000${str(args, "repo")}`, routes);
    return { outcome: "saved", routes };
  },
  repo_pr_review_usage: (args) => demoPrReviewOverview(str(args, "account"), str(args, "repo")),
  repo_pr_review_rerun: (args) => {
    demoPrReruns.add(`${str(args, "account")}/${str(args, "repo")}#${String(args["pull"])}`);
    return demoPrReviewOverview(str(args, "account"), str(args, "repo"));
  },
  repo_branches: (args) => ({
    ...(demoBranches.get(`${str(args, "account")}/${str(args, "repo")}`) ?? {
      integration: null,
      release: null,
    }),
    detected: "main",
    target_missing: null,
    release_missing: null,
  }),
  set_repo_branches: (args) => {
    const own = {
      integration: strOrNull(args, "integration"),
      release: strOrNull(args, "release"),
    };
    demoBranches.set(`${str(args, "account")}/${str(args, "repo")}`, own);
    return own;
  },
  set_repo_pr_review: (args) => {
    const review = args["review"] as RepoPrReview;
    demoPrReview.set(`${str(args, "account")}/${str(args, "repo")}`, review);
    return review;
  },
  set_repo_policy: (args) => ({
    score: (args["score"] as typeof DEMO_SCORE | null) ?? null,
    global_score: DEMO_SCORE,
    required_checks: Array.isArray(args["requiredChecks"]) ? args["requiredChecks"] : [],
  }),
  remove_account: nothing,
  rating_decline: nothing,
  set_ui_calm: nothing,
  open_store_review: nothing,
  sync_now: () => {
    demoSync();
    demoPollNow();
  },
  refresh_repo_lists: () => [],
  restart_app: nothing,
  open_url: nothing,
  open_log: nothing,
  reveal_log: nothing,
  feedback_submit: unsupported,
  feedback_status: () => null,
  // The demo takes a picked image as it is (no core to clean it); nothing is ever sent from here.
  feedback_attach_image: (args) => {
    const data = typeof args["data"] === "string" ? args["data"] : "";
    const type = data.startsWith("iVBOR")
      ? "image/png"
      : data.startsWith("/9j/")
        ? "image/jpeg"
        : null;
    return type === null
      ? { kind: "invalid", reason: "format" }
      : {
          kind: "ok",
          attachment: { name: "screenshot.png", type, data },
          size: Math.floor((data.length * 3) / 4),
        };
  },
  feedback_attach_file: () => ({ kind: "invalid", reason: "format" }),
  // The demo has no screen to capture: the dialogs offer paste and pick only.
  screenshot_supported: () => false,
  screenshot_capture: () => ({ kind: "unsupported" }),
  // The page gets drops itself here (`NewTaskDialog`); the shell names no paths.
  dropped_files: () => [],
  dropped_file_read: () => null,
  feedback_pending_attachments: () => [],
  open_system_settings: nothing,
  log_frontend_error: nothing,
  log_link_shared: nothing,
  // The browser demo never records or sends usage statistics (hard stop).
  track_usage: nothing,
  usage_consent: () => null,
  set_usage_consent: nothing,
  usage_language: nothing,
  export_settings: nothing,
  install_skill: nothing,
  remove_skill: nothing,
  repo_files: nothing,
  discovery_cancel: nothing,
  dispatcher_detach: (args) => {
    demoDetach(Number(args["session"]));
  },
  dispatcher_input: (args) => {
    demoInput(Number(args["session"]), String(args["data"]));
  },
  // The demo's agents take no files.
  dispatcher_paste_file: () => false,
  dispatcher_paste_paths: () => false,
  // Streams through `invokeStream`; a plain call (no channel) gets no session.
  dispatcher_attach: () => 0,
  dispatcher_interactive: () => true,
  dispatcher_resize: (args) => {
    demoResize(Number(args["session"]), Number(args["cols"]), Number(args["rows"]));
  },
  agent_chat_send: nothing,
  agent_chat_stop: nothing,
  agent_session_open: nothing,
  orchestrator_chat_send: nothing,
  orchestrator_chat_stop: nothing,
  orchestrator_chat_proposal: nothing,
  orchestrator_chat_proposal_apply: nothing,
  orchestrator_chat_proposal_discard: nothing,
  setup_clone_repo: nothing,
  // Working copies (#755); the repo detail page reads one through `setup_local_copy`.
  ...copiesHandlers,
  ...satelliteFilesHandlers,
  // The prompt library (#1820), in memory.
  ...promptHandlers,
  // The memory page (#2075), in memory.
  ...memoryHandlers,
  // Wake devices (Wake-on-LAN), in memory.
  ...wakeDevicesHandlers,
  ...mergeBlockHandlers,
  ...houseRulesHandlers,
  ...pullCareHandlers((account, repo, number) =>
    snaps
      .find((s) => s.account === account)
      ?.dashboard.find((r) => r.full_name === repo)
      ?.pulls.find((p) => p.number === number),
  ),
  ...promisesHandlers,
  ...approvalPolicyHandlers,
  ...agentSpendHandlers,
  ...agentModelsHandlers,
  // `?needsYou=report`: no refused merge (#919).
  merge_blocks: () => (demoNeedsYouReport() ? [] : mergeBlockHandlers["merge_blocks"]?.({})),
  ...readinessHandlers,
  // Release planning (spec 10): the read model, report and milestones follow the demo's changes.
  ...releaseHandlers,
  // Completing releases, their runs and the release session (rules 9 to 11).
  ...releaseRunHandlers,
  // "Danach: Autopilot anhalten", the default: an active autopilot pauses before the steps run.
  release_complete: (args) => {
    const account = str(args, "account");
    const repo = str(args, "repo");
    const index = REPOS.filter((r) => r.account === account).findIndex((r) => r.fullName === repo);
    const pause =
      str(args, "after") !== "continue" && demoRepoState(account, repo, index) === "active";
    const answer = releaseRunHandlers["release_complete"]?.({ ...args, pause }) as
      { outcome: string } | undefined;
    if (pause && answer?.outcome === "started") {
      demoSetState("paused")(args);
      demoRepublish();
    }
    return answer;
  },
  ...releaseSetupHandlers,
  // The release view of the model, with the repos switched on or paused in this session (#337).
  orchestrator_read_model: (args) => {
    const model = demoModel(
      releaseHandlers["orchestrator_read_model"]?.(args) as ReturnType<typeof readModel>,
    );
    // With `?stagger` the orchestrator answers a moment after the window opened (#940), and the
    // classifier reads the repositories one by one, as after an update (#1421).
    const read =
      STAGGER_STEP === null
        ? model
        : demoPass(model, STAGGER_OPENED, Date.now() - STAGGER_OPENED, STAGGER_STEP);
    return stagger === null || ACCOUNTS.every((a) => stagger.done(a.id))
      ? read
      : stagger.later(read);
  },
  // File browser (#2057): one small working copy per repo in memory.
  ...fileHandlers,
  // Removing repos (removal dialog): switches them off in the demo settings, never deletes.
  ...repoRemoveHandlers(
    () => settings,
    (next) => {
      settings = next;
    },
  ),
  setup_agents_md_status: (args) => (demoSetup.agentsMd.has(demoKey(args)) ? "current" : "missing"),
  setup_write_agents_md: (args) => {
    demoSetup.agentsMd.add(demoKey(args));
  },
  setup_map_labels: nothing,
  setup_set_local_path: nothing,
  setup_start_dispatcher: nothing,
  automations: () => demoAutomations(),
  discovery_search: empty,
  host_remove: nothing,
  orchestrator_chat_start: () => null,
  send_chat_test: unsupported,
};

export const browserPlatform: Platform = {
  name: "browser",
  invoke<T>(command: string, args?: CommandArgs): Promise<T> {
    const handler = handlers[command];
    if (handler === undefined) {
      return Promise.reject(new DemoError(`Unknown command: ${command}`));
    }
    try {
      const result = handler(args ?? {}) as T;
      // The core asks the classifier to poll after each change of the user (docs/startup.md).
      if (CHANGE_COMMANDS.has(command)) demoPollNow();
      return Promise.resolve(result);
    } catch (error) {
      return Promise.reject(error instanceof Error ? error : new DemoError(String(error)));
    }
  },
  invokeStream<T, M>(
    command: string,
    args: CommandArgs,
    _channelArg: string,
    onMessage: (message: M) => void,
  ): Promise<T> {
    if (command === "worker_create_run") {
      return demoCreateRun(args, (event) => {
        onMessage(event as M);
      }) as Promise<T>;
    }
    const releaseStream = releaseStreams[command];
    if (releaseStream !== undefined) {
      return releaseStream(args, (step) => {
        onMessage(step as M);
      }) as Promise<T>;
    }
    if (command === "dispatcher_attach") {
      const id = demoAttach(String(args["issue"]), args["preview"] === true, (message) => {
        onMessage(message as M);
      });
      return Promise.resolve(id as T);
    }
    return browserPlatform.invoke<T>(command, args);
  },
  listen<T>(event: string, handler: (payload: T) => void): Promise<() => void> {
    const set = listeners.get(event) ?? new Set<Listener>();
    const wrapped: Listener = (payload) => {
      handler(payload as T);
    };
    set.add(wrapped);
    listeners.set(event, set);
    return Promise.resolve(() => {
      set.delete(wrapped);
    });
  },
};
