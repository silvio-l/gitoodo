import { MobileError } from "./client";
import type { Platform } from "./platform";
import { forgetCredentials, loadCredentials, pair, webSession } from "./webClient";
import { readOffer } from "./crypto";
import { chime } from "./feedback";

/** The phone page in a browser: the behaviour since #1687. */
export function webPlatform(): Platform {
  return {
    kind: "web",
    notifications: null,
    version: () => Promise.resolve(null),
    openLink(url) {
      window.open(url, "_blank", "noopener");
    },
    feel(feel) {
      // Android browsers vibrate; Safari has no vibration and ignores it.
      const pattern = feel === "success" ? [12, 60, 18] : feel === "tap" ? 8 : [30, 40, 30];
      if (typeof navigator !== "undefined" && "vibrate" in navigator) navigator.vibrate(pattern);
    },
    arrived() {
      // A browser knows nothing of the ring mode; it plays only after a first touch anyway.
      chime();
      if (typeof navigator !== "undefined" && "vibrate" in navigator) navigator.vibrate(15);
    },
    restore() {
      // A fresh pairing code in the address replaces what the browser kept.
      if (readOffer(location.hash) !== null) return Promise.resolve(null);
      const credentials = loadCredentials();
      return Promise.resolve(credentials === null ? null : webSession(credentials));
    },
    async pair(code, name) {
      // The home-screen app has its own storage. A fresh link must belong to this desktop.
      let fragment = code;
      if (!code.startsWith("#")) {
        let url: URL;
        try {
          url = new URL(code);
        } catch {
          throw new MobileError("code");
        }
        if (url.origin !== location.origin) throw new MobileError("code");
        fragment = url.hash;
      }
      const offer = readOffer(fragment);
      if (offer === null) throw new MobileError("code");
      return webSession(await pair(offer, name));
    },
    forget() {
      forgetCredentials();
      return Promise.resolve();
    },
    scan() {
      return Promise.resolve({ kind: "unavailable" });
    },
    cancelScan() {
      return Promise.resolve();
    },
    openSettings() {
      return Promise.resolve();
    },
    badge() {
      // The tab's title carries the count.
    },
  };
}
