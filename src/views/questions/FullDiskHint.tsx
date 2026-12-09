// The card of the Full Disk Access hint in "Fragen an mich" (#2790): one action to the
// permissions page, and "Don't ask again". Optional, so it counts nowhere as "needs you".

import { t } from "../../i18n";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { fullDiskHint, useFullDiskHintShown } from "./useFullDiskHint";

export function FullDiskHintCard({
  onShow,
  onDismiss,
}: {
  readonly onShow: () => void;
  readonly onDismiss: () => void;
}) {
  return (
    <Card as="section" className="full-disk-hint" data-testid="full-disk-hint">
      <div className="full-disk-hint__text">
        <strong>{t("permissions.diskHintTitle")}</strong>
        <span>{t("permissions.diskHintText")}</span>
      </div>
      <div className="full-disk-hint__actions">
        <Button variant="secondary" onClick={onShow} data-testid="full-disk-hint-show">
          {t("permissions.diskHintShow")}
        </Button>
        <button
          type="button"
          className="full-disk-hint__dismiss"
          onClick={onDismiss}
          data-testid="full-disk-hint-dismiss"
        >
          {t("permissions.diskHintDismiss")}
        </button>
      </div>
    </Card>
  );
}

export function FullDiskHint() {
  const shown = useFullDiskHintShown();
  const { openSettingsAt } = useRouter();
  if (!shown) return null;
  return (
    <FullDiskHintCard
      onShow={() => {
        openSettingsAt("permissions");
      }}
      onDismiss={fullDiskHint.dismiss}
    />
  );
}
