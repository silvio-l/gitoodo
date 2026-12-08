import { describe, expect, it } from "vitest";

import type { Plural } from "./define";
import {
  detectLang,
  formatDuration,
  formatSoon,
  lang,
  LANGS,
  LOCALES,
  matchLang,
  pluralForm,
  setLanguage,
  setSystemLanguages,
  t,
  tables,
  tFor,
  tp,
  type Lang,
} from "./index";

type Flat = ReadonlyMap<string, unknown>;

function flatten(language: Lang): Flat {
  const entries: [string, unknown][] = [];
  for (const [ns, table] of Object.entries(tables[language])) {
    for (const [key, value] of Object.entries(table as Record<string, unknown>)) {
      entries.push([`${ns}.${key}`, value]);
    }
  }
  return new Map(entries);
}

function isPlural(value: unknown): value is Plural {
  return typeof value === "object" && value !== null;
}

function texts(value: unknown): string[] {
  return isPlural(value)
    ? Object.values<string | undefined>({ ...value }).filter((v) => v !== undefined)
    : [String(value)];
}

function placeholders(text: string): string[] {
  return [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1] ?? "").sort();
}

// Brand names, hosts and technical identifiers that read the same in every language.
const SHARED = [
  "storage.unitGb",
  "overview.filterForge",
  "chatTriggers.groupGitoodo",
  "chatTriggers.kindPull",
  "repoItems.kindPull",
  "control.rowPull",
  "detail.byline",
  "settings.accountHost",
  "settings.chatKindSlack",
  "settings.chatKindTeams",
  "settings.dispatcherGit",
  "settings.dispatcherPercent",
  "settings.forgeGitea",
  "settings.forgeGithub",
  "settings.forgeGitlab",
  "settings.hostPlaceholder",
  "settings.keyAlt",
  "settings.keyMeta",
  "skills.desktopTitle",
  "skills.folderClaude",
  "skills.folderGemini",
  "support.bmac",
  "support.github",
  "support.kofi",
  "support.paypal",
  // The Resolver is a component name, like the Dispatcher.
  "workers.stateResolver",
  "workers.kindResolver",
  "health.componentResolver",
  "needs.resolverSheet",
  // A machine with its workers and places in the status bar's tooltip, "macstudio 2/3".
  "workerBar.machine",
];

// Key caps of the shortcut sheet, printed in English on most keyboards.
const KEY_CAPS = [
  "shortcuts.keyEnd",
  "shortcuts.keyEnter",
  "shortcuts.keyEscape",
  "shortcuts.keyHome",
];

// Git merge styles keep their command names outside of Chinese.
const MERGE_STYLES = [
  "settings.dispatcherMergeFastForward",
  "settings.dispatcherMergeRebase",
  "settings.dispatcherMergeSquash",
];

/** Prompt library texts that read the same in every language (#1820). */
const PROMPT_SAME = [
  "prompts.formatJson",
  "prompts.formatMarkdown",
  "prompts.formatCsv",
  "prompts.exportFileName",
  "prompts.exPullTag",
];

/** The memory page's "{entries} · {tokens}" line, the same pattern in every language (#2075). */
const MEMORY_SAME = ["memory.count"];

/** Values intentionally identical to English per language; a stale entry fails the guard. */
const SAME_AS_ENGLISH: Readonly<Record<Exclude<Lang, "en">, readonly string[]>> = {
  // German, the source language, shares the usual loanwords with English.
  de: [
    "wakeDevices.rowValue",
    "wakeDevices.manualName",
    // The inquiry dialog's repository field (#2368): "Repository" is the German word too.
    "inquiry.repo",
    // The CI runner's repository field: "Repository" is the German word too.
    "ciRunner.repo",
    // Repository precedence (#2364): "Normal" is the German word too.
    "weight.normal",
    // The memory page (#2075): "Memory" is the product word in German too; "Status" and "Text".
    ...MEMORY_SAME,
    "memory.row",
    "memory.pageTitle",
    "memory.fieldStatus",
    "memory.fieldText",
    // "{time}: {state}", an hour of the status history and its state.
    "health.markHour",
    // "{machines}: {figure}", a machine name in front of a figure (#1859).
    "kpi.onMachines",
    // The annotation editor's "Orange" and "Text" (#1857), the same words in German.
    "annotate.colorOrange",
    "annotate.toolText",
    // The phone app's help (#2116): "Autopilot" and "Feedback", the same words in German.
    "mobileHelp.termAutopilot",
    "mobileHelp.feedbackTitle",
    // The prompt library (#1820): file format names, the export's file name and the "git" tag.
    ...PROMPT_SAME,
    // "{gb} GB", a size on the Storage bar (#1809); every language writes GB.
    "storage.gbValue",
    // The review level "Standard" (#2134), the same word in German.
    "prReview.levelStandard",
    // "Prompts", "Prompt", "Format" and the English example tags, the same in German.
    "prompts.button",
    "prompts.fieldText",
    "prompts.exportFormat",
    "prompts.exReviewTag",
    "prompts.exTestsTag",
    "prompts.exPlanTag",
    "kpi.usageAgent",
    // "Agent" column header of the combined weekly usage table (#2411).
    "kpi.usageWeeksAgent",
    // "≈ {amount}", the short estimated cost (#1713).
    "kpi.spendShort",
    "storage.kindAndroidSdk",
    // The batch bar's "Labels …" and "Release …" (#1707), the same loanwords in German.
    "releaseBatch.labels",
    "releaseBatch.release",
    "releaseBatch.filterRelease",
    // Counts of the start dialog (#1421) read "12/33" everywhere.
    // "Triage", the same word in German.
    "workers.kindTriage",
    // "Details", the fold of a collapsed block in an issue text: the same word in German.
    "detail.detailsSummary",
    // "Triage: {issue}", the status bar entry while a call runs (#1471).
    "triage.footerNew",
    // "{repo}: {done}", the note after switching the autopilot on (#380).
    "overview.prepareDone",
    ...SHARED,
    // "Worktree agent-session/…": the git term and a branch name (#991).
    "ownSession.inWorktree",
    // Release sessions and runs (#1146): "Release v1.4.0", "Terminal", "Agent", "Name", "Version".
    "ownSession.release",
    "ownSession.terminal",
    "releaseRun.modeTerminal",
    "releaseRun.nameField",
    "releaseRun.runRow",
    "releaseRun.runTitle",
    "releaseRun.versionField",
    // Release settings (#1147): "Label" and the SemVer parts "Major", "Minor", "Patch".
    "releaseSetup.attrLabel",
    "releaseSetup.partMajor",
    "releaseSetup.partMinor",
    "releaseSetup.partPatch",
    "releaseSetup.sourceLabel",
    // The forge's milestone is a "Release" for the user: "Release", "Releases", "Release {title}".
    "chatTriggers.detailMilestone",
    "dashboard.milestoneTitle",
    "settings.ruleMilestones",
    // Section names of a repository's settings (#926) and its search group "Repository · x".
    "repoSettings.sectionAutopilot",
    "repoSettings.sectionReleases",
    "repoSettings.searchGroup",
    // The list separator ", " is the same in Latin and Devanagari script.
    "health.hostWaitPlatformJoin",
    // "#7 in repo": the same words in both languages (#939).
    "native.controlAlertItem",
    "native.controlAlertQuestionBody",
    "repoItems.kindIssue",
    "repoItems.labels",
    "repoItems.rowLabel",
    "questions.rowLabel",
    "hygiene.branch",
    "health.subjectAccount",
    "skills.title",
    "skills.permAutomation",
    "limits.bar",
    "mobile.status",
    "mobile.releases",
    "mobile.releaseVersion",
    // "Repos", the short tab label in both languages.
    "mobile.tabRepositories",
    "onboarding.setupReposTitle",
    "onboarding.setupDetails",
    "onboarding.setupPartLabels",
    "rights.modeOrchestrator",
    "rights.roleNameAdmin",
    "overview.repoTitle",
    "overview.side",
    "overview.sortAlphabetical",
    "overview.sumPulls",
    "picker.groupMembers",
    "picker.groupRepos",
    "chatTriggers.detailRepo",
    "chatTriggers.groupRepos",
    "chatTriggers.kindIssue",
    "chatTriggers.refRepo",
    "dashboard.chatAssistant",
    "dashboard.groupByRepo",
    "dashboard.groupByStatus",
    "dashboard.itemPull",
    "dashboard.labelReview",
    "dashboard.labelsAction",
    "dashboard.labelsStatus",
    "dashboard.orchScore",
    "board.filterChecks",
    "board.filterLabel",
    "board.filterRepo",
    "board.orphanOpen",
    "board.sheetLabels",
    "board.sheetRepo",
    "board.pageRelease",
    "board.pageWork",
    "dashboard.repo",
    "dashboard.termLive",
    "dashboard.termOpen",
    "dashSearch.repoAdd",
    "doctor.stateProblem",
    // "Screenshots (optional)": the loanword the German app uses (#207).
    "feedback.screenshots",
    "filter.filter",
    "filter.filterActive",
    "filter.groupRepos",
    "filter.groupStatus",
    "filter.subjectIssue",
    "guide.releasesTitle",
    "health.componentDispatcher",
    "health.componentTriage",
    "health.details",
    "health.title",
    "health.version",
    "hosts.factSystem",
    "hosts.portLabel",
    "native.chatRepo",
    "onboarding.phaseOrchestrator",
    "onboarding.phaseRepos",
    "questions.groupCount",
    "questions.intakeByRepo",
    // "Release {title}", "Release" and "Version" are German words too.
    "releasePlan.addRelease",
    "releasePlan.chipHint",
    "releasePlan.nameField",
    // "Details" is a German word too.
    "releasePlan.whyDetail",
    // "Label", "Labels": the forge term in German too (#1439).
    "releasePick.filterTopic",
    "releasePick.labels",
    // "Autopilot:" is the same word in German.
    "releaseFocus.labelShort",
    // The repo page's autopilot switch (#1075).
    "overview.workSwitch",
    // "Autopilot" and "Version" in the release menu and its sheet (#1499).
    "releaseMenu.autopilot",
    "releaseMenu.version",
    // "Release": the same word in German (#1461).
    "newTask.releaseLabel",
    "repoDetail.back",
    "repoDetail.routeLabel",
    "repoDetail.routeTo",
    ...MERGE_STYLES,
    "projectSetup.name",
    "projectSetup.repo",
    "projectSetup.stepLabels",
    "settings.dispatcher",
    "settings.dispatcherHidden",
    "settings.dispatcherTrusted",
    "settings.forgeLabel",
    "settings.groupSystem",
    "settings.modeOrchestrator",
    "settings.nameLabel",
    "settings.pasteLabel",
    "settings.repoAuto",
    "settings.repos",
    "settings.accentOrange",
    "settings.skill",
    "settings.viewKindIssue",
    "settings.viewRepos",
    "setup.svcDispatcher",
    "shell.errorAccount",
    "shell.tabChat",
    "shortcuts.keyEnter",
    "shortcuts.keyEscape",
  ],
  "zh-Hans": [
    ...MEMORY_SAME,
    // The glossary keeps the loanwords "Repo" and "Issue" (#1091).
    "chatTriggers.detailRepo",
    "chatTriggers.kindIssue",
    "chatTriggers.refRepo",
    "dashboard.groupByRepo",
    "dashboard.repo",
    "filter.groupRepos",
    "native.chatRepo",
    "projectSetup.repo",
    "questions.intakeByRepo",
    "repoItems.kindIssue",
    // The prompt library (#1820): file format names, the export's file name and the "git" tag.
    ...PROMPT_SAME,
    // "{gb} GB", a size on the Storage bar (#1809); every language writes GB.
    "storage.gbValue",
    "storage.kindAndroidSdk",
    // "≈ {amount}", the short estimated cost (#1713).
    "kpi.spendShort",
    "limits.percent",
    ...SHARED,
    "hosts.charQuoted",
    "overview.sortAlphabetical",
    ...KEY_CAPS,
    "settings.keyCtrl",
    "settings.keyDelete",
    "settings.keyShift",
  ],
  hi: [
    "wakeDevices.rowValue",
    ...MEMORY_SAME,
    // "{time}: {state}", an hour of the status history and its state.
    "health.markHour",
    // The prompt library (#1820): file format names, the export's file name and the "git" tag.
    ...PROMPT_SAME,
    // "{gb} GB", a size on the Storage bar (#1809); every language writes GB.
    "storage.gbValue",
    // The example tags stay the English words a Hindi developer types.
    "prompts.exReviewTag",
    "prompts.exTestsTag",
    "prompts.exPlanTag",
    "prompts.exBugTag",
    // "{machines}: {figure}", a machine name in front of a figure (#1859).
    "kpi.onMachines",
    "kpi.usageAgent",
    // "≈ {amount}", the short estimated cost (#1713).
    "kpi.spendShort",
    "storage.kindAndroidSdk",
    // "{repo}: {done}", the note after switching the autopilot on (#380).
    "overview.prepareDone",
    // “{name}”: {problem}, a refused file (#1459).
    "newTask.fileProblem",
    // “{id}”: {reason}, an automation the core refused (#1088).
    "automations.coreSchedule",
    "health.hostWaitPlatformJoin",
    "repoItems.rowLabel",
    "questions.rowLabel",
    "limits.dateTime",
    "limits.percent",
    ...SHARED,
    "hosts.charQuoted",
    "health.subjectAccount",
    "overview.sortAlphabetical",
    ...MERGE_STYLES,
    "dashSearch.chipQuery",
    "dashboard.itemPull",
    "shell.errorAccount",
    "settings.keyCtrl",
    "settings.keyDelete",
    "settings.keyShift",
    ...KEY_CAPS,
  ],
  es: [
    // The CI runner's status line: "no" is the Spanish word too.
    "ciRunner.no",
    "wakeDevices.rowValue",
    // "tokens" is the Spanish word too, as on the memory page (#2236).
    "mobile.memoryTokens",
    // Repository precedence (#2364): "Normal" is the Spanish word too.
    "weight.normal",
    // A review's row (#2386): pull request, time, duration, tokens and cost only.
    "prReview.recentRow",
    ...MEMORY_SAME,
    // "{time}: {state}" and "{ok}/{seen} h" of the status history; "Workers" is the loanword.
    "health.figureWorkers",
    "health.historyShare",
    "health.markHour",
    // "Workers: –", the status bar's worker count without a dispatcher.
    "workerBar.offline",
    // The prompt library (#1820): file format names, the export's file name and the "git" tag.
    ...PROMPT_SAME,
    // "{gb} GB", a size on the Storage bar (#1809); every language writes GB.
    "storage.gbValue",
    // "Prompts", "Prompt" and "plan", the same in Spanish.
    "prompts.button",
    "prompts.fieldText",
    "prompts.exPlanTag",
    // "{machines}: {figure}", a machine name in front of a figure (#1859).
    "kpi.onMachines",
    "kpi.usageAgent",
    // "≈ {amount}", the short estimated cost (#1713).
    "kpi.spendShort",
    "storage.kindAndroidSdk",
    // "No", the same word in Spanish (phone answer, #1687).
    "mobile.no",
    // "Repos", the short tab label (es keeps the loanword).
    "mobile.tabRepositories",
    "startDialog.lineCount",
    "startDialog.stateError",
    // "{repo}: {done}", the note after switching the autopilot on (#380).
    "overview.prepareDone",
    // "Worktree agent-session/…": the git term and a branch name (#991).
    "ownSession.inWorktree",
    // "Terminal" of a release session (#1146).
    "ownSession.terminal",
    "releaseRun.modeTerminal",
    // "Workers", the coding agents' name in the app (#926).
    "repoSettings.sectionWorkers",
    "health.hostWaitPlatformJoin",
    "repoItems.kindIssue",
    "repoItems.rowLabel",
    "questions.rowLabel",
    "limits.dateTime",
    "board.pagePulls",
    "board.pageWork",
    "onboarding.setupReposTitle",
    "repoDetail.routeTo",
    ...SHARED,
    "health.subjectAccount",
    "skills.title",
    "health.componentWorkers",
    "kpi.workers",
    "health.stateError",
    "overview.reasonPull",
    "overview.sortAlphabetical",
    // "No" is the same word in Spanish.
    "questions.intakeByRepo",
    "questions.intakeNo",
    "chatTriggers.argRepo",
    "chatTriggers.argScope",
    "chatTriggers.detailRepo",
    "chatTriggers.groupRepos",
    "chatTriggers.kindIssue",
    "chatTriggers.refRepo",
    "dashboard.chatToolError",
    "dashboard.groupByRepo",
    "dashboard.itemPull",
    "dashboard.termOpen",
    "dashboard.total",
    "dashSearch.repoAdd",
    "detail.no",
    "hosts.stateError",
    // The macOS Spanish menu says "Zoom" too.
    "native.menuBarZoom",
    "setup.svcDispatcher",
    ...MERGE_STYLES,
    "settings.dispatcher",
    "settings.dispatcherTrusted",
    "settings.dispatcherWorkers",
    "agentsPage.roleWorkers",
    "agentsPage.roles",
    "agentsPage.rolesShort",
    "settings.viewKindIssue",
    // The glossary keeps the loanword "issue" (#1091).
    "filter.subjectIssue",
    "settings.viewKindPull",
    "settings.viewRepos",
    "settingsNav.general",
    "shell.errorAccount",
    "shell.tabChat",
    "limits.fiveHourShort",
    "limits.workers",
    "settings.keyCtrl",
    "shortcuts.groupGeneral",
    "shortcuts.keyEscape",
  ],
  ar: [
    "wakeDevices.rowValue",
    ...MEMORY_SAME,
    // "{time}: {state}", an hour of the status history and its state.
    "health.markHour",
    // The prompt library (#1820): file format names, the export's file name and the "git" tag.
    ...PROMPT_SAME,
    // "{gb} GB", a size on the Storage bar (#1809); every language writes GB.
    "storage.gbValue",
    // "{machines}: {figure}", a machine name in front of a figure (#1859).
    "kpi.onMachines",
    "kpi.usageAgent",
    // "≈ {amount}", the short estimated cost (#1713).
    "kpi.spendShort",
    // "{span}", the time left read on from the label "مدة كفاية الحصة" (#1874).
    "kpi.forecastLeadOut",
    "storage.kindAndroidSdk",
    // "{repo}: {done}", the note after switching the autopilot on (#380).
    "overview.prepareDone",
    "repoItems.rowLabel",
    "questions.rowLabel",
    "limits.dateTime",
    ...SHARED,
    "health.subjectAccount",
    ...MERGE_STYLES,
    "dashboard.itemPull",
    "shell.errorAccount",
    "settings.keyCtrl",
    "settings.keyDelete",
    "settings.keyShift",
    ...KEY_CAPS,
  ],
};

const reference = flatten("de");
const english = flatten("en");

describe("catalogue", () => {
  it.each(LANGS)("%s has exactly the keys of the German reference", (language) => {
    expect([...flatten(language).keys()].sort()).toEqual([...reference.keys()].sort());
  });

  it.each(LANGS)("%s has every plural category its language needs", (language) => {
    const needed = new Intl.PluralRules(LOCALES[language]).resolvedOptions().pluralCategories;
    for (const [key, value] of flatten(language)) {
      if (!isPlural(reference.get(key))) continue;
      expect(isPlural(value), key).toBe(true);
      const plural = value as Plural;
      for (const category of needed) expect(plural[category], `${key}.${category}`).toBeDefined();
    }
  });

  it.each(LANGS)("%s keeps the placeholders of English", (language) => {
    for (const [key, value] of flatten(language)) {
      const expected = placeholders(texts(english.get(key)).join(" "));
      for (const text of texts(value)) {
        const found = placeholders(text);
        expect(
          found.every((name) => expected.includes(name)),
          `${key}: ${text}`,
        ).toBe(true);
      }
      expect(new Set(placeholders(texts(value).join(" "))), key).toEqual(new Set(expected));
    }
  });

  it.each(LANGS.filter((l) => l !== "en"))("%s translates every text", (language) => {
    const allowed = SAME_AS_ENGLISH[language];
    const same = [...flatten(language)]
      .filter(([key, value]) => JSON.stringify(value) === JSON.stringify(english.get(key)))
      .map(([key]) => key)
      .sort();
    expect(same).toEqual([...allowed].sort());
  });
});

describe("done items on the repo page", () => {
  const DONE_KEYS = [
    "repoItems.chipDone",
    "repoItems.chipDoneAtLeast",
    "repoItems.chipDoneBare",
    "repoItems.doneAgo",
    "repoItems.mergedAgo",
    "repoItems.closedAgo",
    "repoItems.rowLabelDone",
    "repoItems.loadMore",
    "repoItems.closedSearchNote",
    "repoItems.noClosed",
  ];

  it.each(LANGS)("%s names the done chip, the closing time and the paging", (language) => {
    const all = flatten(language);
    for (const key of DONE_KEYS) {
      const value = all.get(key);
      expect(value, key).toBeDefined();
      for (const text of texts(value)) expect(text.trim(), key).not.toBe("");
    }
    for (const key of ["repoItems.doneAgo", "repoItems.mergedAgo", "repoItems.closedAgo"]) {
      expect(texts(all.get(key)).join(" "), key).toContain("{age}");
    }
    // The former open/closed switch is gone; the chip replaced it.
    expect(all.has("repoItems.scopeLabel")).toBe(false);
  });
});

describe("matchLang and detectLang", () => {
  it.each([
    ["es-MX", "es"],
    ["zh-CN", "zh-Hans"],
    ["zh-SG", "zh-Hans"],
    ["zh-Hans", "zh-Hans"],
    ["ar-EG", "ar"],
    ["de-AT", "de"],
    ["hi-IN", "hi"],
    ["en-US", "en"],
  ])("maps %s to %s", (tag, expected) => {
    expect(matchLang(tag)).toBe(expected);
  });

  it("does not offer Simplified Chinese for Traditional Chinese", () => {
    expect(matchLang("zh-TW")).toBeNull();
    expect(matchLang("zh-Hant-HK")).toBeNull();
  });

  it("takes the first supported preference and falls back to English", () => {
    expect(detectLang(["fr-FR", "de-AT", "en"])).toBe("de");
    expect(detectLang(["zh-TW", "fr"])).toBe("en");
    expect(detectLang([])).toBe("en");
  });
});

describe("System with the shell's system languages (#1121)", () => {
  // The shell starts with the chosen language, so navigator.languages names that one.
  it("follows the system's languages, not the webview's, once the choice is System", () => {
    try {
      setLanguage("de");
      setSystemLanguages(["es-US", "en-US"]);
      expect(lang).toBe("de");
      setLanguage("system");
      expect(lang).toBe("es");
      setSystemLanguages(["ar-EG"]);
      expect(lang).toBe("ar");
    } finally {
      setSystemLanguages([]);
      setLanguage("en");
    }
  });
});

describe("pluralForm", () => {
  const arabic: Plural = {
    zero: "zero",
    one: "one",
    two: "two",
    few: "few",
    many: "many",
    other: "other",
  };

  it.each([
    [0, "zero"],
    [1, "one"],
    [2, "two"],
    [3, "few"],
    [11, "many"],
    [100, "other"],
  ])("Arabic %d takes the %s form", (count, form) => {
    expect(pluralForm("ar", arabic, count)).toBe(form);
  });

  it("falls back to other when a form is missing", () => {
    expect(pluralForm("de", { other: "x" }, 1)).toBe("x");
  });
});

/** "xFor" texts that never name a control showing "x": tooltips and icon-only buttons. */
const FOR_NOT_NAMES = new Set([
  "board.openForgeFor",
  "board.sessionFor",
  "agentSession.openFor",
  // The release row's session mark is an icon; "sessionRunning" is its tooltip (#1146).
  "releaseRun.sessionRunningFor",
  // The release row's remove mark is an icon; "action" is its tooltip (#1476).
  "releaseRemove.actionFor",
  // The flag and the plus of an issue are icons; "change" and "take" are their tooltips (#1530).
  "releaseMembers.changeFor",
  "releaseMembers.takeFor",
]);

describe("label in name (#337)", () => {
  // A control showing one text and announcing another cannot be called by what it shows
  // (voice control, WCAG 2.5.3): every "xLabel" name contains its visible "x".
  it.each(LANGS)("%s names start from the visible text", (language) => {
    const table = flatten(language);
    const misses: string[] = [];
    for (const [key, value] of table) {
      // The repo search shows its label as text; "repoSearch" is only the placeholder.
      if (key === "filter.repoSearchLabel") continue;
      // Tooltips, or names of icon-only buttons; beside their text the text is the name.
      if (FOR_NOT_NAMES.has(key)) continue;
      // "xLabel", and "xFor" (the visible "x" naming its subject, e.g. "Show output: run for #4").
      const suffix = key.endsWith("Label") ? "Label" : key.endsWith("For") ? "For" : null;
      if (suffix === null || typeof value !== "string") continue;
      const shown = table.get(key.slice(0, -suffix.length));
      if (typeof shown !== "string" || shown.includes("{")) continue;
      if (!value.toLocaleLowerCase().includes(shown.toLocaleLowerCase()))
        misses.push(`${key}: ${value}`);
    }
    expect(misses).toEqual([]);
  });
});

describe("formatSoon", () => {
  // The report: on Thursday, 19 Nov 2026, Claude said "your weekly limit resets Nov 22, 7am";
  // the worker tile said "Pausiert bis So. 07:00", the same moment in the user's own time zone.
  it("names the weekday of a reset within six days, in local time", () => {
    const reset = new Date(2026, 10, 22, 7, 0).getTime();
    const now = new Date(2026, 10, 19, 19, 20).getTime();
    setLanguage("de");
    expect(formatSoon(reset, now)).toMatch(/^So\.?,? 07:00$/);
    setLanguage("en");
    expect(formatSoon(reset, now)).toMatch(/^Sun,? 07:00/);
    // Today only the time, beyond six days the date.
    expect(formatSoon(new Date(2026, 10, 19, 22, 0).getTime(), now)).toMatch(/^(22:00|10:00\sPM)$/);
    expect(formatSoon(new Date(2026, 10, 27, 7, 0).getTime(), now)).toMatch(/Nov/);
  });
});

describe("formatDuration (#1846)", () => {
  const HOUR = 3_600_000;
  const left = 5 * 24 * HOUR + 22 * HOUR + 40 * 60_000;

  it("writes days and hours in every language, rounded down", () => {
    const expected: Record<Lang, string> = {
      de: "5 T 22 Std.",
      en: "5d 22h",
      "zh-Hans": "5天22小时",
      hi: "5 दिन 22 घं॰",
      es: "5 d 22 h",
      ar: "5 ي 22 س",
    };
    try {
      for (const language of LANGS) {
        setLanguage(language);
        expect(formatDuration(left)).toBe(expected[language]);
      }
    } finally {
      setLanguage("en");
    }
  });

  it("drops a zero part and goes down to minutes, at least one", () => {
    setLanguage("de");
    try {
      expect(formatDuration(3 * 24 * HOUR + 59 * 60_000)).toBe("3 T");
      expect(formatDuration(21 * HOUR + 59 * 60_000)).toBe("21 Std. 59 Min.");
      expect(formatDuration(4 * HOUR)).toBe("4 Std.");
      expect(formatDuration(42 * 60_000 + 59_000)).toBe("42 Min.");
      expect(formatDuration(5_000)).toBe("1 Min.");
    } finally {
      setLanguage("en");
    }
  });
});

describe("placeholders in right-to-left texts (#1056)", () => {
  const FSI = "\u2068";
  const PDI = "\u2069";

  it("isolates text values together with a leading @ in Arabic", () => {
    setLanguage("ar");
    try {
      const text = t("workerAccount.checkOk", { login: "alex" });
      expect(text).toContain(`${FSI}@alex${PDI}`);
      expect(t("workerAccount.botLabel", { host: "homelab/delta-web" })).toContain(
        `${FSI}homelab/delta-web${PDI}`,
      );
      expect(tp("storage.partWorktreesValue", 2, { size: "1.2 GB" })).toContain(
        `${FSI}1.2 GB${PDI}`,
      );
    } finally {
      setLanguage("en");
    }
  });

  it("leaves left-to-right languages and texts for the forge plain", () => {
    setLanguage("en");
    expect(t("workerAccount.checkOk", { login: "alex" })).toBe(
      "@alex can work in every checked repo.",
    );
    setLanguage("ar");
    try {
      expect(tFor("ar", "workerAccount.checkOk", { login: "alex" })).not.toMatch(/[\u2066-\u2069]/);
      // An empty value adds no isolate.
      expect(t("workerAccount.checkLabel", { host: "" })).not.toContain(FSI);
    } finally {
      setLanguage("en");
    }
  });

  it("keeps fixed paths in Arabic texts isolated left to right", () => {
    const misses = [...flatten("ar")]
      .filter(([, value]) => typeof value === "string" && /(^|[^\u2066])~\//.test(value))
      .map(([key]) => key);
    expect(misses).toEqual([]);
  });
});

describe("setup mode hint (#1338)", () => {
  it("describes the button in the future, not as a running check", () => {
    for (const language of LANGS) {
      expect(tFor(language, "setup.modeHint")).not.toBe(tFor(language, "setup.hint"));
    }
    expect(tFor("de", "setup.modeHint")).not.toMatch(/gerade/);
  });
});

describe("the drop and paste hint beside 'Attach file' (#2196)", () => {
  // Documents go in as well as images, in the new-task dialog and in an answer.
  it("speaks of files, not only images, in every language", () => {
    const expected: Record<Lang, string> = {
      de: "oder Dateien hineinziehen oder mit ⌘V einfügen",
      en: "or drag files here or paste them with ⌘V",
      "zh-Hans": "或将文件拖到此处，或用 ⌘V 粘贴",
      hi: "या फ़ाइलें यहाँ खींचें या ⌘V से चिपकाएँ",
      es: "o arrastra archivos aquí o pégalos con ⌘V",
      ar: "أو اسحب الملفات إلى هنا أو الصقها بـ ⁦⌘V⁩",
    };
    for (const language of LANGS) {
      expect(tFor(language, "newTask.pasteHint", { mod: "⌘" })).toBe(expected[language]);
    }
  });
});
