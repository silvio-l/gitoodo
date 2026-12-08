// Browser side of the landing page analytics (decisions and names: analytics.ts). Loads the
// Matomo tracker as an external script with the canonical queue, then sends the interaction
// events and the Core Web Vitals. Everything is a no-op without a site id, off the published
// hosts, or after Matomo's opt-out (first-party cookie mtm_consent_removed); every event goes
// through window._paq, so the tracker's own opt-out check applies to all of them as well.

import { onCLS, onFCP, onINP, onLCP, onTTFB, type Metric } from "web-vitals";

import {
  ACTIONS,
  CATEGORY,
  CONTACT_KINDS,
  CONTACT_SENT_EVENT,
  clickEvents,
  contactEvent,
  hasOptedOut,
  isAnalyticsEnabled,
  isTrackedLocation,
  loaderQueue,
  sectionEvent,
  trackerScript,
  vitalEvent,
} from "./analytics";

export interface Paq {
  push: (command: readonly unknown[]) => unknown;
}

/** The parts of window the loader touches, so tests can pass a plain object. */
export interface TrackerWindow {
  _paq?: Paq;
  readonly location: { readonly hostname: string; readonly pathname: string };
  readonly document: {
    readonly cookie: string;
    createElement: (tag: "script") => { src: string; async: boolean };
    readonly head: { appendChild: (node: never) => unknown };
  };
}

/**
 * Queues the canonical commands and appends the tracker script. Returns the queue, or null when
 * nothing may be tracked: no site id, not one of the published hosts, or opted out.
 */
export function startTracking(win: TrackerWindow, siteId: number | null): Paq | null {
  if (!isAnalyticsEnabled(siteId)) return null;
  if (!isTrackedLocation(win.location.hostname, win.location.pathname)) return null;
  if (hasOptedOut(win.document.cookie)) return null;
  const paq: Paq = win._paq ?? ([] as (readonly unknown[])[]);
  win._paq = paq;
  for (const command of loaderQueue(siteId)) paq.push(command);
  const script = win.document.createElement("script");
  script.src = trackerScript();
  script.async = true;
  win.document.head.appendChild(script as never);
  return paq;
}

/**
 * Clicks on links and buttons: CTA (with position, system and release state), download, support,
 * language, outbound documents, and starting the hero video by hand.
 */
function trackClicks(paq: Paq): void {
  const body = document.body;
  document.addEventListener(
    "click",
    (event) => {
      const target = event.target instanceof Element ? event.target : null;
      const toggle = target?.closest<HTMLElement>("[data-video-toggle]") ?? null;
      if (toggle !== null) {
        // Capture phase: the state is still the one before this click.
        const figure = toggle.closest<HTMLElement>("[data-video]");
        if (figure?.dataset["state"] !== "playing") {
          paq.push(["trackEvent", CATEGORY, ACTIONS.video, "hero"]);
        }
        return;
      }
      const el = target?.closest<HTMLElement>("a[href], button[data-track]") ?? null;
      if (el === null) return;
      for (const e of clickEvents({
        kind: el.dataset["track"],
        name: el.dataset["trackName"],
        href: el instanceof HTMLAnchorElement ? el.href : undefined,
        lang: body.dataset["lang"] ?? "en",
        os: body.dataset["os"] ?? "other",
        release: body.dataset["release"] ?? "unknown",
      })) {
        paq.push(e);
      }
    },
    { capture: true },
  );
}

/** Opening a FAQ question, named by its number. */
function trackFaq(paq: Paq): void {
  document.querySelectorAll<HTMLDetailsElement>("details.faq__item").forEach((item, i) => {
    item.addEventListener("toggle", () => {
      if (item.open) paq.push(["trackEvent", CATEGORY, ACTIONS.faq, String(i + 1)]);
    });
  });
}

/** Each top-level section of the page once when a tenth of it is in view. */
function trackSections(paq: Paq): void {
  if (!("IntersectionObserver" in window)) return;
  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        const el = entry.target as HTMLElement;
        observer.unobserve(el);
        paq.push(sectionEvent((el.dataset["testid"] ?? "").replace(/^landing-/, "")));
      }
    },
    { threshold: 0.1 },
  );
  for (const section of document.querySelectorAll<HTMLElement>("main > section[data-testid]")) {
    observer.observe(section);
  }
}

/**
 * A contact message the relay accepted (contactWidget.ts), by its kind only. The pre-launch
 * conversion: "Notify me at launch" counts when the form was sent, not when it was opened.
 */
function trackContact(paq: Paq): void {
  document.addEventListener(CONTACT_SENT_EVENT, (event) => {
    const detail: unknown = event instanceof CustomEvent ? event.detail : null;
    const kind = CONTACT_KINDS.find((k) => k === detail);
    if (kind !== undefined) paq.push(contactEvent(kind));
  });
}

/** The five Core Web Vitals of real visits, like the other sites. */
function trackVitals(paq: Paq): void {
  const report = (metric: Metric): void => {
    paq.push(vitalEvent(metric));
  };
  onLCP(report);
  onINP(report);
  onCLS(report);
  onFCP(report);
  onTTFB(report);
}

/** Starts analytics for this page; does nothing without a site id, off the hosts or opted out. */
export function analytics(siteId: number | null): void {
  const paq = startTracking(window, siteId);
  if (paq === null) return;
  trackClicks(paq);
  trackFaq(paq);
  trackSections(paq);
  trackContact(paq);
  trackVitals(paq);
}
