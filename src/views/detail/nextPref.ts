// "Danach nächste Frage öffnen" (#245): one switch for all cards, kept in localStorage so it
// survives app restarts. Off unless the user switched it on.

const KEY = "gitoodo.openNextAfterSend";

export function loadOpenNext(): boolean {
  try {
    return window.localStorage.getItem(KEY) === "1";
  } catch {
    return false;
  }
}

export function saveOpenNext(on: boolean): void {
  try {
    if (on) window.localStorage.setItem(KEY, "1");
    else window.localStorage.removeItem(KEY);
  } catch {
    // Storage blocked: the switch then holds only for this session.
  }
}
