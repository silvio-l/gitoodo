import { searchInputProps } from "../../ui/searchInput";
import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import {
  clearChatWebhook,
  getChatWebhookConfigured,
  listRepos,
  notificationStatus,
  type NotificationPermission,
  getWindowMode,
  openLog,
  resetWindowSize,
  type WindowMode,
  revealLog,
  sendChatTest,
  setChatWebhook,
  subscribe,
} from "../../core/api";
import type { AccountConfig, ChatKind, ReminderLead, RepoRef, Settings } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import { useSync } from "../../state/sync";
import { useRouter } from "../../state/router";
import { ErrorBar } from "../../ui/ErrorBar";
import { SettingsHint } from "./SettingsHint";
import {
  SETTLE_MS,
  freshReset,
  setWindowSizeReset,
  subscribeWindowSizeReset,
  windowSizeReset,
  windowSizeStatus,
} from "./windowSizeReset";
import { NotifyAllowHint } from "./NotifyAllow";
import { notifyHint } from "./permissions";
import {
  Choices,
  IntervalSection,
  LanguagePage,
  AiAssistPage,
  ModePage,
  Page,
  Switch,
  ThemePage,
  SaveFailedBar,
  useSave,
  type PageProps,
} from "./GeneralPages";
import { SkillPage } from "./SkillPage";
import { ShortcutPage } from "./ShortcutPage";
import { trayCounterTexts } from "./trayCounter";
import { AccountRepos } from "./RepoStates";
import { AutomationsPage } from "./AutomationsPage";
import { HostsPage } from "./HostsPage";
import { PromptsPage } from "../prompts/PromptsPage";
import { MemoryPage } from "../memory/MemoryPage";
import { WakeDevicesPage } from "./WakeDevicesPage";
import { StoragePage } from "./StoragePage";
import { DispatcherPage } from "./DispatcherPage";
import { AgentsPage } from "./AgentsPage";
import { LimitWarningsCard } from "./LimitWarningsCard";
import { AboutSection } from "./AboutSection";
import { HelpSection } from "./HelpSection";
import { ProjectSetupPage } from "./ProjectSetup";
import { ChatHandles } from "./ChatHandles";
import { MobilePage } from "./MobilePage";
import type { SetupMode } from "./setupFlow";
import { LeitstandPage } from "./LeitstandPage";
import { PageFooter } from "./pageFooter";
import { RestoreDefaults } from "./RestoreDefaults";
import { resetFields } from "./reset";
import { AdvancedSection } from "./AdvancedSection";
import { Icon } from "../../ui/Icon";
import {
  addWaitingView,
  canRemoveWaitingView,
  hasDefaultName,
  moveWaitingView,
  scopeId,
  setNotification,
  removeWaitingView,
  renameWaitingView,
  canDropAccount,
  setViewAccount,
  setViewFlag,
  setViewKind,
  setViewLabels,
  setViewRepo,
  setViewRepoMode,
  viewCoversAccount,
  viewHasRepo,
  waitingViews,
  type NotificationKind,
  type ViewKind,
  type ViewLabels,
  type ViewRepos,
  type WaitingView,
} from "./model";

import type { DetailPage } from "./structure";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { Picker } from "../../ui/Picker";
import { useKnownLabels } from "../../state/candidates";
import { EmptyState } from "../../ui/EmptyState";
import { Card } from "../../ui/Card";
import { currentOpener } from "../../ui/modalDialog";
import { SectionHeader } from "../../ui/SectionHeader";
import { RepoLoadError } from "./RepoLoadError";

const TRAY_COUNTER = trayCounterTexts(navigator.platform);

function viewName(view: WaitingView): string {
  return hasDefaultName(view) ? t("settings.viewWaitingForMe") : view.name;
}

/** Log entry of the general card: opens the log file or shows it in the file manager. */
export function LogRow() {
  const [failed, setFailed] = useState(false);
  const run = (action: () => Promise<void>) => {
    setFailed(false);
    action().catch(() => {
      setFailed(true);
    });
  };
  return (
    <li className="settings-log" data-testid="settings-log">
      <div className="list-row__text">
        <span className="list-row__label" id="settings-log-title">
          {t("settings.log")}
        </span>
        <span className="settings-log__hint">{t("settings.logHint")}</span>
      </div>
      <div className="settings-log__actions" role="group" aria-labelledby="settings-log-title">
        <Button
          variant="secondary"
          onClick={() => {
            run(openLog);
          }}
          data-testid="settings-log-open"
        >
          {t("settings.logOpen")}
        </Button>
        <Button
          variant="secondary"
          onClick={() => {
            run(revealLog);
          }}
          data-testid="settings-log-folder"
        >
          {t("settings.logFolder")}
        </Button>
      </div>
      {failed && <ErrorBar message={t("settings.logFailed")} testId="settings-log-error" />}
    </li>
  );
}

/**
 * Window size: the user drags an edge of the window; this puts it back to the default. The outcome
 * lives in `windowSizeReset`, since the shrinking window remounts this row (#1326).
 */
export function WindowSizeRow() {
  const reset = useSyncExternalStore(subscribeWindowSizeReset, windowSizeReset, windowSizeReset);
  const [mode, setMode] = useState<WindowMode | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    let active = true;
    getWindowMode().then(
      (current) => {
        if (active) setMode(current);
      },
      () => undefined,
    );
    return () => {
      active = false;
    };
  }, []);
  useEffect(() => {
    const target = button.current;
    if (target === null || !freshReset(reset, Date.now())) return undefined;
    // Remounted after the reset, the focus went with the old button: it comes back here.
    const active = document.activeElement;
    if (active === null || active === document.body) target.focus({ preventScroll: true });
    // The window shrinks and moves in steps; each step can push the focused button out of view.
    const keep = () => {
      if (document.activeElement === target) target.scrollIntoView({ block: "nearest" });
    };
    const frame = window.requestAnimationFrame(keep);
    window.addEventListener("resize", keep);
    const timer = window.setTimeout(stop, SETTLE_MS);
    function stop() {
      window.cancelAnimationFrame(frame);
      window.removeEventListener("resize", keep);
      window.clearTimeout(timer);
    }
    return stop;
  }, [reset]);
  const status = windowSizeStatus(reset, mode);
  return (
    <li className="settings-log" data-testid="settings-window-size">
      <div className="list-row__text">
        <span className="list-row__label" id="settings-window-size-title">
          {t("settings.windowSize")}
        </span>
        <span
          className="settings-log__hint"
          role="status"
          aria-live="polite"
          data-testid="settings-window-size-status"
        >
          {t(status.key, status.vars)}
        </span>
      </div>
      <div
        className="settings-log__actions"
        role="group"
        aria-labelledby="settings-window-size-title"
      >
        <Button
          ref={button}
          variant="secondary"
          onClick={() => {
            setWindowSizeReset({ outcome: "idle", mode, at: Date.now() });
            resetWindowSize().then(
              () => {
                setWindowSizeReset({ outcome: "done", mode, at: Date.now() });
              },
              () => {
                setWindowSizeReset({ outcome: "failed", mode, at: Date.now() });
              },
            );
          }}
          data-testid="settings-window-size-reset"
        >
          {t("settings.windowSizeReset")}
        </Button>
      </div>
      {reset.outcome === "failed" && (
        <ErrorBar message={t("settings.windowSizeFailed")} testId="settings-window-size-error" />
      )}
    </li>
  );
}

/**
 * Where the repos page is: the list or "Add repository" (#430). One repository's settings are its
 * own page next to the repository (#926); a row here opens them.
 */
type ReposView =
  | { readonly view: "list" }
  | {
      readonly view: "add";
      readonly mode: SetupMode;
      readonly account: string | null;
      readonly repo: string;
    };

function ReposPage({ settings, onSaved, onBack }: PageProps) {
  const { accounts } = useSync();
  const { openRepoSettings } = useRouter();
  const { busy, failed, save, retry } = useSave(onSaved);
  const [view, setView] = useState<ReposView>({ view: "list" });
  const [query, setQuery] = useState("");
  const toList = () => {
    setView({ view: "list" });
  };
  const onDisabled = (next: RepoRef[]) => {
    save({ ...settings, disabled_repos: next });
  };
  const error = failed && <SaveFailedBar onRetry={retry} testId="settings-repos-error" />;

  if (view.view === "add") {
    return (
      <ProjectSetupPage
        initialMode={view.mode}
        initialAccount={view.account}
        initialRepo={view.repo}
        backLabel={t("repoDetail.back")}
        onOpen={(account, repo) => {
          toList();
          openRepoSettings(account, repo);
        }}
        onBack={toList}
      />
    );
  }
  return (
    <Page page="repos" title={t("settings.repos")} hint={t("settings.reposHint")} onBack={onBack}>
      <div className="repo-list__tools">
        <label className="visually-hidden" htmlFor="settings-repos-search">
          {t("repoDetail.search")}
        </label>
        <Input
          id="settings-repos-search"
          className="repo-list__search"
          type="search"
          {...searchInputProps}
          placeholder={t("repoDetail.searchPlaceholder")}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
          }}
          data-testid="settings-repos-search"
        />
        <Button
          variant="primary"
          onClick={() => {
            setView({ view: "add", mode: "new", account: null, repo: "" });
          }}
          data-testid="settings-repos-add"
        >
          <Icon name="plus" />
          {t("repoDetail.add")}
        </Button>
      </div>
      {accounts.length === 0 && (
        <EmptyState data-testid="settings-repos-none">{t("settings.accountsNone")}</EmptyState>
      )}
      {accounts.map((account) => (
        <AccountRepos
          key={account.id}
          account={account}
          disabled={settings.disabled_repos}
          busy={busy}
          query={query}
          onOpen={(repo) => {
            openRepoSettings(account.id, repo);
          }}
          onDisabled={onDisabled}
        />
      ))}
      {error}
    </Page>
  );
}

const VIEW_LABEL_FIELDS: readonly { field: ViewLabels; label: MessageKey; testId: string }[] = [
  { field: "labels_include", label: "settings.viewLabelsInclude", testId: "labels-include" },
  { field: "labels_exclude", label: "settings.viewLabelsExclude", testId: "labels-exclude" },
];

/** Labels chosen from the enabled repos (#728); every change saves at once. */
function LabelsField({
  testId,
  label,
  labels,
  disabled,
  onCommit,
}: {
  testId: string;
  label: string;
  labels: readonly string[];
  disabled: boolean;
  onCommit: (labels: string[]) => void;
}) {
  const known = useKnownLabels(null);
  return (
    <div className="settings-labels wizard-field" data-testid={testId}>
      <label className="wizard-label" htmlFor={`${testId}-input`}>
        {label}
      </label>
      <Picker
        id={`${testId}-input`}
        testId={`${testId}-picker`}
        look="label"
        multiple
        values={labels}
        options={known.options}
        loading={known.loading}
        failed={known.failed}
        placeholder={t("picker.placeholderLabels")}
        disabled={disabled}
        describedBy={`${testId}-hint`}
        onChange={onCommit}
      />
      <span className="wizard-hint" id={`${testId}-hint`}>
        {t("settings.viewLabelsHint")}
      </span>
    </div>
  );
}

/** Name of a view; saved when the field loses focus or on Enter, a blank name is dropped. */
function ViewNameField({
  testId,
  name,
  disabled,
  onCommit,
}: {
  testId: string;
  name: string;
  disabled: boolean;
  onCommit: (name: string) => void;
}) {
  // Follows the stored name without a remount, so a save keeps focus in the field (#337).
  const [text, setText] = useState(name);
  const [shown, setShown] = useState(name);
  if (shown !== name) {
    setShown(name);
    setText(name);
  }
  const commit = () => {
    const next = text.trim();
    if (next === "" || next === name) {
      setText(name);
      return;
    }
    onCommit(next);
  };
  return (
    <label className="settings-labels wizard-field" data-testid={testId}>
      <span className="wizard-label">{t("settings.viewName")}</span>
      <Input
        type="text"
        autoComplete="off"
        value={text}
        readOnly={disabled}
        onChange={(e) => {
          setText(e.target.value);
        }}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === "Enter") commit();
        }}
        data-testid={`${testId}-input`}
      />
    </label>
  );
}

type ViewKindChoice = "all" | ViewKind;

const VIEW_KINDS: readonly { value: ViewKindChoice; label: MessageKey }[] = [
  { value: "all", label: "settings.viewKindAll" },
  { value: "issue", label: "settings.viewKindIssue" },
  { value: "pull", label: "settings.viewKindPull" },
];

const VIEW_REPO_MODES: readonly { value: ViewRepos["mode"]; label: MessageKey }[] = [
  { value: "all", label: "settings.viewReposAll" },
  { value: "selection", label: "settings.viewReposSelection" },
];

/** Criterion row: visible label left, compact segmented control right, optional content below. */
function ViewCriterion<V extends string>({
  testId,
  page,
  label,
  options,
  current,
  disabled,
  onPick,
  children,
}: {
  readonly testId: string;
  readonly page: string;
  readonly label: string;
  readonly options: readonly { value: V; label: MessageKey }[];
  readonly current: V;
  readonly disabled: boolean;
  readonly onPick: (value: V) => void;
  readonly children?: ReactNode;
}) {
  return (
    <div className="settings-criterion" data-testid={testId}>
      <div className="settings-criterion__row">
        {/* The fieldset legend names the control for screen readers; this is its visible twin. */}
        <span className="settings-criterion__text" aria-hidden="true">
          {label}
        </span>
        <Choices
          page={page}
          name={label}
          options={options.map((o) => ({ value: o.value, label: t(o.label) }))}
          current={current}
          disabled={disabled}
          onPick={onPick}
        />
      </div>
      {children}
    </div>
  );
}

/** Repo switches of one account in the selection of a view; the list loads when shown. */
function ViewAccountRepos({
  testId,
  account,
  view,
  disabled,
  onToggle,
}: {
  readonly testId: string;
  readonly account: AccountConfig;
  readonly view: WaitingView;
  readonly disabled: boolean;
  readonly onToggle: (repo: RepoRef, on: boolean) => void;
}) {
  const [list, setList] = useState<RepoList>({ state: "loading" });
  const [round, setRound] = useState(0);
  const retry = () => {
    setList({ state: "loading" });
    setRound((r) => r + 1);
  };
  useEffect(() => {
    let live = true;
    listRepos(account.id).then(
      (repos) => {
        if (live) setList({ state: "ready", repos });
      },
      (error: unknown) => {
        if (live) setList({ state: "failed", error });
      },
    );
    return () => {
      live = false;
    };
  }, [account.id, round]);
  // New repos on the forge join the selection list as soon as a listing finds them.
  useEffect(
    () =>
      subscribe("repo-list", (event) => {
        if (event.account !== account.id) return;
        setList((l) => (l.state === "ready" ? { state: "ready", repos: event.repos } : l));
      }),
    [account.id],
  );
  // Picked repos the forge no longer lists stay visible, so they can be dropped.
  const picked =
    view.repos.mode === "selection"
      ? view.repos.repos.filter((r) => r.account_id === account.id).map((r) => r.full_name)
      : [];
  const listed = list.state === "ready" ? list.repos : [];
  const repos = [...listed, ...picked.filter((name) => !listed.includes(name))];
  const groupId = `${testId}-${scopeId(account.id)}`;
  return (
    <div className="settings-criterion__group" data-testid={groupId}>
      <p className="settings-criterion__account" id={`${groupId}-title`}>
        {account.label}
      </p>
      {list.state === "loading" && (
        <EmptyState role="status" data-testid={`${groupId}-loading`}>
          {t("settings.reposLoading")}
        </EmptyState>
      )}
      {list.state === "failed" && (
        <RepoLoadError
          account={account}
          error={list.error}
          onRetry={retry}
          testId={`${groupId}-error`}
        />
      )}
      {list.state === "ready" && repos.length === 0 && (
        <EmptyState data-testid={`${groupId}-empty`}>
          {t("settings.reposEmpty", { account: account.label })}
        </EmptyState>
      )}
      {repos.length > 0 && (
        <ul className="settings-criterion__list" aria-labelledby={`${groupId}-title`}>
          {repos.map((name) => {
            const repo = { account_id: account.id, full_name: name };
            return (
              <li key={name}>
                <Switch
                  testId={`${groupId}-${scopeId(name)}`}
                  label={name}
                  checked={viewHasRepo(view, repo)}
                  disabled={disabled}
                  onChange={(on) => {
                    onToggle(repo, on);
                  }}
                />
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}

type RepoList =
  | { readonly state: "loading" }
  | { readonly state: "failed"; readonly error: unknown }
  | { readonly state: "ready"; readonly repos: readonly string[] };

/** Account and repo criteria of one view (#146); missing values restrict nothing. */
function ViewScopeRows({
  testId,
  view,
  accounts,
  busy,
  onChange,
}: {
  readonly testId: string;
  readonly view: WaitingView;
  readonly accounts: readonly AccountConfig[];
  readonly busy: boolean;
  readonly onChange: (change: (views: readonly unknown[]) => readonly unknown[]) => void;
}) {
  const known = accounts.map((a) => a.id);
  const covered = accounts.filter((a) => viewCoversAccount(view, a.id));
  const picked = view.repos.mode === "selection" ? view.repos.repos : [];
  return (
    <>
      {accounts.length > 0 && (
        <li>
          <div className="settings-criterion" data-testid={`${testId}-accounts`}>
            <span className="settings-criterion__text" id={`${testId}-accounts-title`}>
              {t("settings.viewAccounts")}
            </span>
            <ul
              className="settings-criterion__list"
              aria-labelledby={`${testId}-accounts-title`}
              aria-describedby={`${testId}-accounts-hint`}
            >
              {accounts.map((account) => (
                <li key={account.id}>
                  <Switch
                    testId={`${testId}-account-${scopeId(account.id)}`}
                    label={account.label}
                    checked={viewCoversAccount(view, account.id)}
                    disabled={
                      busy ||
                      (viewCoversAccount(view, account.id) &&
                        !canDropAccount(view, account.id, known))
                    }
                    onChange={(on) => {
                      onChange((views) => setViewAccount(views, view.id, account.id, on, known));
                    }}
                  />
                </li>
              ))}
            </ul>
            <span className="wizard-hint" id={`${testId}-accounts-hint`}>
              {t("settings.viewAccountsHint")}
            </span>
          </div>
        </li>
      )}
      <li>
        <ViewCriterion
          testId={`${testId}-repos`}
          page={`${testId.slice("settings-".length)}-repos`}
          label={t("settings.viewRepos")}
          options={VIEW_REPO_MODES}
          current={view.repos.mode}
          disabled={busy}
          onPick={(mode) => {
            onChange((views) => setViewRepoMode(views, view.id, mode));
          }}
        >
          {view.repos.mode === "selection" && (
            <>
              {picked.length === 0 && (
                <span className="wizard-hint" role="status" data-testid={`${testId}-repos-none`}>
                  {t("settings.viewReposNone")}
                </span>
              )}
              {covered.map((account) => (
                <ViewAccountRepos
                  key={account.id}
                  testId={`${testId}-repo`}
                  account={account}
                  view={view}
                  disabled={busy}
                  onToggle={(repo, on) => {
                    onChange((views) => setViewRepo(views, view.id, repo, on));
                  }}
                />
              ))}
            </>
          )}
        </ViewCriterion>
      </li>
    </>
  );
}

function ViewsPage({ settings, onSaved, onBack, focusSection }: PageProps) {
  const { busy, failed, save, retry } = useSave(onSaved);
  const { accounts } = useSync();
  const views = waitingViews(settings.views);
  const removable = canRemoveWaitingView(settings.views);
  // Deleting a view drops its filters, labels and counter, so it asks inline first and the
  // status line names the deleted view afterwards (#1325).
  const [confirming, setConfirming] = useState<string | null>(null);
  const [status, setStatus] = useState<string | null>(null);
  const [focusTo, setFocusTo] = useState<{ readonly testId: string } | null>(null);
  useEffect(() => {
    if (focusTo === null) return;
    document.querySelector<HTMLElement>(`[data-testid="${focusTo.testId}"]`)?.focus();
  }, [focusTo]);
  // Where focus goes once a save is through (#337): moving, removing and adding a view change or
  // drop the pressed button, so it would otherwise fall to the page.
  const after = useRef<((ids: readonly string[]) => readonly string[]) | null>(null);
  const ids = views.map((v) => v.id).join("\n");
  useEffect(() => {
    const pick = after.current;
    if (busy || pick === null) return;
    after.current = null;
    const active = document.activeElement;
    if (active !== null && active !== document.body && !active.matches(":disabled")) return;
    for (const target of pick(ids === "" ? [] : ids.split("\n"))) {
      const el = document.querySelector<HTMLElement>(`[data-testid="${target}"]`);
      if (el !== null && !el.matches(":disabled")) {
        el.focus();
        return;
      }
    }
  }, [busy, ids]);
  return (
    <Page
      page="views"
      title={t("settings.views")}
      hint={t(TRAY_COUNTER.hint)}
      focusSelector={focusSection === "interval" ? '[name="settings-interval"]:checked' : undefined}
      onBack={onBack}
    >
      {views.length === 0 && (
        <EmptyState data-testid="settings-views-none">{t("settings.viewsNone")}</EmptyState>
      )}
      {views.map((view, index) => {
        const testId = `settings-views-${scopeId(view.id)}`;
        return (
          <section
            key={view.id}
            className="settings-section"
            aria-labelledby={`${testId}-title`}
            data-testid={testId}
          >
            <SectionHeader title={viewName(view)} id={`${testId}-title`} testId={`${testId}-title`}>
              <div className="settings-view-actions">
                <button
                  type="button"
                  className="icon-button"
                  aria-label={t("settings.viewMoveUp", { view: viewName(view) })}
                  title={t("settings.viewMoveUp", { view: viewName(view) })}
                  disabled={busy || index === 0}
                  onClick={() => {
                    after.current = () => [`${testId}-up`, `${testId}-down`];
                    save({ ...settings, views: [...moveWaitingView(settings.views, view.id, -1)] });
                  }}
                  data-testid={`${testId}-up`}
                >
                  <Icon name="up" />
                </button>
                <button
                  type="button"
                  className="icon-button"
                  aria-label={t("settings.viewMoveDown", { view: viewName(view) })}
                  title={t("settings.viewMoveDown", { view: viewName(view) })}
                  disabled={busy || index === views.length - 1}
                  onClick={() => {
                    after.current = () => [`${testId}-down`, `${testId}-up`];
                    save({ ...settings, views: [...moveWaitingView(settings.views, view.id, 1)] });
                  }}
                  data-testid={`${testId}-down`}
                >
                  <Icon name="down" />
                </button>
                <button
                  type="button"
                  className="icon-button"
                  aria-label={t("settings.viewRemove", { view: viewName(view) })}
                  title={
                    removable
                      ? t("settings.viewRemove", { view: viewName(view) })
                      : t("settings.viewKeepOne")
                  }
                  aria-expanded={confirming === view.id}
                  aria-controls={confirming === view.id ? `${testId}-confirm` : undefined}
                  disabled={busy || !removable || confirming === view.id}
                  onClick={() => {
                    setStatus(null);
                    setConfirming(view.id);
                    setFocusTo({ testId: `${testId}-confirm-cancel` });
                  }}
                  data-testid={`${testId}-remove`}
                >
                  <Icon name="remove" />
                </button>
              </div>
            </SectionHeader>
            {confirming === view.id && (
              <div
                className="account-confirm view-confirm"
                role="group"
                id={`${testId}-confirm`}
                aria-label={t("settings.viewRemoveConfirm", { view: viewName(view) })}
                data-testid={`${testId}-confirm`}
                onKeyDown={(event) => {
                  if (event.key === "Escape" && !busy) {
                    event.stopPropagation();
                    setConfirming(null);
                    setFocusTo({ testId: `${testId}-remove` });
                  }
                }}
              >
                <span>{t("settings.viewRemoveConfirm", { view: viewName(view) })}</span>
                <div className="account-confirm__actions">
                  <Button
                    variant="secondary"
                    busy={busy}
                    onClick={() => {
                      setConfirming(null);
                      setFocusTo({ testId: `${testId}-remove` });
                    }}
                    data-testid={`${testId}-confirm-cancel`}
                  >
                    {t("settings.viewRemoveCancel")}
                  </Button>
                  <Button
                    variant="primary"
                    busy={busy}
                    onClick={() => {
                      const name = viewName(view);
                      // The next view's name, or the previous one's at the end, else "Add view".
                      const rest = views.filter((v) => v.id !== view.id);
                      const near = rest[Math.min(index, rest.length - 1)];
                      after.current = () => [
                        ...(near === undefined
                          ? []
                          : [`settings-views-${scopeId(near.id)}-name-input`]),
                        "settings-views-add",
                      ];
                      save(
                        { ...settings, views: [...removeWaitingView(settings.views, view.id)] },
                        () => {
                          setConfirming(null);
                          setStatus(t("settings.viewRemoved", { view: name }));
                        },
                      );
                    }}
                    data-testid={`${testId}-confirm-delete`}
                  >
                    {t("settings.viewRemoveDo")}
                  </Button>
                </div>
              </div>
            )}
            <Card as="ul">
              <li>
                <ViewNameField
                  testId={`${testId}-name`}
                  name={viewName(view)}
                  disabled={busy}
                  onCommit={(name) => {
                    save({
                      ...settings,
                      views: [...renameWaitingView(settings.views, view.id, name)],
                    });
                  }}
                />
              </li>
              <li>
                <Switch
                  testId={`${testId}-counter`}
                  label={t(TRAY_COUNTER.label)}
                  checked={view.counts_in_tray}
                  disabled={busy}
                  onChange={(value) => {
                    save({
                      ...settings,
                      views: setViewFlag(settings.views, view.id, "counts_in_tray", value),
                    });
                  }}
                />
              </li>
              <li>
                <ViewCriterion
                  testId={`${testId}-kind`}
                  page={`${testId.slice("settings-".length)}-kind`}
                  label={t("settings.viewKind")}
                  options={VIEW_KINDS}
                  current={view.kind ?? "all"}
                  disabled={busy}
                  onPick={(kind) => {
                    save({
                      ...settings,
                      views: [
                        ...setViewKind(settings.views, view.id, kind === "all" ? null : kind),
                      ],
                    });
                  }}
                />
              </li>
            </Card>
            <AdvancedSection testId={`${testId}-filters`} label={t("settings.viewFilters")}>
              <Card as="ul">
                <ViewScopeRows
                  testId={testId}
                  view={view}
                  accounts={accounts}
                  busy={busy}
                  onChange={(change) => {
                    save({ ...settings, views: [...change(settings.views)] });
                  }}
                />
                <li>
                  <Switch
                    testId={`${testId}-assigned`}
                    label={t("settings.viewAssigned")}
                    checked={view.assigned_to_me}
                    disabled={busy}
                    onChange={(value) => {
                      save({
                        ...settings,
                        views: setViewFlag(settings.views, view.id, "assigned_to_me", value),
                      });
                    }}
                  />
                </li>
                {VIEW_LABEL_FIELDS.map((field) => (
                  <li key={field.field}>
                    <LabelsField
                      testId={`${testId}-${field.testId}`}
                      label={t(field.label)}
                      labels={view[field.field]}
                      disabled={busy}
                      onCommit={(labels) => {
                        save({
                          ...settings,
                          views: setViewLabels(settings.views, view.id, field.field, labels),
                        });
                      }}
                    />
                  </li>
                ))}
                <li>
                  <Switch
                    testId={`${testId}-hide-mine`}
                    label={t("settings.viewHideMine")}
                    checked={view.hide_if_my_comment_last}
                    disabled={busy}
                    onChange={(value) => {
                      save({
                        ...settings,
                        views: setViewFlag(
                          settings.views,
                          view.id,
                          "hide_if_my_comment_last",
                          value,
                        ),
                      });
                    }}
                  />
                </li>
              </Card>
            </AdvancedSection>
          </section>
        );
      })}
      <Button
        variant="secondary"
        className="settings-add"
        busy={busy}
        onClick={() => {
          setStatus(null);
          // The new view's name field, so it can be named right away.
          const before = new Set(views.map((v) => v.id));
          after.current = (now) => [
            ...now
              .filter((id) => !before.has(id))
              .map((id) => `settings-views-${scopeId(id)}-name-input`),
            "settings-views-add",
          ];
          save({ ...settings, views: addWaitingView(settings.views, t("settings.viewNewName")) });
        }}
        data-testid="settings-views-add"
      >
        <Icon name="plus" />
        {t("settings.viewAdd")}
      </Button>
      {failed && <SaveFailedBar onRetry={retry} testId="settings-views-error" />}
      <p className="settings-status view-status" role="status" data-testid="settings-views-status">
        {status}
      </p>
      <IntervalSection settings={settings} onSaved={onSaved} />
    </Page>
  );
}

const NOTIFICATION_SWITCHES: readonly { kind: NotificationKind; label: MessageKey }[] = [
  { kind: "question", label: "settings.notifyQuestion" },
];

const REMINDER_LEADS: readonly { value: ReminderLead; label: MessageKey; testId: string }[] = [
  { value: "day", label: "reminder.leadDay", testId: "day" },
  { value: "two_hours", label: "reminder.leadTwoHours", testId: "two-hours" },
];

/** Deadline reminder switch and lead time; lives on the notifications page. */
function ReminderCard({
  settings,
  busy,
  save,
}: {
  readonly settings: Settings;
  readonly busy: boolean;
  readonly save: (next: Settings) => void;
}) {
  const { reminder } = settings;
  return (
    <>
      <Card as="ul">
        <li>
          <Switch
            testId="settings-reminder-enabled"
            label={t("reminder.enabled")}
            checked={reminder.enabled}
            disabled={busy}
            onChange={(enabled) => {
              save({ ...settings, reminder: { ...reminder, enabled } });
            }}
          />
        </li>
      </Card>
      <p className="settings-status">{t("reminder.hint")}</p>
      {/* Only off disables the lead; while saving the radios stay focusable (#337). */}
      <fieldset className="settings-choices" disabled={!reminder.enabled}>
        <legend className="visually-hidden">{t("reminder.lead")}</legend>
        {REMINDER_LEADS.map((option) => (
          <label
            key={option.value}
            className="settings-choice"
            data-testid={`settings-reminder-lead-${option.testId}`}
          >
            <input
              type="radio"
              name="settings-reminder-lead"
              checked={reminder.lead === option.value}
              aria-disabled={busy}
              onChange={() => {
                if (!busy) save({ ...settings, reminder: { ...reminder, lead: option.value } });
              }}
              data-testid={`settings-reminder-lead-${option.testId}-input`}
            />
            <span>{t(option.label)}</span>
          </label>
        ))}
      </fieldset>
    </>
  );
}

function NotificationsPage({ settings, onSaved, onBack }: PageProps) {
  const { busy, failed, save, retry } = useSave(onSaved);
  const [permission, setPermission] = useState<NotificationPermission | null>(null);
  useEffect(() => {
    let active = true;
    // Only reads the state: opening the page never shows the system prompt (#1215).
    notificationStatus()
      .then((value) => {
        if (active) setPermission(value);
      })
      .catch(() => {
        if (active) setPermission("unknown");
      });
    return () => {
      active = false;
    };
  }, []);
  const hint = notifyHint(permission);
  const denied = hint === "denied";
  return (
    <Page
      page="notifications"
      title={t("settings.notifications")}
      hint={t("settings.notifyHint")}
      onBack={onBack}
    >
      <Card as="ul">
        {NOTIFICATION_SWITCHES.map((item) => (
          <li key={item.kind}>
            <Switch
              testId={`settings-notifications-${item.kind}`}
              label={t(item.label)}
              checked={settings.notifications.includes(item.kind)}
              disabled={busy}
              onChange={(enabled) => {
                save({
                  ...settings,
                  notifications: setNotification(item.kind, enabled),
                });
              }}
            />
          </li>
        ))}
      </Card>
      <ReminderCard settings={settings} busy={busy} save={save} />
      {/* What waits counts only from repos with the autopilot on unless this is on (#897). */}
      {settings.app_mode === "orchestrator" && (
        <Card as="ul">
          <li>
            <Switch
              testId="settings-asked-all-repos"
              label={t("settings.askedAllRepos")}
              hint={t("settings.askedAllReposHint")}
              checked={settings.asked_all_repos === true}
              disabled={busy}
              onChange={(enabled) => {
                save({ ...settings, asked_all_repos: enabled });
              }}
            />
          </li>
        </Card>
      )}
      {settings.app_mode === "orchestrator" && (
        <LimitWarningsCard settings={settings} busy={busy} save={save} />
      )}
      {hint === "undecided" ? (
        <NotifyAllowHint testId="settings-notifications-allow" onAnswer={setPermission} />
      ) : (
        <SettingsHint
          testId="settings-notifications-system"
          title={t(denied ? "permissions.notifyDeniedTitle" : "permissions.notifyOffTitle")}
          text={t(denied ? "permissions.notifyDeniedText" : "permissions.notifyOffText")}
          pane="notifications"
        />
      )}
      {failed && <SaveFailedBar onRetry={retry} testId="settings-notifications-error" />}
    </Page>
  );
}

const CHAT_KINDS: readonly { value: ChatKind; label: MessageKey }[] = [
  { value: "slack", label: "settings.chatKindSlack" },
  { value: "teams", label: "settings.chatKindTeams" },
  { value: "matrix", label: "settings.chatKindMatrix" },
];

const CHAT_ERRORS: Readonly<Record<string, MessageKey>> = {
  invalid: "settings.chatErr_invalid",
  not_configured: "settings.chatErr_not_configured",
  unreachable: "settings.chatErr_unreachable",
  timeout: "settings.chatErr_timeout",
  tls: "settings.chatErr_tls",
  status: "settings.chatErr_status",
  keychain: "settings.chatErr_keychain",
};

/** Maps a failed chat command (`message` is only a failure category) to a message key. */
function chatErrorKey(err: unknown): MessageKey {
  const message =
    typeof err === "object" && err !== null && "message" in err ? String(err.message) : "";
  return CHAT_ERRORS[message] ?? "settings.chatErr_other";
}

function ChatPage({ settings, onSaved, onBack }: PageProps) {
  const { busy, failed, save, retry } = useSave(onSaved);
  const [configured, setConfigured] = useState<boolean | null>(null);
  const [url, setUrl] = useState("");
  const [working, setWorking] = useState(false);
  const [result, setResult] = useState<{ ok: boolean; key: MessageKey } | null>(null);
  // The URL save failed: the field carries the error and takes focus back (#337).
  const [urlRefused, setUrlRefused] = useState(false);
  const urlField = useRef<HTMLInputElement>(null);
  const resultLine = useRef<HTMLParagraphElement>(null);
  const settled = useRef(false);
  const opener = useRef<HTMLElement | null>(null);
  const chat = settings.chat;

  useEffect(() => {
    let live = true;
    getChatWebhookConfigured().then(
      (value) => {
        if (live) setConfigured(value);
      },
      () => {
        if (live) setConfigured(false);
      },
    );
    return () => {
      live = false;
    };
  }, []);

  // Buttons disable themselves while a webhook action runs; afterwards focus goes to the refused
  // field or the result instead of falling to the page (#337).
  useEffect(() => {
    if (working || !settled.current) return;
    settled.current = false;
    const active = document.activeElement;
    if (urlRefused) urlField.current?.focus();
    else if (active === null || active === document.body || active.matches(":disabled")) {
      const back = opener.current;
      if (back?.isConnected === true && !back.matches(":disabled")) back.focus();
      else resultLine.current?.focus();
    }
  }, [working, urlRefused]);

  const run = (
    action: () => Promise<void>,
    ok: MessageKey,
    after?: () => void,
    fromUrl = false,
  ) => {
    opener.current = currentOpener();
    setWorking(true);
    setResult(null);
    setUrlRefused(false);
    action().then(
      () => {
        settled.current = true;
        setWorking(false);
        setResult({ ok: true, key: ok });
        after?.();
      },
      (err: unknown) => {
        settled.current = true;
        setWorking(false);
        setUrlRefused(fromUrl);
        setResult({ ok: false, key: chatErrorKey(err) });
      },
    );
  };

  const saveUrl = () => {
    const value = url.trim();
    // A refused address waits for an edit; leaving the field again does not resend it.
    if (value === "" || working || busy || urlRefused) return;
    run(
      () => setChatWebhook(value),
      "settings.chatUrlConfigured",
      () => {
        setUrl("");
        setConfigured(true);
      },
      true,
    );
  };

  const disabled = busy || working;
  return (
    <Page page="chat" title={t("settings.chat")} hint={t("settings.chatHint")} onBack={onBack}>
      <Card as="ul">
        <li>
          <Switch
            testId="settings-chat-enabled"
            label={t("settings.chatOn")}
            checked={chat.enabled}
            disabled={disabled}
            onChange={(enabled) => {
              save({ ...settings, chat: { ...chat, enabled } });
            }}
          />
        </li>
        <li>
          <Switch
            testId="settings-chat-include-text"
            label={t("settings.chatIncludeText")}
            checked={chat.include_text}
            disabled={disabled}
            onChange={(include_text) => {
              save({ ...settings, chat: { ...chat, include_text } });
            }}
          />
        </li>
        <li>
          <Switch
            testId="settings-chat-digest"
            label={t("settings.chatDigest")}
            hint={t("settings.chatDigestHint")}
            checked={chat.digest === true}
            disabled={disabled}
            onChange={(digest) => {
              save({ ...settings, chat: { ...chat, digest } });
            }}
          />
        </li>
      </Card>
      <fieldset className="settings-choices">
        <legend className="visually-hidden">{t("settings.chatKind")}</legend>
        {CHAT_KINDS.map((option) => (
          <label
            key={option.value}
            className="settings-choice"
            data-testid={`settings-chat-kind-${option.value}`}
          >
            <input
              type="radio"
              name="settings-chat-kind"
              checked={chat.kind === option.value}
              // Not `disabled`: the arrow key's choice saves and focus stays on the radio (#337).
              aria-disabled={disabled}
              onChange={() => {
                if (!disabled) save({ ...settings, chat: { ...chat, kind: option.value } });
              }}
              data-testid={`settings-chat-kind-${option.value}-input`}
            />
            <span>{t(option.label)}</span>
          </label>
        ))}
      </fieldset>
      <p className="settings-status" role="status" data-testid="settings-chat-url-status">
        {configured === true ? t("settings.chatUrlConfigured") : t("settings.chatUrlMissing")}
      </p>
      <label className="wizard-field">
        <span className="wizard-label">{t("settings.chatUrl")}</span>
        <input
          className="input"
          type="password"
          autoComplete="off"
          spellCheck={false}
          value={url}
          ref={urlField}
          readOnly={disabled}
          aria-invalid={urlRefused}
          aria-describedby={urlRefused ? "settings-chat-result-message" : undefined}
          onChange={(e) => {
            setUrl(e.target.value);
            setUrlRefused(false);
          }}
          // The address saves when the field is left or with Return (#935); never half-typed.
          onBlur={saveUrl}
          onKeyDown={(e) => {
            if (e.key === "Enter") saveUrl();
          }}
          data-testid="settings-chat-url"
        />
      </label>
      <div className="wizard-actions wizard-actions--start">
        {configured === true && (
          <Button
            variant="secondary"
            disabled={disabled}
            onClick={() => {
              run(clearChatWebhook, "settings.chatUrlMissing", () => {
                setConfigured(false);
              });
            }}
            data-testid="settings-chat-url-clear"
          >
            {t("settings.chatUrlClear")}
          </Button>
        )}
        <Button
          variant="secondary"
          disabled={disabled || configured !== true}
          onClick={() => {
            run(() => sendChatTest(chat.kind), "settings.chatTestOk");
          }}
          data-testid="settings-chat-test"
        >
          {t("settings.chatTest")}
        </Button>
      </div>
      {result !== null && result.ok && (
        <p
          className="settings-status"
          role="status"
          ref={resultLine}
          tabIndex={-1}
          data-testid="settings-chat-result"
        >
          {t(result.key)}
        </p>
      )}
      {result !== null && !result.ok && (
        <ErrorBar
          message={t(result.key)}
          testId="settings-chat-result-error"
          messageId="settings-chat-result-message"
        />
      )}
      <ChatHandles
        chat={chat}
        // Not while a save runs: typing goes on, the next change saves after it.
        disabled={working}
        onSave={(handles) => {
          save({ ...settings, chat: { ...chat, handles } });
        }}
      />
      {failed && <SaveFailedBar onRetry={retry} testId="settings-chat-error" />}
    </Page>
  );
}

type DetailProps = PageProps & {
  readonly page: Exclude<DetailPage, "permissions">;
  readonly onSetup?: () => void;
  /** Counter of the requests to start a phone pairing (#1836); only the phone page reads it. */
  readonly pairRequest?: number | undefined;
};

/**
 * Page behind one settings row, with "Restore defaults" at its end (#337). A reset remounts the
 * page, so drafts and inputs show the restored values instead of what they held before.
 */
export function DetailPageView(props: DetailProps) {
  const { page, settings, onSaved } = props;
  const [generation, setGeneration] = useState(0);
  const [restored, setRestored] = useState(false);
  const footer = useMemo(
    () =>
      resetFields(page).length === 0
        ? null
        : {
            page,
            node: (
              <RestoreDefaults
                page={page}
                settings={settings}
                restored={restored}
                onRestored={(saved) => {
                  onSaved(saved);
                  setRestored(true);
                  setGeneration((g) => g + 1);
                }}
              />
            ),
          },
    [page, settings, restored, onSaved],
  );
  return (
    <PageFooter.Provider value={footer}>
      <DetailPageBody
        key={`${page}-${String(generation)}`}
        {...props}
        onSaved={(saved) => {
          setRestored(false);
          onSaved(saved);
        }}
      />
    </PageFooter.Provider>
  );
}

function DetailPageBody({ page, onSetup, pairRequest, ...props }: DetailProps) {
  switch (page) {
    case "repos":
      return <ReposPage {...props} />;
    case "views":
      return <ViewsPage {...props} />;
    case "notifications":
      return <NotificationsPage {...props} />;
    case "chat":
      return <ChatPage {...props} />;
    case "mobile":
      return <MobilePage onBack={props.onBack} pairRequest={pairRequest} />;
    case "skill":
      return <SkillPage onBack={props.onBack} />;
    case "language":
      return <LanguagePage {...props} />;
    case "codingAgents":
      return <AgentsPage {...props} />;
    case "aiAssist":
      return <AiAssistPage {...props} />;
    case "theme":
      return <ThemePage {...props} />;
    case "shortcut":
      return <ShortcutPage {...props} />;
    case "mode":
      return <ModePage {...props} onSetup={onSetup} />;
    case "leitstand":
      return <LeitstandPage {...props} />;
    case "dispatcher":
      return <DispatcherPage {...props} />;
    case "automations":
      return <AutomationsPage {...props} />;
    case "hosts":
      return <HostsPage {...props} />;
    case "wakeDevices":
      return <WakeDevicesPage onBack={props.onBack} />;
    case "storage":
      return <StoragePage onBack={props.onBack} focusSection={props.focusSection} />;
    case "prompts":
      return <PromptsPage onBack={props.onBack} />;
    case "memory":
      return <MemoryPage onBack={props.onBack} />;
    case "help":
      return (
        <Page page="help" title={t("help.title")} onBack={props.onBack}>
          <HelpSection />
        </Page>
      );
    case "about":
      return (
        <Page page="about" title={t("about.title")} onBack={props.onBack}>
          <AboutSection />
        </Page>
      );
  }
}
