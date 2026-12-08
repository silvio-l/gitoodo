// Screen reader mode of the session terminals (#1385). Without it xterm keeps its rows hidden
// from the accessibility tree, so a screen reader or another accessibility client sees no output
// at all. The mode is on while the system reports an assistive technology (polled while a
// terminal is open, and on every window focus) or while the user turned it on in the settings,
// the fallback for clients the system does not announce.

import { assistiveTechActive } from "../../core/api";

/** How often an open terminal asks whether assistive technology started or stopped. */
const POLL_MS = 10_000;

/** Screen reader mode shown: the setting, or an assistive technology the system reports. */
export function screenReaderOn(setting: boolean, assistive: boolean): boolean {
  return setting || assistive;
}

type Listener = (on: boolean) => void;

let setting = false;
let assistive = false;
const listeners = new Set<Listener>();
let poll: ReturnType<typeof setInterval> | null = null;

/** Whether new terminals start in screen reader mode. */
export function terminalScreenReader(): boolean {
  return screenReaderOn(setting, assistive);
}

function update(nextSetting: boolean, nextAssistive: boolean): void {
  const before = terminalScreenReader();
  setting = nextSetting;
  assistive = nextAssistive;
  const after = terminalScreenReader();
  if (after !== before) for (const listener of listeners) listener(after);
}

/** Applies the stored setting (`terminal_screen_reader`, absent = off). */
export function setTerminalScreenReader(on: boolean | undefined): void {
  update(on === true, assistive);
}

/** Asks the system again; a failed question keeps the last answer. */
async function refreshAssistive(): Promise<void> {
  try {
    update(setting, await assistiveTechActive());
  } catch {
    // The terminal keeps its mode; the next poll asks again.
  }
}

function onFocus(): void {
  void refreshAssistive();
}

/**
 * Calls `listener` whenever the mode changes. The first subscriber starts asking the system,
 * the last one to leave stops it.
 */
export function subscribeTerminalScreenReader(listener: Listener): () => void {
  listeners.add(listener);
  if (listeners.size === 1 && typeof window !== "undefined") {
    void refreshAssistive();
    poll = setInterval(onFocus, POLL_MS);
    window.addEventListener("focus", onFocus);
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && typeof window !== "undefined") {
      if (poll !== null) clearInterval(poll);
      poll = null;
      window.removeEventListener("focus", onFocus);
    }
  };
}
