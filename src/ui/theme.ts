// Appearance: light, dark or following the system, plus accent colour and high contrast (#489).
//
// In the app the Rust shell sets the native window theme from settings.json before the hidden
// window is first shown (and again on every save), so `prefers-color-scheme` inside the webview
// already matches the choice at the first paint; tokens.css follows that media query as long as
// <html> carries no `data-theme`. This module additionally pins `data-theme` to the resolved
// value so the switch is instant and also works without the shell (dev server, tests).
// Accent and contrast exist only in the webview: `data-accent` and `data-contrast` on <html>
// select the matching token blocks in tokens.css. High contrast is on when the setting asks for it
// or the system does ("Increase contrast" on macOS, `prefers-contrast: more`; #1161), and follows
// a change of the system setting while the app runs. Reduced motion works the same way (#1387):
// `data-motion="reduce"` on <html> while the setting or the system ("Reduce motion",
// `prefers-reduced-motion: reduce`) asks for it; tokens.css then stops every animation and
// transition and swaps the moving marks for their still forms.

import type { Settings, ThemeChoice } from "../core/types";

export type AccentChoice = NonNullable<Settings["accent"]>;

/** Offered accents in display order; the first is the default (brand teal). */
export const ACCENTS: readonly AccentChoice[] = [
  "teal",
  "blue",
  "violet",
  "green",
  "orange",
  "graphite",
];

export type ResolvedTheme = "light" | "dark";

const DARK_QUERY = "(prefers-color-scheme: dark)";
const CONTRAST_QUERY = "(prefers-contrast: more)";
const MOTION_QUERY = "(prefers-reduced-motion: reduce)";

/** Theme actually shown for a choice; `system` follows the OS appearance. */
export function resolveTheme(choice: ThemeChoice, systemDark: boolean): ResolvedTheme {
  if (choice === "system") return systemDark ? "dark" : "light";
  return choice;
}

function mediaQuery(query: string): MediaQueryList | null {
  return typeof window === "undefined" || typeof window.matchMedia !== "function"
    ? null
    : window.matchMedia(query);
}

function darkQuery(): MediaQueryList | null {
  return mediaQuery(DARK_QUERY);
}

/** High contrast shown: the setting, or the system's increased contrast. */
export function resolveContrast(setting: boolean, systemMore: boolean): boolean {
  return setting || systemMore;
}

let contrastSetting = false;
let contrastWatch: MediaQueryList | null = null;

function paintContrast(): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement.dataset;
  if (resolveContrast(contrastSetting, contrastWatch?.matches ?? false)) root["contrast"] = "more";
  else delete root["contrast"];
}

/** Motion reduced: the setting, or the system's reduced motion. */
export function resolveReduceMotion(setting: boolean, systemReduce: boolean): boolean {
  return setting || systemReduce;
}

let motionSetting = false;
let motionWatch: MediaQueryList | null = null;

function paintMotion(): void {
  if (typeof document === "undefined") return;
  const root = document.documentElement.dataset;
  if (resolveReduceMotion(motionSetting, motionWatch?.matches ?? false)) root["motion"] = "reduce";
  else delete root["motion"];
}

let current: ThemeChoice = "system";
let watching: MediaQueryList | null = null;

function paint(): void {
  if (typeof document === "undefined") return;
  const resolved = resolveTheme(current, darkQuery()?.matches ?? false);
  document.documentElement.dataset["theme"] = resolved;
}

function onSystemChange(): void {
  if (current === "system") paint();
}

/** Applies the appearance right away; `system` keeps following OS changes. */
function setTheme(choice: ThemeChoice): void {
  current = choice;
  if (watching === null) {
    watching = darkQuery();
    watching?.addEventListener("change", onSystemChange);
  }
  paint();
}

/** Applies theme, accent, contrast and motion of the stored settings right away. */
export function setAppearance(
  settings: Pick<Settings, "theme" | "accent" | "high_contrast" | "reduce_motion">,
): void {
  setTheme(settings.theme);
  if (typeof document === "undefined") return;
  const root = document.documentElement.dataset;
  const accent = settings.accent ?? "teal";
  if (accent === "teal") delete root["accent"];
  else root["accent"] = accent;
  contrastSetting = settings.high_contrast === true;
  if (contrastWatch === null) {
    contrastWatch = mediaQuery(CONTRAST_QUERY);
    contrastWatch?.addEventListener("change", paintContrast);
  }
  paintContrast();
  motionSetting = settings.reduce_motion === true;
  if (motionWatch === null) {
    motionWatch = mediaQuery(MOTION_QUERY);
    motionWatch?.addEventListener("change", paintMotion);
  }
  paintMotion();
}
