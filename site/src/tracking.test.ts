import { describe, expect, it } from "vitest";

import { startTracking, type TrackerWindow } from "./tracking";

interface Fake extends TrackerWindow {
  readonly scripts: { src: string; async: boolean }[];
}

function fakeWindow(hostname: string, pathname: string, cookie = ""): Fake {
  const scripts: { src: string; async: boolean }[] = [];
  return {
    scripts,
    location: { hostname, pathname },
    document: {
      cookie,
      createElement: () => ({ src: "", async: false }),
      head: {
        appendChild: (node: never) => {
          scripts.push(node);
          return node;
        },
      },
    },
  };
}

describe("startTracking", () => {
  it("loads nothing without a site id", () => {
    const win = fakeWindow("gitoodo.com", "/");
    expect(startTracking(win, null)).toBeNull();
    expect(win._paq).toBeUndefined();
    expect(win.scripts).toEqual([]);
  });

  it("loads nothing off the published hosts (local preview, forks)", () => {
    const win = fakeWindow("127.0.0.1", "/");
    expect(startTracking(win, 15)).toBeNull();
    expect(win._paq).toBeUndefined();
    expect(win.scripts).toEqual([]);
  });

  it("loads nothing after Matomo's opt-out", () => {
    const win = fakeWindow("gitoodo.com", "/", "mtm_consent_removed=1700000000");
    expect(startTracking(win, 15)).toBeNull();
    expect(win._paq).toBeUndefined();
    expect(win.scripts).toEqual([]);
  });

  it("queues the canonical commands and appends the external tracker script", () => {
    const win = fakeWindow("gitoodo.com", "/de/");
    const paq = startTracking(win, 15);
    expect(paq).not.toBeNull();
    expect(win._paq).toBe(paq);
    expect(win._paq).toEqual([
      ["disableCookies"],
      ["enableHeartBeatTimer"],
      ["trackPageView"],
      ["enableLinkTracking"],
      ["setTrackerUrl", "https://matomo.silvio-und-maik.de/matomo.php"],
      ["setSiteId", "15"],
    ]);
    expect(win.scripts).toEqual([
      { src: "https://matomo.silvio-und-maik.de/matomo.js", async: true },
    ]);
  });

  it("keeps commands queued before the loader ran", () => {
    const win = fakeWindow("www.gitoodo.com", "/");
    const early: (readonly unknown[])[] = [["trackEvent", "Engagement", "x", "y"]];
    win._paq = early;
    startTracking(win, 15);
    expect(early[0]).toEqual(["trackEvent", "Engagement", "x", "y"]);
    expect(early).toHaveLength(7);
  });
});
