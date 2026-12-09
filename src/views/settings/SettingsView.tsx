import { useCallback, useEffect, useMemo, useRef, useState, type ReactElement } from "react";
import { accountsNeedingToken, getSettings } from "../../core/api";
import type { AccountConfig, AgentKind, Settings } from "../../core/types";
import { setLanguage, t } from "../../i18n";
import { useBuildInfo } from "../../state/useBuildInfo";
import { useRouter } from "../../state/router";
import { useSync } from "../../state/sync";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { AccountsSection } from "./AccountsSection";
import { WorkerAccountSection } from "../workerAccount/WorkerAccountSection";
import { BackupPage } from "./BackupPage";
import { PermissionsPage } from "./PermissionsPage";
import { DetailPageView } from "./SectionPages";
import type { FocusSection } from "./GeneralPages";
import { GroupPage, SettingsOverview, groupTitle } from "./SettingsGroups";
import { PageBackLabel, PageLeave, type LeaveGuard } from "./pageFooter";
import {
  groupOf,
  isDetailPage,
  parseEntryLink,
  settingsTarget,
  type DetailPage,
  type SettingsEntry,
  type SettingsGroup,
} from "./structure";
import { ProjectSetupPage } from "./ProjectSetup";
import type { SetupMode } from "./setupFlow";
import { SetupAssistant } from "./SetupAssistant";
import { TokenWizard } from "./TokenWizard";
import { FullWidthClaim } from "./fullWidth";
import { wizardModeFor } from "./rights";
import { onTokenReplaced, openReplaceToken } from "../../state/replaceToken";
import { tabLabel } from "../shell/tabLabel";
import { SupportPage } from "../support/SupportPage";
import { setSingleKeyShortcuts } from "../../ui/shortcuts";
import { setAppearance } from "../../ui/theme";
import { setTerminalScreenReader } from "../dashboard/terminalReader";
import { setFirstWeekday } from "../../ui/weekStart";
import { Card } from "../../ui/Card";
import { ListDetail } from "../../ui/ListDetail";
import { ListRow } from "../../ui/ListRow";
import { layoutOf } from "../../shell/sizeClass";
import { useShellLayout } from "../shell/layout";
import { onRepoRemovalChange } from "../repoRemove/store";
import { onTextSizeKey } from "../../ui/textSize";
import { clearWindowSizeReset } from "./windowSizeReset";
import "./Settings.css";

type Page =
  | { readonly kind: "main" }
  | {
      readonly kind: "group";
      readonly group: SettingsGroup;
      /** Entry a search result or deep link points at. */
      readonly focus?: SettingsEntry | undefined;
      /** Counter of search jumps, so a repeated jump to the shown page focuses again. */
      readonly jump?: number | undefined;
    }
  | {
      readonly kind: "detail";
      readonly page: DetailPage;
      readonly focusSection?: FocusSection | undefined;
    }
  | { readonly kind: "backup" }
  | { readonly kind: "support" }
  | {
      readonly kind: "setup";
      /** Repo a project flow opened from the assistant ended on; the assistant goes on with it. */
      readonly target?: { readonly account: string; readonly repo: string } | undefined;
    }
  /** New project or adopted repo, opened from the setup assistant (#569); it returns there. */
  | {
      readonly kind: "project";
      readonly mode: SetupMode;
      /** Opened from the sidebar (#1653): back returns there, the result opens the repo. */
      readonly fromRouter?: boolean;
    }
  | {
      readonly kind: "wizard";
      /** Set when the setup assistant opened the wizard; closing it returns there. */
      readonly fromSetup?: boolean;
    };

const MAIN: Page = { kind: "main" };
const SUPPORT: Page = { kind: "support" };

const ACCOUNTS: Page = { kind: "group", group: "accounts", focus: "accounts" };
const FIRST_GROUP: Page = { kind: "group", group: "accounts" };

/** Entry of the section list that holds `page`, marked while both show side by side (#493). */
function currentOf(page: Page): SettingsGroup | "support" | undefined {
  switch (page.kind) {
    case "group":
      return page.group;
    case "detail":
      return groupOf(page.page);
    case "backup":
      return groupOf("backup");
    case "setup":
    case "project":
      return groupOf("mode");
    case "wizard":
      return "accounts";
    case "support":
      return "support";
    case "main":
      return undefined;
  }
}

/** Page an entry opens: its own page, or its group scrolled to it (#426). */
function entryPage(entry: SettingsEntry): Page {
  if (isDetailPage(entry)) return { kind: "detail", page: entry };
  if (entry === "backup") return { kind: "backup" };
  return { kind: "group", group: groupOf(entry), focus: entry };
}

/**
 * Page the router asks for: the support page, the account list for a focused account, or any
 * settings page id, old ones mapped to the new groups (#426).
 */
function startPage(page: string | null, account: string | null, request = 0): Page {
  if (page === "support") return SUPPORT;
  if (page === "setup") return { kind: "setup" };
  if (page === "new-project") return { kind: "project", mode: "new", fromRouter: true };
  if (page === "trusted-authors")
    return { kind: "detail", page: "dispatcher", focusSection: "authors" };
  if (page === "worker-agents")
    return { kind: "detail", page: "codingAgents", focusSection: "workerAgents" };
  if (page === "triage") return { kind: "detail", page: "aiAssist", focusSection: "triage" };
  if (page === "triage-rules")
    return { kind: "detail", page: "aiAssist", focusSection: "triage-rules" };
  if (page?.startsWith("budget:") === true)
    return { kind: "detail", page: "aiAssist", focusSection: page as `budget:${AgentKind}` };
  if (page === "mobile-pair") return { kind: "detail", page: "mobile", focusSection: "pair" };
  // Storage at one part (#1809): the reserve, the disk bar, the user's build output.
  if (page === "storage:reserve")
    return { kind: "detail", page: "storage", focusSection: "reserve" };
  if (page === "storage:disk") return { kind: "detail", page: "storage", focusSection: "disk" };
  if (page === "storage:repo-build") {
    return { kind: "detail", page: "storage", focusSection: "repo-build" };
  }
  // A settings hit of the jump palette (#1570): the same page a hit of the own search opens.
  const link = parseEntryLink(page);
  if (link !== null) {
    const target = entryPage(link.entry);
    if (target.kind === "detail") return { ...target, focusSection: link.section };
    // Negative: never the same as a jump of the own search, which counts up from 1.
    if (target.kind === "group") return { ...target, jump: -request };
    return target;
  }
  const target = settingsTarget(page);
  if (target.kind === "main" && account !== null) return ACCOUNTS;
  return target.kind === "main" ? MAIN : target;
}

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly settings: Settings };

function GeneralSkeleton() {
  return (
    <div className="settings-section" aria-hidden="true" data-testid="settings-general-loading">
      <span className="settings-skeleton settings-skeleton--title" />
      <Card>
        {[0, 1, 2, 3].map((i) => (
          <div key={i} className="list-row list-row--skeleton">
            <span className="settings-skeleton" />
          </div>
        ))}
      </Card>
    </div>
  );
}

/** Settings: accounts with token wizard, then the section and general rows. `settingsAccount` is focused. */
export function SettingsView() {
  const { back, settingsAccount, settingsPage, settingsRequest, tab, openRepoSettings } =
    useRouter();
  const { sizeClass } = useShellLayout();
  const build = useBuildInfo();
  const { sideBySide, nav } = layoutOf(sizeClass);
  const { refreshAccounts, permissions, snapshots } = useSync();
  // The search also finds each repository's own settings (#926).
  const searchRepos = useMemo(
    () =>
      snapshots.flatMap((snap) =>
        (snap.repos ?? []).map((repo) => ({ account: snap.account, repo })),
      ),
    [snapshots],
  );
  const [page, setPage] = useState<Page>(() =>
    startPage(settingsPage, settingsAccount, settingsRequest),
  );
  const [shownRequest, setShownRequest] = useState(settingsRequest);
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  // The overview unmounts on narrow layouts while a search result is open.
  const [searchQuery, setSearchQuery] = useState("");
  // Detail pages remount when crossing the split-view breakpoint; keep this session choice here.
  const [needingToken, setNeedingToken] = useState<readonly string[]>([]);

  // "Standardgröße" keeps its confirmation across the remount it causes, not across a reopening.
  useEffect(() => clearWindowSizeReset, []);

  // An error bar's "Beheben" jumps back to the account list and the support ask opens its page,
  // also while settings are open. Each request counts, so the same page asked for again (About from the status bar) opens again.
  if (shownRequest !== settingsRequest) {
    setShownRequest(settingsRequest);
    setPage(startPage(settingsPage, settingsAccount, settingsRequest));
  }

  // State changes only in the callbacks, so the effect below never sets state synchronously.
  const fetchSettings = useCallback(() => {
    getSettings().then(
      (settings) => {
        setLanguage(settings.language);
        setFirstWeekday(settings.first_weekday);
        setLoaded({ state: "ready", settings });
      },
      () => {
        setLoaded({ state: "failed" });
      },
    );
  }, []);

  useEffect(fetchSettings, [fetchSettings]);
  // A removal switches repos off in the stored settings: take them over, or a later save here
  // would switch them on again.
  useEffect(() => onRepoRemovalChange(fetchSettings), [fetchSettings]);
  // Cmd/Ctrl+= and - save the text size while settings are open: take it over, or a later save
  // here would set the previous size again (#1079).
  useEffect(
    () =>
      onTextSizeKey((settings) => {
        setLoaded({ state: "ready", settings });
      }),
    [],
  );

  const fetchNeedingToken = useCallback(() => {
    accountsNeedingToken().then(setNeedingToken, () => {
      setNeedingToken([]);
    });
  }, []);

  // Also after the token wizard closes and after a replaced token: it clears the mark.
  useEffect(() => {
    if (page.kind !== "wizard") fetchNeedingToken();
  }, [page.kind, fetchNeedingToken]);
  useEffect(() => onTokenReplaced(fetchNeedingToken), [fetchNeedingToken]);

  const load = () => {
    setLoaded({ state: "loading" });
    fetchSettings();
  };

  // Long flows (token wizard, setup assistant, project setup) fold the section list away (#1343).
  const [fullWidth, setFullWidth] = useState(0);
  const claimFullWidth = useCallback(() => {
    setFullWidth((n) => n + 1);
    return () => {
      setFullWidth((n) => n - 1);
    };
  }, []);

  // The open page's say before the section list switches away from it (#1321).
  const leaveGuard = useRef<LeaveGuard | null>(null);
  const holdLeave = useCallback((guard: LeaveGuard) => {
    leaveGuard.current = guard;
    return () => {
      if (leaveGuard.current === guard) leaveGuard.current = null;
    };
  }, []);
  const guarded = (go: () => void) => {
    const guard = leaveGuard.current;
    if (guard === null) go();
    else guard(go);
  };

  // Row of the section list to focus once it shows again, so Back does not drop focus.
  const returnTo = useRef<string | null>(null);
  const jumps = useRef(0);
  const toMain = () => {
    const from = currentOf(page);
    returnTo.current =
      from === undefined
        ? null
        : from === "support"
          ? "settings-support"
          : `settings-group-${from}`;
    setPage(MAIN);
  };
  useEffect(() => {
    if (page.kind !== "main" || returnTo.current === null) return;
    const testId = returnTo.current;
    returnTo.current = null;
    document.querySelector<HTMLElement>(`[data-testid="${testId}"]`)?.focus();
  }, [page]);

  /** Back from a page: to the group that holds it. */
  // Back lands on the row the page was opened from, not on the group's title.
  const toGroup = (entry: SettingsEntry) => () => {
    setPage({ kind: "group", group: groupOf(entry), focus: entry });
  };

  const renew = (account: AccountConfig) => {
    openReplaceToken({ account });
  };

  const saved = (settings: Settings) => {
    // Every view that counts weeks follows the setting right away (#1679).
    setFirstWeekday(settings.first_weekday);
    setLoaded({ state: "ready", settings });
  };

  /** The page `current` stands for; `null` for the section list or while settings load. */
  const pageView = (current: Page): ReactElement | null => {
    switch (current.kind) {
      case "main":
        return null;
      case "wizard":
        return (
          <TokenWizard
            focusTitle
            rightsMode={
              current.fromSetup === true
                ? "orchestrator"
                : wizardModeFor(loaded.state === "ready" ? loaded.settings.app_mode : undefined)
            }
            onClose={
              current.fromSetup === true
                ? () => {
                    setPage({ kind: "setup" });
                  }
                : toGroup("accounts")
            }
          />
        );
      case "support": {
        // Opened from the ask: back returns to the list it was shown above.
        const fromTab = settingsPage === "support";
        return (
          <SupportPage
            backLabel={fromTab ? tabLabel(tab) : t("settings.back")}
            onBack={fromTab ? back : toMain}
          />
        );
      }
      case "backup":
        return (
          <PageBackLabel value={groupTitle(groupOf("backup"))}>
            <BackupPage
              needingToken={needingToken}
              onChanged={() => {
                getSettings().then(
                  (settings) => {
                    setLanguage(settings.language);
                    setAppearance(settings);
                    setSingleKeyShortcuts(settings.single_key_shortcuts);
                    setTerminalScreenReader(settings.terminal_screen_reader);
                    setFirstWeekday(settings.first_weekday);
                    setLoaded({ state: "ready", settings });
                  },
                  () => {
                    setLoaded({ state: "failed" });
                  },
                );
                refreshAccounts();
                fetchNeedingToken();
              }}
              onRenew={renew}
              onBack={toGroup("backup")}
            />
          </PageBackLabel>
        );
    }
    if (loaded.state !== "ready") return null;
    switch (current.kind) {
      case "setup":
        return (
          <SetupAssistant
            settings={loaded.settings}
            onSaved={saved}
            onBack={() => {
              setPage({ kind: "detail", page: "mode" });
            }}
            onAddAccount={() => {
              setPage({ kind: "wizard", fromSetup: true });
            }}
            onRenew={(account) => {
              openReplaceToken({ account, mode: "orchestrator" });
            }}
            onRepos={() => {
              setPage({ kind: "detail", page: "repos" });
            }}
            initialTarget={current.target ?? null}
            onProject={(mode) => {
              setPage({ kind: "project", mode });
            }}
          />
        );
      case "project":
        if (current.fromRouter === true) {
          return (
            <ProjectSetupPage
              initialMode={current.mode}
              backLabel={tabLabel(tab)}
              onOpen={(account, repo) => {
                openRepoSettings(account, repo);
              }}
              onBack={back}
            />
          );
        }
        return (
          <ProjectSetupPage
            initialMode={current.mode}
            backLabel={t("setup.title")}
            onOpen={(account, repo) => {
              setPage({ kind: "setup", target: { account, repo } });
            }}
            onBack={() => {
              setPage({ kind: "setup" });
            }}
          />
        );
      case "detail":
        return (
          <PageBackLabel value={groupTitle(groupOf(current.page))}>
            {current.page === "permissions" ? (
              build?.os === "macos" && (
                <PermissionsPage store={build.store} onBack={toGroup(current.page)} />
              )
            ) : (
              <DetailPageView
                page={current.page}
                focusSection={current.focusSection}
                // Each request from the top bar or the status bar starts the pairing again, also
                // while the phone page already shows (#1836).
                pairRequest={current.focusSection === "pair" ? shownRequest : undefined}
                settings={loaded.settings}
                onSaved={saved}
                onBack={toGroup(current.page)}
                onSetup={() => {
                  setPage({ kind: "setup" });
                }}
              />
            )}
          </PageBackLabel>
        );
      case "group":
        return (
          <GroupPage
            // A search hit counts as a new request: pages inside the group (repo setup) reset.
            key={`${current.group}-${current.focus ?? ""}-${current.jump ?? 0}`}
            group={current.group}
            focus={current.focus}
            jump={current.jump}
            build={build}
            settings={loaded.settings}
            onSaved={saved}
            // Next to the section list the way back stays in view.
            onBack={sideBySide ? undefined : toMain}
            onOpen={(entry) => {
              setPage(entryPage(entry));
            }}
            accounts={
              <>
                <AccountsSection
                  focusedAccount={settingsAccount}
                  needingToken={needingToken}
                  permissions={permissions}
                  onAdd={() => {
                    setPage({ kind: "wizard" });
                  }}
                  onRenew={renew}
                />
                {loaded.settings.app_mode === "orchestrator" && <WorkerAccountSection />}
              </>
            }
          />
        );
    }
  };

  // Side by side (#493) the section list stays and the first group fills an empty detail.
  const currentPage: Page =
    page.kind === "detail" && page.page === "permissions" && build?.os !== "macos" ? MAIN : page;
  const shown = sideBySide && currentPage.kind === "main" ? FIRST_GROUP : currentPage;
  const current = currentOf(shown);

  const list = (
    <div className="settings-page" data-testid="settings-view">
      {/* Where the sidebar shows the sections, it is the way out; the back would repeat it. */}
      {nav !== "sidebar" && (
        <button type="button" className="settings-back" onClick={back} data-testid="settings-back">
          <Icon name="back" />
          {tabLabel(tab)}
        </button>
      )}
      <h2 className="settings-page__title" data-testid="settings-title">
        {t("settings.title")}
      </h2>
      {loaded.state === "loading" && <GeneralSkeleton />}
      {loaded.state === "failed" && (
        <ErrorBar
          message={t("settings.loadFailed")}
          actionLabel={t("settings.retry")}
          onAction={load}
          log
          testId="settings-load-error"
        />
      )}
      {loaded.state === "ready" && (
        <SettingsOverview
          build={build}
          settings={loaded.settings}
          query={searchQuery}
          onQueryChange={setSearchQuery}
          current={sideBySide && current !== "support" ? current : undefined}
          onGroup={(group) => {
            guarded(() => {
              setPage({ kind: "group", group });
            });
          }}
          onEntry={(entry, focusSection) => {
            guarded(() => {
              const target = entryPage(entry);
              jumps.current += 1;
              setPage(
                target.kind === "detail"
                  ? { ...target, focusSection }
                  : target.kind === "group"
                    ? { ...target, jump: jumps.current }
                    : target,
              );
            });
          }}
          onSupport={() => {
            guarded(() => {
              setPage(SUPPORT);
            });
          }}
          repos={searchRepos}
          onRepoSection={(hit) => {
            guarded(() => {
              openRepoSettings(hit.account, hit.repo, hit.section);
            });
          }}
          footer={
            <div className="settings-section" data-testid="settings-support-section">
              <Card as="ul">
                <li>
                  <ListRow
                    className="list-row--stack"
                    leading={
                      <span className="support-heart" aria-hidden="true">
                        <Icon name="heart" />
                      </span>
                    }
                    label={t("support.entry")}
                    value={t("support.entryHint")}
                    trailing="chevron"
                    aria-current={sideBySide && current === "support" ? "page" : undefined}
                    onClick={() => {
                      guarded(() => {
                        setPage(SUPPORT);
                      });
                    }}
                    data-testid="settings-support"
                  />
                </li>
              </Card>
            </div>
          }
        />
      )}
    </div>
  );

  if (!sideBySide) return <PageLeave value={holdLeave}>{pageView(page) ?? list}</PageLeave>;
  return (
    <PageLeave value={holdLeave}>
      <FullWidthClaim value={claimFullWidth}>
        <ListDetail
          testId="settings-split"
          widthId="settings"
          narrow
          wide={sizeClass === "wide"}
          // At the expanded size a long flow would get a narrow third column (#1343); from the
          // wide size up the detail has room beside the list.
          listHidden={fullWidth > 0 && sizeClass === "expanded"}
          list={list}
          detail={pageView(shown) ?? (loaded.state === "loading" ? <GeneralSkeleton /> : null)}
        />
      </FullWidthClaim>
    </PageLeave>
  );
}
