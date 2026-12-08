import type { RatingStatus } from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { storeReviewLabel } from "./about";

/**
 * "Im App Store bewerten" / "Im Microsoft Store bewerten" (#712) next to "Weiterempfehlen".
 * Not in the DOM unless the build reports a store with a build-time ID (fail closed). A click
 * only opens the store page; it is no ask and changes no counter.
 */
export function StoreReviewButton({
  status,
  disabled,
  onClick,
}: {
  readonly status: RatingStatus | null;
  readonly disabled: boolean;
  readonly onClick: () => void;
}) {
  const label = storeReviewLabel(status);
  if (label === null) return null;
  return (
    <Button
      variant="secondary"
      disabled={disabled}
      data-testid="settings-rate-store"
      onClick={onClick}
    >
      {t(label)}
    </Button>
  );
}
