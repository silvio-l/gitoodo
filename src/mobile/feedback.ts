// What the phone plays when something worked (#1885): the Gitoodo chime (scripts/mobile-chime.py,
// the same sound as the app's notifications) at a quiet volume. A phone on silent, or a browser
// that allows sound only after a touch, stays quiet; nothing waits for it.

const CHIME = new URL("./chime.m4a", import.meta.url).href;

export function chime(): void {
  try {
    const audio = new Audio(CHIME);
    audio.volume = 0.6;
    audio.play().catch(() => undefined);
  } catch {
    // No audio in this webview: the haptics and the screen say it.
  }
}

// The setting "Sound for new questions" (#2113): on unless turned off, kept on this phone.
const SOUND_KEY = "gitoodo.mobile.sound";

export function readArrivalSound(): boolean {
  try {
    return localStorage.getItem(SOUND_KEY) !== "off";
  } catch {
    return true;
  }
}

export function keepArrivalSound(on: boolean): void {
  try {
    if (on) localStorage.removeItem(SOUND_KEY);
    else localStorage.setItem(SOUND_KEY, "off");
  } catch {
    // Not kept: the next start has the sound on again.
  }
}
