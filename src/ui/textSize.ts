// Text size (#1079, WCAG 1.4.4): the setting `text_size` under Appearance and Cmd/Ctrl+= / - / 0
// step through the same values. The Rust shell zooms every window's page by it when the app
// starts and on every save (`apply_text_size` in src-tauri/src/commands.rs): a page zoom, so
// spacing and widths grow with the text and the layout reflows instead of scrolling sideways.
// The keys act on every page, the onboarding included; outside the shell (browser demo) they
// stay the browser's own zoom.

import { getSettings, saveSettings } from "../core/api";
import type { Settings } from "../core/types";
import { insideTauri } from "../platform/tauri";
import { matchShortcut, type KeyInput } from "./shortcuts";

/** Steps in percent; `TEXT_SIZES` in crates/core/src/store/settings.rs. The first is the default. */
export const TEXT_SIZES: readonly number[] = [100, 110, 125, 150, 175, 200];

export const DEFAULT_TEXT_SIZE = 100;

/** The stored size; absent in older settings files (= 100). */
export function textSizeOf(settings: Pick<Settings, "text_size">): number {
  return settings.text_size ?? DEFAULT_TEXT_SIZE;
}

/**
 * The size after one step: `1` the next larger step, `-1` the next smaller one, `0` back to the
 * default. A value between two steps (set by hand in the file) moves to the neighbouring step.
 */
export function stepTextSize(current: number, direction: 1 | -1 | 0): number {
  if (direction === 0) return DEFAULT_TEXT_SIZE;
  if (direction === 1) return TEXT_SIZES.find((size) => size > current) ?? current;
  return [...TEXT_SIZES].reverse().find((size) => size < current) ?? current;
}

const DIRECTION = { "text.larger": 1, "text.smaller": -1, "text.reset": 0 } as const;

/** The step `event` asks for, or `null` when it presses none of the text size keys. */
export function textSizeKey(event: KeyInput, mac: boolean): 1 | -1 | 0 | null {
  const id = matchShortcut(event, "textSize", { mac, typing: true });
  return id === null ? null : DIRECTION[id];
}

const listeners = new Set<(settings: Settings) => void>();

/** Calls `listener` with the saved settings after a key changed the size; returns the unsubscribe. */
export function onTextSizeKey(listener: (settings: Settings) => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

// Keys pressed quickly one after another step from the size the previous press saved.
let queue: Promise<unknown> = Promise.resolve();

function step(direction: 1 | -1 | 0): void {
  queue = queue
    .then(async () => {
      const settings = await getSettings();
      const next = stepTextSize(textSizeOf(settings), direction);
      if (next === textSizeOf(settings)) return;
      const saved = await saveSettings({ ...settings, text_size: next });
      for (const listener of listeners) listener(saved);
    })
    .catch(() => undefined);
}

/** Binds the keys once for the whole page; only inside the shell, which applies the zoom. */
export function installTextSizeKeys(mac: boolean): void {
  if (!insideTauri()) return;
  window.addEventListener("keydown", (event) => {
    if (event.defaultPrevented) return;
    const direction = textSizeKey(event, mac);
    if (direction === null) return;
    // Also in text fields: none of these chords types a character.
    event.preventDefault();
    step(direction);
  });
}
