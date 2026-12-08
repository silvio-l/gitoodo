import { t } from "../../i18n";
import { useRouter } from "../../state/router";
import { useSupport } from "../../state/support";
import { Icon } from "../../ui/Icon";
import { paymentLinksAllowed } from "./logic";
import { useSupportChannel } from "./useSupportChannel";
import { Button } from "../../ui/Button";
import "./Support.css";

/**
 * The inline ask above the list the answer came from. No dialog, no focus move, nothing blocked:
 * it sits in the flow until one of its three actions is used.
 */
export function SupportAsk() {
  const { askVisible, later, never, dismiss } = useSupport();
  const { openSupport } = useRouter();
  const channel = useSupportChannel();
  if (!askVisible || channel === null) return null;
  const money = paymentLinksAllowed(channel);
  return (
    <section className="support-ask" aria-labelledby="support-ask-title" data-testid="support-ask">
      <span className="support-ask__heart" aria-hidden="true">
        <Icon name="heart" />
      </span>
      <div className="support-ask__body">
        <h2 className="support-ask__title" id="support-ask-title" data-testid="support-ask-title">
          {t("support.askTitle")}
        </h2>
        <p className="support-ask__text">{t(money ? "support.askText" : "support.askTextFree")}</p>
        <div className="support-ask__actions">
          <Button
            variant="primary"
            onClick={() => {
              dismiss();
              openSupport();
            }}
            data-testid="support-ask-open"
          >
            {t("support.askOpen")}
          </Button>
          <Button variant="secondary" onClick={later} data-testid="support-ask-later">
            {t("support.askLater")}
          </Button>
          <button
            type="button"
            className="support-ask__never"
            onClick={never}
            data-testid="support-ask-never"
          >
            {t("support.askNever")}
          </button>
        </div>
      </div>
    </section>
  );
}
