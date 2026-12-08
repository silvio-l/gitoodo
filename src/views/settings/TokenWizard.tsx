import { useEffect, useReducer, useRef, type SubmitEvent } from "react";
import { addAccount, checkToken, openUrl, resolveBaseUrl } from "../../core/api";
import type { AccountConfig, AddedAccount, ForgeKind } from "../../core/types";
import { errorCategory, track, type WizardPage } from "../../core/usage";
import { t, tp, type MessageKey } from "../../i18n";
import { useSync } from "../../state/sync";
import { Bar } from "../../ui/Bar";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { EmptyTray } from "../../ui/Logo";
import { adminScopeText } from "../workerAccount/createModel";
import { LocalNetworkHint, useLocalNetworkNote } from "./SettingsHint";
import { RightsBlock, useRightNeeds } from "./RightsPanel";
import { WIZARD_MODES, type WizardMode } from "./rights";
import { HOST_ERROR_MESSAGE_ID, WizardHostField } from "./WizardHostField";
import { keychainKey, toCmdError, wizardErrorKey, wizardErrorText } from "./model";
import { useFullWidthPage } from "./fullWidth";
import {
  STEP_COUNT,
  canAdvance,
  checkPassed,
  hostLabel,
  hostValid,
  initialWizard,
  isTokenFilled,
  reduceWizard,
  rightsConfirmed,
  stepMarks,
  TOKEN_ERROR_MESSAGE_ID,
  tokenDescribedBy,
  tokenPageUrl,
  tokenRefused,
  type WizardStart,
  type WizardState,
} from "./wizard";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";

const MODE_TEXT: Record<WizardMode, { label: MessageKey; hint: MessageKey }> = {
  questions: { label: "rights.modeQuestions", hint: "rights.modeQuestionsHint" },
  direct: { label: "rights.modeDirect", hint: "rights.modeDirectHint" },
  orchestrator: { label: "rights.modeOrchestrator", hint: "rights.modeOrchestratorHint" },
};

const FORGES: readonly { kind: ForgeKind; label: MessageKey }[] = [
  { kind: "gitea", label: "settings.forgeGitea" },
  { kind: "github", label: "settings.forgeGithub" },
  { kind: "gitlab", label: "settings.forgeGitlab" },
];

function forgeName(kind: ForgeKind): string {
  const forge = FORGES.find((f) => f.kind === kind);
  return forge === undefined ? kind : t(forge.label);
}

/** Stores the checked token as a new account. */
function storeAccount(state: WizardState, token: string): Promise<AddedAccount> {
  const label = state.label.trim() === "" ? null : state.label.trim();
  return addAccount(state.kind, label, state.baseUrl, token);
}

function Progress({ state }: { readonly state: WizardState }) {
  const text = t("settings.wizardStep", { step: state.step, count: STEP_COUNT });
  return (
    <div className="wizard-progress" data-testid="wizard-progress">
      <ol className="wizard-progress__bars" aria-hidden="true">
        {stepMarks(state).map((mark, i) => (
          <li
            key={`step-${String(i + 1)}-${mark}`}
            className={`wizard-progress__bar wizard-progress__bar--${mark}`}
            data-testid={`wizard-progress-${String(i + 1)}`}
            data-state={mark}
          >
            {mark === "failed" && "!"}
          </li>
        ))}
      </ol>
      <span className="wizard-progress__text" data-testid="wizard-progress-text">
        {text}
      </span>
    </div>
  );
}

/** The hint that says why Next waits, named by the button while it does (#732). */
const CONFIRM_HINT_ID = "wizard-confirm-hint";

/** Wizard steps 1–4 by their usage statistics name. */
const PAGES: readonly WizardPage[] = ["host", "create", "paste", "done"];

/**
 * Token wizard for a new account: forge and host, create the token, paste and check it, done. A
 * stored account's token is replaced in `ReplaceTokenDialog`, without the wizard.
 */
export function TokenWizard({
  onClose,
  onDone = onClose,
  backLabel,
  rightsMode = "questions",
  preset,
  onAdded,
  adminScope,
  focusTitle = false,
}: {
  /** Back button: leaves without an account. */
  readonly onClose: () => void;
  /** Final button after the account is stored; `onClose` unless said otherwise (onboarding). */
  readonly onDone?: () => void;
  /** Name of the page the back button returns to; the settings unless said otherwise. */
  readonly backLabel?: string;
  /**
   * The mode preselected in step 2 (#567, #732): the operating mode chosen in onboarding or set in
   * the app; the setup assistant asks for the orchestrator's rights.
   */
  readonly rightsMode?: WizardMode;
  /** Preset forge, origin and name of a new account (#764). */
  readonly preset?: WizardStart["preset"];
  /** Told the stored account right after it is stored (#764). */
  readonly onAdded?: (account: AccountConfig) => void;
  /**
   * The own account's admin scope (#764) on Forgejo/Gitea and GitLab: `optional` names it as the
   * way Gitoodo can later create the worker account itself. Never for a worker account's token.
   */
  readonly adminScope?: "optional" | undefined;
  /**
   * Focus the title when the wizard opens as its own page (settings), as the other settings pages
   * do, so keyboard focus does not fall back to the document; not where the host moves focus.
   */
  readonly focusTitle?: boolean;
}) {
  useFullWidthPage();
  const { refreshAccounts } = useSync();
  const [state, dispatch] = useReducer(reduceWizard, { mode: rightsMode, preset }, initialWizard);
  const needs = useRightNeeds(state.kind, state.mode);
  const confirmed = rightsConfirmed(state);
  const heading = useRef<HTMLHeadingElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const tokenField = useRef<HTMLInputElement>(null);
  const firstRender = useRef(true);

  const failed = state.step === 4 && state.added === null;
  useEffect(() => {
    // Move focus to the new step's heading so screen readers announce it; not on first render.
    if (firstRender.current) {
      firstRender.current = false;
      return;
    }
    heading.current?.focus();
  }, [state.step, failed]);

  useEffect(() => {
    if (state.step === 3) tokenField.current?.focus();
  }, [state.step]);

  useEffect(() => {
    if (focusTitle) title.current?.focus();
  }, [focusTitle]);

  // Usage statistics: which wizard page was reached, per forge type; once per page.
  const trackedPage = useRef<string | null>(null);
  useEffect(() => {
    const page: WizardPage = PAGES[state.step - 1] ?? "host";
    const shown = failed ? "failed" : page;
    if (trackedPage.current === shown) return;
    trackedPage.current = shown;
    track({ type: "wizard_step", forge: state.kind, page: shown });
  }, [state.step, failed, state.kind]);

  // Both steps that reach the forge share it: the address check and the token check (#1207).
  const localNetwork = useLocalNetworkNote(state.baseUrl, state.busy, state.error);

  const next = (event: SubmitEvent) => {
    event.preventDefault();
    if (state.step !== 1) {
      dispatch({ type: "next" });
      return;
    }
    if (!canAdvance(state)) return;
    dispatch({ type: "resolve" });
    if (!hostValid(state.baseUrl)) return;
    resolveBaseUrl(state.baseUrl).then(
      (baseUrl) => {
        dispatch({ type: "resolved", baseUrl });
      },
      (err: unknown) => {
        dispatch({ type: "failed", error: toCmdError(err) });
      },
    );
  };

  const check = (event: SubmitEvent) => {
    event.preventDefault();
    const field = tokenField.current;
    if (field === null || state.busy) return;
    // The field keeps its value while the check can still fail, so a typo or a server error
    // does not force a new paste; it is cleared as soon as the account is stored or the step ends.
    const token = field.value.trim();
    // Empty input is no verification error: the button is disabled, so this only guards the Enter key.
    if (token === "" || !canAdvance(state)) return;
    dispatch({ type: "submit" });
    const run = async () => {
      const result = await checkToken(state.kind, state.baseUrl, token);
      dispatch({ type: "checked", check: result });
      track({
        type: "token_check",
        forge: state.kind,
        result: checkPassed(result, state.mode) ? "ok" : "missing_scopes",
      });
      if (!checkPassed(result, state.mode)) {
        field.value = "";
        return;
      }
      const added = await storeAccount(state, token);
      field.value = "";
      dispatch({ type: "added", added });
      onAdded?.(added.account);
      refreshAccounts();
    };
    run().catch((err: unknown) => {
      track({ type: "token_check", forge: state.kind, result: errorCategory(err) ?? "other" });
      dispatch({ type: "failed", error: toCmdError(err) });
    });
  };

  const showPrevious = state.step === 3 || state.step === 2;

  const previous = showPrevious && (
    <Button
      variant="secondary"
      busy={state.busy}
      onClick={() => {
        dispatch({ type: "back" });
      }}
      data-testid="wizard-previous"
    >
      {t("settings.wizardPrevious")}
    </Button>
  );

  return (
    <div className="settings-page wizard" data-testid="wizard-view">
      <button
        type="button"
        className="settings-back"
        onClick={onClose}
        disabled={state.busy}
        data-testid="wizard-back"
      >
        <Icon name="back" />
        {backLabel ?? t("settings.back")}
      </button>
      <h2 className="settings-page__title" ref={title} tabIndex={-1} data-testid="wizard-title">
        {t("settings.wizardTitle")}
      </h2>
      <Progress state={state} />

      {state.step === 1 && (
        <form className="wizard-step" onSubmit={next} data-testid="wizard-step-1" noValidate>
          <h3
            className="wizard-step__title"
            ref={heading}
            tabIndex={-1}
            data-testid="wizard-step-title"
          >
            {t("settings.stepForgeTitle")}
          </h3>
          <fieldset className="wizard-forges">
            <legend className="wizard-label">{t("settings.forgeLabel")}</legend>
            {FORGES.map((forge) => (
              <label
                key={forge.kind}
                className="wizard-forge"
                data-testid={`wizard-forge-${forge.kind}`}
              >
                <input
                  type="radio"
                  name="forge"
                  value={forge.kind}
                  checked={state.kind === forge.kind}
                  onChange={() => {
                    dispatch({ type: "kind", kind: forge.kind });
                  }}
                  data-testid={`wizard-forge-${forge.kind}-input`}
                />
                <span>{t(forge.label)}</span>
              </label>
            ))}
          </fieldset>
          <WizardHostField
            state={state}
            onChange={(baseUrl) => {
              dispatch({ type: "baseUrl", baseUrl });
            }}
          />
          {/* Directly below the address it is about, before the optional name (#337). */}
          {state.error !== null && (
            <ErrorBar
              message={
                localNetwork === "blocked"
                  ? t("permissions.localNetworkBlocked")
                  : t(wizardErrorKey(state.error))
              }
              log
              testId="wizard-host-error"
              messageId={HOST_ERROR_MESSAGE_ID}
            />
          )}
          <LocalNetworkHint note={localNetwork} testId="wizard-host-local-network" />
          <label className="wizard-field">
            <span className="wizard-label">{t("settings.nameLabel")}</span>
            <Input
              type="text"
              autoComplete="off"
              placeholder={t("settings.namePlaceholder")}
              value={state.label}
              onChange={(e) => {
                dispatch({ type: "label", label: e.target.value });
              }}
              data-testid="wizard-name"
            />
          </label>
          <div className="wizard-actions">
            <Button
              type="submit"
              variant="primary"
              busy={state.busy}
              disabled={!state.busy && !canAdvance(state)}
              aria-busy={state.busy}
              data-testid="wizard-next"
            >
              {state.busy ? t("settings.hostChecking") : t("settings.wizardNext")}
            </Button>
          </div>
        </form>
      )}

      {state.step === 2 && (
        <form className="wizard-step" onSubmit={next} data-testid="wizard-step-2">
          <h3
            className="wizard-step__title"
            ref={heading}
            tabIndex={-1}
            data-testid="wizard-step-title"
          >
            {t("settings.stepCreateTitle")}
          </h3>
          <fieldset className="wizard-forges" data-testid="wizard-mode">
            <legend className="wizard-label">{t("rights.modeLabel")}</legend>
            {WIZARD_MODES.map((m) => (
              <label
                key={m}
                className="wizard-forge wizard-forge--hinted"
                data-testid={`wizard-mode-${m}`}
              >
                <input
                  type="radio"
                  name="rights-mode"
                  value={m}
                  checked={state.mode === m}
                  onChange={() => {
                    dispatch({ type: "mode", mode: m });
                  }}
                  data-testid={`wizard-mode-${m}-input`}
                />
                <span className="wizard-forge__body">
                  <span>{t(MODE_TEXT[m].label)}</span>
                  <span className="wizard-forge__hint">{t(MODE_TEXT[m].hint)}</span>
                </span>
              </label>
            ))}
          </fieldset>
          <RightsBlock
            kind={state.kind}
            load={needs}
            title={t("settings.createText", { forge: forgeName(state.kind) })}
            testId="wizard-rights"
          />
          {adminScope !== undefined && state.kind !== "github" && (
            <p className="wizard-hint" data-testid="wizard-admin-scope">
              {t(adminScopeText(state.kind, adminScope))}
            </p>
          )}
          <p className="wizard-hint">{t("settings.permRenewHint")}</p>
          <Button
            variant="secondary"
            className="wizard-open"
            onClick={() => {
              void openUrl(tokenPageUrl(state.kind, state.baseUrl)).catch(() => {
                // The link is also reachable in the forge's own settings.
              });
            }}
            data-testid="wizard-open-token-page"
          >
            {t("settings.createOpen")}
            <Icon name="external" />
          </Button>
          <label className="rights-confirm" data-testid="wizard-rights-confirm">
            <input
              type="checkbox"
              checked={confirmed}
              disabled={needs.state !== "ready"}
              onChange={(e) => {
                dispatch({ type: "confirm", confirmed: e.target.checked });
              }}
              data-testid="wizard-rights-confirm-input"
            />
            <span>{t("rights.confirm")}</span>
          </label>
          {!confirmed && (
            <p className="wizard-hint" id={CONFIRM_HINT_ID} data-testid="wizard-confirm-hint">
              {t("rights.confirmHint")}
            </p>
          )}
          <div className="wizard-actions">
            {previous}
            <Button
              type="submit"
              variant="primary"
              disabled={!canAdvance(state)}
              aria-describedby={confirmed ? undefined : CONFIRM_HINT_ID}
              data-testid="wizard-next"
            >
              {t("settings.wizardNext")}
            </Button>
          </div>
        </form>
      )}

      {state.step === 3 && (
        <form className="wizard-step" onSubmit={check} data-testid="wizard-step-3" noValidate>
          <h3
            className="wizard-step__title"
            ref={heading}
            tabIndex={-1}
            data-testid="wizard-step-title"
          >
            {t("settings.stepPasteTitle")}
          </h3>
          <label className="wizard-field">
            <span className="wizard-label">{t("settings.pasteLabel")}</span>
            <Input
              ref={tokenField}
              mono
              type="password"
              name="token"
              autoComplete="off"
              autoCapitalize="off"
              spellCheck={false}
              disabled={state.busy}
              onChange={(e) => {
                dispatch({ type: "token", filled: isTokenFilled(e.target.value) });
              }}
              aria-describedby={tokenDescribedBy(state)}
              aria-invalid={tokenRefused(state)}
              data-testid="wizard-token"
            />
            <span className="wizard-hint" id="wizard-token-hint">
              {t("settings.pasteHint", { host: hostLabel(state.baseUrl) })}
            </span>
          </label>
          {state.error !== null && (
            <ErrorBar
              message={
                localNetwork === "blocked"
                  ? t("permissions.localNetworkBlocked")
                  : errorText(state.error, state.errorWait)
              }
              log
              testId="wizard-error"
              messageId={TOKEN_ERROR_MESSAGE_ID}
            />
          )}
          <LocalNetworkHint note={localNetwork} testId="wizard-local-network" />
          <div className="wizard-actions">
            {previous}
            <Button
              type="submit"
              variant="primary"
              busy={state.busy}
              disabled={!state.busy && !canAdvance(state)}
              aria-busy={state.busy}
              data-testid="wizard-check"
            >
              {state.busy ? t("settings.pasteChecking") : t("settings.pasteCheck")}
            </Button>
          </div>
        </form>
      )}

      {failed && (
        <div className="wizard-step" data-testid="wizard-step-4">
          <h3
            className="wizard-step__title"
            ref={heading}
            tabIndex={-1}
            data-testid="wizard-step-title"
          >
            {t("settings.missingTitle")}
          </h3>
          <RightsBlock
            kind={state.kind}
            load={needs}
            title={t("settings.missingText")}
            missing={state.missingScopes}
            onlyMissing
            testId="wizard-missing"
          />
          <p className="wizard-text">{t("settings.missingAgain")}</p>
          <div className="wizard-actions">
            <Button
              variant="primary"
              onClick={() => {
                dispatch({ type: "retry" });
              }}
              data-testid="wizard-retry"
            >
              {t("settings.retry")}
            </Button>
          </div>
        </div>
      )}

      {state.step === 4 && state.added !== null && (
        <div className="wizard-step wizard-done" data-testid="wizard-step-4">
          <EmptyTray size={96} />
          <h3
            className="wizard-step__title"
            ref={heading}
            tabIndex={-1}
            data-testid="wizard-done-title"
          >
            {t("settings.doneTitle", { login: state.added.login })}
          </h3>
          <p className="wizard-text">{t("settings.doneText", { account: state.added.label })}</p>
          <p className="wizard-hint" data-testid="wizard-keychain">
            {t(keychainKey(navigator.userAgent))}
          </p>
          <div className="wizard-done__account" data-testid="wizard-done-account">
            <Bar tone="handled" step={3} />
            <span>
              {t("settings.accountHost", {
                login: state.added.login,
                host: hostLabel(state.added.base_url),
              })}
            </span>
          </div>
          <div className="wizard-actions">
            <Button variant="primary" onClick={onDone} data-testid="wizard-done">
              {t("settings.wizardDone")}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}

/** Translated text of the step-3 error, with the wait a rate limit named (#337). */
function errorText(kind: string, waitSecs: number | null): string {
  const text = wizardErrorText(kind, waitSecs);
  return "plural" in text ? tp(text.plural, text.count) : t(text.key);
}
