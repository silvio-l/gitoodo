// The quiet "Show all N / Show less" toggle under a shortened list (./showMoreModel.ts).

import { t } from "../i18n";
import { join } from "./classNames";
import "./ShowMore.css";

export function ShowMore({
  total,
  expanded,
  onToggle,
  controls,
  testId,
  className,
}: {
  readonly total: number;
  readonly expanded: boolean;
  readonly onToggle: () => void;
  /** Id of the list it shortens. */
  readonly controls?: string | undefined;
  readonly testId: string;
  readonly className?: string | undefined;
}) {
  return (
    <button
      type="button"
      className={join("show-more", className)}
      aria-expanded={expanded}
      aria-controls={controls}
      onClick={onToggle}
      data-testid={testId}
    >
      {expanded ? t("overview.showLess") : t("overview.showAll", { count: total })}
    </button>
  );
}
