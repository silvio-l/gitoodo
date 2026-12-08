import { useCallback, useEffect, useRef, useState } from "react";
import {
  chooseSettingsExportFile,
  chooseSettingsImportFile,
  exportSettings,
  importSettings,
  previewSettingsImport,
  restoreSettingsBackup,
  settingsBackupTime,
} from "../../core/api";
import type { AccountConfig, ImportPreview, ImportResult } from "../../core/types";
import { formatDateTime, t, type MessageKey } from "../../i18n";
import { useSync } from "../../state/sync";
import { ErrorBar } from "../../ui/ErrorBar";
import { Page } from "./GeneralPages";
import {
  REJECTION_KEYS,
  accountsWithoutToken,
  changedSettingKeys,
  exportFileName,
  previewIsEmpty,
  rejection,
} from "./transfer";
import { Button } from "../../ui/Button";

type Busy = "export" | "import" | "restore" | null;

type Confirm =
  | { readonly kind: "import"; readonly path: string; readonly preview: ImportPreview }
  | { readonly kind: "restore"; readonly at: number };

function errorKey(err: unknown): MessageKey {
  return REJECTION_KEYS[rejection(err)];
}

function PreviewList({
  label,
  items,
  testId,
}: {
  readonly label: string;
  readonly items: readonly string[];
  readonly testId: string;
}) {
  if (items.length === 0) return null;
  return (
    <div className="backup-preview__group" data-testid={testId}>
      <span className="backup-preview__label">{label}</span>
      <ul className="backup-preview__items">
        {items.map((item) => (
          <li key={item}>{item}</li>
        ))}
      </ul>
    </div>
  );
}

/** What the chosen file would change, before anything is replaced. */
function Preview({ preview }: { readonly preview: ImportPreview }) {
  const { accounts } = useSync();
  const known = [...preview.accounts_added, ...accounts];
  const withoutToken = accountsWithoutToken(
    known.filter((a, i) => known.findIndex((b) => b.id === a.id) === i),
    preview.accounts_without_token,
  );
  return (
    <div className="backup-preview" data-testid="settings-backup-preview">
      {previewIsEmpty(preview) ? (
        <p className="backup-preview__label">{t("settings.transferSame")}</p>
      ) : (
        <>
          <PreviewList
            label={t("settings.transferChanged")}
            items={changedSettingKeys(preview.changed_settings).map((key) => t(key))}
            testId="settings-backup-preview-settings"
          />
          <PreviewList
            label={t("settings.transferAdded")}
            items={preview.accounts_added.map((a) => a.label)}
            testId="settings-backup-preview-added"
          />
          <PreviewList
            label={t("settings.transferRemoved")}
            items={preview.accounts_removed.map((a) => a.label)}
            testId="settings-backup-preview-removed"
          />
        </>
      )}
      <PreviewList
        label={t("settings.transferNeedToken")}
        items={withoutToken.map((a) => a.label)}
        testId="settings-backup-preview-tokens"
      />
      {preview.migrated && (
        <p className="backup-preview__label" data-testid="settings-backup-preview-migrated">
          {t("settings.transferMigrated")}
        </p>
      )}
    </div>
  );
}

/**
 * "Sichern und Laden": export the settings to a file, load one after a preview, and put back
 * the automatic backup taken before every load. Tokens never travel with the file.
 */
export function BackupPage({
  needingToken,
  onChanged,
  onRenew,
  onBack,
}: {
  readonly needingToken: readonly string[];
  /** Settings were replaced: reload them, the accounts and the token list. */
  readonly onChanged: () => void;
  readonly onRenew: (account: AccountConfig) => void;
  readonly onBack: () => void;
}) {
  const { accounts } = useSync();
  const [busy, setBusy] = useState<Busy>(null);
  const [error, setError] = useState<MessageKey | null>(null);
  const [notice, setNotice] = useState<MessageKey | null>(null);
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const [backupAt, setBackupAt] = useState<number | null>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const opener = useRef<HTMLButtonElement | null>(null);
  const restoreFocus = useRef(false);

  const loadBackupTime = useCallback(() => {
    settingsBackupTime().then(setBackupAt, () => {
      setBackupAt(null);
    });
  }, []);

  useEffect(loadBackupTime, [loadBackupTime]);

  useEffect(() => {
    if (confirm !== null) cancel.current?.focus();
    else if (restoreFocus.current) {
      // The opener is disabled while the confirmation shows; focus it once it renders enabled.
      restoreFocus.current = false;
      opener.current?.focus();
    }
  }, [confirm]);

  const start = (what: Busy) => {
    setBusy(what);
    setError(null);
    setNotice(null);
  };

  const fail = (err: unknown) => {
    setBusy(null);
    setError(errorKey(err));
    refocus();
  };

  // After the native file dialog the page has no focus; give it back to the button used (#337).
  const refocus = () => {
    const active = document.activeElement;
    if (active === null || active === document.body) opener.current?.focus();
  };

  const close = () => {
    setConfirm(null);
    setError(null);
    restoreFocus.current = true;
  };

  const exportFile = (button: HTMLButtonElement) => {
    opener.current = button;
    start("export");
    chooseSettingsExportFile(
      t("settings.transferExportTitle"),
      t("settings.transferFilter"),
      exportFileName(new Date()),
    )
      .then(async (path) => {
        if (path === null) return null;
        await exportSettings(path);
        return path;
      })
      .then((path) => {
        setBusy(null);
        if (path !== null) setNotice("settings.transferExported");
        refocus();
      }, fail);
  };

  const pickFile = (button: HTMLButtonElement) => {
    opener.current = button;
    start("import");
    chooseSettingsImportFile(t("settings.transferImportTitle"), t("settings.transferFilter"))
      .then(async (path) => {
        if (path === null) return null;
        return { path, preview: await previewSettingsImport(path) };
      })
      .then((picked) => {
        setBusy(null);
        if (picked !== null) setConfirm({ kind: "import", ...picked });
        else refocus();
      }, fail);
  };

  const replace = (current: Confirm) => {
    start(current.kind);
    const done = (result: ImportResult) => {
      setBusy(null);
      setConfirm(null);
      setNotice(
        result.warnings.length > 0
          ? "settings.transferPartly"
          : current.kind === "import"
            ? "settings.transferImported"
            : "settings.transferRestored",
      );
      loadBackupTime();
      onChanged();
    };
    (current.kind === "import" ? importSettings(current.path) : restoreSettingsBackup()).then(
      done,
      fail,
    );
  };

  const renewable = accountsWithoutToken(accounts, needingToken);

  return (
    <Page
      page="backup"
      title={t("settings.backup")}
      hint={t("settings.backupHint")}
      onBack={onBack}
    >
      <div className="wizard-actions wizard-actions--start">
        <Button
          variant="secondary"
          onClick={(e) => {
            if (busy === null) exportFile(e.currentTarget);
          }}
          // Not `disabled` while the file dialog is open: focus must survive it (#337).
          aria-disabled={busy !== null}
          disabled={confirm !== null}
          data-testid="settings-backup-export"
        >
          {t("settings.transferExport")}
        </Button>
        <Button
          variant="secondary"
          onClick={(e) => {
            if (busy === null) pickFile(e.currentTarget);
          }}
          aria-disabled={busy !== null}
          disabled={confirm !== null}
          data-testid="settings-backup-import"
        >
          {t("settings.transferImport")}
        </Button>
      </div>
      {error !== null && confirm === null && (
        <ErrorBar message={t(error)} testId="settings-backup-error" />
      )}
      {confirm !== null && (
        <div
          className="account-confirm backup-confirm"
          role="group"
          aria-label={t(
            confirm.kind === "import" ? "settings.transferImport" : "settings.transferRestore",
          )}
          onKeyDown={(e) => {
            if (e.key === "Escape" && busy === null) {
              e.stopPropagation();
              close();
            }
          }}
          data-testid="settings-backup-confirm"
        >
          {confirm.kind === "import" && <Preview preview={confirm.preview} />}
          <p className="account-confirm__text">
            {confirm.kind === "import"
              ? t("settings.transferReplaceConfirm")
              : t("settings.transferRestoreConfirm", { time: formatDateTime(confirm.at) })}
          </p>
          {error !== null && <ErrorBar message={t(error)} testId="settings-backup-confirm-error" />}
          <div className="account-confirm__actions">
            <Button
              ref={cancel}
              variant="secondary"
              onClick={close}
              busy={busy !== null}
              data-testid="settings-backup-cancel"
            >
              {t("settings.skillCancel")}
            </Button>
            <Button
              variant="primary"
              onClick={() => {
                replace(confirm);
              }}
              disabled={busy !== null}
              data-testid="settings-backup-confirm-yes"
            >
              {t(
                confirm.kind === "import"
                  ? "settings.transferReplaceYes"
                  : "settings.transferRestoreYes",
              )}
            </Button>
          </div>
        </div>
      )}
      <p className="settings-status" role="status" data-testid="settings-backup-status">
        {notice !== null ? t(notice) : ""}
      </p>
      {renewable.length > 0 && (
        <div className="backup-renew" data-testid="settings-backup-renew">
          <span className="backup-preview__label">{t("settings.transferNeedToken")}</span>
          <ul className="backup-renew__list">
            {renewable.map((account) => (
              <li key={account.id} className="backup-renew__row">
                <span className="account-row__alert" aria-hidden="true">
                  !
                </span>
                <span className="backup-renew__label">{account.label}</span>
                <Button
                  variant="secondary"
                  onClick={() => {
                    onRenew(account);
                  }}
                  data-testid={`settings-backup-renew-${account.id}`}
                >
                  {t("settings.accountRenew")}
                </Button>
              </li>
            ))}
          </ul>
        </div>
      )}
      <div className="backup-restore" data-testid="settings-backup-restore">
        <span className="list-row__label">{t("settings.transferPrevious")}</span>
        {backupAt === null ? (
          <span className="settings-log__hint" data-testid="settings-backup-restore-none">
            {t("settings.transferNoPrevious")}
          </span>
        ) : (
          <>
            <span className="settings-log__hint" data-testid="settings-backup-restore-time">
              {t("settings.transferPreviousFrom", { time: formatDateTime(backupAt) })}
            </span>
            <div className="wizard-actions wizard-actions--start">
              <Button
                variant="secondary"
                onClick={(e) => {
                  opener.current = e.currentTarget;
                  setError(null);
                  setNotice(null);
                  setConfirm({ kind: "restore", at: backupAt });
                }}
                disabled={busy !== null || confirm !== null}
                data-testid="settings-backup-restore-open"
              >
                {t("settings.transferRestore")}
              </Button>
            </div>
          </>
        )}
      </div>
    </Page>
  );
}
