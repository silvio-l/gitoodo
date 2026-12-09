import { searchInputProps } from "../../ui/searchInput";
import { useEffect, useId, useRef, useState, type ReactNode } from "react";
import type { BuildInfo } from "../../core/api";
import type { Settings } from "../../core/types";
import { t, tIn, tp, type MessageKey } from "../../i18n";
import { AdvancedSection } from "./AdvancedSection";
import {
  AutostartRow,
  Page,
  SettingsRow,
  aiAssistLabel,
  aiLanguageLabel,
  appModeLabel,
  intervalLabel,
  languageLabel,
  themeLabel,
} from "./GeneralPages";
import { leitstandLabel } from "./LeitstandPage";
import { notificationsSummary, waitingViews } from "./model";
import { RatingRow } from "./RatingRow";
import { QuitServicesRow } from "./QuitServicesRow";
import { SidebarStartRow } from "./SidebarStartRow";
import { DockedRow, dockedLabel } from "./DockedRow";
import { WeeklyReviewRow } from "./WeeklyReviewRow";
import { UsageRow } from "./UsageRow";
import { LogRow, WindowSizeRow } from "./SectionPages";
import { shortcutText } from "./ShortcutPage";
import {
  ENTRY_LABELS,
  GROUP_HINTS,
  GROUP_TITLES,
  LAYOUT,
  SETTINGS_GROUPS,
  groupOf,
  isAdvanced,
  matchesQuery,
  repoSearchItems,
  searchRepoSettings,
  searchSettings,
  searchSection,
  searchTerms,
  entryWaitsForOrchestrator,
  entryShown,
  type RepoSearchItem,
  type SearchItem,
  type SettingsEntry,
  type SettingsGroup,
} from "./structure";
import { Input } from "../../ui/Input";
import { useSearchFocusKey } from "../../ui/SearchField";
import { Card } from "../../ui/Card";

export function groupTitle(group: SettingsGroup): string {
  return t(GROUP_TITLES[group]);
}

/** Test id of an entry's element; the window size row kept its older kebab-case id. */
function entryTestId(entry: SettingsEntry): string {
  return `settings-${entry === "windowSize" ? "window-size" : entry}`;
}

interface EntryText {
  readonly label: string;
  readonly value?: string;
  /** Further words the search finds the entry by, e.g. the title of a page merged into it. */
  readonly keywords?: string;
}

/** Label and current value of every entry, as the rows show them and the search matches them. */
function entryTexts(settings: Settings): Readonly<Record<SettingsEntry, EntryText>> {
  const off = settings.disabled_repos.length;
  const counted = waitingViews(settings.views).filter((v) => v.counts_in_tray).length;
  return {
    accounts: { label: t(ENTRY_LABELS.accounts) },
    worker: { label: t(ENTRY_LABELS.worker) },
    repos: {
      label: t(ENTRY_LABELS.repos),
      value: off === 0 ? t("settings.reposAll") : tp("settings.reposOff", off),
    },
    views: {
      label: t(ENTRY_LABELS.views),
      // The sync interval lives on this page; the row says so first, so "how often" is found by
      // reading the group, not only by searching (#337).
      value: `${t("settings.interval")} ${intervalLabel(settings.poll_interval_secs)} · ${tp("settings.viewsCounted", counted)}`,
      keywords: `${t("settings.interval")} ${intervalLabel(settings.poll_interval_secs)}`,
    },
    mode: {
      label: t(ENTRY_LABELS.mode),
      value: appModeLabel(settings),
      keywords: `${t("setup.entry")} ${t("setup.entryValue")}`,
    },
    chat: {
      label: t(ENTRY_LABELS.chat),
      value: settings.chat.enabled ? t("settings.on") : t("settings.off"),
    },
    mobile: { label: t(ENTRY_LABELS.mobile), value: t("mobile.title") },
    codingAgents: {
      label: t(ENTRY_LABELS.codingAgents),
      value: t("agentsPage.rowValue"),
      keywords: t("agentsPage.synonyms"),
    },
    aiAssist: { label: t(ENTRY_LABELS.aiAssist), value: aiAssistLabel(settings.ai) },
    skill: {
      label: t(ENTRY_LABELS.skill),
      value: `${t("skills.questions")} · ${t("skills.desktopTitle")}`,
    },
    prompts: {
      label: t(ENTRY_LABELS.prompts),
      value: t("prompts.rowValue"),
      keywords: t("prompts.synonyms"),
    },
    memory: {
      label: t(ENTRY_LABELS.memory),
      value: t("memory.rowValue"),
      keywords: t("memory.synonyms"),
    },
    dispatcher: { label: t(ENTRY_LABELS.dispatcher), value: t("settings.dispatcherValue") },
    automations: { label: t(ENTRY_LABELS.automations), value: t("automations.rowValue") },
    hosts: { label: t(ENTRY_LABELS.hosts), value: t("hosts.rowValue") },
    wakeDevices: {
      label: t(ENTRY_LABELS.wakeDevices),
      value: t("wakeDevices.rowValue"),
      keywords: t("wakeDevices.synonyms"),
    },
    leitstand: { label: t(ENTRY_LABELS.leitstand), value: leitstandLabel(settings) },
    notifications: {
      label: t(ENTRY_LABELS.notifications),
      value: t(notificationsSummary(settings.notifications, settings.reminder.enabled)),
    },
    permissions: { label: t(ENTRY_LABELS.permissions) },
    rating: { label: t(ENTRY_LABELS.rating) },
    weeklyReview: { label: t(ENTRY_LABELS.weeklyReview) },
    usage: { label: t(ENTRY_LABELS.usage) },
    language: {
      label: t(ENTRY_LABELS.language),
      value: languageLabel(settings.language),
      keywords: `${t("settings.aiLanguage")} ${aiLanguageLabel(settings.ai)}`,
    },
    theme: { label: t(ENTRY_LABELS.theme), value: themeLabel(settings.theme) },
    shortcut: {
      label: t(ENTRY_LABELS.shortcut),
      value: shortcutText(settings.global_shortcut),
      keywords: t("settings.singleKeys"),
    },
    docked: { label: dockedLabel() },
    autostart: { label: t(ENTRY_LABELS.autostart) },
    quitServices: { label: t(ENTRY_LABELS.quitServices) },
    backup: { label: t(ENTRY_LABELS.backup), value: t("settings.backupValue") },
    storage: { label: t(ENTRY_LABELS.storage), value: t("storage.rowValue") },
    windowSize: { label: t(ENTRY_LABELS.windowSize) },
    sidebarStart: { label: t(ENTRY_LABELS.sidebarStart) },
    log: { label: t(ENTRY_LABELS.log) },
    help: { label: t(ENTRY_LABELS.help) },
    about: { label: t(ENTRY_LABELS.about) },
  };
}

/** What the settings search looks through, built once per settings and language. */
export interface SettingsSearchSource {
  readonly items: readonly SearchItem[];
  /** Every section of every repository (#926); empty where repository hits are not wanted. */
  readonly repoItems: readonly (SearchItem & { readonly target: RepoSearchItem })[];
  /** Words that find the support page (#337); `null` where it is not offered. */
  readonly supportText: string | null;
  /** The sync interval as the views page shows it: finds that section of the page. */
  readonly intervalValue: string;
}

/** One settings entry the search found, with the part of its page it points at. */
export interface SettingsEntryHit {
  readonly id: SettingsEntry;
  readonly label: string;
  readonly group: string;
  readonly section: "interval" | undefined;
}

export interface SettingsHits {
  readonly entries: readonly SettingsEntryHit[];
  readonly repos: readonly RepoSearchItem[];
  readonly support: boolean;
}

const NO_SETTINGS_HITS: SettingsHits = { entries: [], repos: [], support: false };

/**
 * The one source of settings hits (#1570): the settings' own search and the jump palette both
 * read it, so a term finds the same entries in both places.
 */
export function settingsSearchSource(
  settings: Settings,
  options: {
    readonly repos?: readonly { readonly account: string; readonly repo: string }[];
    readonly support?: boolean;
    readonly build?: BuildInfo | null;
  } = {},
): SettingsSearchSource {
  const texts = entryTexts(settings);
  const english = (key: MessageKey) => tIn("en", key);
  const items = SETTINGS_GROUPS.flatMap((group) =>
    [...LAYOUT[group].common, ...LAYOUT[group].advanced]
      // The orchestrator account section exists only in orchestrator mode.
      .filter((id) => entryShown(id, settings.app_mode, options.build?.os))
      .map((id) => {
        const text = texts[id];
        const terms = searchTerms(id, t, english, options.build?.store);
        return {
          id,
          ...text,
          keywords: [text.keywords, terms].filter(Boolean).join(" "),
          group: groupTitle(group),
        };
      }),
  );
  return {
    items,
    repoItems: repoSearchItems(options.repos ?? [], t, english),
    supportText:
      options.support === false
        ? null
        : [
            t("support.entry"),
            t("support.entryHint"),
            t("settingsNav.synSupport"),
            tIn("en", "settingsNav.synSupport"),
          ].join(" "),
    intervalValue: intervalLabel(settings.poll_interval_secs),
  };
}

/** The settings, repository settings and support page `query` finds; nothing for an empty one. */
export function findSettings(query: string, source: SettingsSearchSource): SettingsHits {
  if (query.trim() === "") return NO_SETTINGS_HITS;
  const english = (key: MessageKey) => tIn("en", key);
  return {
    entries: searchSettings(query, source.items).map((hit) => ({
      id: hit.id,
      label: hit.label,
      group: hit.group,
      section: searchSection(hit.id, query, source.intervalValue, t, english),
    })),
    repos: searchRepoSettings(query, source.repoItems),
    support: source.supportText !== null && matchesQuery(query, source.supportText),
  };
}

/** Overview: the settings search and one row per group. */
export function SettingsOverview({
  settings,
  build,
  query,
  onQueryChange,
  onGroup,
  onEntry,
  onSupport,
  footer,
  current,
  repos = [],
  onRepoSection,
}: {
  readonly settings: Settings;
  readonly build?: BuildInfo | null;
  /** Repositories whose settings the search finds (#926). */
  readonly repos?: readonly { readonly account: string; readonly repo: string }[];
  /** Opens one repository's settings at a section, from a search hit. */
  readonly onRepoSection?: (hit: RepoSearchItem) => void;
  readonly query: string;
  readonly onQueryChange: (query: string) => void;
  /** Group whose page shows next to the list (#493); none while pushed. */
  readonly current?: SettingsGroup | undefined;
  readonly onGroup: (group: SettingsGroup) => void;
  /** A search result: opens the entry's page, or its group scrolled to it. */
  readonly onEntry: (entry: SettingsEntry, focusSection?: "interval") => void;
  readonly footer: ReactNode;
  /** Opens the support page, which the search also finds by its own words (#337). */
  readonly onSupport?: () => void;
}) {
  const statusId = useId();
  const searching = query.trim().length > 0;
  // Built only while searching, in the current language; a few entries per repository.
  const source = settingsSearchSource(settings, {
    build: build ?? null,
    repos: onRepoSection === undefined || !searching ? [] : repos,
    support: onSupport !== undefined,
  });
  const found = findSettings(query, source);
  const hits = found.entries;
  const repoHits = found.repos;
  const support = found.support && onSupport !== undefined ? onSupport : null;
  const count = hits.length + repoHits.length + (support === null ? 0 : 1);
  const results = useRef<HTMLElement>(null);
  const searchInput = useRef<HTMLInputElement>(null);
  useSearchFocusKey(searchInput);
  const open = (hit: SettingsEntryHit) => {
    onEntry(hit.id, hit.section);
  };
  return (
    <>
      <div className="settings-search" role="search" data-testid="settings-search-region">
        <label className="visually-hidden" htmlFor="settings-search">
          {t("settingsNav.searchPlaceholder")}
        </label>
        <Input
          id="settings-search"
          ref={searchInput}
          className="settings-search__input"
          type="search"
          {...searchInputProps}
          autoComplete="off"
          spellCheck={false}
          placeholder={t("settingsNav.searchPlaceholder")}
          aria-describedby={searching ? statusId : undefined}
          value={query}
          onChange={(e) => {
            onQueryChange(e.target.value);
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape" && query !== "") {
              e.stopPropagation();
              onQueryChange("");
            }
            // Return opens the best hit; Down moves into the results (#337).
            const first = hits[0];
            const firstRepo = repoHits[0];
            if (!searching || (first === undefined && firstRepo === undefined && support === null))
              return;
            if (e.key === "Enter") {
              e.preventDefault();
              if (first !== undefined) open(first);
              else if (firstRepo !== undefined) onRepoSection?.(firstRepo);
              else support?.();
            } else if (e.key === "ArrowDown") {
              const target = results.current?.querySelector<HTMLElement>("button");
              if (target) {
                e.preventDefault();
                target.focus();
              }
            }
          }}
          data-testid="settings-search"
        />
      </div>
      {searching ? (
        <section
          ref={results}
          className="settings-section"
          aria-label={t("settingsNav.search")}
          data-testid="settings-search-results"
        >
          <p
            id={statusId}
            className="section-header__meta"
            role="status"
            data-testid="settings-search-status"
          >
            {count === 0 ? t("settingsNav.searchNone") : tp("settingsNav.searchCount", count)}
          </p>
          {count > 0 && (
            <Card as="ul" data-testid="settings-search-results">
              {hits.map((hit) => (
                <SettingsRow
                  key={hit.id}
                  id={`search-result-${hit.id}`}
                  label={hit.label}
                  value={hit.group}
                  onOpen={() => {
                    open(hit);
                  }}
                />
              ))}
              {repoHits.map((hit) => (
                <SettingsRow
                  key={`${hit.account}/${hit.repo}/${hit.section}`}
                  id={`search-result-repo-${hit.section}`}
                  label={hit.label}
                  value={hit.group}
                  onOpen={() => {
                    onRepoSection?.(hit);
                  }}
                />
              ))}
              {support !== null && (
                <SettingsRow
                  id="search-result-support"
                  label={t("support.entry")}
                  value={t("support.entryHint")}
                  onOpen={support}
                />
              )}
            </Card>
          )}
        </section>
      ) : (
        <section
          className="settings-section"
          aria-label={t("settings.title")}
          data-testid="settings-groups"
        >
          <Card as="ul">
            {SETTINGS_GROUPS.map((group) => (
              <SettingsRow
                key={group}
                id={`group-${group}`}
                label={groupTitle(group)}
                value={t(GROUP_HINTS[group])}
                subtitle
                current={group === current}
                onOpen={() => {
                  onGroup(group);
                }}
              />
            ))}
          </Card>
        </section>
      )}
      {!searching && footer}
    </>
  );
}

const CONTROLS = "button, input, select, textarea";

/**
 * Element a search jump focuses inside an entry: the entry itself when it is a control (a row that
 * opens a page), its only control, or else its heading. Never just the first of several controls,
 * which on the accounts list would be "Remove" of the first account (#1016).
 */
function jumpTarget(entry: HTMLElement): HTMLElement {
  if (entry.matches(CONTROLS)) return entry;
  const controls = entry.querySelectorAll<HTMLElement>(CONTROLS);
  const only = controls.length === 1 ? controls[0] : undefined;
  if (only !== undefined) return only;
  const labelledBy = entry.getAttribute("aria-labelledby");
  const heading = labelledBy === null ? null : document.getElementById(labelledBy);
  const target = heading ?? entry;
  if (!target.matches(CONTROLS) && !target.hasAttribute("tabindex")) target.tabIndex = -1;
  return target;
}

/**
 * Puts the entry into view and focus once the group page shows it (a search jump). `jump` changes
 * with every jump, so Return on a hit whose page is already open moves focus there again.
 */
/** How long a jump waits for an entry that renders after its data loaded. */
const JUMP_WAIT_MS = 3000;

function useFocusEntry(focus: SettingsEntry | undefined, jump: number | undefined) {
  useEffect(() => {
    if (focus === undefined) return undefined;
    const selector = `[data-testid="${entryTestId(focus)}"]`;
    const land = (): boolean => {
      const target = document.querySelector<HTMLElement>(selector);
      if (target === null) return false;
      target.scrollIntoView({ block: "center" });
      jumpTarget(target).focus();
      return true;
    };
    if (land()) return undefined;
    // Sections with their own data (the orchestrator account) appear a moment later.
    const observer = new MutationObserver(() => {
      if (land()) stop();
    });
    const timer = window.setTimeout(() => {
      stop();
    }, JUMP_WAIT_MS);
    const stop = () => {
      observer.disconnect();
      window.clearTimeout(timer);
      document.removeEventListener("pointerdown", stop, true);
      document.removeEventListener("keydown", stop, true);
    };
    observer.observe(document.body, { childList: true, subtree: true });
    // Whoever clicks or types meanwhile keeps their focus.
    document.addEventListener("pointerdown", stop, true);
    document.addEventListener("keydown", stop, true);
    return stop;
  }, [focus, jump]);
}

/** One group: its common entries first, the rarely used ones in a collapsed "Advanced" section. */
export function GroupPage({
  group,
  focus,
  jump,
  settings,
  build,
  onSaved,
  onBack,
  onOpen,
  accounts,
}: {
  readonly group: SettingsGroup;
  /** Entry a search result jumped to; its "Advanced" section opens for it. */
  readonly focus?: SettingsEntry | undefined;
  /** Changes with every search jump, also to the page already shown. */
  readonly jump?: number | undefined;
  readonly settings: Settings;
  readonly build?: BuildInfo | null;
  readonly onSaved: (settings: Settings) => void;
  /** Absent next to the section list, which stays in view (#493). */
  readonly onBack?: (() => void) | undefined;
  /** Opens an entry with its own page (detail pages, setup, backup). */
  readonly onOpen: (entry: SettingsEntry) => void;
  /** The account list, rendered where the layout puts "accounts". */
  readonly accounts: ReactNode;
}) {
  const texts = entryTexts(settings);
  const [advancedOpen, setAdvancedOpen] = useState(
    () => focus !== undefined && groupOf(focus) === group && isAdvanced(focus),
  );
  useFocusEntry(focus, jump);
  const row = (entry: SettingsEntry): ReactNode => {
    switch (entry) {
      case "accounts":
      case "worker":
        return null;
      case "docked":
        return <DockedRow key={entry} settings={settings} onSaved={onSaved} />;
      case "autostart":
        return <AutostartRow key={entry} settings={settings} onSaved={onSaved} />;
      case "quitServices":
        return <QuitServicesRow key={entry} settings={settings} onSaved={onSaved} />;
      case "rating":
        return <RatingRow key={entry} settings={settings} onSaved={onSaved} />;
      case "weeklyReview":
        return <WeeklyReviewRow key={entry} settings={settings} onSaved={onSaved} />;
      case "usage":
        return <UsageRow key={entry} />;
      case "windowSize":
        return <WindowSizeRow key={entry} />;
      case "sidebarStart":
        return <SidebarStartRow key={entry} settings={settings} onSaved={onSaved} />;
      case "log":
        return <LogRow key={entry} />;
      default:
        return (
          <SettingsRow
            key={entry}
            id={entry}
            label={texts[entry].label}
            value={
              // In direct mode the row says that it waits for the orchestrator (#1372); the mode
              // row that switches sits in the same group.
              entryWaitsForOrchestrator(entry, settings.app_mode)
                ? t("settingsNav.orchestratorOnly")
                : (texts[entry].value ?? "")
            }
            onOpen={() => {
              onOpen(entry);
            }}
          />
        );
    }
  };
  const { common, advanced } = LAYOUT[group];
  const rows = common.filter(
    (entry) =>
      entry !== "accounts" && entry !== "worker" && entryShown(entry, settings.app_mode, build?.os),
  );
  return (
    <Page page={`group-${group}`} title={groupTitle(group)} onBack={onBack}>
      {common.includes("accounts") && accounts}
      {rows.length > 0 && (
        <Card as="ul" data-testid={`settings-group-${group}-common`}>
          {rows.map(row)}
        </Card>
      )}
      {advanced.length > 0 && (
        <AdvancedSection
          testId={`settings-group-${group}-advanced`}
          open={advancedOpen}
          onToggle={setAdvancedOpen}
        >
          <Card as="ul">{advanced.map(row)}</Card>
        </AdvancedSection>
      )}
    </Page>
  );
}
