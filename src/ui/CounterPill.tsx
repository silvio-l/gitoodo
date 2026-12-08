import "./CounterPill.css";

/** Largest number shown in full; above it the pill reads "999+" so it fits the narrow rail (#1389). */
const COUNTER_CAP = 999;

export function counterLabel(count: number): string {
  return count > COUNTER_CAP ? `${COUNTER_CAP}+` : String(count);
}

/**
 * Magenta counter pill. `null` renders an empty placeholder pill (first sync: no fake numbers);
 * 0 is neutral because magenta only means "something waits".
 */
export function CounterPill({
  count,
  testId,
}: {
  readonly count: number | null;
  readonly testId?: string;
}) {
  const tone = count === null ? "empty" : count > 0 ? "waiting" : "zero";
  return (
    <span className="counter" data-testid={testId}>
      <span
        className={`counter__pill counter__pill--${tone}${count === null ? " shimmer" : ""}`}
        title={count !== null && count > COUNTER_CAP ? String(count) : undefined}
      >
        {count === null ? "" : counterLabel(count)}
      </span>
    </span>
  );
}
