// The one source of the brand in the app (assets/brand): the mark, the
// empty-tray illustration and the lockup. Colours come from tokens, so the check stays visible in
// dark mode and the letters follow the theme. Every other component renders the brand through
// these components; `brand.test.ts` guards that.

import { BARS, CHECK, LOCKUP_VIEWBOX, LOGO_VIEWBOX, TRAY, WORD_GIT, WORD_OODO } from "./logoPaths";

/** The three parts of the mark, in the coordinates of `LOGO_VIEWBOX` and the lockup's. */
function MarkPaths() {
  return (
    <>
      <path fill="var(--brand-teal)" fillRule="evenodd" d={TRAY} />
      <path fill="var(--color-waiting)" fillRule="evenodd" d={BARS} />
      <path fill="var(--color-check)" fillRule="evenodd" d={CHECK} />
    </>
  );
}

/**
 * Full mark, 24 pt in the header. Decorative: the view title names the screen. `x`/`y` place it
 * inside an illustration's `<svg>` (onboarding art).
 */
export function LogoMark({
  size = 24,
  x,
  y,
}: {
  readonly size?: number;
  readonly x?: number;
  readonly y?: number;
}) {
  return (
    <svg viewBox={LOGO_VIEWBOX} x={x} y={y} width={size} height={size} aria-hidden="true">
      <MarkPaths />
    </svg>
  );
}

/** Empty tray with the check: "nothing waits". 96 pt. */
export function EmptyTray({ size = 96 }: { readonly size?: number }) {
  return (
    <svg viewBox={LOGO_VIEWBOX} width={size} height={size} aria-hidden="true">
      <path fill="var(--brand-teal)" fillRule="evenodd" d={TRAY} />
      <path fill="var(--color-check)" fillRule="evenodd" d={CHECK} />
    </svg>
  );
}

/** Width of the lockup per unit of height (`LOCKUP_VIEWBOX`). */
const LOCKUP_RATIO = 767.3 / 182.9;

/**
 * Mark and wordmark as one picture, exactly as in assets/brand/gitoodo-lockup.svg: one viewBox, so
 * size ratio and gap never drift. `height` is the mark's height in pt. Paths never mirror, so it
 * reads left to right in every writing direction, like the logo files. With `label` it is an image
 * with that name (where the lockup stands for the app), otherwise decorative.
 */
export function Lockup({
  height = 24,
  label,
  className,
}: {
  readonly height?: number;
  readonly label?: string;
  readonly className?: string;
}) {
  const name = label === undefined ? { "aria-hidden": true } : { role: "img", "aria-label": label };
  return (
    <svg
      viewBox={LOCKUP_VIEWBOX}
      height={height}
      width={Math.round(height * LOCKUP_RATIO * 10) / 10}
      className={className === undefined ? "lockup" : `lockup ${className}`}
      focusable="false"
      data-testid="brand-lockup"
      {...name}
    >
      <MarkPaths />
      <path fill="var(--brand-teal)" fillRule="evenodd" d={WORD_GIT} />
      <path fill="var(--color-waiting)" fillRule="evenodd" d={WORD_OODO} />
    </svg>
  );
}
