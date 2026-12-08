// Doctor (#369): per account, whether the background services read the token without a keychain
// prompt, with the one fix (grant access once). Shown in the setup assistant and the orchestrator
// view. Only states and account names reach this file, never a token.

import { useCallback, useEffect, useState } from "react";
import { serviceTokenAccess, serviceTokenGrant, type AccountTokenAccess } from "../../core/api";
import type { CmdError } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import { useSync } from "../../state/sync";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { allReadable, grantOutcome, tokenAccessRows, type AccessRow } from "./tokenAccessState";
import { Button } from "../../ui/Button";
import { KeychainGrantDialog } from "./KeychainGrantDialog";
import "./TokenAccess.css";

interface Failure {
  readonly account: string;
  readonly name: string;
  readonly key: MessageKey;
}

function failureKey(err: unknown): MessageKey {
  const reason = typeof err === "object" && err !== null ? (err as CmdError).reason : undefined;
  return reason === "cli_missing" ? "setup.cliMissing" : "setup.tokenGrantFailed";
}

/**
 * The rows and their fix. `testId` is the prefix: `<prefix>` on the section, `<prefix>-<i>` on a
 * row with `-state`, `-grant` and `-recheck`, `<prefix>-waiting` and `<prefix>-error`.
 * `onChanged` reloads the states after a grant or for a new check.
 */
export function TokenAccessList({
  testId,
  rows,
  onChanged,
}: {
  readonly testId: string;
  readonly rows: readonly AccessRow[];
  readonly onChanged: () => void;
}) {
  const [granting, setGranting] = useState<AccessRow | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [explaining, setExplaining] = useState<AccessRow | null>(null);

  const grant = (row: AccessRow) => {
    setGranting(row);
    setFailure(null);
    serviceTokenGrant(row.account)
      .then(
        (after) => {
          const key = grantOutcome(after);
          return key === null ? null : { account: row.account, name: row.name, key };
        },
        (err: unknown) => ({ account: row.account, name: row.name, key: failureKey(err) }),
      )
      .then(
        (outcome) => {
          setGranting(null);
          setFailure(outcome);
          onChanged();
        },
        () => undefined,
      );
  };

  const titleId = `${testId}-title`;
  return (
    <section className="token-access" aria-labelledby={titleId} data-testid={testId}>
      <h4 id={titleId} className="token-access__title">
        {t("setup.tokenTitle")}
      </h4>
      <p className="token-access__hint">{t("setup.tokenHint")}</p>
      <ul className="token-access__rows">
        {rows.map((row, index) => {
          const id = `${testId}-${String(index)}`;
          return (
            <li
              key={row.account}
              className={`token-access__row token-access__row--${row.tone}`}
              data-testid={id}
            >
              <span className="token-access__mark" aria-hidden="true">
                {row.tone === "ok" ? (
                  <Icon name="check" />
                ) : row.action === "grant" ? (
                  <Icon name="lock" />
                ) : null}
              </span>
              <div className="token-access__text">
                <span className="token-access__name">{row.name}</span>
                <span className="token-access__state" data-testid={`${id}-state`}>
                  {t(row.label)}
                </span>
              </div>
              {row.action === "grant" && (
                <Button
                  variant="primary"
                  onClick={() => {
                    setExplaining(row);
                  }}
                  disabled={granting !== null}
                  aria-busy={granting?.account === row.account}
                  aria-label={`${t("setup.tokenGrant")}: ${row.name}`}
                  data-testid={`${id}-grant`}
                >
                  {granting?.account === row.account
                    ? t("setup.tokenGranting")
                    : t("setup.tokenGrant")}
                </Button>
              )}
              {row.action === "recheck" && (
                <Button
                  variant="secondary"
                  onClick={onChanged}
                  busy={granting !== null}
                  aria-label={`${t("setup.tokenRecheck")}: ${row.name}`}
                  data-testid={`${id}-recheck`}
                >
                  {t("setup.tokenRecheck")}
                </Button>
              )}
            </li>
          );
        })}
      </ul>
      {explaining !== null && (
        <KeychainGrantDialog
          testId={`${testId}-explain`}
          accountName={explaining.name}
          onCancel={() => {
            setExplaining(null);
          }}
          onContinue={() => {
            const row = explaining;
            setExplaining(null);
            grant(row);
          }}
        />
      )}
      {granting !== null && (
        <p className="token-access__hint" role="status" data-testid={`${testId}-waiting`}>
          {t("setup.tokenGrantHint")}
        </p>
      )}
      {failure !== null && (
        <ErrorBar
          testId={`${testId}-error`}
          message={t(failure.key, { account: failure.name })}
          log={failure.key === "setup.tokenGrantFailed"}
        />
      )}
    </section>
  );
}

/**
 * Self-loading status for the orchestrator view: nothing while no service can exist, one calm line
 * when every token is readable, else the rows with their fix. The board splits it (#729): `problems`
 * shows only the rows to fix (on "In flight"), `ok` only the calm line (on "Control"); `all` both.
 */
export function TokenAccessStatus({
  testId,
  show = "all",
}: {
  readonly testId: string;
  readonly show?: "all" | "problems" | "ok";
}) {
  const { accounts } = useSync();
  const [entries, setEntries] = useState<readonly AccountTokenAccess[]>([]);
  const ids = accounts.map((a) => a.id).join("\n");

  const load = useCallback(() => {
    let live = true;
    const list = ids === "" ? [] : ids.split("\n");
    Promise.all(
      list.map((account) =>
        serviceTokenAccess(account).then(
          (access) => ({ account, access }),
          () => ({ account, access: "failed" as const }),
        ),
      ),
    ).then(
      (found) => {
        if (live) setEntries(found);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [ids]);

  useEffect(load, [load]);

  const rows = tokenAccessRows(entries, accounts);
  if (rows.length === 0) return null;
  if (allReadable(rows)) {
    if (show === "problems") return null;
    return (
      <p className="token-access__summary" role="status" data-testid={`${testId}-ok`}>
        <span className="token-access__mark" aria-hidden="true">
          <Icon name="check" />
        </span>
        {t("setup.tokenAllReadable", { accounts: rows.map((r) => r.name).join(", ") })}
      </p>
    );
  }
  if (show === "ok") return null;
  return (
    <div className="token-access__frame">
      <TokenAccessList
        testId={testId}
        rows={rows}
        onChanged={() => {
          load();
        }}
      />
    </div>
  );
}
