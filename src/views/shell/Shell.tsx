import { countedFailing, needsYouHint, needsYouTotal, overallState } from "./overall";
import { InquiryHost } from "../overview/InquiryHost";
import { useWaitingBlocks } from "../questions/mergeBlockStore";
import { useWaitingMemory } from "../questions/memoryInboxStore";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import {
  attachWindow,
  detachWindow,
  getSettings,
  getWindowMode,
  setNeedsYou,
  subscribe,
  type WindowMode,
} from "../../core/api";
import { accountCauses, isKeychainCause, isRetriedCause, type SyncCause } from "../../core/errors";
import { t, useLanguage, type MessageKey } from "../../i18n";
import { useClassifierPass } from "../../state/classifierPassStore";
import { syncLine } from "../../state/loadLine";
import { LoadLineView } from "./LoadLine";
import { track, usageLanguage } from "../../core/usage";
import {
  baseView,
  highlightedTab,
  isPageView,
  useRouter,
  type PageView,
  type TabView,
  type View,
} from "../../state/router";
import { focusAfterAnswer } from "../../shell/selection";
import { layoutOf, useFitsWidth, useSizeClass } from "../../shell/sizeClass";
import { useNow, useSync } from "../../state/sync";
import { useRetryGrace } from "../../state/useRetryGrace";
import { StartChip, useStartChipShown } from "./StartChip";
import { SyncEntry } from "./SyncEntry";
import { repoNewsText } from "../../state/repoNews";
import { footerVersion } from "../../core/buildIdentity";
import { useBuildIdentity } from "../../state/buildIdentity";
import { useOrchestratorMode } from "../../state/appMode";
import { useCalmFlag } from "../../ui/calm";
import { ErrorBar } from "../../ui/ErrorBar";
import { focusLost, landingOf, landWhenReady, MAIN_PANEL_ID } from "../../ui/focusRescue";
import { Header } from "../../ui/Header";
import { currentOpener } from "../../ui/modalDialog";
import { isTypingTarget, matchShortcut, TAB_SHORTCUTS } from "../../ui/shortcuts";
import { Icon } from "../../ui/Icon";
import { PaneSplitter, usePaneWidth } from "../../ui/PaneSplitter";
import { PANE_MIN, SHEET_SHARE } from "../../ui/paneWidth";
import { Tabs, type TabItem } from "../../ui/Tabs";
import { AgentSessionHost } from "../agentSession/AgentSessionHost";
import { HelpMenu } from "../help/HelpMenu";
import { guessMac } from "../help/variant";
import { RepoSidebar } from "../sidebar/RepoSidebar";
import { useWorkspace } from "../sidebar/workspace";
import { repoNeeds, repoNeedsCount } from "../sidebar/repoActivity";
import { SupportAsk } from "../support/SupportAsk";
import { WeeklyReview } from "../review/WeeklyReview";
import { StatusOverview } from "../status/StatusOverview";
import { StatusAccessContext, type StatusAccess } from "../status/statusAccess";
import { syncProblem } from "../status/model";
import { lasts } from "../status/persistence";
import { useHealth } from "../status/useHealth";
import { usePhoneStatus } from "../status/usePhoneStatus";
import { useAttentionNotice } from "../status/useAttentionNotice";
import { useFullDiskHintWatch } from "../questions/useFullDiskHint";
import {
  dismissHint,
  loadDismissedHints,
  pendingHints,
  saveDismissedHints,
} from "../settings/tokenScopes";
import { AgentUsage } from "./AgentUsage";
import { DiskStatus } from "./DiskStatus";
import { StartDialog } from "./StartDialog";
import { TriageStatus } from "./TriageStatus";
import { WorkerCount } from "./WorkerCount";
import { useDispatcherStatus } from "./useDispatcherStatus";
import type { DispatcherStatusReply, HygieneStatus } from "../../core/types";
import { SheetAnsweredContext, ShellLayoutContext, type ShellLayout } from "./layout";
import { scrollKey, scrollTarget } from "./panelScroll";
import { KeychainHint } from "./KeychainHint";
import { ShortcutStartError } from "./ShortcutStartError";
import { SHORTCUT_KINDS } from "../../state/startupErrors";
import { HaltBanner } from "./HaltBanner";
import { UpdateNotice } from "../update/UpdateNotice";
import { isHalted, setHalted, useControlState } from "../../state/halt";
import { ScopeHint } from "./ScopeHint";
import { WorkerHintEntry } from "../workerAccount/WorkerHint";
import { tabLabel } from "./tabLabel";
import { isTask } from "../questions/tasks";
import { reachableTab, visibleTabs } from "./tabs";
import { useNotificationTargets } from "../../state/notificationTarget";
import { phoneEntryTarget, phoneEntryTexts, type PhoneEntry } from "./phoneEntry";
import { usePhoneEntry } from "./usePhoneEntry";
import { sameControl } from "./sameControl";
import "./Shell.css";

const PANEL_ID = "shell-panel";
/** The tab panel inside the main landmark; `role="tabpanel"` on `<main>` would drop the landmark. */
const TABPANEL_ID = MAIN_PANEL_ID;
const SIDE_ID = "shell-side";
const SHEET_ID = "shell-sheet";
const SHEET_HEADING_ID = "shell-sheet-heading";

/** Elements a click on the uncovered list acts on itself; a click anywhere else closes the sheet. */
const OWN_CLICK = "button, a, input, select, textarea, label, summary, [role='button'], [tabindex]";

/** Sidebar width until the user drags its divider (#491). */
const SIDEBAR_DEFAULT = { expanded: 280, wide: 300 } as const;

/** Icons of the rail and sidebar entries (#491); the bar of the compact layout shows text only. */
const TAB_ICONS = {
  home: "overview",
  questions: "inbox",
  dashboard: "board",
  chat: "chat",
} as const;

/** The list rows of the panel by their test ids, in list order. */
/** The control drawn anew for the removed `gone`, if it is shown and not behind a sheet. */
function shownSuccessor(gone: Element): HTMLElement | null {
  if (!(gone instanceof HTMLElement)) return null;
  const next = sameControl(gone, document);
  if (next === null || next.getClientRects().length === 0 || next.closest("[inert]") !== null) {
    return null;
  }
  return next;
}

function panelRows(): HTMLElement[] {
  return [...document.querySelectorAll<HTMLElement>(`#${PANEL_ID} [data-row][data-testid]`)];
}

/**
 * Where focus lands when no row is left after an answer (#494): the view's heading or empty state,
 * marked `data-sheet-return`. It is made focusable only for this one landing, so it never counts
 * as a control of the list (a click on it beside the sheet still closes the sheet).
 */
function focusPanelFallback(): void {
  const target =
    document.querySelector<HTMLElement>(`#${PANEL_ID} [data-sheet-return]`) ??
    document.getElementById(PANEL_ID);
  if (target === null) return;
  if (!target.hasAttribute("tabindex")) {
    target.setAttribute("tabindex", "-1");
    target.addEventListener(
      "blur",
      () => {
        target.removeAttribute("tabindex");
      },
      { once: true },
    );
  }
  target.focus();
}

/**
 * After a page shortcut, Cmd+comma or the settings gear (#1163): a focus left in the header or the
 * sidebar stayed there, so nothing told a screen reader that the page changed. It goes to the new
 * page's landing (its heading, else its first control). A focus inside the main area is left to
 * the layout rescue, which moves it only when the change removed its control.
 */
function landInPanel(): void {
  const panel = document.getElementById(TABPANEL_ID);
  if (panel?.contains(document.activeElement) === true) return;
  landWhenReady(() => landingOf(document.getElementById(TABPANEL_ID)));
}

/**
 * Focus of the detail sheet (#478): opening moves it to the sheet heading, closing returns it to
 * the selected list row, else to whatever had it before. Switching the question keeps it where the
 * user put it, unless focus was lost with the previous card (sending with "open the next question"
 * removes the Send button): then it goes to the sheet heading (#337). A new question always starts
 * at the top of the sheet. WKWebView does not focus a clicked button, so the row is looked up rather than
 * remembered. After a sent answer (#494) focus moves on to the next row instead, since the answered
 * one may already have left the list: the rows are read while the question is shown, and the
 * returned callback marks the coming close as one after an answer.
 */
function useSheetFocus(
  open: boolean,
  selected: string,
  heading: RefObject<HTMLElement | null>,
  body: RefObject<HTMLElement | null>,
): () => void {
  const opener = useRef<Element | null>(null);
  const wasOpen = useRef(open);
  const shownKey = useRef(selected);
  useLayoutEffect(() => {
    const before = shownKey.current;
    shownKey.current = selected;
    if (!open || before === selected || before === "") return;
    body.current?.scrollTo({ top: 0 });
    const active = document.activeElement;
    if (active === null || active === document.body || !active.isConnected) {
      heading.current?.focus();
    }
  }, [open, selected, heading, body]);
  const shownRows = useRef<{ readonly order: string[]; readonly id: string | null } | null>(null);
  const answered = useRef(false);
  const noteAnswered = useCallback(() => {
    answered.current = true;
  }, []);
  useLayoutEffect(() => {
    if (!open) return;
    // The list as it stands while this question is shown, before any answer re-sorts it.
    const current = document.querySelector<HTMLElement>(
      `#${PANEL_ID} [data-row][aria-current="true"]`,
    );
    shownRows.current = {
      order: panelRows().map((row) => row.dataset["testid"] ?? ""),
      id: current?.dataset["testid"] ?? null,
    };
  }, [open, selected]);
  useLayoutEffect(() => {
    if (open === wasOpen.current) return;
    wasOpen.current = open;
    if (open) {
      opener.current = currentOpener();
      answered.current = false;
      heading.current?.focus();
      return;
    }
    const back = opener.current;
    opener.current = null;
    const before = shownRows.current;
    const afterAnswer = answered.current;
    shownRows.current = null;
    answered.current = false;
    if (afterAnswer && before !== null) {
      const rows = panelRows();
      const id = focusAfterAnswer(
        before.order,
        before.id,
        rows.map((row) => row.dataset["testid"] ?? ""),
      );
      const row = rows.find((r) => r.dataset["testid"] === id);
      if (row !== undefined) row.focus();
      else focusPanelFallback();
      return;
    }
    // Focus the user already moved into the list beside the sheet (a row's action, #1098) stays
    // there: Escape only closes the sheet and does not pull it back to the row.
    const active = document.activeElement;
    if (
      active instanceof HTMLElement &&
      active.isConnected &&
      document.getElementById(PANEL_ID)?.contains(active) === true
    ) {
      return;
    }
    const row = document.querySelector<HTMLElement>(`#${PANEL_ID} [data-row][aria-current="true"]`);
    if (row !== null) row.focus();
    else if (back instanceof HTMLElement && back.isConnected) back.focus();
    else focusPanelFallback();
  }, [open, heading]);
  return noteAnswered;
}

/**
 * Leaving the settings (Escape, back) returns focus to the control they were opened from, else to
 * the settings button, instead of dropping it on the page (#337). Focus that the next view placed
 * itself is kept. A pushed page (the repository list in compact and medium windows) is drawn anew
 * after the settings: its control with the same test ID takes the focus (#1598).
 */
function useSettingsFocusReturn(view: View): void {
  const opener = useRef<HTMLElement | null>(null);
  const was = useRef(view);
  useEffect(() => {
    if (view === "settings") return;
    const note = (event: FocusEvent) => {
      if (event.target instanceof HTMLElement) opener.current = event.target;
    };
    document.addEventListener("focusin", note);
    return () => {
      document.removeEventListener("focusin", note);
    };
  }, [view]);
  useLayoutEffect(() => {
    const before = was.current;
    was.current = view;
    if (before !== "settings" || view === "settings") return;
    const active = document.activeElement;
    if (active !== null && active !== document.body) return;
    const gone = opener.current;
    const back = gone === null || gone.isConnected ? gone : sameControl(gone, document);
    if (back !== null) back.focus();
    else document.querySelector<HTMLElement>('[data-testid="shell-settings"]')?.focus();
  }, [view]);
}

/**
 * Keeps the scroll position of every view shown in the shared panel (#1108): each new page starts
 * at the top, Back finds the list where it was. The position is noted while the view scrolls,
 * because by the time the next view is drawn the browser has already clamped it to the new height.
 */
function usePanelScroll(
  panel: RefObject<HTMLElement | null>,
  view: View,
  trail: readonly PageView[],
  repo: string | null,
): void {
  const saved = useRef(new Map<string, number>());
  const key = scrollKey(view, repo);
  const shown = useRef({ key, view, trail });
  useEffect(() => {
    const el = panel.current;
    if (el === null) return undefined;
    const note = () => {
      saved.current.set(shown.current.key, el.scrollTop);
    };
    el.addEventListener("scroll", note, { passive: true });
    return () => {
      el.removeEventListener("scroll", note);
    };
  }, [panel]);
  useLayoutEffect(() => {
    const before = shown.current;
    shown.current = { key, view, trail };
    if (before.key === key) return;
    const top = scrollTarget(before, { view, trail }, saved.current.get(key));
    if (top === null) return;
    if (top === 0) saved.current.delete(key);
    panel.current?.scrollTo({ top });
  }, [panel, key, view, trail]);
}

/** Mode of the main window, kept current by the shell's `window-mode` event. */
function useWindowMode(): WindowMode {
  const [mode, setMode] = useState<WindowMode>("popover");
  useEffect(() => {
    let active = true;
    getWindowMode()
      .then((current) => {
        if (active) setMode(current);
      })
      .catch(() => undefined);
    const stop = subscribe("window-mode", setMode);
    return () => {
      active = false;
      stop();
    };
  }, []);
  useEffect(() => {
    // tokens.css drops the popover's drawn corners in the detached window.
    document.documentElement.dataset["window"] = mode;
  }, [mode]);
  return mode;
}

/**
 * Whether the user docked the window to the tray icon (`docked` in the settings); read again on
 * every view change and when the window docks or detaches, so the choice
 * shows once the settings close. Only then does the header offer detaching and docking.
 */
function useDocked(view: View, mode: WindowMode): boolean {
  const [docked, setDocked] = useState(false);
  useEffect(() => {
    let live = true;
    getSettings().then(
      (settings) => {
        if (live) setDocked(settings.docked === true);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [view, mode]);
  return docked;
}

function toggleWindowMode(mode: WindowMode): void {
  (mode === "detached" ? attachWindow() : detachWindow()).catch(() => undefined);
}

const CAUSE_TEXT = {
  token_rejected: "shell.causeTokenRejected",
  missing_scope: "shell.causeMissingScope",
  unreachable: "shell.causeUnreachable",
  tls: "shell.causeTls",
  rate_limited: "shell.causeRateLimited",
  keychain_access: "shell.causeKeychainAccess",
  keychain_denied: "shell.causeKeychainDenied",
  failed: "shell.causeFailed",
} as const satisfies Readonly<Record<string, MessageKey>>;

/** Translated cause only; the raw core text is never shown (it could carry server details). */
function causeText(cause: SyncCause): string {
  return t(CAUSE_TEXT[cause.code], cause.code === "missing_scope" ? { scope: cause.scope } : {});
}

function SyncErrors({ onKeychainResolved }: { readonly onKeychainResolved: () => void }) {
  const { snapshots, accounts, startupErrors, statuses, permissions } = useSync();
  const { openSettings, openAutostart, openShortcut, openRenew } = useRouter();
  const [dismissed, setDismissed] = useState<readonly string[]>(loadDismissedHints);
  const bars: ReactNode[] = [];
  for (const [i, err] of startupErrors.entries()) {
    // The shortcut's bar names it and opens its page (#1380).
    if (SHORTCUT_KINDS.includes(err.kind)) {
      bars.push(
        <ShortcutStartError
          key={`startup-${String(i)}`}
          kind={err.kind}
          onFix={openShortcut}
          testId={`shell-error-startup-${String(i)}`}
        />,
      );
      continue;
    }
    bars.push(
      <ErrorBar
        key={`startup-${String(i)}`}
        message={t("shell.startupFailed", { kind: err.kind })}
        actionLabel={t("shell.errorFix")}
        onAction={() => {
          // An autostart failure opens its own row, not the account list (#1218).
          if (err.kind === "autostart") openAutostart();
          else openSettings();
        }}
        log
        testId={`shell-error-startup-${String(i)}`}
      />,
    );
  }
  // The snapshot carries the error of the last run; after a restart only the status knows it.
  // Both are cleared by the next successful sync.
  const causes = accountCauses(statuses, snapshots);
  // While the start runs, the sync tries again on its own: the start dialog and the chip say
  // "trying again" for the retry grace, so the bar waits as well (#1692).
  const retried = useRetryGrace(
    accounts
      .filter((a) => {
        const cause = causes.get(a.id);
        return cause !== undefined && isRetriedCause(cause);
      })
      .map((a) => a.id),
  );
  const statusByAccount = new Map(statuses.map((s) => [s.account, s]));
  const now = useNow();
  for (const account of accounts) {
    const cause = causes.get(account.id);
    if (cause === undefined || retried.has(account.id)) continue;
    const status = statusByAccount.get(account.id);
    if (
      status?.failures !== undefined &&
      !lasts(
        syncProblem(cause),
        { failures: status.failures, since: status.failedSince ?? null },
        now,
      )
    ) {
      continue;
    }
    if (isKeychainCause(cause)) {
      bars.push(
        <KeychainHint
          key={account.id}
          accountId={account.id}
          accountLabel={account.label}
          cause={cause.code}
          // The core asks the classifier to read the account again; the status follows (#337).
          onResolved={onKeychainResolved}
        />,
      );
      continue;
    }
    // A rejected token or a missing scope is fixed with a new token, right here.
    const tokenFix = cause.code === "token_rejected" || cause.code === "missing_scope";
    bars.push(
      <ErrorBar
        key={account.id}
        message={t("shell.errorAccount", { account: account.label, cause: causeText(cause) })}
        actionLabel={tokenFix ? t("replaceToken.action") : t("shell.errorFix")}
        onAction={() => {
          if (tokenFix) openRenew(account.id);
          else openSettings(account.id);
        }}
        log
        testId={`shell-error-${account.id}`}
      />,
    );
  }
  for (const gap of pendingHints(permissions, dismissed)) {
    const account = accounts.find((a) => a.id === gap.account);
    if (account === undefined) continue;
    bars.push(
      <ScopeHint
        key={`scopes-${account.id}`}
        permissions={gap}
        accountLabel={account.label}
        onRenew={() => {
          openRenew(account.id);
        }}
        onDismiss={() => {
          const next = dismissHint(dismissed, gap, permissions);
          saveDismissedHints(next);
          setDismissed(next);
        }}
      />,
    );
  }
  if (bars.length === 0) return null;
  return <div className="shell__errors">{bars}</div>;
}

/**
 * Last successful sync, relative; the exact time on hover. At the trailing end the quiet,
 * permanent way to the support page (docs/support.md): no badge, no motion. Last the "?" of the
 * help menu (#203). In orchestrator mode the worker count (running and free places over all machines)
 * and the coding agents' usage limits follow the sync time (#307, #759),
 * and an existing install that still writes as the user gets one quiet entry to the orchestrator
 * account before the trailing group (#764, #919): never a banner above the work.
 */
function Footer({
  orchestrator,
  dispatcher,
  hygiene,
  phone,
}: {
  readonly orchestrator: boolean;
  readonly dispatcher: DispatcherStatusReply | null;
  readonly hygiene: HygieneStatus | null;
  readonly phone: PhoneEntry;
}) {
  const { lastSuccessAt, neverSynced, progress } = useSync();
  const { openSupport, openAbout, openSettings, openPhone } = useRouter();
  const phoneTexts = phoneEntryTexts(phone);
  const build = useBuildIdentity();
  // With the orchestrator on, its picture comes from the classifier: "Synced" waits for its pass.
  const pass = useClassifierPass(orchestrator);
  const syncing = syncLine(progress, pass);
  const startChip = useStartChipShown();
  let content: ReactNode = null;
  if (startChip) {
    // The start dialog was closed while the start still runs: how far, and the way back to it.
    content = <StartChip />;
  } else if (syncing !== null) {
    // "Synced" only once every account answered (#940) and the classifier's look through the
    // issues is through (#1421); until then, how far, with a slim bar.
    content = (
      <LoadLineView
        what="sync"
        model={syncing}
        inline
        title={t("startup.loadingHint")}
        testId="shell-last-sync"
      />
    );
  } else if (lastSuccessAt !== null) {
    // The orchestrator's picture is as fresh as the classifier's last pass, not the window's.
    // A click shows when the next sync comes and offers "Sync now"; a change the user just made
    // says here when it takes effect (docs/startup.md, "Next sync").
    content = <SyncEntry at={pass?.polledAt ?? lastSuccessAt} orchestrator={orchestrator} />;
  } else if (neverSynced === false) {
    // A sync attempt ended but none succeeded yet; the error bar says why.
    content = <span data-testid="shell-last-sync">{t("shell.notSyncedYet")}</span>;
  }
  return (
    <footer className="shell__footer" data-testid="shell-footer">
      {content}
      <WorkerCount reply={dispatcher} orchestrator={orchestrator} />
      <AgentUsage />
      <DiskStatus reply={dispatcher} hygiene={hygiene} />
      {orchestrator && <TriageStatus />}
      {build !== null && build !== "failed" && (
        <button
          type="button"
          className="shell__build"
          aria-label={t("about.footerVersion", { version: footerVersion(build) })}
          title={t("about.title")}
          onClick={openAbout}
          data-testid="shell-build"
        >
          <bdi>{footerVersion(build)}</bdi>
        </button>
      )}
      {orchestrator && <WorkerHintEntry onOpen={openSettings} />}
      <span className="shell__footer-end">
        {phoneTexts !== null && (
          // The phone access (#1836): "Pair a phone" until one is paired, then how many are.
          <button
            type="button"
            className="shell__phone"
            aria-label={phoneTexts.name}
            title={phoneTexts.name}
            onClick={() => {
              openPhone(phoneEntryTarget(phone) === "mobile-pair");
            }}
            data-kind={phone.kind}
            data-testid="footer-phone"
          >
            <Icon name="phone" />
            <span className="shell__phone-label" aria-hidden="true">
              {phoneTexts.short}
            </span>
          </button>
        )}
        <button
          type="button"
          className="shell__support"
          aria-label={t("support.entry")}
          title={t("support.entry")}
          onClick={openSupport}
          data-testid="footer-support"
        >
          <Icon name="heart" />
        </button>
        <HelpMenu />
      </span>
    </footer>
  );
}

/**
 * Popover frame: header, tabs, error bars, the current view, footer. Every piece of information
 * shows once (#84): the header always carries the same wordmark, the tab names the view and holds
 * its count, and every view names itself in its own heading.
 */
export function Shell({
  children,
  detail,
}: {
  readonly children: ReactNode;
  /** The question, shown in the detail sheet over the current view (#478). */
  readonly detail: ReactNode;
}) {
  const router = useRouter();
  const { loaded, running, requestSync, snapshots, repoNews } = useSync();
  // The sheet names what it shows: "Frage" or, for an issue without a question block, "Aufgabe".
  const { selected } = router;
  const selectedTask = useMemo(() => {
    if (selected === null) return false;
    const entry = snapshots
      .find((s) => s.account === selected.account)
      ?.questions.find((q) => q.repo === selected.repo && q.number === selected.number);
    return entry !== undefined && isTask(entry);
  }, [selected, snapshots]);
  const syncing = useCalmFlag(running);
  const { openSettings, openAbout } = router;
  const status = useHealth();
  useAttentionNotice(status.health, status.loaded);
  useFullDiskHintWatch();
  const [statusOpen, setStatusOpen] = useState(false);
  const failing = countedFailing(status.health);
  // One source for every "needs you" (#919, docs/counters.md): the repos' marks in the sidebar
  // (what waits for the user and stalled issues, autopilot repos only), the refused merges and
  // the parts of the status only the user can fix. Tray title and Dock badge show the same
  // number: the window reports it to the app below.
  const workspace = useWorkspace();
  const repoPart = useMemo(() => repoNeeds(workspace.activity), [workspace.activity]);
  const blocks = useWaitingBlocks();
  // The workers' proposals for the memory (#2236): counted like the rest, never notified.
  const memory = useWaitingMemory();
  const questions = loaded ? repoNeedsCount(repoPart) : null;
  const mode = useWindowMode();
  const root = useRef<HTMLDivElement>(null);
  // One read of the phone access for the top bar and the status bar (#1836).
  const phone = usePhoneEntry();
  const phoneTexts = phoneEntryTexts(phone);
  const sizeClass = useSizeClass(root);
  const { nav, sideBySide, sheet } = layoutOf(sizeClass);

  useEffect(
    () =>
      subscribe("open-settings", () => {
        openSettings();
      }),
    [openSettings],
  );
  // The app menu's "About Gitoodo" (macOS) opens the same page as the status bar version.
  useEffect(() => subscribe("open-about", openAbout), [openAbout]);

  const { showTab, back, view } = router;
  // Usage statistics (counted in the core, unless switched off): which views are used, and the language shown.
  useEffect(() => {
    // A repository's settings count as settings; the usage views stay the same (#926).
    const used =
      view === "dashboard"
        ? "board"
        : view === "home"
          ? "overview"
          : view === "repoSettings"
            ? "settings"
            : view;
    track({ type: "view_opened", view: used });
  }, [view]);
  const language = useLanguage();
  useEffect(() => {
    usageLanguage(language);
  }, [language]);
  const orchestrator = useOrchestratorMode(view);
  // The status page in short for the paired phones (#2115).
  usePhoneStatus(status, orchestrator, phone.kind === "paired");
  const docked = useDocked(view, mode);
  const tabs = visibleTabs(orchestrator === true);
  // The emergency stop (orchestrator mode): one shared copy of the core's switch.
  const control = useControlState();
  const halted = isHalted(control);
  // One poll for the header and the status bar's disk warning (#970).
  const dispatcher = useDispatcherStatus().reply;
  const diskFull = dispatcher?.status?.disk?.level === "critical";
  const overall = overallState({
    halted,
    questions,
    failing,
    blocks,
    memory,
    diskFull,
  });
  const needsYou = useMemo(
    () => needsYouTotal(questions, blocks, failing, memory),
    [questions, blocks, failing, memory],
  );
  useEffect(() => {
    if (needsYou === null) return;
    // A failed call is logged by the invoke layer; the tray keeps the core's count meanwhile.
    setNeedsYou(needsYou).catch(() => undefined);
  }, [needsYou]);
  const toggleHalt = useCallback(() => {
    if (control === null) return;
    // A failed call is logged by the invoke layer; the button keeps showing the core's state.
    setHalted(!halted).catch(() => undefined);
  }, [control, halted]);
  useSettingsFocusReturn(view);

  // The chat tab disappears with orchestrator mode: its view gives way to the start page.
  const target = isPageView(view) ? null : reachableTab(view, orchestrator);
  useEffect(() => {
    if (target !== null && target !== view) showTab(target);
  }, [target, view, showTab]);

  // 1-4 switch the tab, Esc leaves settings; never while typing. Cmd/Ctrl+Shift+D detaches or
  // re-attaches the window, Ctrl+, (Cmd+, on macOS) opens the settings, both also while typing.
  // On macOS the app menu of the detached window takes Cmd+, before the page sees it; opening
  // twice would only show the same page. Keys: src/ui/shortcuts.ts.
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      const id = matchShortcut(event, "shell", {
        mac: guessMac,
        typing: isTypingTarget(event.target),
      });
      if (id === null) return;
      if (id === "window.detach") {
        if (!docked) return;
        event.preventDefault();
        toggleWindowMode(mode);
      } else if (id === "halt.toggle") {
        if (orchestrator !== true) return;
        event.preventDefault();
        toggleHalt();
      } else if (id === "settings.open") {
        event.preventDefault();
        if (view !== "settings") {
          openSettings();
          landInPanel();
        }
      } else if (id === "settings.back") {
        // A repository's settings are settings too: Escape leaves them like the app's (#1598).
        if (view !== "settings" && view !== "repoSettings") return;
        event.preventDefault();
        back();
      } else {
        const tab = TAB_SHORTCUTS[id];
        if (!tabs.includes(tab)) return;
        event.preventDefault();
        showTab(tab);
        landInPanel();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, [showTab, back, openSettings, view, mode, docked, tabs, orchestrator, toggleHalt]);

  // The question opens as a sheet over the view it was picked from (#478): the shell and the
  // navigation describe that view, the sheet only covers it.
  const { tab: currentTab, trail } = router;
  const base = useMemo(() => baseView({ view, tab: currentTab, trail }), [view, currentTab, trail]);
  const sheetOpen = view === "detail";
  const cover = sheet === "cover";
  const { refresh: refreshStatus } = status;
  const statusAccess: StatusAccess = useMemo(
    () => ({
      workers: status.workers,
      open: () => {
        track({ type: "view_opened", view: "status" });
        setStatusOpen(true);
        refreshStatus();
      },
      health: status.health,
      refresh: refreshStatus,
    }),
    [status.workers, status.health, refreshStatus],
  );
  // A click on a notification opens what it is about (#939).
  const { openDetail, openRepo, openHosts, openStorage, openSettingsAt } = router;
  useNotificationTargets({
    showTab,
    openDetail,
    openRepo,
    openHosts,
    openStatus: statusAccess.open,
    openStorage,
    openPermissions: () => {
      openSettingsAt("permissions");
    },
  });
  // The settings sections scroll on their own next to their page (#493); the panel then does not.
  const panes = sideBySide && base.view === "settings";
  // From the rail up the sections stay in reach next to a pushed page too, the settings included.
  const selectedTab: TabView | null = !isPageView(base.view)
    ? base.view
    : nav === "tabs"
      ? null
      : router.tab;
  // The entry drawn as current; on a repo page or in the settings none is (#478, #493).
  const highlighted = useMemo(() => highlightedTab(base, nav), [base, nav]);
  // Only an entry the navigation lists can be marked.
  const listed = highlighted !== null && tabs.includes(highlighted) ? highlighted : null;
  // The sidebar divider (#491) leaves the column at least what list and detail need side by side,
  // elsewhere what the question sheet and the strip of list beside it need: a sidebar dragged to
  // its widest left the sheet covering all but 40 px of the list, and Tab went on to rows under
  // it (#1161).
  const body = useRef<HTMLDivElement>(null);
  const sidebar = usePaneWidth({
    id: "sidebar",
    container: body,
    defaultWidth: SIDEBAR_DEFAULT[sizeClass === "wide" ? "wide" : "expanded"],
    min: PANE_MIN.sidebar,
    restMin: panes
      ? PANE_MIN.list + 1 + PANE_MIN.detail
      : Math.max(PANE_MIN.content, PANE_MIN.detail + 1 + PANE_MIN.uncovered),
  });
  // The sheet's divider (#478): about two thirds of the window until dragged, always leaving a
  // strip of the list to click.
  const stage = useRef<HTMLDivElement>(null);
  const sheetWidth = usePaneWidth({
    id: "detailSheet",
    container: stage,
    defaultWidth: (available) => Math.round(available * SHEET_SHARE),
    min: PANE_MIN.detail,
    restMin: PANE_MIN.uncovered,
  });
  const heading = useRef<HTMLHeadingElement>(null);
  const selectedKey =
    selected === null ? "" : `${selected.account}/${selected.repo}#${String(selected.number)}`;
  const sheetBody = useRef<HTMLDivElement>(null);
  const noteAnswered = useSheetFocus(sheetOpen, selectedKey, heading, sheetBody);
  // Beside the sheet a click on the uncovered list, outside its own controls, closes it.
  const panel = useRef<HTMLElement>(null);
  usePanelScroll(panel, base.view, base.trail, router.repo);
  // Room for list and detail side by side in the content area itself (#1161).
  const panelSplits = useFitsWidth(panel, PANE_MIN.list + PANE_MIN.detail + 1);
  const split = sideBySide && panelSplits;
  const layout: ShellLayout = useMemo(() => ({ sizeClass, split }), [sizeClass, split]);
  useEffect(() => {
    const el = panel.current;
    if (el === null || !sheetOpen || cover) return undefined;
    const onClick = (event: MouseEvent) => {
      if (event.target instanceof Element && event.target.closest(OWN_CLICK) !== null) return;
      back();
    };
    el.addEventListener("click", onClick);
    return () => {
      el.removeEventListener("click", onClick);
    };
  }, [sheetOpen, cover, back]);
  // A size or page change can remove the focused control (a sidebar row, a back button, a
  // divider), and the focus falls to the page (#1158). Once the new layout is drawn, the open
  // sheet's heading takes it, else the same control drawn anew (the pushed list's row in the
  // sidebar column, #1598), else the shown page's heading (a board page opened from an overview
  // tile, #1136) or the main area's first control; a page that places the focus
  // itself has done so by then. Only for a control the change removed: the first measure at the
  // start, or a focus the user left on the page, stay as they are.
  const lastFocus = useRef<Element | null>(null);
  // The shown page counts too: a tab key ("2") changes it without changing the route's view (#1163).
  const layoutKey = `${sizeClass} ${String(split)} ${view} ${base.view}`;
  const layoutSeen = useRef(layoutKey);
  useEffect(() => {
    if (layoutSeen.current === layoutKey) return undefined;
    layoutSeen.current = layoutKey;
    const frame = requestAnimationFrame(() => {
      const last = lastFocus.current;
      if (last === null || last.isConnected) return;
      if (!focusLost(document.activeElement, document.body)) return;
      // The view's own first control, not a prompt above it; a page that mounts late (the board)
      // is waited for a few frames (#1163).
      landWhenReady(
        () =>
          heading.current ??
          shownSuccessor(last) ??
          landingOf(document.getElementById(TABPANEL_ID)),
      );
    });
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [layoutKey]);
  const resizable = nav === "sidebar" && selectedTab !== null;
  // The sidebar column lists the repos itself; the pushed list would only repeat it.
  useEffect(() => {
    if (nav === "sidebar" && view === "repos") back();
  }, [nav, view, back]);

  return (
    <ShellLayoutContext value={layout}>
      <SheetAnsweredContext value={noteAnswered}>
        <div
          className="shell"
          data-size-class={sizeClass}
          data-nav={nav}
          data-split={panes ? "" : undefined}
          data-testid="shell-root"
          ref={root}
          onFocus={(event) => {
            lastFocus.current = event.target;
          }}
        >
          <AgentSessionHost />
          <Header
            home={{
              label: t("shell.home"),
              onOpen: () => {
                showTab("home");
                landInPanel();
              },
            }}
            syncing={syncing}
            busy={running}
            syncLabel={t("shell.sync")}
            syncingLabel={t("shell.syncing")}
            syncNote={repoNewsText(repoNews)}
            settingsLabel={t("shell.settings")}
            detached={mode === "detached"}
            windowLabel={t(mode === "detached" ? "shell.attach" : "shell.detach")}
            onToggleWindow={
              docked
                ? () => {
                    toggleWindowMode(mode);
                  }
                : undefined
            }
            onSync={requestSync}
            onSettings={() => {
              openSettings();
              landInPanel();
            }}
            statusLabel={t("health.open")}
            // The overall state below says what needs the user; the status button only opens
            // the page for looking (#878), so it carries no second count.
            statusHint={null}
            onStatus={statusAccess.open}
            overall={
              overall === null
                ? null
                : {
                    ...overall,
                    // "Needs you" names its parts, so it never differs from the repos' marks
                    // without saying why (#1043).
                    hint:
                      overall.kind === "paused"
                        ? t("shell.overallDiskHint")
                        : overall.kind === "needs" && questions !== null
                          ? needsYouHint(questions, blocks, failing, memory)
                          : t("shell.overallHint"),
                    onOpen: () => {
                      if (overall.target === "storage") {
                        router.openStorage();
                        return;
                      }
                      showTab(overall.target === "questions" ? "questions" : "home");
                      landInPanel();
                    },
                  }
            }
            phone={
              phoneTexts === null
                ? null
                : {
                    label: phoneTexts.name,
                    onOpen: () => {
                      router.openPhone(phoneEntryTarget(phone) === "mobile-pair");
                    },
                  }
            }
            stop={
              orchestrator === true
                ? {
                    halted,
                    label: t(halted ? "halt.resume" : "halt.stop"),
                    hint: t(halted ? "halt.resumeHint" : "halt.stopHint"),
                    disabled: control === null,
                    onToggle: toggleHalt,
                  }
                : null
            }
          />
          {statusOpen && (
            <StatusOverview
              health={status.health}
              loaded={status.loaded}
              failed={status.failed}
              readAt={status.readAt}
              dispatcher={status.dispatcher}
              orchestrator={orchestrator}
              repos={workspace.readModel}
              onRefresh={status.refresh}
              onClose={() => {
                setStatusOpen(false);
              }}
            />
          )}
          <div className="shell__body" ref={body}>
            {selectedTab !== null && (
              <div
                className="shell__side"
                id={SIDE_ID}
                style={resizable ? { width: sidebar.width } : undefined}
                data-testid="shell-side"
              >
                <nav className="shell__nav" aria-label={t("shell.tabs")} data-testid="shell-nav">
                  <Tabs<TabView>
                    label={t("shell.tabs")}
                    orientation={nav === "tabs" ? "horizontal" : "vertical"}
                    panelId={TABPANEL_ID}
                    selected={listed}
                    onSelect={router.showTab}
                    testId="shell-tabs"
                    items={(
                      [
                        // The overview leads; "All repositories" (#880) follows.
                        {
                          id: "home",
                          label: tabLabel("home"),
                          icon: TAB_ICONS.home,
                          testId: "shell-tab-home",
                        },
                        {
                          id: "dashboard",
                          label: tabLabel("dashboard"),
                          icon: TAB_ICONS.dashboard,
                          testId: "shell-tab-dashboard",
                        },
                        {
                          id: "questions",
                          label: tabLabel("questions"),
                          // The same number as the header's "needs you" (#919).
                          count: needsYou,
                          icon: TAB_ICONS.questions,
                          testId: "shell-tab-questions",
                        },
                        {
                          id: "chat",
                          label: tabLabel("chat"),
                          icon: TAB_ICONS.chat,
                          testId: "shell-tab-chat",
                        },
                      ] as const satisfies readonly TabItem<TabView>[]
                    ).filter((item) => tabs.includes(item.id))}
                  />
                </nav>
                {nav === "sidebar" && (
                  <RepoSidebar
                    workspace={workspace}
                    selectedKey={router.repo}
                    onOpenRepo={router.openRepo}
                    onOpenSettings={router.openRepoSettings}
                  />
                )}
              </div>
            )}
            {resizable && (
              <PaneSplitter
                pane={sidebar}
                label={t("shell.resizeSidebar")}
                controls={SIDE_ID}
                testId="shell-splitter"
              />
            )}
            <div className="shell__column">
              {/* One area for the banners that must stay in sight (#1073): in a short window it
                  shrinks and scrolls on its own, so the view below keeps a usable height. */}
              <div className="shell__banners" data-testid="shell-banners">
                {orchestrator === true && halted && <HaltBanner />}
                <SyncErrors onKeychainResolved={status.refresh} />
              </div>
              <div className="shell__stage" ref={stage}>
                <main
                  className="shell__panel"
                  id={PANEL_ID}
                  ref={panel}
                  // Covered by the sheet: out of reach for keyboard and screen reader alike.
                  inert={sheetOpen && cover}
                  // Beside the sheet the list keeps to the strip it leaves free (#1098): no row or
                  // action of it ever lies, focused or not, under the sheet.
                  style={sheetOpen && !cover ? { marginInlineEnd: sheetWidth.width } : undefined}
                  data-testid="shell-panel"
                >
                  {/* The prompts scroll with the view (#1366): above it they took a fixed height,
                      so in a short window the board shrank to nothing and their own buttons lay
                      below the window edge. In the scrolling panel a focused button scrolls into
                      view and the view below keeps the whole panel. */}
                  <div className="shell__prompts" data-testid="shell-prompts">
                    {/* Prompts wait while a question is open: in a small window they would leave
                        the question no room (#1013). Errors and the halt banner stay. */}
                    {/* Only above a list: that is where the answer was sent from
                        (docs/support.md). */}
                    {selectedTab !== null && base.view !== "settings" && !sheetOpen && (
                      <SupportAsk />
                    )}
                    {/* The direct macOS build updates itself (#1569): explained once, then a
                        prepared update that waits for the window to close. */}
                    <UpdateNotice
                      visible={selectedTab !== null && base.view !== "settings" && !sheetOpen}
                    />
                    {/* Once a week, at most one prompt per session together with the ask (#707). */}
                    <WeeklyReview
                      visible={selectedTab !== null && base.view !== "settings" && !sheetOpen}
                    />
                  </div>
                  <div
                    className="shell__content"
                    id={TABPANEL_ID}
                    role={listed === null ? undefined : "tabpanel"}
                    aria-labelledby={listed === null ? undefined : `tab-${listed}`}
                  >
                    <StatusAccessContext value={statusAccess}>{children}</StatusAccessContext>
                  </div>
                </main>
                {/* The start's steps over every page until it is through (#1421). */}
                <StatusAccessContext value={statusAccess}>
                  <StartDialog />
                </StatusAccessContext>
                {sheetOpen && (
                  // A labelled region, not a dialog: the navigation and, beside the sheet, the list
                  // stay usable while it is open, so nothing is modal and focus is not trapped.
                  <section
                    className="shell-sheet"
                    id={SHEET_ID}
                    aria-labelledby={SHEET_HEADING_ID}
                    data-mode={sheet}
                    style={cover ? undefined : { width: sheetWidth.width }}
                    data-testid="shell-sheet"
                  >
                    <div className="shell-sheet__column">
                      <div className="shell-sheet__bar">
                        <h2
                          className="shell-sheet__heading"
                          id={SHEET_HEADING_ID}
                          ref={heading}
                          tabIndex={-1}
                          data-testid="shell-sheet-heading"
                        >
                          {t(selectedTask ? "tasks.title" : "detail.title")}
                        </h2>
                        <button
                          type="button"
                          className="shell-sheet__close"
                          aria-label={t(selectedTask ? "tasks.close" : "detail.close")}
                          title={t(selectedTask ? "tasks.close" : "detail.close")}
                          aria-keyshortcuts="Escape"
                          onClick={back}
                          data-testid="shell-sheet-close"
                        >
                          <Icon name="close" />
                        </button>
                      </div>
                      <div className="shell-sheet__body" ref={sheetBody}>
                        {detail}
                      </div>
                    </div>
                    {/* After the content so Tab reaches heading and close first (#494); CSS
                        keeps it at the sheet's inline-start edge. */}
                    {!cover && (
                      <PaneSplitter
                        edge="end"
                        pane={sheetWidth}
                        label={t("shell.resizeDetail")}
                        controls={SHEET_ID}
                        testId="shell-sheet-splitter"
                      />
                    )}
                  </section>
                )}
              </div>
            </div>
          </div>
          <Footer
            orchestrator={orchestrator === true}
            dispatcher={dispatcher}
            hygiene={status.hygiene}
            phone={phone}
          />
          <InquiryHost />
        </div>
      </SheetAnsweredContext>
    </ShellLayoutContext>
  );
}
