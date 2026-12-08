import { describe, expect, it } from "vitest";

import {
  ACTIONS,
  CATEGORY,
  MATOMO_URL,
  clickEvents,
  contactEvent,
  contactKind,
  ctaName,
  hasOptedOut,
  installerOs,
  isAnalyticsEnabled,
  isTrackedLocation,
  linkTarget,
  loaderQueue,
  optOutScript,
  redirectTarget,
  sectionEvent,
  trackerScript,
  vitalEvent,
  type Clicked,
} from "./analytics";

const click = (c: Partial<Clicked>): Clicked => ({
  kind: undefined,
  name: undefined,
  href: undefined,
  lang: "de",
  os: "mac",
  release: "yes",
  ...c,
});

describe("Matomo configuration", () => {
  it("uses the team's central instance", () => {
    expect(MATOMO_URL).toBe("https://matomo.silvio-und-maik.de/");
    expect(trackerScript()).toBe("https://matomo.silvio-und-maik.de/matomo.js");
  });

  it("is disabled without a site id", () => {
    expect(isAnalyticsEnabled(null)).toBe(false);
    expect(isAnalyticsEnabled(undefined)).toBe(false);
    expect(isAnalyticsEnabled(0)).toBe(false);
    expect(isAnalyticsEnabled(15)).toBe(true);
  });

  it("tracks only the published hosts and path", () => {
    expect(isTrackedLocation("gitoodo.com", "/")).toBe(true);
    expect(isTrackedLocation("gitoodo.com", "/de/privacy/")).toBe(true);
    expect(isTrackedLocation("www.gitoodo.com", "/es/")).toBe(true);
    // The former Pages address only redirects to the custom domain; it never counts.
    expect(isTrackedLocation("silvio-l.github.io", "/gitoodo/")).toBe(false);
    expect(isTrackedLocation("gitoodo.app", "/")).toBe(false);
    expect(isTrackedLocation("127.0.0.1", "/gitoodo/")).toBe(false);
    expect(isTrackedLocation("someone.github.io", "/gitoodo/")).toBe(false);
  });

  it("recognises Matomo's opt-out cookie", () => {
    expect(hasOptedOut("")).toBe(false);
    expect(hasOptedOut("gitoodo=1")).toBe(false);
    expect(hasOptedOut("a=1; mtm_consent_removed=1700000000")).toBe(true);
  });
});

describe("canonical loader queue (the Matomo tracking standard)", () => {
  const queue = loaderQueue(15);

  it("keeps the standard's order and sets endpoint and site id", () => {
    expect(queue).toEqual([
      ["disableCookies"],
      ["enableHeartBeatTimer"],
      ["trackPageView"],
      ["enableLinkTracking"],
      ["setTrackerUrl", "https://matomo.silvio-und-maik.de/matomo.php"],
      ["setSiteId", "15"],
    ]);
  });

  it("normalises a base URL without trailing slash", () => {
    expect(loaderQueue(3, "https://m.example")[4]).toEqual([
      "setTrackerUrl",
      "https://m.example/matomo.php",
    ]);
  });

  it("never emits setAnonymizeIp (invalid method, stops the whole queue)", () => {
    expect(queue.flat()).not.toContain("setAnonymizeIp");
  });

  it("does not honour Do Not Track, like every site of the instance (opt-out instead)", () => {
    expect(queue.flat()).not.toContain("setDoNotTrack");
  });

  it("sets no cookies", () => {
    const names = queue.map((c) => c[0]);
    expect(names).toContain("disableCookies");
    expect(names.join()).not.toMatch(/setCookieDomain|setSiteCookie|rememberCookieConsentGiven/);
  });
});

describe("opt-out embed", () => {
  it("uses Matomo's opt-out script in the page language", () => {
    const url = new URL(optOutScript("de", "matomo-opt-out"));
    expect(url.origin).toBe("https://matomo.silvio-und-maik.de");
    expect(url.searchParams.get("action")).toBe("optOutJS");
    expect(url.searchParams.get("divId")).toBe("matomo-opt-out");
    expect(url.searchParams.get("language")).toBe("de");
    expect(url.searchParams.get("showIntro")).toBe("1");
  });

  it("maps Simplified Chinese to Matomo's code", () => {
    expect(new URL(optOutScript("zh-Hans", "x")).searchParams.get("language")).toBe("zh-cn");
  });
});

describe("click events", () => {
  it("names a CTA by position, role, system and release state", () => {
    expect(
      clickEvents(click({ kind: "cta", name: "hero:compare", href: "https://x/#compare" })),
    ).toEqual([["trackEvent", CATEGORY, ACTIONS.cta, "hero:compare (mac, release)"]]);
    expect(ctaName("final:primary", "windows", "no")).toBe("final:primary (windows, no-release)");
    expect(ctaName("builds:primary", "other", "unknown")).toBe("builds:primary (other, release?)");
  });

  it("counts an installer CTA as CTA and as download per system and channel", () => {
    const events = clickEvents(
      click({
        kind: "cta",
        name: "hero:primary",
        href: "https://github.com/silvio-l/gitoodo/releases/download/v1/Gitoodo_universal.dmg",
      }),
    );
    expect(events).toEqual([
      ["trackEvent", "Engagement", "CTA geklickt", "hero:primary (mac, release)"],
      ["trackEvent", "Engagement", "Download gestartet", "mac/direct"],
    ]);
    expect(installerOs("https://x/Gitoodo_1.0_x64-setup.exe")).toBe("windows");
    expect(installerOs("https://x/Gitoodo.msi?x=1")).toBe("windows");
    expect(installerOs("https://x/Gitoodo-1.0.0-windows-x64.msix")).toBe("windows");
    expect(installerOs("https://x/latest/download/Gitoodo.appinstaller")).toBe("windows");
  });

  it("counts copying the install command as CTA and as a download through the terminal", () => {
    expect(clickEvents(click({ kind: "install", name: "hero:windows" }))).toEqual([
      ["trackEvent", "Engagement", "CTA geklickt", "hero:copy-windows (mac, release)"],
      ["trackEvent", "Engagement", "Download gestartet", "windows/terminal"],
    ]);
    expect(clickEvents(click({ kind: "install", name: "nonsense" }))).toEqual([]);
  });

  it("sends the Sponsor goal event for support links", () => {
    expect(
      clickEvents(click({ kind: "support", name: "kofi", href: "https://ko-fi.com/silviol" })),
    ).toEqual([["trackEvent", "Engagement", "Unterstützen geklickt", "kofi"]]);
  });

  it("records a language switch from and to, but not the current language", () => {
    expect(clickEvents(click({ kind: "language", name: "es", href: "https://x/es/" }))).toEqual([
      ["trackEvent", "Engagement", "Sprache gewechselt", "de>es"],
    ]);
    expect(clickEvents(click({ kind: "language", name: "de", href: "https://x/de/" }))).toEqual([]);
  });

  it("classifies outbound links to the repository and its documents", () => {
    const repo = "https://github.com/silvio-l/gitoodo";
    expect(linkTarget(repo)).toBe("github");
    expect(linkTarget(`${repo}/blob/main/docs/question-format.md`)).toBe("spec");
    expect(linkTarget(`${repo}/blob/main/skill/gitoodo-questions/SKILL.md`)).toBe("skill");
    expect(linkTarget(`${repo}/blob/main/docs/privacy.md`)).toBe("app-privacy");
    expect(linkTarget("https://forgejo.org/docs/latest/")).toBe("forge-docs");
    expect(linkTarget("https://example.com/")).toBeNull();
    expect(linkTarget("mailto:x@example.com")).toBeNull();
    expect(clickEvents(click({ href: repo }))).toEqual([
      ["trackEvent", "Engagement", "Link geöffnet", "github"],
    ]);
  });

  it("sends nothing for a plain internal link", () => {
    expect(clickEvents(click({ href: "https://gitoodo.com/#faq" }))).toEqual([]);
  });
});

describe("other events", () => {
  it("names a seen section", () => {
    expect(sectionEvent("faq")).toEqual(["trackEvent", "Engagement", "Abschnitt gesehen", "faq"]);
  });

  it("reports Core Web Vitals like the other sites, CLS scaled to an integer", () => {
    expect(vitalEvent({ name: "LCP", value: 1234.6, rating: "good" })).toEqual([
      "trackEvent",
      "Core Web Vitals",
      "LCP",
      "good",
      1235,
    ]);
    expect(vitalEvent({ name: "CLS", value: 0.0421, rating: "good" })[4]).toBe(42);
  });
});

describe("root redirect", () => {
  it("keeps campaign parameters and the fragment", () => {
    expect(redirectTarget("de", "?utm_campaign=x_social_y&mtm_kwd=de", "#faq")).toBe(
      "de/?utm_campaign=x_social_y&mtm_kwd=de#faq",
    );
    expect(redirectTarget("es", "", "")).toBe("es/");
  });
});

describe("contact sent", () => {
  const notice = "Please let me know when Gitoodo is released.";

  it("counts the launch notice as notify, even with a line added", () => {
    expect(contactKind({ category: "other", message: notice, notice })).toBe("notify");
    expect(contactKind({ category: "other", message: `${notice}\nThanks!`, notice })).toBe(
      "notify",
    );
  });

  it("uses the picked category otherwise; no category is the catch-all", () => {
    expect(contactKind({ category: "idea", message: "Rewritten", notice })).toBe("idea");
    expect(contactKind({ category: "problem", message: "x", notice: null })).toBe("problem");
    expect(contactKind({ category: null, message: "x", notice: null })).toBe("other");
    expect(contactKind({ category: "notify", message: "x", notice: null })).toBe("other");
  });

  it("sends the kind only, never text or address", () => {
    expect(ACTIONS.contact).toBe("Kontakt gesendet");
    expect(contactEvent("notify")).toEqual(["trackEvent", CATEGORY, "Kontakt gesendet", "notify"]);
  });
});
