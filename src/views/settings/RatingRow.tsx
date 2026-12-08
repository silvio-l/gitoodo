import { useEffect, useRef, useState } from "react";
import { ratingDecline, ratingStatus, type RatingStatus } from "../../core/api";
import type { Settings } from "../../core/types";
import { t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { SaveFailedBar, Switch, useSave } from "./GeneralPages";
import { Button } from "../../ui/Button";

/**
 * Rating request of the store builds (#76): the `rating_prompt` switch and the permanent
 * "Don't ask again". Renders nothing where the build can never ask (direct builds, Linux).
 */
export function RatingRow({
  settings,
  onSaved,
}: {
  readonly settings: Settings;
  readonly onSaved: (settings: Settings) => void;
}) {
  const [status, setStatus] = useState<RatingStatus | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [declining, setDeclining] = useState(false);
  const [declineFailed, setDeclineFailed] = useState(false);
  const { busy, failed, save, retry } = useSave(onSaved);
  const cancel = useRef<HTMLButtonElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const declinedNote = useRef<HTMLSpanElement>(null);
  // Focus moves to the note only right after declining here, never when the page opens.
  const [justDeclined, setJustDeclined] = useState(false);

  useEffect(() => {
    ratingStatus().then(setStatus, () => {
      setStatus(null);
    });
  }, []);

  // Into the confirmation on open, back to its trigger on cancel.
  const opened = useRef(false);
  useEffect(() => {
    if (confirming) cancel.current?.focus();
    else if (opened.current) trigger.current?.focus();
    opened.current = confirming;
  }, [confirming]);

  useEffect(() => {
    if (justDeclined) declinedNote.current?.focus();
  }, [justDeclined]);

  if (!status?.available) return null;

  if (status.declined) {
    return (
      <li className="settings-log" data-testid="settings-rating">
        <div className="list-row__text">
          <span className="list-row__label">{t("settings.rating")}</span>
          <span
            className="settings-log__hint"
            ref={declinedNote}
            tabIndex={-1}
            role="status"
            data-testid="settings-rating-declined"
          >
            {t("settings.ratingDeclined")}
          </span>
        </div>
      </li>
    );
  }

  const close = () => {
    setConfirming(false);
  };

  const decline = () => {
    setDeclining(true);
    setDeclineFailed(false);
    ratingDecline().then(
      () => {
        setDeclining(false);
        setConfirming(false);
        setStatus({ ...status, declined: true });
        setJustDeclined(true);
      },
      () => {
        setDeclining(false);
        setDeclineFailed(true);
      },
    );
  };

  return (
    <li className="settings-toggle" data-testid="settings-rating">
      <Switch
        testId="settings-rating-switch"
        label={t("settings.rating")}
        hint={t("settings.ratingHint")}
        checked={settings.rating_prompt ?? true}
        disabled={busy || declining}
        onChange={(on) => {
          save({ ...settings, rating_prompt: on });
        }}
      />
      {!confirming && (
        <div className="settings-toggle__actions">
          <Button
            ref={trigger}
            variant="secondary"
            onClick={() => {
              setDeclineFailed(false);
              setConfirming(true);
            }}
            data-testid="settings-rating-decline"
          >
            {t("settings.ratingDecline")}
          </Button>
        </div>
      )}
      {confirming && (
        <div
          className="account-confirm"
          role="group"
          aria-labelledby="settings-rating-confirm-text"
          onKeyDown={(e) => {
            if (e.key === "Escape" && !declining) {
              e.stopPropagation();
              close();
            }
          }}
          data-testid="settings-rating-confirm"
        >
          <p className="account-confirm__text" id="settings-rating-confirm-text">
            {t("settings.ratingDeclineConfirm")}
          </p>
          {declineFailed && (
            <ErrorBar
              message={t("settings.ratingDeclineFailed")}
              testId="settings-rating-decline-error"
            />
          )}
          <div className="account-confirm__actions">
            <Button
              ref={cancel}
              variant="secondary"
              onClick={close}
              busy={declining}
              data-testid="settings-rating-cancel"
            >
              {t("settings.ratingDeclineCancel")}
            </Button>
            <Button
              variant="primary"
              onClick={decline}
              busy={declining}
              data-testid="settings-rating-confirm-yes"
            >
              {t("settings.ratingDeclineYes")}
            </Button>
          </div>
        </div>
      )}
      {failed && <SaveFailedBar onRetry={retry} testId="settings-rating-error" />}
    </li>
  );
}
