import type { AccountPermissions } from "../../core/types";
import { t } from "../../i18n";
import { scopeGaps } from "../settings/tokenScopes";
import { Button } from "../../ui/Button";
import "./KeychainHint.css";

/**
 * Calm one-time note about a token that lacks scopes (#178): names them, offers the renew wizard
 * and goes away for good once dismissed, until the gap changes. The settings row keeps the state.
 */
export function ScopeHint({
  permissions,
  accountLabel,
  onRenew,
  onDismiss,
}: {
  readonly permissions: AccountPermissions;
  readonly accountLabel: string;
  readonly onRenew: () => void;
  readonly onDismiss: () => void;
}) {
  const gaps = scopeGaps(permissions);
  if (gaps === null) return null;
  const testId = `shell-scopes-${permissions.account}`;
  const scopes = [...gaps.required, ...gaps.optional].join(", ");
  return (
    <div className="shell__keychain" role="status" data-testid={testId}>
      <p className="shell__keychain-title">
        {t("shell.scopeHintTitle", { account: accountLabel })}
      </p>
      <p className="shell__keychain-text">
        {t(gaps.blocksSync ? "shell.scopeHintSyncText" : "shell.scopeHintText", { scopes })}
      </p>
      <div className="shell__hint-actions">
        <Button variant="secondary" onClick={onRenew} data-testid={`${testId}-renew`}>
          {t("shell.scopeHintRenew")}
        </Button>
        <button
          type="button"
          className="button shell__hint-dismiss"
          onClick={onDismiss}
          data-testid={`${testId}-dismiss`}
        >
          {t("shell.scopeHintDismiss")}
        </button>
      </div>
    </div>
  );
}
