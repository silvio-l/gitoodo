import { useEffect, useRef, useState } from "react";
import { defaultSettings } from "../../core/api";
import type { Settings } from "../../core/types";
import { setLanguage, t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { setAppearance } from "../../ui/theme";
import { setFirstWeekday } from "../../ui/weekStart";
import { useSave } from "./GeneralPages";
import { isSectionDefault, resetSection } from "./reset";
import type { DetailPage } from "./structure";
import { Button } from "../../ui/Button";

/**
 * "Restore defaults" at the end of a settings page (#337): resets only the fields of this page
 * after a confirmation. Disabled while the page already shows its defaults.
 */
export function RestoreDefaults({
  page,
  settings,
  restored,
  onRestored,
}: {
  readonly page: DetailPage;
  readonly settings: Settings;
  /** The last reset of this page succeeded and nothing changed since. */
  readonly restored: boolean;
  readonly onRestored: (settings: Settings) => void;
}) {
  const [defaults, setDefaults] = useState<Settings | null>(null);
  const [confirming, setConfirming] = useState(false);
  const { busy, failed, save } = useSave(onRestored);
  const cancel = useRef<HTMLButtonElement>(null);
  const opener = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    let live = true;
    defaultSettings().then(
      (loaded) => {
        if (live) setDefaults(loaded);
      },
      () => {
        if (live) setDefaults(null);
      },
    );
    return () => {
      live = false;
    };
  }, []);

  // A reset remounts the page and the page focuses its heading, which scrolls to the top; the
  // confirmation at the end then lies below the pane's edge (#1329). Once that focus settled,
  // bring the status into view and keep focus beside the place of action.
  const status = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    if (!restored) return;
    const frame = requestAnimationFrame(() => {
      status.current?.focus({ preventScroll: true });
      status.current?.scrollIntoView({ block: "nearest" });
    });
    return () => {
      cancelAnimationFrame(frame);
    };
  }, [restored]);

  const returning = useRef(false);
  useEffect(() => {
    if (confirming) cancel.current?.focus();
    else if (returning.current) {
      returning.current = false;
      opener.current?.focus();
    }
  }, [confirming]);

  const close = () => {
    returning.current = true;
    setConfirming(false);
  };
  const atDefaults = defaults === null || isSectionDefault(settings, defaults, page);
  const id = `settings-${page}-restore-defaults`;

  return (
    <div className="settings-restore" data-testid={`${id}-region`}>
      {!confirming && (
        <Button
          ref={opener}
          variant="secondary"
          busy={busy}
          disabled={atDefaults}
          onClick={() => {
            setConfirming(true);
          }}
          data-testid={id}
        >
          {t("settingsNav.restoreDefaults")}
        </Button>
      )}
      {confirming && defaults !== null && (
        <div
          className="account-confirm backup-confirm"
          role="group"
          aria-label={t("settingsNav.restoreDefaults")}
          onKeyDown={(e) => {
            if (e.key === "Escape" && !busy) {
              e.stopPropagation();
              close();
            }
          }}
          data-testid={`${id}-confirm`}
        >
          <p className="account-confirm__text">{t("settingsNav.restoreDefaultsConfirm")}</p>
          {failed && (
            <ErrorBar message={t("settingsNav.restoreDefaultsFailed")} testId={`${id}-error`} />
          )}
          <div className="account-confirm__actions">
            <Button
              ref={cancel}
              variant="secondary"
              onClick={close}
              busy={busy}
              data-testid={`${id}-cancel`}
            >
              {t("settings.skillCancel")}
            </Button>
            <Button
              variant="primary"
              busy={busy}
              onClick={() => {
                save(resetSection(settings, defaults, page), (saved) => {
                  if (page === "theme") setAppearance(saved);
                  if (page === "language") {
                    setLanguage(saved.language);
                    setFirstWeekday(saved.first_weekday);
                  }
                });
              }}
              data-testid={`${id}-yes`}
            >
              {t("settingsNav.restoreDefaultsYes")}
            </Button>
          </div>
        </div>
      )}
      <p
        ref={status}
        tabIndex={-1}
        className="settings-status"
        role="status"
        data-testid={`${id}-status`}
      >
        {restored ? t("settingsNav.restoreDefaultsDone") : ""}
      </p>
    </div>
  );
}
