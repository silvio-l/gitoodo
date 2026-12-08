import { useEffect, useRef, useState } from "react";
import { errorText } from "../detail/errors";
import { t } from "../../i18n";
import { setHalted } from "../../state/halt";
import { Button } from "../../ui/Button";
import { landOnPage } from "../../ui/focusRescue";
import { Icon } from "../../ui/Icon";
import "./HaltBanner.css";

/**
 * Across the main area while everything is stopped (the emergency stop): says so in words, with
 * the one way back. Resuming restores each repo's own state; it switches nothing on.
 */
export function HaltBanner() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // Resuming removes the banner with the button that had the focus (#1599): once it is gone, the
  // focus goes to the shown page instead of staying on the page body.
  const resumed = useRef(false);
  useEffect(() => {
    const flag = resumed;
    return () => {
      if (flag.current) requestAnimationFrame(landOnPage);
    };
  }, []);
  return (
    <section
      className="halt-banner"
      role="status"
      aria-labelledby="halt-banner-title"
      data-testid="shell-halt-banner"
    >
      <span className="halt-banner__mark" aria-hidden="true">
        <Icon name="pause" />
      </span>
      <div className="halt-banner__text">
        <h2 className="halt-banner__title" id="halt-banner-title">
          {t("halt.bannerTitle")}
        </h2>
        <p className="halt-banner__hint">{t("halt.bannerText")}</p>
        {error !== null && (
          <p className="halt-banner__error" role="alert" data-testid="shell-halt-banner-error">
            {error}
          </p>
        )}
      </div>
      <Button
        variant="primary"
        className="halt-banner__action"
        busy={busy}
        title={t("halt.resumeHint")}
        onClick={() => {
          setBusy(true);
          setError(null);
          // Set before the call: the banner can leave before the promise settles.
          resumed.current = true;
          setHalted(false)
            .catch((e: unknown) => {
              resumed.current = false;
              setError(t("halt.failed", { message: errorText(e) }));
            })
            .finally(() => {
              setBusy(false);
            });
        }}
        data-testid="shell-halt-banner-resume"
      >
        {t("halt.resume")}
      </Button>
    </section>
  );
}
