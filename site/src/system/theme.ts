// Colours of the WebGL layers, read from the page's CSS tokens, so the scenes follow light, dark and
// the page's theme switch (`data-theme` on <html>, `themechange` event) without a reload.

import type { Group } from "./model";

/** One role group's colours (system.css, role palette): line, rest tint, active fill. */
interface GroupColors {
  readonly line: string;
  readonly wash: string;
  readonly strong: string;
}

export interface Palette {
  readonly surface: string;
  readonly surface2: string;
  readonly side: string;
  readonly line: string;
  readonly lineStrong: string;
  readonly ink: string;
  readonly accent: string;
  readonly brandTeal: string;
  readonly waiting: string;
  readonly tealWash: string;
  readonly waitingWash: string;
  readonly groups: Readonly<Record<Group, GroupColors>>;
  readonly dark: boolean;
}

/** The effective theme: the explicit choice on <html> if any, else the system preference. */
function isDark(): boolean {
  const chosen = document.documentElement.dataset["theme"];
  if (chosen === "dark") return true;
  if (chosen === "light") return false;
  return window.matchMedia("(prefers-color-scheme: dark)").matches;
}

export function palette(): Palette {
  const css = getComputedStyle(document.documentElement);
  const v = (name: string, fallback: string): string =>
    css.getPropertyValue(name).trim() || fallback;
  return {
    surface: v("--surface", "#ffffff"),
    surface2: v("--surface-2", "#f6f6f8"),
    side: v("--sys-side", "#ececf0"),
    line: v("--line", "#e3e3e8"),
    lineStrong: v("--line-strong", "#c4c4cc"),
    ink: v("--ink", "#17171a"),
    accent: v("--accent", "#126b67"),
    brandTeal: v("--brand-teal", "#29aea9"),
    waiting: v("--waiting", "#9a2a9e"),
    tealWash: v("--sys-teal-wash", "#e7f3f2"),
    waitingWash: v("--sys-waiting-wash", "#f6eaf6"),
    groups: {
      owner: group("owner", ["#b45309", "#fdf4e4", "#fbdfae"]),
      forge: group("forge", ["#1d4ed8", "#edf2fd", "#cddbfb"]),
      brain: group("brain", ["#6d28d9", "#f3eefc", "#dccdf8"]),
      workers: group("workers", ["#126b67", "#e9f4f3", "#c2e4e1"]),
    },
    dark: isDark(),
  };
  function group(g: Group, [line, wash, strong]: readonly [string, string, string]): GroupColors {
    return {
      line: v(`--sys-${g}`, line),
      wash: v(`--sys-${g}-wash`, wash),
      strong: v(`--sys-${g}-strong`, strong),
    };
  }
}

/** Calls `cb` whenever the effective theme may have changed. */
export function onTheme(cb: () => void): void {
  // Styles settle after the attribute changes; read the tokens on the next frame.
  const later = (): void => {
    requestAnimationFrame(cb);
  };
  new MutationObserver(later).observe(document.documentElement, {
    attributes: true,
    attributeFilter: ["data-theme"],
  });
  document.addEventListener("themechange", later);
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", later);
}

/** Whether the visitor paused the motion with the system graphic's control. */
export function motionPaused(): boolean {
  return document.documentElement.dataset["motion"] === "paused";
}
