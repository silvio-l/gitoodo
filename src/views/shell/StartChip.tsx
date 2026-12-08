// The start in the background (#1421, docs/startup.md): after the user closed the start dialog,
// the status bar says calmly how far the start is; a click opens the dialog again. It is a plain
// button in the tab order, so Enter and Space open the dialog too, and a polite live region beside
// it tells screen readers how far the start is, at most every 5 seconds (#1692).

import { formatPercent, t } from "../../i18n";
import { reopenStartDialog, useStartBackground } from "../../state/startBackground";
import { useThrottledAnnouncement } from "../../ui/throttledAnnouncement";
import "./StartChip.css";

/** Test id of the chip; the start dialog reopened from it hands the focus back to it. */
export const START_CHIP_ID = "start-chip";

/** "Still loading · 42 %": what the chip shows and its live region says. */
export function startChipText(fraction: number): string {
  return t("startDialog.background", { percent: formatPercent(Math.floor(fraction * 100)) });
}

/** "Still loading · 42 %" with a slim bar, or nothing once the start is through. */
export function StartChip() {
  const { loading, fraction } = useStartBackground();
  if (!loading) return null;
  return <StartChipView fraction={fraction} />;
}

/** The chip itself; also rendered on its own in tests. */
export function StartChipView({ fraction }: { readonly fraction: number }) {
  const percent = Math.floor(fraction * 100);
  const text = startChipText(fraction);
  const spoken = useThrottledAnnouncement(text);
  return (
    <>
      <button
        type="button"
        className="start-chip"
        title={t("startDialog.backgroundHint")}
        aria-description={t("startDialog.backgroundHint")}
        onClick={reopenStartDialog}
        data-testid={START_CHIP_ID}
      >
        <span className="start-chip__text">{text}</span>
        <span className="start-chip__track" aria-hidden="true">
          <span className="start-chip__fill" style={{ inlineSize: `${String(percent)}%` }} />
        </span>
      </button>
      <span
        className="visually-hidden"
        role="status"
        aria-live="polite"
        data-testid={`${START_CHIP_ID}-live`}
      >
        {spoken}
      </span>
    </>
  );
}

/** Whether the chip shows (the status bar then leaves out its own load line). */
export function useStartChipShown(): boolean {
  return useStartBackground().loading;
}
