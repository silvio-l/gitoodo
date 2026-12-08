import "./NeedsYouMark.css";

/**
 * The one mark for "needs you" (#919): a magenta disc with "?". The header, the status page, the
 * sidebar and the repository list all show this shape, never a plain dot. Decorative: the text
 * next to it (or the row's label) says "needs you".
 */
export function NeedsYouMark({
  size = 12,
  testId,
}: {
  readonly size?: number;
  readonly testId?: string;
}) {
  return (
    <svg
      className="needs-you-mark"
      viewBox="0 0 12 12"
      width={size}
      height={size}
      aria-hidden="true"
      focusable="false"
      data-testid={testId}
    >
      <circle cx="6" cy="6" r="6" className="needs-you-mark__fill" />
      <path d="M4.4 4.6a1.6 1.6 0 1 1 2.3 1.4c-.5.3-.7.6-.7 1.1" className="needs-you-mark__on" />
      <circle cx="6" cy="9.2" r=".8" className="needs-you-mark__dot" />
    </svg>
  );
}
