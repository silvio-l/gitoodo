// Help center content (user guide): one entry per topic, in reading order. Pure data plus search, so
// coverage and wording rules are tested without the UI (topics.test.ts).
//
// Keeping it current: a new view, navigation entry or "Wartet auf dich" reason needs a topic here
// (the tests list what is missing). Texts live in src/i18n/guide.ts; a UI label inside a text is a
// `{name}` placeholder filled from the app's own key (`ui`), so a renamed label can never go stale
// in the guide. Terms and labels quote the app's keys directly for the same reason.
//
// Modes: a topic or block marked `mode` shows only in that app mode (topicsFor), so direct mode never
// explains the chat, the autopilot or the workers it does not have.

import type { MessageKey } from "../../i18n";
import type { TabView } from "../../state/router";
import type { AttentionKind } from "../overview/overviewModel";

export type HelpTopicId =
  | "intro"
  | "daily"
  | "overview"
  | "waiting"
  | "questions"
  | "board"
  | "chat"
  | "repos"
  | "status"
  | "labels"
  | "services"
  | "merge"
  | "releases"
  | "settings"
  | "troubleshooting";

/** UI labels a text fills in by placeholder name. */
type Ui = Readonly<Record<string, MessageKey>>;

/** One line of text, with the UI labels it names. */
export interface HelpLine {
  readonly text: MessageKey;
  readonly ui?: Ui;
}

/** The app mode a topic or block belongs to; without one it shows in both modes. */
type HelpMode = "orchestrator" | "direct";

interface Moded {
  readonly mode?: HelpMode;
}

export type HelpBlock = Moded &
  (
    | ({ readonly kind: "p" } & HelpLine)
    | { readonly kind: "steps"; readonly items: readonly HelpLine[] }
    | { readonly kind: "list"; readonly items: readonly HelpLine[] }
    /** A heading inside the topic; `id` is the deep-link anchor. */
    | { readonly kind: "section"; readonly id: string; readonly heading: MessageKey }
    /** A UI label as the app shows it (`label` is the app's own key) and what it means. */
    | ({ readonly kind: "term"; readonly label: MessageKey } & HelpLine)
    /** A forge label by its identifier, its name on the board and its meaning. */
    | {
        readonly kind: "label";
        readonly code: string;
        readonly name: MessageKey;
        readonly text: MessageKey;
      }
    /** The chat's slash commands, generated from `COMMANDS`. */
    | { readonly kind: "commands" }
    /** The button that starts the introduction tour. */
    | { readonly kind: "tour" }
  );

export interface HelpTopic extends Moded {
  readonly id: HelpTopicId;
  readonly title: MessageKey;
  readonly blocks: readonly HelpBlock[];
}

/** Where the help center opens: a topic, optionally one of its sections. */
export interface HelpTarget {
  readonly topic: HelpTopicId;
  readonly section?: string;
}

const SETTINGS = "shell.settings";
const AUTOMATION = "settingsNav.automation";
const STATUS = "health.open";
const ALL_REPOS = "shell.tabDashboard";
/** Shown only in orchestrator mode, or only in direct mode. */
const ORCH = { mode: "orchestrator" } as const;
const DIRECT = { mode: "direct" } as const;

export const TOPICS: readonly HelpTopic[] = [
  {
    id: "intro",
    title: "guide.introTitle",
    blocks: [
      { ...ORCH, kind: "p", text: "guide.introLead" },
      { ...DIRECT, kind: "p", text: "guide.introLeadDirect" },
      { kind: "p", text: "guide.introLedger" },
      {
        ...ORCH,
        kind: "steps",
        items: [
          { text: "guide.introStep1", ui: { newIssue: "board.newIssue", chat: "shell.tabChat" } },
          { text: "guide.introStep2" },
          { text: "guide.introStep3" },
          { text: "guide.introStep4" },
        ],
      },
      { kind: "section", id: "direct", heading: "guide.introDirectHeading" },
      {
        kind: "p",
        text: "guide.introDirect",
        ui: {
          allRepos: ALL_REPOS,
          questions: "shell.tabQuestions",
          settings: SETTINGS,
          automation: AUTOMATION,
        },
      },
    ],
  },
  {
    id: "daily",
    title: "guide.dailyTitle",
    blocks: [
      { ...ORCH, kind: "p", text: "guide.dailyLead" },
      {
        ...ORCH,
        kind: "steps",
        items: [
          {
            text: "guide.daily1",
            ui: { ok: "shell.overallOk" },
          },
          { text: "guide.daily2", ui: { questions: "shell.tabQuestions" } },
          { text: "guide.daily3", ui: { newIssue: "board.newIssue", chat: "shell.tabChat" } },
          { text: "guide.daily4" },
        ],
      },
      { ...ORCH, kind: "p", text: "guide.dailyRest" },
      // Direct mode: no chat, autopilot or sessions, so three steps.
      { ...DIRECT, kind: "p", text: "guide.dailyLeadDirect" },
      {
        ...DIRECT,
        kind: "steps",
        items: [
          { text: "guide.daily1", ui: { ok: "shell.overallOk" } },
          { text: "guide.daily2", ui: { questions: "shell.tabQuestions" } },
          { text: "guide.daily3Direct", ui: { allRepos: ALL_REPOS } },
        ],
      },
      { kind: "tour" },
    ],
  },
  {
    id: "overview",
    title: "board.pageOverview",
    blocks: [
      {
        ...ORCH,
        kind: "p",
        text: "guide.overviewLead",
        ui: {
          strip: "kpi.strip",
          utilisation: "kpi.utilisation",
          activity: "kpi.activity",
          achievements: "kpi.achievements",
        },
      },
      {
        ...ORCH,
        kind: "p",
        text: "guide.overviewPrimary",
        ui: { issues: "board.pageWork", sessions: "workers.repoSessions", status: STATUS },
      },
      // Direct mode has no worker places (no utilisation tile).
      {
        ...DIRECT,
        kind: "p",
        text: "guide.overviewLeadDirect",
        ui: { strip: "kpi.strip", activity: "kpi.activity", achievements: "kpi.achievements" },
      },
      {
        ...DIRECT,
        kind: "p",
        text: "guide.overviewPrimaryDirect",
        ui: { issues: "board.pageWork" },
      },
      {
        kind: "p",
        text: "guide.overviewQuiet",
        ui: { streak: "kpi.streak", answerTime: "kpi.answerTime" },
      },
      {
        kind: "p",
        text: "guide.overviewAchievements",
        ui: { achievements: "kpi.achievements", streak: "kpi.mergeStreak" },
      },
    ],
  },
  {
    id: "waiting",
    title: "overview.needsYou",
    blocks: [
      {
        kind: "p",
        text: "guide.waitingLead",
        ui: {
          needsYou: "overview.needsYou",
          questions: "shell.tabQuestions",
          issues: "board.pageWork",
          checks: "kpi.checks",
        },
      },
      { kind: "section", id: "question", heading: "overview.kindQuestion" },
      { kind: "p", text: "guide.waitingQuestion" },
      { kind: "p", text: "guide.waitingQuestionFix", ui: { send: "detail.send" } },
      { kind: "section", id: "overdue", heading: "overview.kindOverdue" },
      { kind: "p", text: "guide.waitingOverdue" },
      { kind: "p", text: "guide.waitingOverdueFix", ui: { questions: "shell.tabQuestions" } },
      { kind: "section", id: "checks", heading: "overview.kindChecks" },
      { kind: "p", text: "guide.waitingChecks" },
      { kind: "p", text: "guide.waitingChecksFix", ui: { failing: "overview.openRun" } },
      { ...ORCH, kind: "section", id: "resolver", heading: "workers.stateResolver" },
      {
        ...ORCH,
        kind: "p",
        text: "guide.waitingResolver",
        ui: { resolver: "workers.stateResolver", setting: "settings.dispatcherResolver" },
      },
    ],
  },
  {
    id: "questions",
    title: "shell.tabQuestions",
    blocks: [
      { ...ORCH, kind: "p", text: "guide.questionsLead" },
      { ...DIRECT, kind: "p", text: "guide.questionsLeadDirect" },
      {
        kind: "p",
        text: "guide.questionsAnswer",
        ui: { recommendations: "detail.applyRecommendations" },
      },
      {
        kind: "list",
        items: [
          { text: "guide.questionsSnooze", ui: { snooze: "questions.actionSnooze" } },
          { text: "guide.questionsAi", ui: { aiPrompt: "detail.aiPrompt" } },
          { text: "guide.questionsKeys", ui: { shortcuts: "help.shortcuts" } },
        ],
      },
      // Approvals of foreign contributions and who is trusted (#916); the approval bundle's help
      // link opens this section.
      // Only the orchestrator holds back foreign contributions and worker follow-ups.
      { ...ORCH, kind: "section", id: "approvals", heading: "guide.questionsApprovalsHeading" },
      {
        ...ORCH,
        kind: "p",
        text: "guide.questionsApprovals",
        ui: { list: "questions.intakeList" },
      },
      {
        ...ORCH,
        kind: "p",
        text: "guide.questionsFollowUps",
        ui: {
          repoSettings: "repoSettings.title",
          workers: "repoSettings.sectionWorkers",
          approve: "repoSettings.followUpApprovalLabel",
          settings: SETTINGS,
          dispatcher: "settings.dispatcher",
        },
      },
      {
        ...ORCH,
        kind: "p",
        text: "guide.questionsTrust",
        ui: {
          trust: "trust.action",
          settings: SETTINGS,
          dispatcher: "settings.dispatcher",
          authors: "settings.dispatcherAuthors",
          undo: "questions.intakeUndo",
        },
      },
    ],
  },
  {
    id: "board",
    title: "shell.tabDashboard",
    blocks: [
      { ...ORCH, kind: "p", text: "guide.boardLead" },
      { ...DIRECT, kind: "p", text: "guide.boardLeadDirect" },
      {
        ...ORCH,
        kind: "list",
        items: [
          { text: "guide.boardSession", ui: { session: "board.session" } },
          { text: "guide.boardDiscuss", ui: { discuss: "board.discuss" } },
        ],
      },
      // One section per board subpage (#729); the page's help link opens its own.
      { kind: "section", id: "now", heading: "board.pageNow" },
      { kind: "p", text: "board.pageNowDirectHint" },
      { kind: "section", id: "work", heading: "board.pageWork" },
      { kind: "p", text: "board.pageWorkHint" },
      // The quick filters took over what "In progress" and "Control" showed (#933).
      // The quick filters and the done group are the orchestrator board's.
      {
        ...ORCH,
        kind: "p",
        text: "guide.boardQuick",
        ui: {
          held: "board.quickHeld",
          checks: "kpi.checks",
          blocked: "dashboard.orchBlocked",
          stalled: "dashboard.orchStalled",
          next: "board.nowUpNext",
        },
      },
      // The done issues (#1458): the group, its quick filter and "include done".
      {
        ...ORCH,
        kind: "p",
        text: "guide.boardDone",
        ui: {
          done: "board.doneGroup",
          more: "board.doneMore",
          quick: "board.doneGroup",
          include: "board.doneInclude",
        },
      },
      { ...ORCH, kind: "p", text: "guide.boardPause", ui: { pause: "halt.stop" } },
      { kind: "section", id: "pulls", heading: "board.pagePulls" },
      { kind: "p", text: "board.pagePullsHint" },
      // Direct mode's board has only the pages above (BoardNav).
      { ...ORCH, kind: "section", id: "release", heading: "board.pageRelease" },
      { ...ORCH, kind: "p", text: "board.releaseHint" },
      { ...ORCH, kind: "p", text: "guide.releaseLead" },
      { ...ORCH, kind: "section", id: "sessions", heading: "workers.repoSessions" },
      { ...ORCH, kind: "p", text: "workers.pageHint" },
      { ...ORCH, kind: "p", text: "workers.help" },
      { ...ORCH, kind: "p", text: "board.workerTerms" },
      { ...ORCH, kind: "p", text: "board.orphanHelp" },
      { ...ORCH, kind: "section", id: "distribution", heading: "weight.pageTitle" },
      { ...ORCH, kind: "p", text: "weight.pageHint" },
      { ...ORCH, kind: "p", text: "weight.guideHelp" },
    ],
  },
  {
    ...ORCH,
    id: "chat",
    title: "shell.tabChat",
    blocks: [
      { kind: "p", text: "guide.chatLead" },
      { kind: "p", text: "guide.chatProposal" },
      { kind: "section", id: "commands", heading: "guide.chatCommandsHeading" },
      { kind: "p", text: "guide.chatTriggers" },
      { kind: "commands" },
    ],
  },
  {
    id: "repos",
    title: "overview.side",
    blocks: [
      { ...ORCH, kind: "p", text: "guide.reposLead" },
      { ...DIRECT, kind: "p", text: "guide.reposLeadDirect" },
      // New work starts in the repository's view (#882).
      { ...ORCH, kind: "p", text: "guide.boardNew", ui: { newIssue: "board.newIssue" } },
      {
        kind: "p",
        text: "guide.reposGroups",
        ui: { newGroup: "overview.newGroup", ungrouped: "overview.ungrouped" },
      },
      {
        kind: "p",
        text: "guide.reposFilter",
        ui: { search: "overview.search", filters: "overview.filters", sort: "overview.sort" },
      },
      // The autopilot switch next to each repository.
      {
        ...ORCH,
        kind: "p",
        text: "guide.reposStates",
        ui: { settings: SETTINGS, accounts: "settingsNav.accounts" },
      },
      // Each repository's own settings (#926).
      {
        kind: "p",
        text: "guide.reposSettings",
        ui: { repoSettings: "repoSettings.title", menu: "repoSettings.menu", settings: SETTINGS },
      },
      // The legend of the state marks in the tree (#740).
      { kind: "p", text: "guide.reposLegend" },
      { kind: "term", label: "overview.issueWaiting", text: "guide.legendWaiting" },
      { ...ORCH, kind: "term", label: "overview.issueWorking", text: "guide.legendWorking" },
      { ...ORCH, kind: "term", label: "overview.issueBlocked", text: "guide.legendBlocked" },
      { kind: "term", label: "overview.issueFailing", text: "guide.legendFailing" },
      { kind: "term", label: "overview.issueReview", text: "guide.legendReview" },
      { ...ORCH, kind: "term", label: "overview.issueClaimed", text: "guide.legendClaimed" },
      { ...ORCH, kind: "term", label: "overview.issueReady", text: "guide.legendReady" },
      { ...ORCH, kind: "term", label: "overview.issueDone", text: "guide.legendDone" },
    ],
  },
  {
    id: "status",
    title: "health.title",
    blocks: [
      { kind: "p", text: "guide.statusLead", ui: { status: STATUS } },
      { kind: "p", text: "guide.statusQuiet" },
      {
        kind: "p",
        text: "guide.statusHint",
        ui: { allRepos: "shell.tabDashboard" },
      },
      // From the former "Activity" page of "All repos" (#933), only in orchestrator mode.
      { ...ORCH, kind: "section", id: "activity", heading: "control.activityTitle" },
      { ...ORCH, kind: "p", text: "guide.statusActivity" },
    ],
  },
  {
    ...ORCH,
    id: "labels",
    title: "guide.labelsTitle",
    blocks: [
      { kind: "p", text: "guide.labelsLead" },
      { kind: "label", code: "ready", name: "dashboard.orchReady", text: "guide.labelsReady" },
      {
        kind: "label",
        code: "blocked",
        name: "dashboard.orchBlocked",
        text: "guide.labelsBlocked",
      },
      {
        kind: "label",
        code: "needs-clarification",
        name: "dashboard.orchNeedsClarification",
        text: "guide.labelsClarify",
      },
      {
        kind: "label",
        code: "in-progress",
        name: "dashboard.orchInProgress",
        text: "guide.labelsProgress",
      },
      {
        kind: "label",
        code: "in-review",
        name: "dashboard.orchInReview",
        text: "guide.labelsReview",
      },
      {
        kind: "label",
        code: "needs-human",
        name: "dashboard.orchNeedsHuman",
        text: "guide.labelsHuman",
      },
      {
        kind: "label",
        code: "stalled",
        name: "dashboard.orchStalled",
        text: "guide.labelsStalled",
      },
      { kind: "p", text: "guide.labelsFlow" },
      { kind: "p", text: "guide.labelsPriority", ui: { settings: SETTINGS } },
    ],
  },
  {
    ...ORCH,
    id: "services",
    title: "guide.servicesTitle",
    blocks: [
      { kind: "p", text: "guide.servicesLead" },
      { kind: "term", label: "health.componentClassifier", text: "guide.servicesClassifier" },
      { kind: "term", label: "health.componentDispatcher", text: "guide.servicesDispatcher" },
      { kind: "term", label: "health.componentWorkers", text: "guide.servicesWorkers" },
      { kind: "term", label: "health.componentTriage", text: "guide.servicesTriage" },
      { kind: "section", id: "keychain", heading: "health.componentKeychain" },
      { kind: "p", text: "guide.servicesKeychain", ui: { grant: "shell.keychainAllow" } },
      {
        kind: "p",
        text: "guide.servicesSetup",
        ui: { settings: SETTINGS, automation: AUTOMATION, status: STATUS },
      },
    ],
  },
  {
    ...ORCH,
    id: "merge",
    title: "guide.mergeTitle",
    blocks: [
      {
        kind: "p",
        text: "guide.mergeLead",
        ui: { settings: SETTINGS, automation: AUTOMATION, repoSettings: "repoSettings.title" },
      },
      { kind: "section", id: "control", heading: "control.mergeTitle" },
      { kind: "p", text: "control.mergeHint" },
      {
        kind: "p",
        text: "guide.mergeWhere",
        ui: { issues: "board.pageWork", gate: "control.inReviewGate", held: "board.quickHeld" },
      },
      {
        kind: "list",
        items: [
          { text: "guide.mergeHold", ui: { hold: "control.hold" } },
          { text: "guide.mergeVeto", ui: { veto: "control.veto" } },
          { text: "guide.mergeRelease", ui: { release: "control.release" } },
        ],
      },
      { kind: "p", text: "guide.mergeLimit" },
    ],
  },
  // Releases (#1139): planning, the autopilot's focus, the settings, the session and completing.
  {
    ...ORCH,
    id: "releases",
    title: "guide.releasesTitle",
    blocks: [
      { kind: "p", text: "guide.releaseLead" },
      { kind: "section", id: "plan", heading: "board.release" },
      {
        kind: "steps",
        items: [
          { text: "guide.releasePlan", ui: { new: "releasePlan.newRelease" } },
          { text: "guide.releaseFocus" },
          { text: "guide.releaseManage" },
          { text: "guide.releaseSettings", ui: { settings: "releaseRun.settings" } },
          { text: "guide.releaseSession", ui: { session: "releaseRun.session" } },
          { text: "guide.releaseComplete", ui: { complete: "releasePlan.cut" } },
        ],
      },
      { kind: "section", id: "complete", heading: "releaseRun.complete" },
      { kind: "p", text: "guide.releaseRights" },
      { kind: "p", text: "guide.releaseCommands" },
      { kind: "p", text: "guide.releaseDue" },
      { kind: "p", text: "guide.releaseOptional" },
    ],
  },
  {
    id: "settings",
    title: "shell.settings",
    blocks: [
      { kind: "p", text: "guide.settingsLead", ui: { search: "settingsNav.search" } },
      // The settings' own group names and hints: the guide repeats them, it never rewords them.
      { kind: "term", label: "settingsNav.accounts", text: "settingsNav.accountsHint" },
      { kind: "term", label: "settingsNav.agents", text: "settingsNav.agentsHint" },
      {
        ...ORCH,
        kind: "term",
        label: "settingsNav.automation",
        text: "settingsNav.automationHint",
      },
      // Direct mode: the group is where the orchestrator is switched on.
      {
        ...DIRECT,
        kind: "term",
        label: "settingsNav.automation",
        text: "guide.settingsAutomationDirect",
      },
      { kind: "term", label: "settingsNav.notifications", text: "settingsNav.notificationsHint" },
      { kind: "term", label: "settingsNav.general", text: "settingsNav.generalHint" },
      // The cleanup's leftovers, in Settings › Storage beside the automatic cleanup.
      { ...ORCH, kind: "section", id: "leftovers", heading: "hygiene.boardTitle" },
      { ...ORCH, kind: "p", text: "hygiene.intro" },
      {
        ...ORCH,
        kind: "p",
        text: "guide.leftoversPlace",
        ui: { settings: SETTINGS, storage: "storage.row" },
      },
    ],
  },
  {
    id: "troubleshooting",
    title: "guide.troubleTitle",
    blocks: [
      { kind: "p", text: "guide.troubleLead", ui: { status: STATUS, fix: "shell.errorFix" } },
      { kind: "term", label: "shell.causeTokenRejected", text: "guide.troubleToken" },
      {
        kind: "term",
        label: "shell.causeKeychainAccess",
        text: "guide.troubleKeychain",
        ui: { grant: "shell.keychainAllow" },
      },
      { kind: "term", label: "shell.causeUnreachable", text: "guide.troubleNetwork" },
      { kind: "term", label: "shell.causeRateLimited", text: "guide.troubleRate" },
      { ...ORCH, kind: "term", label: "health.problemAgentLogin", text: "guide.troubleAgent" },
      {
        kind: "term",
        label: "health.problemServiceStopped",
        text: "guide.troubleService",
        ui: { restart: "health.actionRestart" },
      },
      {
        kind: "p",
        text: "guide.troubleMore",
        ui: { log: "shell.errorLog", feedback: "help.feedback" },
      },
    ],
  },
];

/** The topic of every navigation tab; a new tab without one fails the coverage test. */
export const TAB_TOPICS: Readonly<Record<TabView, HelpTopicId>> = {
  home: "overview",
  questions: "questions",
  dashboard: "board",
  chat: "chat",
};

/** Topics of the shell's other places: repository sidebar, status overview, settings. */
export const PLACE_TOPICS = {
  repos: "repos",
  status: "status",
  settings: "settings",
} as const satisfies Readonly<Record<string, HelpTopicId>>;

/** The section of the "Wartet auf dich" topic that explains each reason and how to resolve it. */
export const ATTENTION_TARGETS: Readonly<Record<AttentionKind, HelpTarget>> = {
  question: { topic: "waiting", section: "question" },
  overdue: { topic: "waiting", section: "overdue" },
  checks: { topic: "waiting", section: "checks" },
};

/** Whether something marked with `mode` shows in this app mode. */
function shows(entry: Moded, orchestrator: boolean): boolean {
  return entry.mode === undefined || entry.mode === (orchestrator ? "orchestrator" : "direct");
}

/** `topic` with only the blocks of this app mode. */
export function topicIn(topic: HelpTopic, orchestrator: boolean): HelpTopic {
  return { ...topic, blocks: topic.blocks.filter((block) => shows(block, orchestrator)) };
}

/** The topics of this app mode, in reading order, each with only the blocks of that mode. */
export function topicsFor(orchestrator: boolean): HelpTopic[] {
  return TOPICS.filter((topic) => shows(topic, orchestrator)).map((topic) =>
    topicIn(topic, orchestrator),
  );
}

export function topicById(id: HelpTopicId): HelpTopic {
  const topic = TOPICS.find((entry) => entry.id === id);
  if (topic === undefined) throw new Error(`unknown help topic ${id}`);
  return topic;
}

/** Section ids of a topic, in order. */
export function sectionsOf(topic: HelpTopic): string[] {
  return topic.blocks.flatMap((block) => (block.kind === "section" ? [block.id] : []));
}

/** Resolves a message key in the shown language; injected so tests can read any language. */
export type Resolve = (key: MessageKey) => string;

/** A text cut into plain runs and the UI labels it names, in order. */
export interface Segment {
  readonly text: string;
  /** The run is a UI label of the app. */
  readonly ui: boolean;
  /** Where the run starts in the unfilled text; unique, so it keys the run. */
  readonly at: number;
}

/** Splits `text` at its `{name}` placeholders and fills each with its UI label. */
export function segments(text: string, ui: Ui | undefined, resolve: Resolve): Segment[] {
  const out: Segment[] = [];
  let at = 0;
  for (const match of text.matchAll(/\{(\w+)\}/g)) {
    const key = ui?.[match[1] ?? ""];
    if (key === undefined) continue;
    if (match.index > at) out.push({ text: text.slice(at, match.index), ui: false, at });
    out.push({ text: resolve(key), ui: true, at: match.index });
    at = match.index + match[0].length;
  }
  if (at < text.length) out.push({ text: text.slice(at), ui: false, at });
  return out;
}

function line(entry: HelpLine, resolve: Resolve): string {
  return segments(resolve(entry.text), entry.ui, resolve)
    .map((segment) => segment.text)
    .join("");
}

/** Every word a topic shows, for the search; the commands block by its command names. */
export function topicText(
  topic: HelpTopic,
  resolve: Resolve,
  commands: readonly string[] = [],
): string {
  const parts = [resolve(topic.title)];
  for (const block of topic.blocks) {
    switch (block.kind) {
      case "p":
        parts.push(line(block, resolve));
        break;
      case "steps":
      case "list":
        parts.push(...block.items.map((item) => line(item, resolve)));
        break;
      case "section":
        parts.push(resolve(block.heading));
        break;
      case "term":
        parts.push(resolve(block.label), line(block, resolve));
        break;
      case "label":
        parts.push(block.code, resolve(block.name), resolve(block.text));
        break;
      case "commands":
        parts.push(...commands.map((name) => `/${name}`));
        break;
      case "tour":
        parts.push(resolve("guide.tourStart"));
        break;
    }
  }
  return parts.join(" ");
}

function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLocaleLowerCase();
}

/**
 * Topics whose words contain every word of `query` (case and accents ignored), the ones whose title
 * matches first; an empty query keeps all in reading order.
 */
export function searchTopics(
  topics: readonly HelpTopic[],
  query: string,
  resolve: Resolve,
  commands: readonly string[] = [],
): HelpTopic[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...topics];
  const hits = topics.filter((topic) => {
    const haystack = fold(topicText(topic, resolve, commands));
    return words.every((word) => haystack.includes(word));
  });
  const inTitle = (topic: HelpTopic) =>
    words.some((word) => fold(resolve(topic.title)).includes(word));
  return [...hits.filter(inTitle), ...hits.filter((topic) => !inTitle(topic))];
}

/**
 * The topic the article shows while searching (#1125): the shown one when it is still among the
 * hits, else the first hit; without a query or hits it stays.
 */
export function topicForSearch(
  hits: readonly HelpTopic[],
  active: HelpTopicId,
  query: string,
): HelpTopicId {
  const first = hits[0];
  if (query.trim() === "" || first === undefined) return active;
  return hits.some((hit) => hit.id === active) ? active : first.id;
}
