import { AskToLine, useAskTo } from "../settings/AskTo";
import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { searchInputProps } from "../../ui/searchInput";
import {
  getSettings,
  listRepos,
  notificationPermission,
  removeAccount,
  saveSettings,
  setAutostart,
  setShortcut,
  suggestedShortcut,
  type NotificationPermission,
} from "../../core/api";
import type { AccountConfig, AppMode, OnboardingState, RepoRef, Settings } from "../../core/types";
import { errorCategory, setUsageConsent, track, usageConsent } from "../../core/usage";
import type { SettingsPage } from "../../state/router";
import { setLanguage, t, useLanguage } from "../../i18n";
import { openReplaceToken } from "../../state/replaceToken";
import { useSync } from "../../state/sync";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Lockup } from "../../ui/Logo";
import { OnboardingArt } from "./OnboardingArt";
import { notifyTextKeys, reposTextKey } from "./modeTexts";
import { OrchestratorSetup, type SetupPhase } from "./OrchestratorSetup";
import { CopiesSetup } from "./CopiesSetup";
import type { Sizes } from "./copiesModel";
import { useWorkersSetup } from "./WorkersSetup";
import { useWorkSetup } from "./WorkSetup";
import { useFirstSetup } from "./FirstSetup";
import { WorkerAccountStep } from "./WorkerAccountStep";
import { Switch, languageOptions } from "../settings/GeneralPages";
import { UsageDetails } from "../settings/UsageRow";
import { SettingsHint, useOpenSettings } from "../settings/SettingsHint";
import { shortcutText } from "../settings/ShortcutPage";
import { TokenWizard } from "../settings/TokenWizard";
import { wizardModeFor } from "../settings/rights";
import { notifyHint } from "../settings/permissions";
import { isMacPlatform } from "../settings/shortcut";
import { enabledRepoCount, repoEnabled, scopeId, setRepoEnabled } from "../settings/model";
import { ownerOf, owners } from "../settings/bulkSelection";
import {
  FINISHED,
  advance,
  flowMode,
  handoff,
  initialShare,
  modeAvailable,
  phases,
  previous,
  progress,
  recommendedMode,
  resumeIndex,
  resumedChoices,
  withChoices,
  type RunChoices,
  setReposEnabled,
  labelWithAccount,
  shownMode,
  finishedBefore,
  shows,
  stepsFor,
  type BuildVariant,
  type Phase,
  type Step,
} from "./model";
import { useBuildIdentity } from "../../state/buildIdentity";
import { useAgentCheck } from "../settings/AgentCheckPanel";
import { agentReady } from "../settings/agentCheck";
import type { IconName } from "../../ui/Icon";
import type { MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { RepoLoadError } from "../settings/RepoLoadError";
import "../settings/Settings.css";
import { tourAfterOnboarding } from "../tour/model";
import "./Onboarding.css";

const MAC = isMacPlatform(navigator.platform);

// Settings writes run one after another, each on the latest stored settings, so the progress
// never overwrites what a step (autostart, shortcut, account) just stored in the core.
let writes: Promise<unknown> = Promise.resolve();

function update(patch: (settings: Settings) => Settings): void {
  writes = writes
    .then(async () => saveSettings(patch(await getSettings())))
    .catch(() => {
      // Logged by the api layer; the next step's write tries again.
    });
}

/**
 * Keeps keyboard focus clear of the sticky bar (#1054, WCAG 2.4.11): the bar's height changes with
 * the window width and the wrapped phases, so it is measured and fed to `scroll-padding-block-start`
 * on the scrolling page, which focus and `scrollIntoView` honour.
 */
function useBarClearance() {
  const page = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const scroller = page.current;
    const sticky = bar.current;
    if (scroller === null || sticky === null) return;
    const apply = () => {
      scroller.style.setProperty("--onboarding-bar-size", `${sticky.offsetHeight}px`);
    };
    apply();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(apply);
    observer.observe(sticky);
    return () => {
      observer.disconnect();
    };
  }, []);
  return { page, bar };
}

/** Resolves once every write queued so far is stored (or has failed and been logged). */
function stored(): Promise<unknown> {
  return writes;
}

/**
 * First-run onboarding over the whole window; `onFinish` hands over to the normal views, with the
 * setup assistant as the first page once orchestrator mode was chosen (#569).
 */
export function OnboardingView({
  initial,
  replay = false,
  onFinish,
}: {
  readonly initial: OnboardingState | null | undefined;
  /** Started again from Help or the settings: it can be closed at any step (#337). */
  readonly replay?: boolean;
  readonly onFinish: (start: SettingsPage | null) => void;
}) {
  useLanguage();
  const [state] = useState(initial);
  const steps = stepsFor(state);
  const [index, setIndex] = useState(() => resumeIndex(state));
  const step = steps[index] ?? "usage";
  // A run from Help or Settings, or the account-only run, never feeds the first-run funnel.
  const review = replay || state?.done === true;
  useEffect(() => {
    track({ type: "onboarding_step", step, move: "view", replay: review });
  }, [step, review]);
  // The store build cannot run the orchestrator (#355): its mode step offers direct only (#714).
  const build = useBuildIdentity();
  const variant: BuildVariant = build !== null && build !== "failed" ? build.variant : "direct";
  // The run's choices so far, stored with every step so a restart resumes with them (#1116).
  const [resumed] = useState(() => resumedChoices(state));
  const choices = useRef<RunChoices>(resumed);
  const keep = useCallback(
    (patch: RunChoices) => {
      choices.current = { ...choices.current, ...patch };
      if (state?.done === true) return;
      update((s) =>
        s.onboarding != null && !s.onboarding.done
          ? { ...s, onboarding: withChoices(s.onboarding, choices.current) }
          : s,
      );
    },
    [state],
  );
  // Shown on the mode step vs. stored in this run: only a stored choice leads into the setup.
  const [mode, setMode] = useState<AppMode | undefined>(resumed.mode);
  const [chosen, setChosen] = useState<AppMode | undefined>(resumed.mode);
  const [storedMode, setStoredMode] = useState<AppMode | undefined>(undefined);
  useEffect(() => {
    let live = true;
    getSettings().then(
      (settings) => {
        if (live) {
          setStoredMode(settings.app_mode);
          setMode((picked) => picked ?? shownMode(settings.app_mode, finishedBefore(settings)));
        }
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);
  const shown = variant === "store" ? "direct" : mode;
  // What the run follows: the shown preselection only counts once stored (#714).
  const effective = flowMode(chosen, storedMode, variant);
  const pickMode = (app_mode: AppMode) => {
    setMode(app_mode);
    setChosen(app_mode);
    choices.current = { ...choices.current, mode: app_mode };
    update((s) =>
      s.onboarding != null && !s.onboarding.done && state?.done !== true
        ? { ...s, app_mode, onboarding: withChoices(s.onboarding, choices.current) }
        : { ...s, app_mode },
    );
  };
  // The orchestrator step set every part and repo up: no setup assistant afterwards.
  const [setUp, setSetUp] = useState(resumed.set_up === true);
  // The working copies were confirmed (#755): the setup clones missing copies in the background.
  const [clones, setClones] = useState<Sizes | null>(null);
  // Repos ticked in the "work" step; `null` until it ran in this session (#337).
  const [picked, setPicked] = useState<ReadonlySet<string> | null>(null);
  // The usage switch's place before "Finish" stores it, kept across a restart (#1116).
  const [pendingShare, setPendingShare] = useState(resumed.share);
  const start = handoff(steps, chosen, setUp);

  const goTo = (next: number, stored: OnboardingState) => {
    update((s) => ({ ...s, onboarding: withChoices(stored, choices.current) }));
    setIndex(next);
  };

  const forwardAs = (follow: AppMode) => {
    let result = advance(state, index);
    // Direct mode passes over the orchestrator step.
    while (result.index !== null && !shows(steps[result.index], follow)) {
      result = advance(state, result.index);
    }
    if (result.index === null) {
      // The app reads the settings as soon as it takes over: hand over only once every queued write
      // (mode, account, progress) is stored, or the setup assistant asks for the mode again.
      // A full run offers the introduction tour once, in the app that takes over (src/views/tour).
      const fullRun = steps.includes("mode");
      update((s) => ({
        ...s,
        onboarding: result.state,
        tour: tourAfterOnboarding(s.tour, fullRun),
      }));
      void stored().then(() => {
        onFinish(start);
      });
      return;
    }
    goTo(result.index, result.state);
  };
  const forward = () => {
    forwardAs(effective);
  };
  const moved = (how: "next" | "skip") => {
    track({ type: "onboarding_step", step, move: how, replay: review });
    if (step === "orchestrator" && how === "skip") {
      track({ type: "setup_outcome", outcome: "skipped" });
    }
  };
  const next = () => {
    moved("next");
    forward();
  };
  const skip = () => {
    moved("skip");
    forward();
  };
  // The last step stores the usage choice first, so the events held until now go out or are
  // dropped before the app takes over.
  const finish = (share: boolean) => {
    moved("next");
    track({ type: "onboarding_complete", replay: review });
    void setUsageConsent(share)
      .catch(() => undefined)
      .then(forward);
  };
  const setupOutcome = useCallback(
    (ok: boolean) => {
      setSetUp(ok);
      keep({ set_up: ok });
      track({ type: "setup_outcome", outcome: ok ? "ok" : "failed" });
    },
    [keep],
  );

  const back = () => {
    track({ type: "onboarding_step", step, move: "back", replay: review });
    let to = previous(index);
    while (to > 0 && !shows(steps[to], effective)) to = previous(to);
    goTo(to, { done: state?.done === true, step: to });
  };
  // Before the mode step is passed, the count previews the shown choice; afterwards the followed one.
  const counted = index > steps.indexOf("mode") ? effective : (chosen ?? shown);

  // Closing a replay keeps the introduction finished, so it does not come back at the next start.
  const leave = () => {
    track({ type: "onboarding_step", step, move: "leave", replay: review });
    update((s) => ({ ...s, onboarding: FINISHED }));
    void stored().then(() => {
      onFinish(null);
    });
  };
  const { page, bar } = useBarClearance();
  const frame = {
    step,
    index,
    position: progress(steps, index, counted),
    onBack: back,
    onSkip: skip,
    onLeave: replay ? leave : undefined,
  };
  return (
    <div className="onboarding" data-testid="onboarding-view" ref={page}>
      <div
        className="onboarding__bar"
        data-tauri-drag-region="deep"
        data-testid="onboarding-bar"
        ref={bar}
      >
        <span className="onboarding__brand">
          <Lockup height={24} />
        </span>
        {steps.length > 1 && <Phases steps={steps} index={index} />}
      </div>
      <div className="onboarding__content">
        {step === "language" && <LanguageStep {...frame} onNext={next} />}
        {step === "account" && <AccountStep {...frame} onNext={next} mode={effective} />}
        {step === "repos" && <RepoStep {...frame} onNext={next} mode={effective} />}
        {step === "copies" && (
          <CopiesStep
            {...frame}
            onNext={next}
            onConfirmed={(sizes) => {
              setClones(sizes);
              next();
            }}
          />
        )}
        {step === "worker" && <WorkerAccountStep {...frame} onNext={next} />}
        {step === "work" && (
          <WorkStep
            {...frame}
            onNext={next}
            picked={picked}
            onPicked={(chosen) => {
              setPicked(chosen);
              next();
            }}
          />
        )}
        {step === "orchestrator" && (
          <SetupStep
            {...frame}
            onNext={next}
            onSetUp={setupOutcome}
            clones={clones}
            picked={picked}
          />
        )}
        {step === "workers" && <WorkersStep {...frame} onNext={next} />}
        {step === "first" && <FirstStep {...frame} onNext={next} />}
        {step === "mode" && (
          <ModeStep
            {...frame}
            onNext={() => {
              if (shown !== undefined) {
                pickMode(shown);
                track({ type: "mode_chosen", mode: shown });
              }
              moved("next");
              forwardAs(shown ?? effective);
            }}
            // Skipping stores nothing: the run follows the stored mode, and the step shows it (#714).
            onSkip={() => {
              if (chosen === undefined) setMode(effective);
              skip();
            }}
            mode={shown}
            variant={variant}
            onPick={pickMode}
          />
        )}
        {step === "notifications" && <NotifyStep {...frame} onNext={next} mode={effective} />}
        {step === "autostart" && <AutostartStep {...frame} onNext={next} />}
        {step === "usage" && (
          <UsageStep
            {...frame}
            onNext={next}
            onFinish={finish}
            setup={start !== null}
            pending={pendingShare}
            onShare={(share) => {
              setPendingShare(share);
              keep({ share });
            }}
          />
        )}
      </div>
    </div>
  );
}

export interface StepProps {
  readonly step: Step;
  readonly index: number;
  /** Position among the steps this mode shows, for "step x of y". */
  readonly position: { readonly step: number; readonly total: number };
  readonly onBack: () => void;
  readonly onSkip: () => void;
  readonly onNext: () => void;
  /** Present in a replay: closes the introduction and returns to the app. */
  readonly onLeave?: (() => void) | undefined;
}

const PHASE_LABEL: Record<Phase, MessageKey> = {
  start: "onboarding.phaseStart",
  account: "onboarding.phaseAccount",
  repos: "onboarding.phaseRepos",
  orchestrator: "onboarding.phaseOrchestrator",
  mode: "onboarding.phaseMode",
  system: "onboarding.phaseSystem",
  done: "onboarding.phaseDone",
};

/** Named phases at the top (#617): done ones checked, the current one marked. */
function Phases({ steps, index }: { readonly steps: readonly Step[]; readonly index: number }) {
  return (
    <ol
      className="onboarding__phases"
      aria-label={t("onboarding.phases")}
      data-testid="onboarding-phases"
    >
      {phases(steps, index).map(({ phase, state }, i) => (
        <li
          key={phase}
          className={`onboarding__phase onboarding__phase--${state}`}
          aria-current={state === "current" ? "step" : undefined}
          data-testid={`onboarding-phase-${phase}`}
        >
          <span className="onboarding__phase-mark" aria-hidden="true">
            {state === "done" ? <Icon name="check" /> : i + 1}
          </span>
          <span className="onboarding__phase-label">{t(PHASE_LABEL[phase])}</span>
        </li>
      ))}
    </ol>
  );
}

/** The decorative side panel per step (#617); the copy column carries everything that matters. */
const PANEL: Record<Step, { icon: IconName; title: MessageKey; text: MessageKey }> = {
  language: {
    icon: "terminal",
    title: "onboarding.panelLanguageTitle",
    text: "onboarding.panelLanguageText",
  },
  account: {
    icon: "lock",
    title: "onboarding.panelAccountTitle",
    text: "onboarding.panelAccountText",
  },
  repos: { icon: "repo", title: "onboarding.panelReposTitle", text: "onboarding.panelReposText" },
  copies: { icon: "folder", title: "copies.panelTitle", text: "copies.panelText" },
  worker: {
    icon: "lock",
    title: "workerAccount.panelTitle",
    text: "workerAccount.panelText",
  },
  orchestrator: {
    icon: "board",
    title: "onboarding.panelSetupTitle",
    text: "onboarding.panelSetupText",
  },
  workers: {
    icon: "terminal",
    title: "onboarding.panelWorkersTitle",
    text: "onboarding.panelWorkersText",
  },
  work: { icon: "repo", title: "onboarding.panelWorkTitle", text: "onboarding.panelWorkText" },
  first: { icon: "star", title: "onboarding.panelFirstTitle", text: "onboarding.panelFirstText" },
  mode: { icon: "board", title: "onboarding.panelModeTitle", text: "onboarding.panelModeText" },
  notifications: {
    icon: "clock",
    title: "onboarding.panelNotifyTitle",
    text: "onboarding.panelNotifyText",
  },
  autostart: {
    icon: "star",
    title: "onboarding.panelAutostartTitle",
    text: "onboarding.panelAutostartText",
  },
  usage: { icon: "check", title: "onboarding.panelDoneTitle", text: "onboarding.panelDoneText" },
};

/** Enter on these keeps its own meaning; on anything else it runs the step's main action. */
function ownsEnter(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  if (target instanceof HTMLInputElement)
    return target.type !== "radio" && target.type !== "checkbox";
  return target.closest("textarea, select, button, a[href], [role='switch']") !== null;
}

/**
 * Common frame (#617): a copy column (back, heading, text, content, actions right below) and a
 * decorative panel beside it. Enter runs the main action, Esc goes back, outside text fields.
 */
export function Frame({
  step,
  index,
  position,
  onBack,
  onSkip,
  onLeave,
  title,
  text,
  status,
  action,
  busy = false,
  panelText,
  children,
}: Omit<StepProps, "onNext"> & {
  readonly title: string;
  readonly text?: string;
  /** Replaces the step's panel text where it depends on the mode. */
  readonly panelText?: MessageKey;
  /** What happens in this step as it stands (e.g. who creates the worker account). */
  readonly status?: string | undefined;
  /** Main button; `null` leaves only skip. */
  readonly action: { readonly label: string; readonly onClick: () => void } | null;
  readonly busy?: boolean;
  readonly children?: ReactNode;
}) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    heading.current?.focus();
  }, [step]);
  const keys = useRef({ action, onBack, onLeave, busy, index });
  useEffect(() => {
    keys.current = { action, onBack, onLeave, busy, index };
  });
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || e.altKey || e.metaKey || e.ctrlKey) return;
      const now = keys.current;
      if (now.busy) return;
      if (e.key === "Enter" && now.action !== null && !ownsEnter(e.target)) {
        e.preventDefault();
        now.action.onClick();
      } else if (e.key === "Escape" && (now.index > 0 || now.onLeave !== undefined)) {
        const field =
          e.target instanceof HTMLElement &&
          e.target.closest("input:not([type=radio]):not([type=checkbox]), textarea, select");
        if (field) return;
        e.preventDefault();
        if (now.index > 0) now.onBack();
        else now.onLeave?.();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
    };
  }, []);
  const last = step === "usage";
  const panel = PANEL[step];
  return (
    <section className="onboarding__step" data-testid={`onboarding-step-${step}`}>
      <div className="onboarding__copy">
        <div className="onboarding__top">
          {index > 0 && (
            <button
              type="button"
              className="settings-back"
              onClick={onBack}
              disabled={busy}
              aria-keyshortcuts="Escape"
              data-testid="onboarding-back"
            >
              <Icon name="back" />
              {t("onboarding.back")}
            </button>
          )}
          {position.total > 1 && (
            <span className="visually-hidden" role="status" data-testid="onboarding-progress">
              {t("onboarding.progress", position)}
            </span>
          )}
          {onLeave !== undefined && (
            <button
              type="button"
              className="settings-back onboarding__leave"
              onClick={onLeave}
              disabled={busy}
              aria-keyshortcuts={index === 0 ? "Escape" : undefined}
              data-testid="onboarding-leave"
            >
              <Icon name="close" />
              {t("onboarding.leave")}
            </button>
          )}
        </div>
        <h1
          className="onboarding__title"
          ref={heading}
          tabIndex={-1}
          data-testid="onboarding-title"
        >
          {title}
        </h1>
        {status !== undefined && (
          <p className="onboarding__status" data-testid="onboarding-step-status">
            {status}
          </p>
        )}
        {text !== undefined && <p className="onboarding__text">{text}</p>}
        <div className="onboarding__body">{children}</div>
        <div className="wizard-actions onboarding__actions">
          {action !== null && (
            <Button
              variant="primary"
              onClick={action.onClick}
              busy={busy}
              aria-keyshortcuts="Enter"
              data-testid={last ? "onboarding-finish" : "onboarding-next"}
            >
              {action.label}
            </Button>
          )}
          {!last && (
            <Button variant="secondary" onClick={onSkip} busy={busy} data-testid="onboarding-skip">
              {t("onboarding.skip")}
            </Button>
          )}
        </div>
      </div>
      <aside
        className="onboarding__panel"
        aria-labelledby="onboarding-panel-title"
        data-testid="onboarding-panel"
      >
        <div aria-hidden="true" className="onboarding__art-wrap">
          <OnboardingArt step={step} />
        </div>
        <div className="onboarding__panel-card">
          <span className="onboarding__panel-mark" aria-hidden="true">
            <Icon name={panel.icon} />
          </span>
          <p className="onboarding__panel-title" id="onboarding-panel-title">
            {t(panel.title)}
          </p>
          <p className="onboarding__panel-text">{t(panelText ?? panel.text)}</p>
        </div>
      </aside>
    </section>
  );
}

function LanguageStep(props: StepProps) {
  const [current, setCurrent] = useState<Settings["language"]>("system");
  useEffect(() => {
    let live = true;
    getSettings().then(
      (settings) => {
        if (live) setCurrent(settings.language);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);
  const pick = (language: Settings["language"]) => {
    setCurrent(language);
    setLanguage(language);
    update((s) => ({ ...s, language }));
  };
  return (
    <Frame
      {...props}
      title={t("onboarding.title")}
      text={t("onboarding.welcomeText")}
      action={{ label: t("onboarding.next"), onClick: props.onNext }}
    >
      <fieldset className="settings-choices">
        <legend className="wizard-label">{t("onboarding.languageTitle")}</legend>
        {languageOptions().map((option) => (
          <label
            key={option.value}
            className="settings-choice"
            data-testid={`onboarding-language-${option.value}`}
          >
            <input
              type="radio"
              name="onboarding-language"
              checked={option.value === current}
              onChange={() => {
                pick(option.value);
              }}
              data-testid={`onboarding-language-${option.value}-input`}
            />
            <span lang={option.lang}>{option.label}</span>
          </label>
        ))}
      </fieldset>
    </Frame>
  );
}

function AccountStep({
  mode,
  ...props
}: StepProps & {
  /** The operating mode of this run (step "Arbeitsweise"); the token wizard preselects it (#732). */
  readonly mode: AppMode;
}) {
  const { accounts, refreshAccounts } = useSync();
  const askTo = useAskTo();
  // The wizard adds a new account; a stored one's token is replaced in the dialog.
  const [wizard, setWizard] = useState(false);
  const [removeFailed, setRemoveFailed] = useState(false);
  const [removing, setRemoving] = useState(false);
  if (wizard) {
    return (
      <TokenWizard
        rightsMode={wizardModeFor(mode)}
        adminScope={mode === "orchestrator" ? "optional" : undefined}
        backLabel={t("onboarding.back")}
        onClose={() => {
          setWizard(false);
        }}
        // Back on this step (#1511): it says who the agents' questions go to, one click on.
        onDone={() => {
          setWizard(false);
          refreshAccounts();
        }}
      />
    );
  }
  // "Anderes Konto verbinden": this account goes (token out of the system store), a new one
  // comes through the wizard.
  const replace = (account: AccountConfig) => {
    setRemoving(true);
    setRemoveFailed(false);
    removeAccount(account.id).then(
      () => {
        setRemoving(false);
        refreshAccounts();
        setWizard(true);
      },
      () => {
        setRemoving(false);
        setRemoveFailed(true);
      },
    );
  };
  const connected = accounts.length > 0;
  return (
    <Frame
      {...props}
      busy={removing}
      title={t("onboarding.accountTitle")}
      text={t("onboarding.accountText")}
      action={
        connected
          ? { label: t("onboarding.next"), onClick: props.onNext }
          : {
              label: t("onboarding.accountAdd"),
              onClick: () => {
                setWizard(true);
              },
            }
      }
    >
      {mode === "orchestrator" && (
        <p className="onboarding__hint" data-testid="onboarding-account-orchestrator-hint">
          {t("onboarding.accountOrchestratorHint")}
        </p>
      )}
      {connected && (
        <p className="onboarding__ok" data-testid="onboarding-account-connected">
          <Icon name="check" />
          {t("onboarding.accountConnected")}
        </p>
      )}
      {accounts.map((account) => (
        <div
          key={account.id}
          className="onboarding__account"
          data-testid={`onboarding-account-${account.id}`}
        >
          <span className="onboarding__account-name">{`${account.label} (@${account.login})`}</span>
          <div className="wizard-actions wizard-actions--start">
            <Button
              variant="secondary"
              busy={removing}
              aria-label={labelWithAccount(t("settings.accountRenew"), account.label)}
              onClick={() => {
                openReplaceToken({ account, mode: wizardModeFor(mode) });
              }}
              data-testid={`onboarding-account-${account.id}-renew`}
            >
              {t("settings.accountRenew")}
            </Button>
            <Button
              variant="secondary"
              busy={removing}
              aria-label={labelWithAccount(t("onboarding.accountReplace"), account.label)}
              onClick={() => {
                replace(account);
              }}
              data-testid={`onboarding-account-${account.id}-replace`}
            >
              {t("onboarding.accountReplace")}
            </Button>
          </div>
          <AskToLine
            account={account}
            entry={askTo.list.find((a) => a.account_id === account.id)}
            onSet={askTo.set}
            testId={`onboarding-account-${account.id}-ask-to`}
          />
        </div>
      ))}
      {removeFailed && (
        <ErrorBar
          message={t("onboarding.accountReplaceFailed")}
          testId="onboarding-account-replace-error"
        />
      )}
    </Frame>
  );
}

/**
 * Which repos Gitoodo reads (#617): every repo of each connected account with its switch, the same
 * `disabled_repos` as Settings → Repos. Only the fetch changes; orchestration rules stay as stored.
 */
function RepoStep({ mode, ...props }: StepProps & { readonly mode: AppMode }) {
  const { accounts } = useSync();
  const [disabled, setDisabled] = useState<readonly RepoRef[] | null>(null);
  useEffect(() => {
    let live = true;
    getSettings().then(
      (settings) => {
        if (live) setDisabled(settings.disabled_repos);
      },
      () => {
        if (live) setDisabled([]);
      },
    );
    return () => {
      live = false;
    };
  }, []);
  const save = (next: RepoRef[]) => {
    setDisabled(next);
    update((s) => ({ ...s, disabled_repos: next }));
  };
  // Enabled repos per account, reported as one bucket when the step is left.
  const [enabled, setEnabled] = useState<Readonly<Record<string, number>>>({});
  const count = useCallback((account: string, on: number) => {
    setEnabled((all) => (all[account] === on ? all : { ...all, [account]: on }));
  }, []);
  const leaving = (go: () => void) => () => {
    const total = accounts.reduce((sum, a) => sum + (enabled[a.id] ?? 0), 0);
    track({ type: "repos_enabled", count: total });
    go();
  };
  return (
    <Frame
      {...props}
      onSkip={leaving(props.onSkip)}
      title={t("onboarding.reposTitle")}
      text={t(reposTextKey(mode, accounts.length))}
      action={{ label: t("onboarding.next"), onClick: leaving(props.onNext) }}
    >
      {disabled !== null &&
        accounts.map((account) => (
          <RepoGroup
            key={account.id}
            account={account}
            titled={accounts.length > 1}
            disabled={disabled}
            onChange={save}
            onCount={count}
          />
        ))}
    </Frame>
  );
}

/**
 * Where the working copies live (#755), before anything is cloned: confirming stores the clone
 * folder and the checkout folders; skipping stores nothing and leaves clones to the dispatcher.
 */
function CopiesStep({
  onConfirmed,
  ...props
}: StepProps & { readonly onConfirmed: (sizes: Sizes) => void }) {
  const { accounts } = useSync();
  const confirmRef = useRef<(() => void) | null>(null);
  const [ready, setReady] = useState(false);
  const [busy, setBusy] = useState(false);
  return (
    <Frame
      {...props}
      title={t("copies.title")}
      text={t("copies.text")}
      busy={busy}
      action={
        ready
          ? {
              label: t("copies.confirm"),
              onClick: () => {
                confirmRef.current?.();
              },
            }
          : null
      }
    >
      <CopiesSetup
        accounts={accounts}
        confirmRef={confirmRef}
        onReady={setReady}
        onBusy={setBusy}
        onConfirmed={onConfirmed}
      />
    </Frame>
  );
}

/** One button sets up every repo picked in the step before (#337). */
function SetupStep({
  onSetUp,
  clones,
  picked,
  ...props
}: StepProps & {
  readonly onSetUp: (ok: boolean) => void;
  readonly clones: Sizes | null;
  readonly picked: ReadonlySet<string> | null;
}) {
  const { accounts } = useSync();
  const [phase, setPhase] = useState<SetupPhase>("idle");
  const [ready, setReady] = useState(false);
  const startRef = useRef<(() => void) | null>(null);
  // Set up counts only with a worker agent that can start (#714); otherwise the setup assistant
  // follows the onboarding and shows the way to fix it.
  const { check, recheck } = useAgentCheck();
  const [partsOk, setPartsOk] = useState<boolean | null>(null);
  const agentOk = agentReady(check);
  useEffect(() => {
    if (partsOk !== null) onSetUp(partsOk && agentOk);
  }, [partsOk, agentOk, onSetUp]);
  // Before the run the main button sets up; afterwards it moves on. Nothing to set up: skip only.
  const action =
    phase === "finished"
      ? { label: t("onboarding.next"), onClick: props.onNext }
      : ready
        ? {
            label: t("onboarding.setupRun"),
            onClick: () => {
              startRef.current?.();
            },
          }
        : null;
  return (
    <Frame
      {...props}
      title={t("onboarding.setupTitle")}
      text={t("onboarding.setupText")}
      busy={phase === "running"}
      action={action}
    >
      <OrchestratorSetup
        accounts={accounts}
        clones={clones}
        picked={picked}
        agent={check}
        onRecheck={recheck}
        startRef={startRef}
        onReady={setReady}
        onPhase={(next, ok) => {
          setPhase(next);
          if (next === "finished") setPartsOk(ok);
        }}
      />
    </Frame>
  );
}

/** Above this many repos the group gets a search field. */
const SEARCH_FROM = 8;

function RepoGroup({
  account,
  titled,
  disabled,
  onChange,
  onCount,
}: {
  readonly account: AccountConfig;
  readonly titled: boolean;
  readonly disabled: readonly RepoRef[];
  readonly onChange: (next: RepoRef[]) => void;
  /** Told the number of enabled repos whenever the list or the switches change. */
  readonly onCount: (account: string, on: number) => void;
}) {
  const [list, setList] = useState<readonly string[] | "loading" | "failed">("loading");
  const [error, setError] = useState<unknown>(null);
  const [query, setQuery] = useState("");
  const [round, setRound] = useState(0);
  useEffect(() => {
    let live = true;
    listRepos(account.id).then(
      (repos) => {
        if (live) setList(repos);
      },
      (err: unknown) => {
        if (!live) return;
        track({ type: "repos_load_failed", category: errorCategory(err) ?? "other" });
        setError(err);
        setList("failed");
      },
    );
    return () => {
      live = false;
    };
  }, [account.id, round]);
  const on = Array.isArray(list) ? enabledRepoCount(disabled, account.id, list) : 0;
  useEffect(() => {
    onCount(account.id, on);
  }, [onCount, account.id, on]);
  const testId = `onboarding-repos-${scopeId(account.id)}`;
  const titleId = `${testId}-title`;
  if (list === "loading") {
    return (
      <p className="settings-page__hint" role="status" data-testid={`${testId}-loading`}>
        {t("settings.reposLoading")}
      </p>
    );
  }
  if (list === "failed") {
    return (
      <RepoLoadError
        account={account}
        error={error}
        onRetry={() => {
          setList("loading");
          setRound((r) => r + 1);
        }}
        testId={`${testId}-error`}
      />
    );
  }
  if (list.length === 0) {
    return (
      <p className="settings-page__hint" data-testid={`${testId}-empty`}>
        {t("settings.reposEmpty", { account: account.label })}
      </p>
    );
  }
  const needle = query.trim().toLowerCase();
  const shown = list.filter((repo) => repo.toLowerCase().includes(needle));
  return (
    <section className="onboarding__repos" aria-labelledby={titleId} data-testid={testId}>
      <div className="onboarding__repos-head">
        <span
          id={titleId}
          className={titled ? "wizard-label" : "visually-hidden"}
          data-testid={`${testId}-title`}
        >
          {account.label}
        </span>
        <span className="onboarding__repos-count" role="status" data-testid={`${testId}-count`}>
          {t("onboarding.reposCount", { on, total: list.length })}
        </span>
      </div>
      {list.length > SEARCH_FROM && (
        <input
          type="search"
          {...searchInputProps}
          className="input"
          value={query}
          placeholder={t("onboarding.reposSearch")}
          aria-label={t("onboarding.reposSearch")}
          onChange={(event) => {
            setQuery(event.target.value);
          }}
          data-testid={`${testId}-search`}
        />
      )}
      <div className="onboarding__repos-actions">
        <Button
          variant="secondary"
          disabled={shown.length === 0}
          onClick={() => {
            onChange(setReposEnabled(disabled, account.id, shown, true));
          }}
          data-testid={`${testId}-all-on`}
        >
          {t(needle === "" ? "onboarding.reposAllOn" : "onboarding.reposShownOn")}
        </Button>
        <Button
          variant="secondary"
          disabled={shown.length === 0}
          onClick={() => {
            onChange(setReposEnabled(disabled, account.id, shown, false));
          }}
          data-testid={`${testId}-all-off`}
        >
          {t(needle === "" ? "onboarding.reposAllOff" : "onboarding.reposShownOff")}
        </Button>
      </div>
      {/* Several owners or organisations in one account: each can be taken as a whole (#590). */}
      {owners(shown).length > 1 && (
        <ul className="onboarding__repos-owners" data-testid={`${testId}-owners`}>
          {owners(shown).map((owner) => {
            const own = shown.filter((repo) => ownerOf(repo) === owner);
            const all = own.every((repo) => repoEnabled(disabled, account.id, repo));
            return (
              <li key={owner}>
                <label className="onboarding__repos-owner">
                  <input
                    type="checkbox"
                    checked={all}
                    onChange={() => {
                      onChange(setReposEnabled(disabled, account.id, own, !all));
                    }}
                    data-testid={`${testId}-owner-${scopeId(owner)}`}
                  />
                  <span>{t("setup.bulkAllOf", { owner })}</span>
                </label>
              </li>
            );
          })}
        </ul>
      )}
      {shown.length === 0 ? (
        <p className="settings-page__hint" data-testid={`${testId}-no-match`}>
          {t("repoDetail.noMatch")}
        </p>
      ) : (
        <ul className="onboarding__repo-list" aria-labelledby={titleId}>
          {shown.map((repo) => (
            <li key={repo}>
              <label className="onboarding__repo" data-testid={`${testId}-${scopeId(repo)}`}>
                <input
                  type="checkbox"
                  checked={repoEnabled(disabled, account.id, repo)}
                  onChange={(event) => {
                    onChange(setRepoEnabled(disabled, account.id, repo, event.target.checked));
                  }}
                  data-testid={`${testId}-${scopeId(repo)}-input`}
                />
                <span className="onboarding__repo-name" title={repo}>
                  {repo}
                </span>
              </label>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

function NotifyStep({ mode, ...props }: StepProps & { readonly mode: AppMode }) {
  const texts = notifyTextKeys(mode);
  const [permission, setPermission] = useState<NotificationPermission | null>(null);
  const [busy, setBusy] = useState(false);
  // In context: the system prompt appears only on this button (#91).
  const ask = () => {
    setBusy(true);
    notificationPermission()
      .then(setPermission, () => {
        setPermission("unknown");
      })
      .finally(() => {
        setBusy(false);
      });
  };
  const asked = permission !== null;
  return (
    <Frame
      {...props}
      title={t("onboarding.notifyTitle")}
      text={t(texts.text)}
      panelText={texts.panel}
      busy={busy}
      action={
        asked
          ? { label: t("onboarding.next"), onClick: props.onNext }
          : { label: t("onboarding.notifyAllow"), onClick: ask }
      }
    >
      {/* Persistent live region: it exists before the answer, so the result is announced (#1308). */}
      <div role="status" data-testid="onboarding-notify-status">
        {permission === "granted" && (
          <p className="onboarding__ok" data-testid="onboarding-notify-granted">
            <Icon name="check" />
            {t("onboarding.notifyGranted")}
          </p>
        )}
        {(permission === "unknown" || permission === "undecided") && (
          <p className="settings-page__hint" data-testid="onboarding-notify-unknown">
            {t("onboarding.notifyUnknown")}
          </p>
        )}
      </div>
      {asked && notifyHint(permission) === "denied" && (
        <SettingsHint
          testId="onboarding-notify-denied"
          title={t("permissions.notifyDeniedTitle")}
          text={t("permissions.notifyDeniedText")}
          pane="notifications"
        />
      )}
    </Frame>
  );
}

/** Which repos Gitoodo works in, none ticked by default, and how many workers at once (#337). */
function WorkStep({
  picked,
  onPicked,
  ...props
}: StepProps & {
  /** The ticks of an earlier visit of this step; `null` on the first one (#362). */
  readonly picked: ReadonlySet<string> | null;
  readonly onPicked: (chosen: ReadonlySet<string>) => void;
}) {
  const { accounts } = useSync();
  const setup = useWorkSetup(accounts, picked);
  return (
    <Frame
      {...props}
      title={t("onboarding.workTitle")}
      text={t("onboarding.workText")}
      busy={setup.busy}
      action={{
        label: t("onboarding.next"),
        onClick: () => {
          void setup.apply().then((chosen) => {
            if (chosen !== null) onPicked(chosen);
          });
        },
      }}
    >
      {setup.fields}
    </Frame>
  );
}

/** What happens next, live, with one way to the first job (#337). */
function FirstStep(props: StepProps) {
  const setup = useFirstSetup();
  return (
    <Frame
      {...props}
      title={t("onboarding.firstTitle")}
      text={t("onboarding.firstText", { label: setup.readyLabel })}
      action={{ label: t("onboarding.next"), onClick: props.onNext }}
    >
      {setup.fields}
    </Frame>
  );
}

/** This machine as a worker machine (#750): its name and unknown `host:` labels. */
function WorkersStep(props: StepProps) {
  const setup = useWorkersSetup();
  return (
    <Frame
      {...props}
      title={setup.title}
      text={t("onboarding.workersText")}
      busy={setup.busy}
      action={{
        label: t("onboarding.next"),
        onClick: () => {
          void setup.apply().then((ok) => {
            if (ok) props.onNext();
          });
        },
      }}
    >
      {setup.fields}
    </Frame>
  );
}

function AutostartStep(props: StepProps) {
  const [startAtLogin, setStartAtLogin] = useState(true);
  const [stored, setStored] = useState<string | null>(null);
  const [suggested, setSuggested] = useState<string | null>(null);
  const [useShortcut, setUseShortcut] = useState(true);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<"autostart" | "shortcut" | null>(null);
  const loginItems = useOpenSettings("login_items");

  useEffect(() => {
    let live = true;
    Promise.all([getSettings(), suggestedShortcut()]).then(
      ([settings, suggestion]) => {
        if (!live) return;
        setStored(settings.global_shortcut);
        setSuggested(suggestion);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);

  // The shortcut shown once: the stored one, otherwise the suggestion to switch on.
  const shortcut = stored ?? suggested;

  const apply = () => {
    setBusy(true);
    setFailed(null);
    const run = async () => {
      try {
        await setAutostart(startAtLogin);
      } catch {
        setFailed("autostart");
        return false;
      }
      const wanted = useShortcut ? shortcut : null;
      if (wanted !== stored) {
        try {
          await setShortcut(wanted);
        } catch {
          setUseShortcut(false);
          setFailed("shortcut");
          return false;
        }
      }
      return true;
    };
    void run().then((ok) => {
      setBusy(false);
      if (ok) props.onNext();
    });
  };

  return (
    <Frame
      {...props}
      title={t("onboarding.autostartTitle")}
      text={t("onboarding.autostartText")}
      busy={busy}
      action={{ label: t("onboarding.next"), onClick: apply }}
    >
      <Switch
        testId="onboarding-autostart-switch"
        label={t("onboarding.autostartLabel")}
        checked={startAtLogin}
        disabled={busy}
        onChange={setStartAtLogin}
      />
      {failed === "autostart" && (
        <>
          <ErrorBar
            message={t("onboarding.autostartFailed")}
            actionLabel={t("permissions.openSettings")}
            onAction={loginItems.open}
            testId="onboarding-autostart-error"
          />
          <p className="settings-page__hint" data-testid="onboarding-autostart-denied">
            {t("permissions.autostartDenied")}
          </p>
        </>
      )}
      {loginItems.failed && (
        <ErrorBar message={t("permissions.openFailed")} testId="onboarding-autostart-open-error" />
      )}
      {shortcut !== null && (
        <div className="onboarding__shortcut" data-testid="onboarding-shortcut">
          <Switch
            testId="onboarding-shortcut-switch"
            label={t("onboarding.shortcutLabel", { shortcut: shortcutText(shortcut) })}
            checked={useShortcut}
            disabled={busy}
            onChange={setUseShortcut}
          />
          <p className="settings-page__hint">{t("onboarding.shortcutText")}</p>
        </div>
      )}
      {failed === "shortcut" && (
        <ErrorBar message={t("onboarding.shortcutFailed")} testId="onboarding-shortcut-error" />
      )}
    </Frame>
  );
}

/** Orchestrator first: it is what Gitoodo is for; direct is the lighter alternative. */
const MODES: readonly AppMode[] = ["orchestrator", "direct"];
const MODE_TEXT = {
  direct: { label: "settings.modeDirect", hint: "onboarding.modeDirectHint" },
  orchestrator: { label: "settings.modeOrchestrator", hint: "onboarding.modeOrchestratorHint" },
} as const;

/**
 * Orchestrator or direct (#569): a click stores at once, "next" stores the shown choice, "skip"
 * stores nothing; a stored orchestrator leads into the setup.
 */
function ModeStep({
  mode,
  variant,
  onPick,
  ...props
}: StepProps & {
  readonly mode: AppMode | undefined;
  /** The store build cannot run the orchestrator: it is shown, but not offered (#714). */
  readonly variant: BuildVariant;
  readonly onPick: (mode: AppMode) => void;
}) {
  const recommended = recommendedMode(variant);
  return (
    <Frame
      {...props}
      title={t("onboarding.modeTitle")}
      text={t("onboarding.modeText")}
      action={{ label: t("onboarding.next"), onClick: props.onNext }}
    >
      <fieldset className="settings-choices onboarding__modes" data-variant={variant}>
        <legend className="visually-hidden">{t("onboarding.modeTitle")}</legend>
        {MODES.map((value) => {
          const available = modeAvailable(value, variant);
          return (
            <label
              key={value}
              className="settings-choice"
              data-available={available}
              data-testid={`onboarding-mode-${value}`}
            >
              <input
                type="radio"
                name="onboarding-mode"
                checked={value === mode}
                disabled={!available}
                onChange={() => {
                  onPick(value);
                }}
                data-testid={`onboarding-mode-${value}-input`}
              />
              <span className="onboarding__mode-text">
                <span className="list-row__label">
                  {t(MODE_TEXT[value].label)}
                  {value === recommended && (
                    <span className="onboarding__badge" data-testid="onboarding-mode-recommended">
                      {t("onboarding.modeRecommended")}
                    </span>
                  )}
                </span>
                <span className="settings-switch__hint">
                  {t(available ? MODE_TEXT[value].hint : "onboarding.modeStoreHint")}
                </span>
              </span>
            </label>
          );
        })}
      </fieldset>
    </Frame>
  );
}

/**
 * The closing page and the usage statistics choice (on by default, switchable off here and in
 * Settings): what is measured and what never is. "Finish" stores the choice; until then nothing
 * is sent and setup events wait in memory.
 */
function UsageStep({
  setup,
  onFinish,
  pending,
  onShare,
  ...props
}: StepProps & {
  readonly setup: boolean;
  readonly onFinish: (share: boolean) => void;
  /** Where this run left the switch before a restart (#1116). */
  readonly pending: boolean | undefined;
  /** Told each change, so the switch keeps its place across a restart. */
  readonly onShare: (share: boolean) => void;
}) {
  // `null` while the stored choice loads, so "Finish" cannot store the default over a choice the
  // user made earlier.
  const [share, setShare] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  // Read once on load: later changes come from this switch itself.
  const resumed = useRef(pending);
  useEffect(() => {
    let live = true;
    // A replay shows the stored choice; a first run starts switched on; a resumed run keeps its own.
    usageConsent().then(
      (stored) => {
        if (live) setShare(initialShare(stored, resumed.current));
      },
      // An unreadable choice is not overridden with the default.
      () => {
        if (live) setShare(false);
      },
    );
    return () => {
      live = false;
    };
  }, []);
  const loading = share === null;
  return (
    <Frame
      {...props}
      title={t("onboarding.doneTitle")}
      busy={busy || loading}
      action={{
        label: t(setup ? "onboarding.finishSetup" : "onboarding.finish"),
        onClick: () => {
          if (share === null) return;
          setBusy(true);
          onFinish(share);
        },
      }}
    >
      <p
        className="settings-page__hint"
        data-testid={setup ? "onboarding-done-setup" : "onboarding-done-overview"}
      >
        {t(setup ? "onboarding.doneSetup" : "onboarding.doneOverview")}
      </p>
      <p className="settings-page__hint" data-testid="onboarding-done-tray">
        {t(MAC ? "onboarding.doneTrayMac" : "onboarding.doneTrayOther")}
      </p>
      <p className="settings-page__hint" data-testid="onboarding-done-check">
        {t("onboarding.doneCheck")}
      </p>
      <div className="onboarding__usage" data-testid="onboarding-usage">
        <Switch
          testId="onboarding-usage-switch"
          label={t("usage.switchLabel")}
          hint={t("usage.switchHint")}
          checked={share === true}
          disabled={busy || loading}
          onChange={(on) => {
            setShare(on);
            onShare(on);
          }}
        />
        <UsageDetails testId="onboarding-usage-details" />
        <p className="settings-page__hint" data-testid="onboarding-usage-later">
          {t("usage.changeLater")}
        </p>
      </div>
    </Frame>
  );
}
