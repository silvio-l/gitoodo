import { useEffect, useRef, useState } from "react";
import { recheckPermissions, removeAccount } from "../../core/api";
import type { AccountConfig, AccountPermissions, SnapshotEvent } from "../../core/types";
import { t, tp } from "../../i18n";
import { useSync } from "../../state/sync";
import { Bar } from "../../ui/Bar";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { accountHealth, causeMessage, type AccountHealth } from "./model";
import { permissionsOf, scopeGaps } from "./tokenScopes";
import { scopeId } from "./model";
import { hostLabel } from "./wizard";
import { Chip } from "../../ui/Chip";
import { Button } from "../../ui/Button";
import { EmptyState } from "../../ui/EmptyState";
import { Card } from "../../ui/Card";
import { SectionHeader } from "../../ui/SectionHeader";
import type { AskTo } from "../../core/types";
import { AskToLine, useAskTo } from "./AskTo";

/** Leading mark of an account row: teal = connected, ink "!" = token invalid or missing, grey otherwise. */
function HealthMark({
  health,
  renew,
}: {
  readonly health: AccountHealth;
  readonly renew: boolean;
}) {
  if (renew) {
    return (
      <span className="bar-column" aria-hidden="true">
        <span className="account-row__alert">!</span>
      </span>
    );
  }
  if (health.state === "connected") return <Bar tone="handled" step={3} />;
  return <Bar tone="skeleton" step={3} />;
}

function healthText(health: AccountHealth): string {
  switch (health.state) {
    case "connected":
      return t("settings.accountConnected");
    case "pending":
      return t("settings.accountPending");
    case "invalid":
      return t("settings.accountInvalid");
    case "failing": {
      const { key, vars } = causeMessage(health.cause);
      return t(key, vars);
    }
  }
}

/** One line of missing scopes; required ones block sync, optional ones single features. */
function ScopeLine({
  id,
  need,
  scopes,
}: {
  readonly id: string;
  readonly need: "required" | "optional" | "manage";
  readonly scopes: readonly string[];
}) {
  const label =
    need === "required"
      ? "settings.accountScopeRequired"
      : need === "manage"
        ? "settings.accountScopeManage"
        : "settings.accountScopeOptional";
  const [before = "", after = ""] = t(label, { scopes: "\u0000" }).split("\u0000");
  return (
    <p
      className={`account-row__scope-line account-row__scope-line--${need}`}
      data-testid={`settings-account-${id}-scopes-${need}`}
    >
      {before}
      {scopes.map((scope, i) => (
        <span key={scope}>
          {i > 0 && ", "}
          <code
            className="account-row__scope"
            data-testid={`settings-account-${id}-scope-${scopeId(scope)}`}
          >
            {scope}
          </code>
        </span>
      ))}
      {after}
    </p>
  );
}

function AccountRow({
  account,
  snapshot,
  focused,
  missingToken,
  permissions,
  onRenew,
  onRemoved,
  askTo,
  onAskTo,
}: {
  readonly account: AccountConfig;
  readonly snapshot: SnapshotEvent | undefined;
  readonly focused: boolean;
  /** No token in the keychain, e.g. after loading settings from another computer. */
  readonly missingToken: boolean;
  /** Scopes the stored token lacks (#178), if any. */
  readonly permissions: AccountPermissions | undefined;
  readonly onRenew: (account: AccountConfig) => void;
  /** After a confirmed removal, before the row disappears. */
  readonly onRemoved: () => void;
  /** Who the agents' questions of this account go to (#1511). */
  readonly askTo: AskTo | undefined;
  readonly onAskTo: (accountId: string, login: string | null) => Promise<void>;
}) {
  const { refreshAccounts } = useSync();
  const [confirming, setConfirming] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const row = useRef<HTMLLIElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const removeButton = useRef<HTMLButtonElement>(null);
  const health = accountHealth(snapshot);
  // A missing or invalid token outranks a gap: the token cannot be checked for scopes then.
  const gaps = missingToken || health.state === "invalid" ? null : scopeGaps(permissions);
  const renew = missingToken || health.state === "invalid" || gaps !== null;
  const id = account.id;

  useEffect(() => {
    if (focused) row.current?.scrollIntoView({ block: "nearest" });
  }, [focused]);

  // Focus moves after the render: the remove button is disabled while confirming, so focusing it
  // in the same tick as closing would be a no-op and leave focus on the page (#337).
  const returnFocus = useRef(false);
  useEffect(() => {
    if (confirming) {
      cancel.current?.focus();
    } else if (returnFocus.current) {
      returnFocus.current = false;
      removeButton.current?.focus();
    }
  }, [confirming]);

  const close = () => {
    returnFocus.current = true;
    setConfirming(false);
  };

  const remove = () => {
    setBusy(true);
    setFailed(false);
    removeAccount(id).then(
      () => {
        // The row goes away with the account; focus stays in the section instead of the page.
        onRemoved();
        refreshAccounts();
      },
      () => {
        setBusy(false);
        setFailed(true);
      },
    );
  };

  return (
    <li
      ref={row}
      className={`account-row${focused ? " account-row--focused" : ""}`}
      data-testid={`settings-account-${id}`}
      data-health={missingToken ? "missing" : gaps !== null ? "scopes" : health.state}
    >
      <div className="account-row__main">
        <HealthMark health={health} renew={renew} />
        <div className="account-row__text">
          <span className="account-row__label" title={account.label}>
            {account.label}
          </span>
          <span className="account-row__host">
            {t("settings.accountHost", { login: account.login, host: hostLabel(account.base_url) })}
          </span>
        </div>
        {missingToken ? (
          <Chip data-testid={`settings-account-${id}-status`}>
            {t("settings.accountTokenMissing")}
          </Chip>
        ) : gaps !== null ? (
          <Chip tone="outline" data-testid={`settings-account-${id}-status`}>
            {t("settings.accountScopeMissing")}
          </Chip>
        ) : health.state === "connected" ? (
          <Chip tone="selected" data-testid={`settings-account-${id}-status`}>
            <Icon name="check" />
            {healthText(health)}
          </Chip>
        ) : (
          <Chip data-testid={`settings-account-${id}-status`}>{healthText(health)}</Chip>
        )}
        {/* A healthy token can be replaced too: calm as an icon, prominent below on trouble. */}
        {!renew && (
          <button
            type="button"
            className="icon-button"
            aria-label={t("replaceToken.accountAction", { account: account.label })}
            title={t("replaceToken.action")}
            onClick={() => {
              onRenew(account);
            }}
            disabled={confirming}
            data-testid={`settings-account-${id}-replace`}
          >
            <Icon name="lock" />
          </button>
        )}
        <button
          ref={removeButton}
          type="button"
          className="icon-button"
          aria-label={t("settings.accountRemove", { account: account.label })}
          title={t("settings.accountRemove", { account: account.label })}
          aria-expanded={confirming}
          onClick={() => {
            setConfirming(true);
          }}
          disabled={confirming}
          data-testid={`settings-account-${id}-remove`}
        >
          <Icon name="remove" />
        </button>
      </div>
      {gaps !== null && !confirming && (
        <div className="account-row__scopes" data-testid={`settings-account-${id}-scopes`}>
          {gaps.required.length > 0 && <ScopeLine id={id} need="required" scopes={gaps.required} />}
          {gaps.optional.length > 0 && <ScopeLine id={id} need="optional" scopes={gaps.optional} />}
          {gaps.manage.length > 0 && <ScopeLine id={id} need="manage" scopes={gaps.manage} />}
        </div>
      )}
      {!confirming && (
        <div className="account-row__ask-to">
          <AskToLine
            account={account}
            entry={askTo}
            onSet={onAskTo}
            testId={`settings-account-${id}-ask-to`}
          />
        </div>
      )}
      {renew && !confirming && (
        <div className="account-row__action">
          <Button
            variant="secondary"
            onClick={() => {
              onRenew(account);
            }}
            data-testid={`settings-account-${id}-renew`}
          >
            {t("settings.accountRenew")}
          </Button>
        </div>
      )}
      {confirming && (
        <div
          className="account-confirm"
          role="group"
          aria-label={t("settings.accountRemove", { account: account.label })}
          onKeyDown={(e) => {
            if (e.key === "Escape" && !busy) {
              e.stopPropagation();
              close();
            }
          }}
          data-testid={`settings-account-${id}-confirm`}
        >
          <p className="account-confirm__text">
            {t("settings.removeConfirm", { account: account.label })}
          </p>
          {failed && (
            <ErrorBar
              message={t("settings.removeFailed")}
              testId={`settings-account-${id}-remove-error`}
            />
          )}
          <div className="account-confirm__actions">
            <Button
              ref={cancel}
              variant="secondary"
              onClick={close}
              busy={busy}
              data-testid={`settings-account-${id}-remove-cancel`}
            >
              {t("settings.removeNo")}
            </Button>
            <Button
              variant="primary"
              onClick={remove}
              busy={busy}
              data-testid={`settings-account-${id}-remove-confirm`}
            >
              {t("settings.removeYes")}
            </Button>
          </div>
        </div>
      )}
    </li>
  );
}

/** "Konten": one row per account with its health, renew and remove; "Konto hinzufügen" below. */
export function AccountsSection({
  focusedAccount,
  onAdd,
  needingToken,
  permissions,
  onRenew,
}: {
  readonly focusedAccount: string | null;
  /** Ids of accounts without a keychain token (`accounts_needing_token`). */
  readonly needingToken: readonly string[];
  readonly permissions: readonly AccountPermissions[];
  readonly onAdd: () => void;
  readonly onRenew: (account: AccountConfig) => void;
}) {
  const { accounts, snapshots } = useSync();
  const askTo = useAskTo();
  const addButton = useRef<HTMLButtonElement>(null);
  // Opening the accounts checks every token again (#978): a gap shows here before an action
  // fails. The answer arrives as `permissions-changed`; a failed check keeps the last state.
  useEffect(() => {
    recheckPermissions().catch(() => {
      // Offline or the core busy: the start's check and every token change still report.
    });
  }, []);
  const connected = accounts.filter(
    (a) => accountHealth(snapshots.find((s) => s.account === a.id)).state === "connected",
  ).length;

  return (
    <section
      className="settings-section"
      aria-labelledby="settings-accounts-title"
      data-testid="settings-accounts"
    >
      <SectionHeader
        title={t("settings.accounts")}
        id="settings-accounts-title"
        level={2}
        testId="settings-accounts-title"
      >
        {accounts.length > 0 && (
          <span className="section-header__meta" data-testid="settings-accounts-count">
            {tp("settings.accountsCount", connected)}
          </span>
        )}
      </SectionHeader>
      {accounts.length === 0 ? (
        <EmptyState data-testid="settings-accounts-empty">{t("settings.accountsNone")}</EmptyState>
      ) : (
        <Card as="ul" data-testid="settings-accounts-list">
          {accounts.map((account) => (
            <AccountRow
              key={account.id}
              account={account}
              snapshot={snapshots.find((s) => s.account === account.id)}
              focused={account.id === focusedAccount}
              missingToken={needingToken.includes(account.id)}
              permissions={permissionsOf(permissions, account.id)}
              onRenew={onRenew}
              onRemoved={() => {
                addButton.current?.focus();
              }}
              askTo={askTo.list.find((a) => a.account_id === account.id)}
              onAskTo={askTo.set}
            />
          ))}
        </Card>
      )}
      <Button
        ref={addButton}
        variant="secondary"
        className="settings-add"
        onClick={onAdd}
        data-testid="settings-add-account"
      >
        <Icon name="plus" />
        {t("settings.addAccount")}
      </Button>
    </section>
  );
}
