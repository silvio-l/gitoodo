// "Token ersetzen …": paste a new token for a stored account and save it, without the
// wizard. The core checks that the token belongs to the same user and what it may do; the old
// token stays stored until the new one passed. The token lives only in the password field.

import {
  useEffect,
  useId,
  useReducer,
  useRef,
  useState,
  type KeyboardEvent,
  type Ref,
  type SubmitEvent,
} from "react";
import { getSettings, openUrl, replaceToken } from "../../core/api";
import type { AccountConfig, ForgeKind } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import {
  notifyTokenReplaced,
  registerReplaceOpener,
  type ReplaceRequest,
} from "../../state/replaceToken";
import { useSync } from "../../state/sync";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { showModalWithOpener } from "../../ui/modalDialog";
import { adminScopeText } from "../workerAccount/createModel";
import { toCmdError, wizardErrorKey } from "./model";
import {
  canSave,
  canSaveAnyway,
  INITIAL_REPLACE,
  markedScopes,
  reduceReplace,
  REPLACE_PROBLEM_ID,
  tokenProblem,
  type ReplacePhase,
  type ReplaceState,
} from "./replaceToken";
import { RightsBlock, useRightNeeds } from "./RightsPanel";
import { LocalNetworkHint, useLocalNetworkNote } from "./SettingsHint";
import { wizardModeFor, type WizardMode } from "./rights";
import { hostLabel, tokenPageUrl } from "./wizard";
import "./ReplaceTokenDialog.css";

const FORGE_NAME: Record<ForgeKind, MessageKey> = {
  gitea: "settings.forgeGitea",
  github: "settings.forgeGithub",
  gitlab: "settings.forgeGitlab",
};

const TEST_ID = "replace-token";

/** The verdict under the field; `null` while editing, checking or after saving. */
function PhaseMessage({
  phase,
  localNetwork,
}: {
  readonly phase: ReplacePhase;
  readonly localNetwork: "waiting" | "blocked" | null;
}) {
  switch (phase.kind) {
    case "error":
      return (
        <ErrorBar
          message={
            localNetwork === "blocked"
              ? t("permissions.localNetworkBlocked")
              : t(wizardErrorKey(phase.error))
          }
          log
          testId={`${TEST_ID}-error`}
          messageId={REPLACE_PROBLEM_ID}
        />
      );
    case "other_user":
      return (
        <ErrorBar
          message={t("replaceToken.otherUser", { login: phase.login, expected: phase.expected })}
          testId={`${TEST_ID}-other-user`}
          messageId={REPLACE_PROBLEM_ID}
        />
      );
    case "refused":
      return (
        <ErrorBar
          message={t("replaceToken.refused")}
          testId={`${TEST_ID}-refused`}
          messageId={REPLACE_PROBLEM_ID}
        />
      );
    case "missing":
      return (
        <p className="replace-token__warn" role="alert" data-testid={`${TEST_ID}-missing`}>
          {t("replaceToken.missing")}
        </p>
      );
    default:
      return null;
  }
}

/** The dialog's content; split from the modal shell so it renders in tests. */
export function ReplaceTokenBody({
  account,
  mode,
  adminScope,
  state,
  titleId,
  field,
  onInput,
  onReveal,
  onSave,
  onClose,
}: {
  readonly account: AccountConfig;
  readonly mode: WizardMode;
  readonly adminScope: boolean;
  readonly state: ReplaceState;
  readonly titleId: string;
  readonly field?: Ref<HTMLInputElement>;
  readonly onInput: (value: string) => void;
  readonly onReveal: () => void;
  readonly onSave: (acceptMissing: boolean) => void;
  readonly onClose: () => void;
}) {
  const needs = useRightNeeds(account.kind, mode);
  const [openFailed, setOpenFailed] = useState(false);
  const { phase } = state;
  const host = hostLabel(account.base_url);
  const marked = markedScopes(phase);
  const busy = phase.kind === "busy";
  const localNetwork = useLocalNetworkNote(
    account.base_url,
    busy,
    phase.kind === "error" ? phase.error : null,
  );
  const heading = (
    <div className="replace-token__head">
      <h2 className="replace-token__title" id={titleId}>
        {phase.kind === "saved" ? t("replaceToken.savedTitle") : t("replaceToken.title")}
      </h2>
      <p className="replace-token__account" data-testid={`${TEST_ID}-account`}>
        {/* Isolated, so a right-to-left language keeps the label and the login apart. */}
        <bdi>{account.label}</bdi> ·{" "}
        <bdi>{t("replaceToken.account", { login: account.login, host })}</bdi>
      </p>
    </div>
  );

  if (phase.kind === "saved") {
    return (
      <div className="replace-token__body" data-testid={`${TEST_ID}-saved`}>
        {heading}
        <p className="replace-token__saved" role="status">
          <Icon name="check" />
          <span>{t("replaceToken.savedText")}</span>
        </p>
        {phase.missing.length > 0 && (
          <p className="wizard-hint" data-testid={`${TEST_ID}-saved-missing`}>
            {t("replaceToken.savedMissing")}
          </p>
        )}
        <div className="replace-token__actions">
          <Button variant="primary" onClick={onClose} autoFocus data-testid={`${TEST_ID}-done`}>
            {t("replaceToken.done")}
          </Button>
        </div>
      </div>
    );
  }

  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (canSave(state)) onSave(false);
  };

  return (
    <form className="replace-token__body" onSubmit={submit} noValidate>
      {heading}
      <label className="wizard-field" htmlFor={`${titleId}-token`}>
        <span className="wizard-label">{t("replaceToken.fieldLabel")}</span>
      </label>
      <div className="replace-token__field">
        <Input
          ref={field}
          id={`${titleId}-token`}
          mono
          type={state.revealed ? "text" : "password"}
          name="token"
          autoComplete="off"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          autoFocus
          disabled={busy}
          onChange={(e) => {
            onInput(e.target.value);
          }}
          aria-describedby={
            tokenProblem(phase) ? `${titleId}-hint ${REPLACE_PROBLEM_ID}` : `${titleId}-hint`
          }
          aria-invalid={tokenProblem(phase)}
          data-testid={`${TEST_ID}-input`}
        />
        <Button
          variant="secondary"
          className="replace-token__reveal"
          aria-pressed={state.revealed}
          aria-label={t("replaceToken.showLabel")}
          onClick={onReveal}
          data-testid={`${TEST_ID}-reveal`}
        >
          {state.revealed ? t("replaceToken.hide") : t("replaceToken.show")}
        </Button>
      </div>
      <p className="wizard-hint" id={`${titleId}-hint`}>
        {t("replaceToken.fieldHint")}
      </p>
      <PhaseMessage phase={phase} localNetwork={localNetwork} />
      <LocalNetworkHint note={localNetwork} testId={`${TEST_ID}-local-network`} />
      <Button
        variant="secondary"
        className="wizard-open"
        onClick={() => {
          setOpenFailed(false);
          openUrl(tokenPageUrl(account.kind, account.base_url)).catch(() => {
            setOpenFailed(true);
          });
        }}
        data-testid={`${TEST_ID}-create`}
      >
        {t("replaceToken.create", { host })}
        <Icon name="external" />
      </Button>
      {openFailed && (
        <ErrorBar message={t("readiness.openFailed")} testId={`${TEST_ID}-open-error`} />
      )}
      {adminScope && account.kind !== "github" && (
        <p className="wizard-hint" data-testid={`${TEST_ID}-admin-scope`}>
          {t(adminScopeText(account.kind, "needed"))}
        </p>
      )}
      {/* Open on its own when the token lacks something, so the marks are in view. */}
      <details
        className="replace-token__scopes"
        open={marked.length > 0 || undefined}
        data-testid={`${TEST_ID}-scopes`}
      >
        <summary data-testid={`${TEST_ID}-scopes-toggle`}>{t("replaceToken.scopes")}</summary>
        <RightsBlock
          kind={account.kind}
          load={needs}
          title={t("replaceToken.scopesText", { forge: t(FORGE_NAME[account.kind]) })}
          missing={marked}
          testId={`${TEST_ID}-rights`}
        />
      </details>
      <div className="replace-token__actions">
        <Button variant="secondary" onClick={onClose} busy={busy} data-testid={`${TEST_ID}-cancel`}>
          {t("replaceToken.cancel")}
        </Button>
        {canSaveAnyway(state) ? (
          <Button
            variant="primary"
            onClick={() => {
              onSave(true);
            }}
            data-testid={`${TEST_ID}-save-anyway`}
          >
            {t("replaceToken.saveAnyway")}
          </Button>
        ) : (
          <Button
            type="submit"
            variant="primary"
            busy={busy}
            disabled={!busy && !canSave(state)}
            aria-busy={busy}
            data-testid={`${TEST_ID}-save`}
          >
            {busy ? t("replaceToken.saving") : t("replaceToken.save")}
          </Button>
        )}
      </div>
    </form>
  );
}

interface Open {
  readonly account: AccountConfig;
  readonly mode: WizardMode;
  readonly adminScope: boolean;
}

function ReplaceTokenDialog({
  open,
  onClose,
}: {
  readonly open: Open;
  readonly onClose: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const titleId = useId();
  const [state, dispatch] = useReducer(reduceReplace, INITIAL_REPLACE);
  const busy = state.phase.kind === "busy";

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  const close = () => {
    if (busy) return;
    if (field.current !== null) field.current.value = "";
    onClose();
  };

  const save = (acceptMissing: boolean) => {
    const input = field.current;
    if (input === null) return;
    const token = input.value.trim();
    if (token === "") return;
    dispatch({ type: "submit" });
    replaceToken(open.account.id, token, acceptMissing).then(
      (result) => {
        if (result.state === "saved") {
          input.value = "";
          notifyTokenReplaced(open.account.id);
        }
        dispatch({ type: "result", result });
      },
      (err: unknown) => {
        dispatch({ type: "failed", error: toCmdError(err) });
      },
    );
  };

  // Focus returns to the field after a verdict, so a new paste follows at once.
  const { kind } = state.phase;
  useEffect(() => {
    if (kind !== "busy" && kind !== "saved" && kind !== "edit") field.current?.focus();
  }, [kind]);

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    close();
  };

  return (
    <dialog
      ref={dialog}
      className="keychain-dialog replace-token"
      aria-labelledby={titleId}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        close();
      }}
      data-testid={TEST_ID}
    >
      <ReplaceTokenBody
        account={open.account}
        mode={open.mode}
        adminScope={open.adminScope}
        state={state}
        titleId={titleId}
        field={field}
        onInput={(value) => {
          dispatch({ type: "input", value });
        }}
        onReveal={() => {
          dispatch({ type: "reveal" });
        }}
        onSave={save}
        onClose={close}
      />
    </dialog>
  );
}

/** Mounted once in the app; `openReplaceToken` shows the dialog from anywhere. */
export function ReplaceTokenHost() {
  const { accounts } = useSync();
  const [open, setOpen] = useState<Open | null>(null);
  const [round, setRound] = useState(0);

  useEffect(
    () =>
      registerReplaceOpener((request: ReplaceRequest) => {
        const account =
          typeof request.account === "string"
            ? accounts.find((a) => a.id === request.account)
            : request.account;
        if (account === undefined) return;
        const show = (mode: WizardMode) => {
          setRound((r) => r + 1);
          setOpen({ account, mode, adminScope: request.adminScope === true });
        };
        if (request.mode !== undefined) {
          show(request.mode);
          return;
        }
        getSettings().then(
          (settings) => {
            show(wizardModeFor(settings.app_mode));
          },
          () => {
            show("direct");
          },
        );
      }),
    [accounts],
  );

  if (open === null) return null;
  return (
    <ReplaceTokenDialog
      key={round}
      open={open}
      onClose={() => {
        setOpen(null);
      }}
    />
  );
}
