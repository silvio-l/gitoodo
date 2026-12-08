import "./Bar.css";

type BarTone = "waiting" | "handled" | "skeleton";

/**
 * The logo bar at the leading edge of a row. Magenta = waiting (length = age step),
 * teal = handled, grey = skeleton. Always inside the fixed 28 pt bar column.
 */
export function Bar({ tone, step }: { readonly tone: BarTone; readonly step: 1 | 2 | 3 }) {
  return (
    <span className="bar-column" aria-hidden="true">
      <span
        className={`bar bar--${tone} bar--step-${step}${tone === "skeleton" ? " shimmer" : ""}`}
      />
    </span>
  );
}
