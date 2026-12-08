import { useState, type ReactNode } from "react";
import { t } from "../../i18n";
import { Icon } from "../../ui/Icon";

/**
 * Collapsed "Advanced" part of a settings page (#426): rarely changed or expert settings stay out
 * of the way until asked for. A native `<details>` keeps keyboard and screen reader support; test
 * ids are `<testId>` on the section and `<testId>-toggle` on its summary.
 */
export function AdvancedSection({
  testId,
  label,
  defaultOpen = false,
  open,
  onToggle,
  children,
}: {
  readonly testId: string;
  /** Summary text when the part has a better name than "Advanced" (e.g. "Add a computer"). */
  readonly label?: string;
  /** Uncontrolled start state, e.g. open while a list above it is still empty. */
  readonly defaultOpen?: boolean;
  /** Controlled state; without it the section keeps its own state. */
  readonly open?: boolean;
  readonly onToggle?: (open: boolean) => void;
  readonly children: ReactNode;
}) {
  const [own, setOwn] = useState(defaultOpen);
  const shown = open ?? own;
  return (
    <details
      className="settings-advanced"
      open={shown}
      onToggle={(e) => {
        const next = e.currentTarget.open;
        if (next === shown) return;
        setOwn(next);
        onToggle?.(next);
      }}
      data-testid={testId}
    >
      <summary className="settings-advanced__summary" data-testid={`${testId}-toggle`}>
        <Icon name="chevron" />
        {label ?? t("settingsNav.advanced")}
      </summary>
      <div className="settings-advanced__body">{children}</div>
    </details>
  );
}
