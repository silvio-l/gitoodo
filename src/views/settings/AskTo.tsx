// Who the agents' questions go to (#1511): one visible setting per account, shown in Settings →
// Konten and on the account step of the onboarding. The question block's mention, "Fragen an
// mich" and the notifications all follow it.

import { useCallback, useEffect, useId, useState } from "react";
import { askToList, setAskTo } from "../../core/api";
import type { AccountConfig, AskTo } from "../../core/types";
import { t } from "../../i18n";
import { useSync } from "../../state/sync";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Input } from "../../ui/Input";
import { askToProblem, cleanLogin } from "./askToModel";
import "./AskTo.css";

/** The `ask_to_list` of the connected accounts, read again when the accounts change. */
export function useAskTo(): {
  readonly list: readonly AskTo[];
  readonly set: (accountId: string, login: string | null) => Promise<void>;
} {
  const { accounts } = useSync();
  const [list, setList] = useState<readonly AskTo[]>([]);
  useEffect(() => {
    let live = true;
    askToList().then(
      (next) => {
        if (live) setList(next);
      },
      () => {
        // The core busy or a browser without it: the rows show the account's own login.
      },
    );
    return () => {
      live = false;
    };
  }, [accounts]);
  const set = useCallback(async (accountId: string, login: string | null) => {
    setList(await setAskTo(accountId, login));
  }, []);
  return { list, set };
}

/**
 * "Fragen gehen an: @silvio (dein Konto) [Ändern]". Opens an input when changed, or right away when
 * the account is a system or worker account and nobody was chosen yet (ask, never assume).
 */
export function AskToLine({
  account,
  entry,
  onSet,
  testId,
}: {
  readonly account: AccountConfig;
  readonly entry: AskTo | undefined;
  readonly onSet: (accountId: string, login: string | null) => Promise<void>;
  readonly testId: string;
}) {
  const login = entry?.login ?? account.login;
  const own = login.toLowerCase() === account.login.toLowerCase();
  const unsure = entry?.unsure === true;
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const [problem, setProblem] = useState<"invalid" | "failed" | null>(null);
  const [busy, setBusy] = useState(false);
  const inputId = useId();
  const open = editing || unsure;

  const start = () => {
    setDraft(own ? "" : login);
    setProblem(null);
    setEditing(true);
  };
  const commit = (value: string | null) => {
    const cleaned = value === null ? null : cleanLogin(value);
    if (cleaned !== null && cleaned !== "" && askToProblem(cleaned) !== null) {
      setProblem("invalid");
      return;
    }
    setBusy(true);
    setProblem(null);
    onSet(account.id, cleaned === "" ? null : cleaned).then(
      () => {
        setBusy(false);
        setEditing(false);
      },
      () => {
        setBusy(false);
        setProblem("failed");
      },
    );
  };

  return (
    <div className="ask-to" data-testid={testId}>
      {!open ? (
        <p className="ask-to__line">
          <span className="ask-to__label">{t("settings.askToLabel")}</span>
          <span className="ask-to__login" dir="ltr" data-testid={`${testId}-login`}>
            @{login}
          </span>
          {own && <span className="ask-to__own">{t("settings.askToOwn")}</span>}
          <Button
            variant="secondary"
            className="ask-to__change"
            aria-label={t("settings.askToChangeLabel", { account: account.label })}
            onClick={start}
            data-testid={`${testId}-change`}
          >
            {t("settings.askToChange")}
          </Button>
        </p>
      ) : (
        <form
          className="ask-to__form"
          onSubmit={(e) => {
            e.preventDefault();
            commit(draft);
          }}
          onKeyDown={(e) => {
            if (e.key === "Escape" && editing && !busy) {
              e.stopPropagation();
              setEditing(false);
            }
          }}
        >
          <label className="ask-to__label" htmlFor={inputId}>
            {unsure && !editing ? t("settings.askToUnsure") : t("settings.askToLabel")}
          </label>
          <div className="ask-to__row">
            <Input
              id={inputId}
              className="ask-to__input"
              value={draft}
              placeholder={unsure ? t("settings.askToPlaceholder") : account.login}
              autoComplete="off"
              spellCheck={false}
              dir="ltr"
              disabled={busy}
              autoFocus={editing}
              onChange={(e) => {
                setDraft(e.target.value);
                setProblem(null);
              }}
              data-testid={`${testId}-input`}
            />
            <Button variant="primary" type="submit" busy={busy} data-testid={`${testId}-save`}>
              {t("settings.askToSave")}
            </Button>
            {editing && (
              <Button
                variant="secondary"
                busy={busy}
                onClick={() => {
                  setEditing(false);
                }}
                data-testid={`${testId}-cancel`}
              >
                {t("settings.removeNo")}
              </Button>
            )}
          </div>
          {!own && !unsure && (
            <Button
              variant="secondary"
              className="ask-to__reset"
              busy={busy}
              onClick={() => {
                commit(null);
              }}
              data-testid={`${testId}-reset`}
            >
              {t("settings.askToReset", { login: account.login })}
            </Button>
          )}
          <span className="wizard-hint">{t("settings.askToHint")}</span>
        </form>
      )}
      {problem !== null && (
        <ErrorBar
          message={t(problem === "invalid" ? "settings.askToInvalid" : "settings.askToFailed")}
          testId={`${testId}-error`}
        />
      )}
    </div>
  );
}
