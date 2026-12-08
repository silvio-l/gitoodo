// Colours shared by live terminals and the worker dashboard tiles.

import type { ITheme } from "@xterm/xterm";

// Terminal applications also emit explicit RGB colours, usually for a dark background.
// Keep the terminal surface dark independently of the surrounding app appearance.
// The worker's host tells agents these colours when they ask (crates/cli/src/terminal_queries.rs,
// kept equal by terminalTheme.test.ts).
const ANSI: ITheme = {
  black: "#242424",
  red: "#e88388",
  green: "#a8cc8c",
  yellow: "#dbbd77",
  blue: "#8aabed",
  magenta: "#d6a0d1",
  cyan: "#7acaca",
  white: "#d4d4d4",
  brightBlack: "#a0a0a0",
  brightRed: "#f29da2",
  brightGreen: "#b9df9b",
  brightYellow: "#eed49a",
  brightBlue: "#adc6ff",
  brightMagenta: "#e6b6e1",
  brightCyan: "#9bdede",
  brightWhite: "#f5f5f5",
};

/** Shared surface and palette for full terminals and dashboard previews. */
export function terminalTheme(host: HTMLElement): ITheme {
  const css = getComputedStyle(host);
  const token = (name: string) => css.getPropertyValue(name).trim();
  return {
    ...ANSI,
    background: token("--color-terminal-bg"),
    foreground: token("--color-terminal-text"),
    cursor: "#7acaca",
    cursorAccent: token("--color-terminal-bg"),
    selectionBackground: "#3c5068",
    scrollbarSliderBackground: "rgb(255 255 255 / 18%)",
    scrollbarSliderHoverBackground: "rgb(255 255 255 / 28%)",
    scrollbarSliderActiveBackground: "rgb(255 255 255 / 38%)",
  };
}

/** Calls `repaint` whenever the appearance changes; returns the cleanup. */
export function watchTheme(repaint: () => void): () => void {
  const themeWatch = new MutationObserver(repaint);
  themeWatch.observe(document.documentElement, { attributeFilter: ["data-theme"] });
  const darkQuery = window.matchMedia("(prefers-color-scheme: dark)");
  darkQuery.addEventListener("change", repaint);
  return () => {
    themeWatch.disconnect();
    darkQuery.removeEventListener("change", repaint);
  };
}

/**
 * The terminal font: the mono token's stack, the system's monospaced fonts of each platform, then
 * fonts for the symbols and emoji the agents draw (spinners, check marks, arrows), so none of them
 * falls back to a proportional font that breaks the grid or shows as an empty box.
 */
export const TERMINAL_FONT = [
  "ui-monospace",
  '"SF Mono"',
  "Menlo",
  '"Cascadia Mono"',
  "Consolas",
  '"DejaVu Sans Mono"',
  '"Liberation Mono"',
  '"Noto Sans Mono"',
  '"Apple Symbols"',
  '"Segoe UI Symbol"',
  '"Noto Sans Symbols 2"',
  '"Apple Color Emoji"',
  '"Segoe UI Emoji"',
  '"Noto Color Emoji"',
  "monospace",
].join(", ");
