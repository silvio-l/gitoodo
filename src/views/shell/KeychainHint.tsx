import { useState } from "react";
import { unlockKeychain } from "../../core/api";
import type { KeychainCause } from "../../core/errors";
import { t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { Button } from "../../ui/Button";
import "./KeychainHint.css";

/**
 * Calm note before the keychain prompt: the background sync never shows the system dialog, so the
 * user sees why the token is needed and what to choose, then starts the prompt here. After a
 * denial the same note offers a retry. The core syncs the account again after the attempt.
 */
export function KeychainHint({
  accountId,
  accountLabel,
  cause,
  onResolved,
  testId = `shell-keychain-${accountId}`,
}: {
  readonly accountId: string;
  readonly accountLabel: string;
  readonly cause: KeychainCause;
  /** Runs after the token became readable, e.g. to load what failed before. */
  readonly onResolved?: () => void;
  readonly testId?: string;
}) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const denied = cause === "keychain_denied";

  const request = () => {
    setBusy(true);
    setFailed(false);
    unlockKeychain(accountId)
      .then((state) => {
        setFailed(state === "failed");
        if (state === "available") onResolved?.();
      })
      .catch(() => {
        setFailed(true);
      })
      .finally(() => {
        setBusy(false);
      });
  };

  return (
    <div className="shell__keychain" role="status" data-testid={testId}>
      <p className="shell__keychain-title">{t("shell.keychainTitle", { account: accountLabel })}</p>
      <p className="shell__keychain-text">{t("shell.keychainText")}</p>
      {denied && <p className="shell__keychain-text">{t("shell.keychainDeniedText")}</p>}
      <div>
        <Button variant="secondary" onClick={request} busy={busy} data-testid={`${testId}-action`}>
          {t(denied ? "shell.keychainRetry" : "shell.keychainAllow")}
        </Button>
      </div>
      {failed && <ErrorBar message={t("shell.keychainFailed")} testId={`${testId}-error`} />}
    </div>
  );
}
