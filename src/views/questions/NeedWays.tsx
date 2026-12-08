// The ways out behind "Solve" on "Asked of me" (#919): one button each, the recommended one
// first and marked, with what it does or risks said under it. Stuck issues and issues that wait
// for a machine share it, so both read and work the same.

import { t } from "../../i18n";
import { Button } from "../../ui/Button";

/** One way out, already in the current language. */
export interface NeedWay {
  readonly id: string;
  readonly label: string;
  /** What it does or risks, said under the button; `null` when the label says it all. */
  readonly why: string | null;
  readonly disabled: boolean;
  /** The button's test id. */
  readonly testId: string;
  readonly onChoose: () => void;
}

export function NeedWays({
  id,
  label,
  ways,
  recommendFirst,
  testId,
}: {
  /** The panel's id, for the "Solve" button's `aria-controls`. */
  readonly id: string;
  /** The list's accessible name. */
  readonly label: string;
  readonly ways: readonly NeedWay[];
  /** The first way is the recommended one (not when another button on the line is). */
  readonly recommendFirst: boolean;
  readonly testId: string;
}) {
  return (
    <ul id={id} className="need-ways" aria-label={label} data-testid={testId}>
      {ways.map((way, at) => {
        const best = at === 0 && recommendFirst;
        return (
          <li key={way.id} className="need-ways__way">
            <Button
              variant={best ? "primary" : "secondary"}
              disabled={way.disabled}
              aria-description={best ? t("needs.recommended") : undefined}
              data-recommended={best ? "true" : undefined}
              data-testid={way.testId}
              onClick={way.onChoose}
            >
              {way.label}
            </Button>
            {best && <span className="need-ways__mark">{t("needs.recommended")}</span>}
            {way.why !== null && <p className="need-ways__why">{way.why}</p>}
          </li>
        );
      })}
    </ul>
  );
}
