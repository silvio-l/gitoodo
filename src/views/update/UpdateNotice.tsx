import { useEffect, useState } from "react";
import { getSettings, saveSettings } from "../../core/api";
import type { Settings } from "../../core/types";
import { t } from "../../i18n";
import { useSelfUpdate } from "../../state/selfUpdate";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { noticeOf } from "./model";
import "./UpdateNotice.css";

/**
 * Above the list in the direct macOS build (#1569): once, what the automatic update does and how
 * to switch it off (nothing is downloaded by itself before it was closed); later, a prepared update
 * that waits for the window to close, with "Restart now".
 */
export function UpdateNotice({ visible }: { readonly visible: boolean }) {
  const self = useSelfUpdate();
  const [settings, setSettings] = useState<Settings | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    getSettings().then(setSettings, () => {
      setSettings(null);
    });
  }, []);
  const notice = noticeOf(self.state, settings);
  if (!visible || notice === null || settings === null) return null;

  const close = (auto: boolean) => {
    setBusy(true);
    setFailed(false);
    // Fresh settings: other pages may have saved since this one was read.
    getSettings()
      .then((now) => saveSettings({ ...now, auto_update: auto, auto_update_explained: true }))
      .then(setSettings, () => {
        setFailed(true);
      })
      .finally(() => {
        setBusy(false);
      });
  };

  const title =
    notice.kind === "explain"
      ? t("selfUpdate.noticeTitle")
      : t("selfUpdate.readyTitle", { version: notice.version });
  return (
    <section
      className="update-notice"
      aria-labelledby="update-notice-title"
      data-testid="update-notice"
    >
      <span className="update-notice__mark" aria-hidden="true">
        <Icon name="sync" />
      </span>
      <div className="update-notice__body">
        <h2 className="update-notice__title" id="update-notice-title">
          {title}
        </h2>
        <p className="update-notice__text">
          {notice.kind === "explain"
            ? t("selfUpdate.noticeText")
            : t("selfUpdate.ready", { version: notice.version })}
        </p>
        {failed && (
          <p className="update-notice__error" role="alert" data-testid="update-notice-error">
            {t("settings.saveFailed")}
          </p>
        )}
        <div className="update-notice__actions">
          {notice.kind === "explain" ? (
            <>
              <Button
                variant="primary"
                busy={busy}
                data-testid="update-notice-ok"
                onClick={() => {
                  close(true);
                }}
              >
                {t("selfUpdate.noticeOk")}
              </Button>
              <Button
                variant="secondary"
                busy={busy}
                data-testid="update-notice-off"
                onClick={() => {
                  close(false);
                }}
              >
                {t("selfUpdate.noticeOff")}
              </Button>
            </>
          ) : (
            <Button variant="primary" data-testid="update-notice-restart" onClick={self.install}>
              {t("selfUpdate.restart")}
            </Button>
          )}
        </div>
      </div>
    </section>
  );
}
