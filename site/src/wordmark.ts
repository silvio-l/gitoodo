// The one source of the Gitoodo wordmark (Wortbildmarke: picture mark plus the lettering "Git" in
// teal and "oodo" in magenta) on the site. Every place that shows the brand as a logo renders it
// through `wordmark()`: the header, the footer, the docs and privacy pages and the system graphic.
// Path data comes from src/ui/logoPaths.ts (assets/brand/gitoodo-lockup.svg); colours from the
// classes in site.css, so both themes follow the tokens. Rules: DESIGN.md, "Brand".
// site/src/brand.test.ts fails when a page shows the mark without the lettering, or the mark next
// to the name as live text.

import { BARS, CHECK, LOCKUP_VIEWBOX, TRAY, WORD_GIT, WORD_OODO } from "../../src/ui/logoPaths";

/** Width of the wordmark per unit of height (`LOCKUP_VIEWBOX`). */
export const WORDMARK_RATIO = 767.3 / 182.9;

/** The brand's name: the accessible name of every wordmark that stands alone. */
export const BRAND_NAME = "Gitoodo";

interface WordmarkOptions {
  /** Class of the `<svg>`; it sets the height (CSS) unless `height` is given. */
  readonly className: string;
  /** With a name it is an image named so; without, decorative (the surrounding control names it). */
  readonly label?: string;
  /** Position and height inside a parent `<svg>` (user units); the width follows the ratio. */
  readonly x?: number;
  readonly y?: number;
  readonly height?: number;
}

const n2 = (v: number): string => String(Math.round(v * 100) / 100);

/**
 * The full wordmark as one `<svg>`: mark and lettering in the master file's coordinates, so their
 * proportions and the gap between them never drift. Never mirrored, also in RTL pages.
 */
export function wordmark(o: WordmarkOptions): string {
  const name =
    o.label === undefined ? ' aria-hidden="true"' : ` role="img" aria-label="${o.label}"`;
  const title = o.label === undefined ? "" : `<title>${o.label}</title>`;
  const place =
    o.height === undefined
      ? ""
      : ` x="${n2(o.x ?? 0)}" y="${n2(o.y ?? 0)}" width="${n2(o.height * WORDMARK_RATIO)}" height="${n2(o.height)}"`;
  return `<svg class="${o.className}" data-brand="wordmark"${place} viewBox="${LOCKUP_VIEWBOX}" focusable="false"${name}>${title}<path class="logo__tray" fill-rule="evenodd" d="${TRAY}"/><path class="logo__bars" fill-rule="evenodd" d="${BARS}"/><path class="logo__check" fill-rule="evenodd" d="${CHECK}"/><path class="word__git" fill-rule="evenodd" d="${WORD_GIT}"/><path class="word__oodo" fill-rule="evenodd" d="${WORD_OODO}"/></svg>`;
}
