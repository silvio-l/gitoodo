// Web analytics of the landing page: the team's self-hosted Matomo, cookieless, the same way as on
// the team's other websites (the canonical Matomo snippet).
// Pure decisions and the event names live here, shared by render.ts (build) and tracking.ts
// (browser), and covered by analytics.test.ts.
//
// - No cookies (`disableCookies`); IP anonymisation (2 bytes) and raw-data deletion are configured
//   on the server. No consent banner is needed (§ 25 TDDDG); the right to object is the Matomo
//   opt-out on the privacy page.
// - Do Not Track is deliberately not honoured, as on every site of the instance: the instance has
//   DNT honouring off, and the privacy texts name the opt-out as the way to object. Turning it on
//   here alone would contradict those texts.
// - Only documented tracker methods go into the queue: an unknown one (e.g. setAnonymizeIp) makes
//   the tracker throw and drops every later command, so not even the page view is sent.

/** Central Matomo instance of all projects (Netcup, Germany). */
export const MATOMO_URL = "https://matomo.silvio-und-maik.de/";

/**
 * Matomo site id of the "Gitoodo Website" measurable (created 2026-11-16). Null embeds no tracker at all.
 */
export const MATOMO_SITE_ID: number | null = 16;

/**
 * Hosts (and path prefix) the site is published under (SITE_URL in src/question/specUrl.ts); any
 * other host never sends a hit. GitHub Pages redirects www and the former Pages address to the apex.
 */
const TRACKED: readonly { readonly host: string; readonly path: string }[] = [
  { host: "gitoodo.com", path: "/" },
  { host: "www.gitoodo.com", path: "/" },
];

/** True when a site id is set; without one the build renders no tracker and no data attribute. */
export function isAnalyticsEnabled(siteId: number | null | undefined): siteId is number {
  return typeof siteId === "number" && Number.isInteger(siteId) && siteId > 0;
}

/**
 * True on the published hosts only. A local preview or a fork's Pages copy of the same build must
 * not send hits into the real data.
 */
export function isTrackedLocation(hostname: string, pathname: string): boolean {
  return TRACKED.some((t) => t.host === hostname && pathname.startsWith(t.path));
}

/**
 * True when the visitor used Matomo's opt-out: it leaves the first-party cookie
 * mtm_consent_removed. The page then does not even load the tracker script.
 */
export function hasOptedOut(cookie: string): boolean {
  return cookie.split(";").some((part) => part.trim().startsWith("mtm_consent_removed="));
}

export type PaqCommand = readonly [string, ...(string | number)[]];

/** The canonical queue of the tracking standard, in its order, for one site id. */
export function loaderQueue(siteId: number, matomoUrl: string = MATOMO_URL): PaqCommand[] {
  const base = matomoUrl.endsWith("/") ? matomoUrl : `${matomoUrl}/`;
  return [
    ["disableCookies"],
    ["enableHeartBeatTimer"],
    ["trackPageView"],
    ["enableLinkTracking"],
    ["setTrackerUrl", `${base}matomo.php`],
    ["setSiteId", String(siteId)],
  ];
}

/** Address of the tracker script for a Matomo base URL. */
export function trackerScript(matomoUrl: string = MATOMO_URL): string {
  const base = matomoUrl.endsWith("/") ? matomoUrl : `${matomoUrl}/`;
  return `${base}matomo.js`;
}

/**
 * Matomo language of the opt-out for a site language (Matomo calls Simplified Chinese "zh-cn").
 */
function optOutLanguage(lang: string): string {
  return lang === "zh-Hans" ? "zh-cn" : lang;
}

/** Address of Matomo's opt-out script, rendered into the given element id. */
export function optOutScript(lang: string, divId: string, matomoUrl: string = MATOMO_URL): string {
  const base = matomoUrl.endsWith("/") ? matomoUrl : `${matomoUrl}/`;
  const params = new URLSearchParams({
    module: "CoreAdminHome",
    action: "optOutJS",
    divId,
    language: optOutLanguage(lang),
    showIntro: "1",
  });
  return `${base}index.php?${params.toString()}`;
}

/** Category of every interaction event (the convention of the other sites). */
export const CATEGORY = "Engagement";

/**
 * Event actions. Matomo goals match some exactly (Download, Sponsor, Contact) or by outlink
 * (GitHub), so renaming one breaks its goal: change the goal on the server in the same step.
 */
export const ACTIONS = {
  download: "Download gestartet",
  contact: "Kontakt gesendet",
  support: "Unterstützen geklickt",
  cta: "CTA geklickt",
  link: "Link geöffnet",
  language: "Sprache gewechselt",
  section: "Abschnitt gesehen",
  faq: "FAQ geöffnet",
  video: "Video abgespielt",
} as const;

export type TrackEvent = readonly [
  "trackEvent",
  category: string,
  action: string,
  name: string,
  ...value: number[],
];

const REPO_PATH = "github.com/silvio-l/gitoodo";

/**
 * Target of an outbound link by its address: the repository and its documents, a forge's docs.
 * Null for anything else (Matomo still records it as an outlink).
 */
export function linkTarget(href: string): string | null {
  let url: URL;
  try {
    url = new URL(href);
  } catch {
    return null;
  }
  const where = `${url.hostname}${url.pathname}`;
  if (where.startsWith(REPO_PATH)) {
    const path = where.slice(REPO_PATH.length);
    if (path.endsWith("/docs/question-format.md")) return "spec";
    if (path.includes("/skill/")) return "skill";
    if (path.endsWith("/docs/privacy.md")) return "app-privacy";
    if (path.endsWith("/LICENSE")) return "license";
    if (path.startsWith("/releases")) return "releases";
    return "github";
  }
  if (/^(forgejo\.org|docs\.gitea\.com|docs\.github\.com|codeberg\.org)$/.test(url.hostname)) {
    return "forge-docs";
  }
  return null;
}

/** Desktop system of an installer address, or null when it is not an installer. */
export function installerOs(href: string): "mac" | "windows" | null {
  const name = href.toLowerCase().split(/[?#]/)[0] ?? "";
  if (name.endsWith(".dmg")) return "mac";
  if (/\.(?:exe|msix?|appinstaller)$/.test(name)) return "windows";
  return null;
}

/** What the click handler knows about a clicked link or button. */
export interface Clicked {
  /** Value of data-track: "cta", "install", "support" or "language"; absent for plain links. */
  readonly kind: string | undefined;
  /** Value of data-track-name, e.g. "hero:mac" or "kofi"; for "install" position and system. */
  readonly name: string | undefined;
  /** Resolved href of a link; absent for buttons. */
  readonly href: string | undefined;
  /** Language of the current page (body data-lang). */
  readonly lang: string;
  /** Detected desktop system of the visitor (body data-os): mac, windows or other. */
  readonly os: string;
  /** Whether a release with installers exists (body data-release): yes, no or unknown. */
  readonly release: string;
}

/**
 * Name of a CTA event: position and role, then the visitor's system and whether a release with
 * installers exists, e.g. "hero:mac (mac, release)".
 */
export function ctaName(name: string, os: string, release: string): string {
  const state = release === "yes" ? "release" : release === "no" ? "no-release" : "release?";
  return `${name} (${os}, ${state})`;
}

/**
 * Events for one click, in the order they are sent. A download CTA also counts as a download (per
 * system and channel), an outbound link to the repository or its documents as "Link geöffnet".
 * Copying the one-line install command ("install", e.g. "hero:mac") is a CTA as well and counts
 * as a download through the terminal channel ("mac/terminal"), so the goal sees both ways.
 */
export function clickEvents(c: Clicked): TrackEvent[] {
  const events: TrackEvent[] = [];
  const os = c.href === undefined ? null : installerOs(c.href);
  if (c.kind === "cta" && c.name !== undefined) {
    events.push(["trackEvent", CATEGORY, ACTIONS.cta, ctaName(c.name, c.os, c.release)]);
  }
  if (os !== null) {
    events.push(["trackEvent", CATEGORY, ACTIONS.download, `${os}/direct`]);
  }
  const copied = c.kind === "install" ? /^([a-z]+):(mac|windows)$/.exec(c.name ?? "") : null;
  if (copied !== null) {
    const [, where, system] = copied;
    events.push([
      "trackEvent",
      CATEGORY,
      ACTIONS.cta,
      ctaName(`${where ?? ""}:copy-${system ?? ""}`, c.os, c.release),
    ]);
    events.push(["trackEvent", CATEGORY, ACTIONS.download, `${system ?? ""}/terminal`]);
  }
  if (c.kind === "support" && c.name !== undefined) {
    events.push(["trackEvent", CATEGORY, ACTIONS.support, c.name]);
  }
  if (c.kind === "language" && c.name !== undefined && c.name !== c.lang) {
    events.push(["trackEvent", CATEGORY, ACTIONS.language, `${c.lang}>${c.name}`]);
  }
  const target = c.href === undefined || os !== null ? null : linkTarget(c.href);
  if (target !== null) {
    events.push(["trackEvent", CATEGORY, ACTIONS.link, target]);
  }
  return events;
}

/**
 * What a sent contact message was: the launch notice ("Notify me at launch" before the release)
 * or the category the visitor picked. Never the text or the address.
 */
export const CONTACT_KINDS = ["notify", "problem", "idea", "other"] as const;
export type ContactKind = (typeof CONTACT_KINDS)[number];

/** DOM event contactWidget.ts dispatches on document after the relay accepted a message. */
export const CONTACT_SENT_EVENT = "gitoodo:contact-sent";

/**
 * Kind of a message the relay accepted: "notify" while it still starts with the launch notice
 * that "Notify me at launch" filled in (`notice`, null when the form was not opened that way),
 * else the picked category; without one it counts as "other", the form's catch-all.
 */
export function contactKind(sent: {
  readonly category: string | null;
  readonly message: string;
  readonly notice: string | null;
}): ContactKind {
  const notice = sent.notice?.trim() ?? "";
  if (notice !== "" && sent.message.trim().startsWith(notice)) return "notify";
  return CONTACT_KINDS.find((k) => k !== "notify" && k === sent.category) ?? "other";
}

/** Event for a contact message the relay accepted (sent once per message). */
export function contactEvent(kind: ContactKind): TrackEvent {
  return ["trackEvent", CATEGORY, ACTIONS.contact, kind];
}

/** Event for a section that came into view (sent once per page view). */
export function sectionEvent(section: string): TrackEvent {
  return ["trackEvent", CATEGORY, ACTIONS.section, section];
}

/** Core Web Vitals as the other sites report them: CLS scaled ×1000 to an integer value. */
export function vitalEvent(metric: {
  readonly name: string;
  readonly value: number;
  readonly rating: string;
}): TrackEvent {
  const value = metric.name === "CLS" ? Math.round(metric.value * 1000) : Math.round(metric.value);
  return ["trackEvent", "Core Web Vitals", metric.name, metric.rating, value];
}

/**
 * Root redirect target that keeps the query (campaign parameters such as utm_campaign or
 * mtm_campaign) and the fragment, so a tagged link to the root page is attributed after the
 * language redirect too.
 */
export function redirectTarget(lang: string, search: string, hash: string): string {
  return `${lang}/${search}${hash}`;
}
