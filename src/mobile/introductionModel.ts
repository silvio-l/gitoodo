const INTRODUCTION_KEY = "gitoodo.mobile.introductionSeen";

/** A restored pairing or a saved notification choice also identifies an older installation. */
export function shouldShowIntroduction(
  native: boolean,
  paired: boolean,
  hasNotificationChoice: boolean,
  browser: { readonly localStorage: Pick<Storage, "getItem"> },
): boolean {
  if (!native || paired || hasNotificationChoice) return false;
  try {
    return browser.localStorage.getItem(INTRODUCTION_KEY) === null;
  } catch {
    return true;
  }
}

export function rememberIntroduction(browser: {
  readonly localStorage: Pick<Storage, "setItem">;
}): void {
  try {
    browser.localStorage.setItem(INTRODUCTION_KEY, "1");
  } catch {
    // The guide and pairing are still usable when the webview cannot persist preferences.
  }
}
