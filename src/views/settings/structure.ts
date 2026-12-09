// Settings structure (#426): a few top-level groups, each with its common entries first and the
// rarely used ones behind a collapsed "Advanced" section, plus the search over all entries and the
// mapping of old page ids (deep links, earlier builds) to the new places. The settings of one
// repository have their own page with its sections (#926); the app settings hold only what is
// the same for every repository and the defaults.

import type { BuildInfo } from "../../core/api";
import type { AppMode } from "../../core/types";
import type { MessageKey } from "../../i18n";

/** Pages that open from a plain settings row; their ids are also the row test ids. */
export const DETAIL_PAGES = [
  "repos",
  "views",
  "notifications",
  "permissions",
  "skill",
  "chat",
  "mobile",
  "language",
  "codingAgents",
  "aiAssist",
  "prompts",
  "memory",
  "theme",
  "shortcut",
  "mode",
  "leitstand",
  "dispatcher",
  "automations",
  "hosts",
  "wakeDevices",
  "storage",
  "help",
  "about",
] as const;

export type DetailPage = (typeof DETAIL_PAGES)[number];

/** Entries that are not a detail page: an own page (backup) or controls inline on a group. */
type InlineEntry =
  | "accounts"
  /** The orchestrator account section below the accounts; only in orchestrator mode. */
  | "worker"
  | "backup"
  | "docked"
  | "autostart"
  | "quitServices"
  | "rating"
  | "weeklyReview"
  | "usage"
  | "windowSize"
  | "sidebarStart"
  | "log";

export type SettingsEntry = DetailPage | InlineEntry;

export const SETTINGS_GROUPS = [
  "accounts",
  "agents",
  "automation",
  "notifications",
  "general",
] as const;

export type SettingsGroup = (typeof SETTINGS_GROUPS)[number];

export interface GroupLayout {
  readonly common: readonly SettingsEntry[];
  readonly advanced: readonly SettingsEntry[];
}

/** Which entry sits in which group; the order is the order on the page. */
export const LAYOUT: Readonly<Record<SettingsGroup, GroupLayout>> = {
  accounts: { common: ["accounts", "worker", "repos", "views"], advanced: [] },
  agents: { common: ["codingAgents", "aiAssist", "skill", "prompts", "memory"], advanced: [] },
  automation: {
    common: ["mode", "dispatcher", "automations", "hosts", "wakeDevices"],
    advanced: ["leitstand"],
  },
  notifications: {
    common: ["notifications", "chat", "mobile", "weeklyReview", "rating"],
    advanced: [],
  },
  general: {
    common: [
      "language",
      "theme",
      "sidebarStart",
      "shortcut",
      "docked",
      "autostart",
      "quitServices",
      "permissions",
      "usage",
      "backup",
      "storage",
      "help",
      "about",
    ],
    advanced: ["windowSize", "log"],
  },
};

/**
 * Entries that act only in orchestrator mode (#1372): the services that read them run only there
 * (`services_wanted` in crates/core/src/service_control.rs). The orchestrator account is not
 * offered at all in direct mode; the others stay editable, so a setup can be prepared before the
 * switch, and say that they wait for the orchestrator.
 */
const ORCHESTRATOR_ONLY: Readonly<Partial<Record<SettingsEntry, "hide" | "note">>> = {
  worker: "hide",
  dispatcher: "note",
  automations: "note",
  hosts: "note",
};

/** Whether `entry` is shown in `mode`; files from before the setting mean direct mode. */
export function entryShown(
  entry: SettingsEntry,
  mode: AppMode | undefined,
  os?: BuildInfo["os"],
): boolean {
  if (entry === "permissions") return os === "macos";
  return mode === "orchestrator" || ORCHESTRATOR_ONLY[entry] !== "hide";
}

/** Whether `entry` is shown in `mode` but has no effect there: it carries the mode note. */
export function entryWaitsForOrchestrator(
  entry: SettingsEntry,
  mode: AppMode | undefined,
): boolean {
  return mode !== "orchestrator" && ORCHESTRATOR_ONLY[entry] === "note";
}

/** Title of each group; the settings and the web docs' settings reference (#745) both read it. */
export const GROUP_TITLES: Readonly<Record<SettingsGroup, MessageKey>> = {
  accounts: "settingsNav.accounts",
  agents: "settingsNav.agents",
  automation: "settingsNav.automation",
  notifications: "settingsNav.notifications",
  general: "settingsNav.general",
};

/** One line under each group's title: what the group holds. */
export const GROUP_HINTS: Readonly<Record<SettingsGroup, MessageKey>> = {
  accounts: "settingsNav.accountsHint",
  agents: "settingsNav.agentsHint",
  automation: "settingsNav.automationHint",
  notifications: "settingsNav.notificationsHint",
  general: "settingsNav.generalHint",
};

/** Label of each entry's row, as the settings show it. */
export const ENTRY_LABELS: Readonly<Record<SettingsEntry, MessageKey>> = {
  accounts: "settings.accounts",
  worker: "workerAccount.sectionTitle",
  repos: "settings.repos",
  views: "settings.views",
  mode: "settings.mode",
  chat: "settings.chat",
  mobile: "mobile.row",
  codingAgents: "agentsPage.title",
  aiAssist: "assist.settingsRow",
  skill: "skills.title",
  prompts: "prompts.row",
  memory: "memory.row",
  dispatcher: "settings.dispatcher",
  automations: "automations.row",
  hosts: "hosts.row",
  wakeDevices: "wakeDevices.row",
  leitstand: "settings.leitstand",
  notifications: "settings.notifications",
  permissions: "permissions.title",
  rating: "settings.rating",
  weeklyReview: "review.setting",
  usage: "usage.row",
  language: "settings.language",
  theme: "settings.theme",
  shortcut: "settings.shortcut",
  docked: "settings.docked",
  autostart: "settings.autostart",
  quitServices: "quit.settingLabel",
  backup: "settings.backup",
  storage: "storage.row",
  windowSize: "settings.windowSize",
  sidebarStart: "settings.sidebarStart",
  log: "settings.log",
  help: "help.title",
  about: "settings.about",
};

/** The help text an entry's page or row shows, for the web docs' settings reference (#745). */
export const ENTRY_HINTS: Readonly<Partial<Record<SettingsEntry, MessageKey>>> = {
  repos: "settings.reposHint",
  views: "settings.viewsHint",
  mode: "settings.modeHint",
  chat: "settings.chatHint",
  mobile: "mobile.hint",
  codingAgents: "agentsPage.hint",
  aiAssist: "assist.settingsHint",
  skill: "settings.skillHint",
  prompts: "prompts.pageHint",
  memory: "memory.pageHint",
  dispatcher: "settings.dispatcherHint",
  automations: "automations.hint",
  hosts: "hosts.hint",
  wakeDevices: "wakeDevices.hint",
  leitstand: "settings.leitstandHint",
  notifications: "settings.notifyHint",
  rating: "settings.ratingHint",
  weeklyReview: "review.settingHint",
  usage: "usage.switchHint",
  language: "settings.languageHint",
  theme: "settings.themeHint",
  shortcut: "settings.shortcutHint",
  docked: "settings.dockedHint",
  autostart: "settings.autostartHint",
  quitServices: "quit.settingHint",
  backup: "settings.backupHint",
  storage: "storage.hint",
  windowSize: "settings.windowSizeHint",
  sidebarStart: "settings.sidebarStartHint",
  log: "settings.logHint",
};

export function isDetailPage(id: string): id is DetailPage {
  return (DETAIL_PAGES as readonly string[]).includes(id);
}

function isGroup(id: string): id is SettingsGroup {
  return (SETTINGS_GROUPS as readonly string[]).includes(id);
}

/** Group an entry belongs to. Every entry has exactly one. */
export function groupOf(entry: SettingsEntry): SettingsGroup {
  const found = SETTINGS_GROUPS.find(
    (group) => LAYOUT[group].common.includes(entry) || LAYOUT[group].advanced.includes(entry),
  );
  return found ?? "general";
}

/** Whether the entry sits behind the collapsed "Advanced" section of its group. */
export function isAdvanced(entry: SettingsEntry): boolean {
  return LAYOUT[groupOf(entry)].advanced.includes(entry);
}

/** Where a settings deep link lands. */
export type SettingsTarget =
  | { readonly kind: "main" }
  | { readonly kind: "group"; readonly group: SettingsGroup; readonly focus?: SettingsEntry }
  | { readonly kind: "detail"; readonly page: DetailPage };

/**
 * Old top-level sections and page ids of earlier builds, mapped to their new place. Merged pages
 * open the page that now holds their settings: the AI language sits on the language page, the
 * sync interval on the views page and the setup assistant starts from the mode page.
 */
const LEGACY: Readonly<Record<string, SettingsTarget>> = {
  work: { kind: "group", group: "agents" },
  system: { kind: "group", group: "general" },
  sections: { kind: "group", group: "agents" },
  setup: { kind: "detail", page: "mode" },
  aiLanguage: { kind: "detail", page: "language" },
  interval: { kind: "detail", page: "views" },
  backup: { kind: "group", group: "general", focus: "backup" },
  docked: { kind: "group", group: "general", focus: "docked" },
  autostart: { kind: "group", group: "general", focus: "autostart" },
  quitServices: { kind: "group", group: "general", focus: "quitServices" },
  rating: { kind: "group", group: "notifications", focus: "rating" },
  weeklyReview: { kind: "group", group: "notifications", focus: "weeklyReview" },
  windowSize: { kind: "group", group: "general", focus: "windowSize" },
  sidebarStart: { kind: "group", group: "general", focus: "sidebarStart" },
  log: { kind: "group", group: "general", focus: "log" },
};

/**
 * Page a settings id opens: a detail page id opens that page, a group id its group, an old section
 * or inline entry its new group; anything else (or nothing) the overview.
 */
export function settingsTarget(id: string | null): SettingsTarget {
  if (id === null) return { kind: "main" };
  if (isDetailPage(id)) return { kind: "detail", page: id };
  if (isGroup(id)) return { kind: "group", group: id };
  return LEGACY[id] ?? { kind: "main" };
}

/** Whether `id` names a settings entry. */
function isSettingsEntry(id: string): id is SettingsEntry {
  return Object.hasOwn(ENTRY_LABELS, id);
}

/** Page id that opens one entry (#1570): `entry:<id>`, with the part of its page if any. */
export function entryLink(entry: SettingsEntry, section?: "interval"): `entry:${string}` {
  return section === undefined ? `entry:${entry}` : `entry:${entry}:${section}`;
}

/** The entry (and part of its page) an `entryLink` names; `null` for any other page id. */
export function parseEntryLink(
  page: string | null,
): { readonly entry: SettingsEntry; readonly section: "interval" | undefined } | null {
  if (!page?.startsWith("entry:")) return null;
  const [entry = "", section] = page.slice("entry:".length).split(":");
  if (!isSettingsEntry(entry)) return null;
  return { entry, section: section === "interval" ? "interval" : undefined };
}

/**
 * Texts that find an entry beyond its label and current value (#337): the page's help text, the
 * names of all its options (so "dark" finds the theme while it is set to "system"), the labels of
 * its switches, fields and sections (#1337; `searchCoverage.test.ts` reads them from the pages and
 * fails for one missing here) and everyday synonyms and task words. Each term is searched in the
 * shown language and in English.
 */
export const SEARCH_TERMS: Readonly<Partial<Record<SettingsEntry, readonly MessageKey[]>>> = {
  permissions: [
    "permissions.localNetwork",
    "permissions.notifications",
    "permissions.openSettings",
    "permissions.synPermissions",
  ],
  accounts: ["settings.accountRenew", "settingsNav.synAccounts"],
  worker: ["workerAccount.sectionTitle", "workerAccount.sectionHint", "settingsNav.synWorker"],
  repos: [
    "settings.reposHint",
    "settings.repoAutopilotLabel",
    "repoDetail.addTitle",
    "projectSetup.owner",
    "projectSetup.name",
    "projectSetup.folderPath",
    "projectSetup.activate",
    "projectSetup.autopilot",
    "projectSetup.ci",
    "settingsNav.synRepos",
  ],
  views: [
    "settings.viewsHint",
    "settings.viewsHintOther",
    "settings.viewsHintWindows",
    "settings.intervalHint",
    "settings.viewAssigned",
    "settings.viewHideMine",
    "settingsNav.synViews",
    "settingsNav.synInterval",
  ],
  mode: [
    "settings.modeHint",
    "settings.modeDirect",
    "settings.modeOrchestrator",
    "settings.modeOrchestratorHint",
    "settingsNav.synMode",
    "settingsNav.synOrchestration",
  ],
  chat: [
    "settings.chatHint",
    "settings.chatKindSlack",
    "settings.chatKindTeams",
    "settings.chatKindMatrix",
    "settings.chatOn",
    "settings.chatIncludeText",
    "settings.chatDigest",
    "settingsNav.synChat",
  ],
  mobile: [
    "mobile.title",
    "mobile.hint",
    "mobile.pairTitle",
    "mobile.devicesTitle",
    "mobile.synonyms",
  ],
  codingAgents: [
    "agentsPage.hint",
    "agentsPage.yours",
    "agentsPage.more",
    "agentsPage.roles",
    "agentsPage.rulesTitle",
    "agentsPage.roleWorkers",
    "agentsPage.workerGetsWorkers",
    "agentsPage.roleChat",
    "agentsPage.roleDrafting",
    "agentsPage.roleTitles",
    "agentsPage.fallbacks",
    "agentsPage.machines",
    "agentsPage.signIn",
    "agentsPage.advanced",
    "agentsPage.synonyms",
    "settings.dispatcherAgentProgram",
    "settings.workerPoolTitle",
    "settings.workerPoolShare",
    "settings.workerPoolRedistribute",
    "settings.workerPoolUnknown",
    "settings.dispatcherAcpTitle",
    "settings.dispatcherAcpArgs",
    "settings.dispatcherAcpGuarded",
  ],
  aiAssist: [
    "assist.settingsHint",
    "assist.settingsConsent",
    "assist.settingsSummary",
    "assist.billingTitle",
    "assist.budgetStop",
    "assist.settingsModels",
    "assist.modelPick",
    "agentSession.primerTitle",
    "agentSession.primerLabel",
    "settings.aiLanguage",
    "triage.title",
    "triage.limitLabel",
    "triage.smallLabel",
    "settingsNav.synAssist",
  ],
  skill: [
    "skills.title",
    "skills.questions",
    "skills.desktopTitle",
    "settings.skillHint",
    "skills.permAccessibility",
    "skills.permScreen",
  ],
  dispatcher: [
    "settings.dispatcherHint",
    "agentsPage.workersOnAgents",
    "settings.dispatcherAuthors",
    "settings.dispatcherResolver",
    "settings.dispatcherReplaceRebased",
    "settings.dispatcherTrusted",
    "settings.dispatcherWorkers",
    "settings.dispatcherMaxWorkers",
    "settings.dispatcherUsage",
    "settings.dispatcherGit",
    "settings.dispatcherCloneRoot",
    "settings.dispatcherWorktreeRoot",
    "copies.title",
    "copies.cloneRoot",
    "repoSettings.followUpDefaultLabel",
    "settingsNav.synFollowUps",
    "settingsNav.synOrchestration",
    "settingsNav.synMerge",
    "settingsNav.synDispatcher",
  ],
  automations: [
    "automations.hint",
    "automations.listTitle",
    "automations.formNew",
    "automations.presetsTitle",
    "automations.idLabel",
    "automations.scheduleLabel",
    "automations.every",
    "automations.window",
    "automations.from",
    "automations.to",
    "automations.at",
    "automations.expr",
    "automations.prompt",
    "automations.directory",
    "settingsNav.synAutomations",
    "settingsNav.synOrchestration",
  ],
  wakeDevices: [
    "wakeDevices.hint",
    "wakeDevices.listTitle",
    "wakeDevices.onStart",
    "wakeDevices.wakeNow",
    "wakeDevices.scanTitle",
    "wakeDevices.scan",
    "wakeDevices.manualTitle",
    "wakeDevices.manualName",
    "wakeDevices.manualMac",
    "wakeDevices.synonyms",
  ],
  hosts: [
    "hosts.hint",
    "hosts.addTitle",
    "hosts.hostLabel",
    "hosts.nameLabel",
    "hosts.portLabel",
    "hosts.userLabel",
    "hosts.keyConfirm",
    "hosts.keepPassword",
    "hosts.loginsTitle",
    "hosts.carryTitle",
    "hosts.carryPrefer",
    "hosts.labelsTitle",
    "hosts.localNameField",
    "hosts.leavingTitle",
    "satelliteFiles.title",
    "hosts.desktopUse",
    "settingsNav.synHosts",
    "settingsNav.synOrchestration",
  ],
  leitstand: [
    "settings.leitstandHint",
    "settings.leitstandStale",
    "repoSettings.staleDefault",
    "settings.leitstandMapping",
    "settingsNav.synOrchestration",
  ],
  notifications: [
    "settings.notifyHint",
    "settings.notifyQuestion",
    "settings.askedAllRepos",
    "reminder.enabled",
    "limits.settingsTitle",
    "limits.warnEnabled",
    "limits.perAgent",
    "limits.whereInApp",
    "limits.whereSystem",
    "limits.thresholdLabel",
    "settingsNav.synNotifications",
  ],
  rating: ["settings.ratingHint"],
  weeklyReview: ["review.settingHint", "review.metricsTitle"],
  usage: ["usage.switchLabel", "usage.switchHint", "usage.detailsSummary", "usage.synonyms"],
  language: [
    "settings.languageHint",
    "settings.langSystem",
    "settings.firstWeekday",
    "settings.firstWeekdayHint",
    "settingsNav.synFirstWeekday",
    "settings.forgeLanguage",
    "settings.forgeLanguageHint",
    "settings.aiLanguage",
    "settings.aiLanguageHint",
    "settingsNav.synLanguage",
  ],
  theme: [
    "settings.themeHint",
    "settings.themeSystem",
    "settings.themeLight",
    "settings.themeDark",
    "settings.accent",
    "settings.highContrast",
    "settings.terminalSection",
    "settings.reduceMotion",
    "settings.terminalScreenReader",
    "settings.textSize",
    "settingsNav.synTheme",
  ],
  shortcut: [
    "settings.shortcutHint",
    "settings.appKeys",
    "settings.singleKeys",
    "settingsNav.synShortcut",
  ],
  docked: [
    "settings.dockedOther",
    "settings.dockedHint",
    "settings.dockedHintOther",
    "settingsNav.synDocked",
  ],
  autostart: [
    "settings.autostartHint",
    "settings.autostartHintOther",
    "settings.autostartHidden",
    "settings.autostartHiddenOther",
    "settingsNav.synAutostart",
  ],
  quitServices: [
    "quit.settingHint",
    "quit.choiceKeep",
    "quit.choiceStop",
    "quit.menuStop",
    "quit.servicesTitle",
  ],
  prompts: ["prompts.pageHint", "prompts.whereTitle", "prompts.synonyms", "prompts.formats"],
  memory: [
    "memory.pageHint",
    "memory.synonyms",
    "memory.listTitle",
    "memory.optimizeTitle",
    "memory.optimizeHint",
    "knowledge.title",
    "knowledge.hint",
  ],
  backup: ["settings.backupHint", "settingsNav.synBackup"],
  storage: [
    "storage.hint",
    "storage.buildTitle",
    "storage.suggestTitle",
    "storage.hostSuggestTitle",
    "storage.autoTitle",
    "storage.autoTrees",
    "storage.autoRepoBuild",
    "storage.synonyms",
    "storage.limitKeepFree",
    "storage.limitKeepFreeAutoHint",
    "storage.limitLeftovers",
    "storage.limitBranches",
  ],
  windowSize: ["settings.windowSizeHint", "settingsNav.synWindowSize"],
  sidebarStart: ["settings.sidebarStartHint"],
  log: ["settings.logHint", "settingsNav.synLog"],
  about: ["settingsNav.synAbout"],
};

/**
 * Search words of an entry: its terms in the shown language followed by the English ones, so an
 * English word finds the entry in every language. Repeated words are dropped.
 */
export function searchTerms(
  entry: SettingsEntry,
  translate: (key: MessageKey) => string,
  english: (key: MessageKey) => string,
  store = false,
): string {
  const common = SEARCH_TERMS[entry] ?? [];
  const keys: readonly MessageKey[] =
    entry === "permissions" && !store
      ? [
          ...common,
          "permissions.fullDiskAccess",
          "skills.permAccessibility",
          "permissions.synFullDiskAccess",
        ]
      : common;
  // Placeholders of a label ("Model for {step}") are no words anyone searches for.
  const words = [...keys.map(translate), ...keys.map(english)].flatMap((text) =>
    text
      .replace(/\{\w+\}/gu, " ")
      .split(/\s+/u)
      .filter((word) => word.length > 0),
  );
  return [...new Set(words)].join(" ");
}

/** One searchable entry with the texts the user sees for it. */
export interface SearchItem {
  readonly id: SettingsEntry;
  readonly label: string;
  readonly group: string;
  readonly value?: string;
  /** Further words that find the entry, e.g. the name of a page merged into it. */
  readonly keywords?: string;
}

/** Lower case without diacritics, so "Benachrichtigung" finds "benachrichtigung" and "é" finds "e". */
function fold(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLocaleLowerCase();
}

/**
 * Rank: 0 label starts with the query, 1 a label word starts with it, 2 the entry's own texts
 * (label, value, keywords) contain it, 3 only the group name does (shared by sibling entries).
 */
function rank(item: SearchItem, words: readonly string[]): number | null {
  const label = fold(item.label);
  const own = `${label} ${fold(item.value ?? "")} ${fold(item.keywords ?? "")}`;
  const haystack = `${own} ${fold(item.group)}`;
  if (!words.every((word) => haystack.includes(word))) return null;
  const first = words[0] ?? "";
  if (label.startsWith(first)) return 0;
  if (label.split(/[\s\-–/&·]+/u).some((part) => part.startsWith(first))) return 1;
  return words.every((word) => own.includes(word)) ? 2 : 3;
}

/** Whether `text` contains every word of `query`, e.g. for a search hit outside the entries. */
export function matchesQuery(query: string, text: string): boolean {
  const words = fold(query)
    .split(/\s+/u)
    .filter((word) => word.length > 0);
  const haystack = fold(text);
  return words.length > 0 && words.every((word) => haystack.includes(word));
}

/**
 * Entries whose label, group or current value contain every word of the query, best matches
 * first (stable within a rank). An empty query finds nothing.
 */
export function searchSettings<T extends SearchItem>(query: string, items: readonly T[]): T[] {
  const words = fold(query)
    .split(/\s+/u)
    .filter((word) => word.length > 0);
  if (words.length === 0) return [];
  return items
    .map((item, index) => ({ item, index, rank: rank(item, words) }))
    .filter((hit): hit is { item: T; index: number; rank: number } => hit.rank !== null)
    .sort((a, b) => a.rank - b.rank || a.index - b.index)
    .map((hit) => hit.item);
}

/** Preserve the subsection matched inside a merged settings page. */
export function searchSection(
  entry: SettingsEntry,
  query: string,
  intervalValue: string,
  translate: (key: MessageKey) => string,
  english: (key: MessageKey) => string,
): "interval" | undefined {
  if (entry !== "views") return undefined;
  const keys = ["settings.interval", "settings.intervalHint", "settingsNav.synInterval"] as const;
  const hits = searchSettings(query, [
    {
      id: entry,
      label: translate("settings.interval"),
      group: "",
      value: intervalValue,
      keywords: [...keys.map(translate), ...keys.map(english)].join(" "),
    },
  ]);
  return hits.length > 0 ? "interval" : undefined;
}

/**
 * Sections of one repository's settings (#926), in page order. Release management (versioning,
 * release rules, automations per repository) grows in `releases`; a new repository-level group
 * gets its own id here.
 */
export const REPO_SECTIONS = [
  "autopilot",
  "merging",
  "review",
  "questions",
  "workers",
  "releases",
  "local",
  "forge",
  "order",
  "overview",
] as const;

export type RepoSection = (typeof REPO_SECTIONS)[number];

/** Sections behind the collapsed "Advanced" part of the repository settings. */
export const REPO_ADVANCED: readonly RepoSection[] = ["order", "overview"];

export const REPO_SECTION_TITLES: Readonly<Record<RepoSection, MessageKey>> = {
  autopilot: "repoSettings.sectionAutopilot",
  merging: "repoSettings.sectionMerging",
  review: "repoSettings.sectionReview",
  questions: "repoSettings.sectionQuestions",
  workers: "repoSettings.sectionWorkers",
  releases: "repoSettings.sectionReleases",
  local: "repoSettings.sectionLocal",
  forge: "repoSettings.sectionForge",
  order: "repoSettings.sectionOrder",
  overview: "repoSettings.sectionOverview",
};

export const REPO_SECTION_HINTS: Readonly<Record<RepoSection, MessageKey>> = {
  autopilot: "repoSettings.sectionAutopilotHint",
  merging: "repoSettings.sectionMergingHint",
  review: "repoSettings.sectionReviewHint",
  questions: "repoSettings.sectionQuestionsHint",
  workers: "repoSettings.sectionWorkersHint",
  releases: "repoSettings.sectionReleasesHint",
  local: "repoSettings.sectionLocalHint",
  forge: "repoSettings.sectionForgeHint",
  order: "repoSettings.sectionOrderHint",
  overview: "repoSettings.sectionOverviewHint",
};

/** The options in each section, by their labels: for the search and the web docs. */
export const REPO_SECTION_OPTIONS: Readonly<Record<RepoSection, readonly MessageKey[]>> = {
  autopilot: ["settings.reposHint"],
  merging: [
    "repoSettings.targetLabel",
    "repoSettings.releaseLabel",
    "repoSettings.mergeLabel",
    "repoDetail.checksLabel",
    "approvalPolicy.label",
  ],
  review: ["prReview.modeLabel", "prReview.levelLabel", "prReview.agentLabel"],
  questions: [
    "repoDetail.humanLabel",
    "repoDetail.routesLabel",
    "repoDetail.labelSpecLinkLabel",
    "settings.forgeLanguage",
  ],
  workers: [
    "triage.repoLabel",
    "repoDetail.workerGuardLabel",
    "repoDetail.workerFollowUpsLabel",
    "repoSettings.followUpApprovalLabel",
    "repoDetail.workerSubAgentsLabel",
    "repoDetail.workerMcpServersLabel",
    "repoDetail.worktreeFilesLabel",
    "repoDetail.checkoutFilesLabel",
  ],
  // The release page's own settings (template, versioning, rules, steps, session) and the focus
  // find this section too: it holds the switch and the focus, the release page the rest.
  releases: [
    "repoDetail.releasesLabel",
    "releaseFocus.label",
    "releaseFocus.overflow",
    "releaseRun.settingsTitle",
    "releaseSetup.setupField",
    "releaseSetup.tabVersion",
    "releaseSetup.tabRules",
    "releaseSetup.tabSteps",
    "releaseSetup.tabSession",
  ],
  local: ["repoDetail.pathLabel"],
  forge: ["repoDetail.adopt"],
  order: ["repoDetail.scoreOwnLabel"],
  overview: ["repoSettings.staleLabel"],
};

/** Everyday words that find a section beyond its title and options. */
const REPO_SECTION_SYNONYMS: Readonly<Partial<Record<RepoSection, readonly MessageKey[]>>> = {
  merging: ["settingsNav.synMerge"],
  review: ["prReview.synReview"],
  workers: ["settingsNav.synFollowUps"],
};

export function isRepoSection(id: string | null): id is RepoSection {
  return id !== null && (REPO_SECTIONS as readonly string[]).includes(id);
}

/** A deep link into the "Workers" section at its checkout files (#2636). */
export const CHECKOUT_FILES_SECTION = "workers:checkout-files";

/** The section a deep link `id` opens: a part of a section opens that section. */
export function repoSectionOf(id: string | null): RepoSection | null {
  if (id === CHECKOUT_FILES_SECTION) return "workers";
  return isRepoSection(id) ? id : null;
}

/** One repository section as a search hit (#926): it opens that repository's settings there. */
export interface RepoSearchItem {
  readonly account: string;
  readonly repo: string;
  readonly section: RepoSection;
  readonly label: string;
  /** Where it is: "Repository · owner/name". */
  readonly group: string;
}

/** The search entries of the repository settings: every section of every repository. */
export function repoSearchItems(
  repos: readonly { readonly account: string; readonly repo: string }[],
  translate: (key: MessageKey, params?: Record<string, string>) => string,
  english: (key: MessageKey) => string,
): (SearchItem & { readonly target: RepoSearchItem })[] {
  return repos.flatMap(({ account, repo }) =>
    REPO_SECTIONS.map((section) => {
      const keys = [
        REPO_SECTION_TITLES[section],
        ...REPO_SECTION_OPTIONS[section],
        ...(REPO_SECTION_SYNONYMS[section] ?? []),
      ];
      const label = translate(REPO_SECTION_TITLES[section]);
      const group = translate("repoSettings.searchGroup", { repo });
      const keywords = [...keys.map((key) => translate(key)), ...keys.map(english)].join(" ");
      return {
        // The id only keeps the item type; the target says where it opens.
        id: "repos" as const,
        label,
        group,
        keywords,
        target: { account, repo, section, label, group },
      };
    }),
  );
}

/** Most repository hits the search lists; more words (the repository's name) narrow them. */
export const MAX_REPO_HITS = 8;

/**
 * Repository settings matching the query (#926), best first and at most `MAX_REPO_HITS`. A hit
 * needs a word of the query in the section's title or options, so the repository's name alone
 * does not list all its sections; that is what its own row in "Repositories" is for.
 */
export function searchRepoSettings(
  query: string,
  items: readonly (SearchItem & { readonly target: RepoSearchItem })[],
): RepoSearchItem[] {
  const words = fold(query)
    .split(/\s+/u)
    .filter((word) => word.length > 0);
  const hits = searchSettings(query, items).filter((item) => {
    const about = fold(`${item.label} ${item.keywords ?? ""}`);
    return words.some((word) => about.includes(word));
  });
  return hits.slice(0, MAX_REPO_HITS).map((item) => item.target);
}
