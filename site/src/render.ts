// Renders one language of the landing page to static HTML. Pure functions without DOM or file
// access: build.ts passes the copy and resolves the capture and video files; client.ts enhances
// the result (download detection, share, language memory, showcase tabs, scroll stage,
// video playback).
//
// Layout and brand: DESIGN.md (the app's tokens,
// the real lockup, magenta only for "waiting"). Captures come from the browser demo
// (scripts/site-shots.mjs). Every claim is true for the shipped app; there are no placeholder markers.

import type { Lang } from "../../src/i18n/define";
import type { Translation } from "../../src/i18n/catalogue";
import { QUESTION_FORMAT_URL, SITE_URL } from "../../src/question/specUrl";
import { SUPPORT_DESTINATIONS } from "../../src/views/support/destinations";
import { MATOMO_URL, optOutScript } from "./analytics";
import { CATEGORIES, MAX_EMAIL, MAX_MESSAGE, type RelayConfig } from "./contact";
import type { CommunityLink, Platform } from "./community";
import { DOCS_COPY } from "./docs/copy";
import { formatSize, type Release } from "./release";
import type { MoreId, ShowcaseId, SiteCopy } from "./copy/types";
import { BRAND_NAME, wordmark } from "./wordmark";
import { SITE_LANGS } from "./logic";
import { THEME_SCRIPT_HASH, themeScriptTag } from "./themeHead";
import { renderSystem } from "./system/section";

export const REPO_URL = "https://github.com/silvio-l/gitoodo";
/**
 * Deep links into the repository open `main`: the public repository has only `main` (the release
 * export, docs/release.md) and `gh-pages`; `dev` stays internal.
 */
export const BLOB = `${REPO_URL}/blob/main/`;

const LINKS = {
  build: `${REPO_URL}#build-from-source`,
  skill: `${BLOB}skill/gitoodo-questions/SKILL.md`,
  spec: QUESTION_FORMAT_URL,
  privacy: `${BLOB}docs/privacy.md`,
  license: `${BLOB}LICENSE`,
  changelog: `${BLOB}CHANGELOG.md`,
  issues: `${REPO_URL}/issues`,
  imprint: "https://www.silvio-und-maik.de/impressum/",
  imprintEn: "https://www.silvio-und-maik.de/en/impressum/",
  contact: "mailto:kontakt@silvio-und-maik.de",
  // The list, not /latest: /latest answers 404 while no release exists, which the browser logs.
} as const;

type SupportWay = keyof typeof SUPPORT_DESTINATIONS;

/**
 * Payment ways of the support section in the order the concept fixes (the audience is on GitHub);
 * Buy Me a Coffee stays behind "More ways", as in the app. Ids, addresses and texts are the app's.
 */
const SUPPORT_WAYS = ["github", "kofi", "paypal"] as const satisfies readonly SupportWay[];

/** Origin of the self-hosted Matomo (tracker, opt-out); the only third origin besides GitHub's API. */
const MATOMO_ORIGIN = new URL(MATOMO_URL).origin;

/**
 * Content Security Policy of every page: own files, the team's Matomo
 * (tracker script, its requests and image fallback, and the opt-out script on the privacy page)
 * and the team's relay for the contact form (fetch only; forms never submit natively).
 */
function csp(relay: RelayConfig): string {
  return [
    "default-src 'self'",
    `img-src 'self' ${MATOMO_ORIGIN}`,
    "style-src 'self'",
    `script-src 'self' ${THEME_SCRIPT_HASH} ${MATOMO_ORIGIN}`,
    `connect-src ${MATOMO_ORIGIN} ${new URL(relay.url).origin}`,
    "object-src 'none'",
    "base-uri 'none'",
    "form-action 'none'",
  ].join("; ");
}

/** Name of the publisher, as in its imprint and the footer. */
export const PUBLISHER_NAME = "Silvio Lindstedt und Maik Gräfendorf GbR";
/** The publisher's website (imprint and the team's other projects). */
const PUBLISHER_URL = "https://www.silvio-und-maik.de/";

/** Open Graph locale (language_TERRITORY, as the protocol expects) of a site language. */
const OG_LOCALES: Readonly<Record<Lang, string>> = {
  en: "en_US",
  de: "de_DE",
  es: "es_ES",
  "zh-Hans": "zh_CN",
  hi: "hi_IN",
  ar: "ar_AR",
};

/**
 * The shared social preview tags of a page: site name, locale (with the other languages when the
 * page exists in them) and, when the build found site/og.png, the one preview image of all
 * languages with the large card. Title, description, URL and type stay with each page.
 */
export function socialMeta(input: {
  readonly lang: Lang;
  readonly translated: boolean;
  readonly ogImage: boolean;
}): string {
  const locales = [
    `<meta property="og:site_name" content="${BRAND_NAME}">`,
    `<meta property="og:locale" content="${OG_LOCALES[input.lang]}">`,
    ...(input.translated
      ? SITE_LANGS.filter((l) => l !== input.lang).map(
          (l) => `<meta property="og:locale:alternate" content="${OG_LOCALES[l]}">`,
        )
      : []),
  ];
  const image = input.ogImage
    ? [
        `<meta property="og:image" content="${SITE_URL}og.png">`,
        `<meta property="og:image:width" content="1200">`,
        `<meta property="og:image:height" content="630">`,
        `<meta name="twitter:card" content="summary_large_image">`,
      ]
    : [];
  return [...locales, ...image].join("\n");
}

/** The app icon beside the page (site/build.ts), the image of the structured data. */
const APP_ICON = "gitoodo-icon.png";

/**
 * Structured data of a landing page (schema.org `SoftwareApplication`) as a JSON-LD data block. A
 * data block is never executed, so the CSP's script hashes do not apply to it. Version and
 * download only with a release (site/releases.json); no ratings, there are none.
 */
function softwareJsonLd(input: {
  readonly lang: Lang;
  readonly description: string;
  readonly release: Release | null;
}): string {
  const icon = `${SITE_URL}${APP_ICON}`;
  const data: Record<string, unknown> = {
    "@context": "https://schema.org",
    "@type": "SoftwareApplication",
    name: BRAND_NAME,
    description: input.description,
    url: `${SITE_URL}${langPath(input.lang)}`,
    inLanguage: input.lang,
    applicationCategory: "DeveloperApplication",
    operatingSystem: "macOS, Windows",
    image: icon,
    offers: { "@type": "Offer", price: "0", priceCurrency: "USD" },
    license: LINKS.license,
    isAccessibleForFree: true,
    publisher: {
      "@type": "Organization",
      name: PUBLISHER_NAME,
      url: PUBLISHER_URL,
      logo: icon,
    },
  };
  if (input.release !== null) {
    data["softwareVersion"] = input.release.version;
    data["downloadUrl"] = [input.release.mac.url, input.release.windows.url];
  }
  // "<" never appears raw, so the block cannot end early or open a tag.
  const json = JSON.stringify(data).replace(/</g, "\\u003c");
  return `<script type="application/ld+json">${json}</script>`;
}

/** Imprint of the publisher; it exists in German and English. */
function imprintUrl(lang: Lang): string {
  return lang === "de" ? LINKS.imprint : LINKS.imprintEn;
}

/** Path of a language's privacy page relative to the site root. */
export function privacyPath(lang: Lang): string {
  return `${langPath(lang)}privacy/`;
}

/** Captures below site/shots (`{lang}-{theme}-{view}.png`, wide ones `{lang}-{theme}-wide-{view}`). */
export type View =
  | "01-questions"
  | "02-dashboard"
  | "03-question-card"
  | "04-answer-ready"
  | "05-chat"
  | "06-workers"
  | "07-help"
  | "08-tour"
  | "09-weekly"
  | "10-onboarding"
  | "11-forward"
  | "12-settings-merge"
  | "13-repo-setup"
  | "14-accounts"
  | "15-overview"
  | "16-release"
  | `wide-${string}`;
export type Theme = "light" | "dark";

/**
 * Which page a template renders; the footer's language links stay on the same page ("notFound",
 * the 404 page, links each language's home).
 */
type Page = "home" | "privacy" | "notFound";

/** A capture file below shots/ with its pixel size. */
export interface Shot {
  readonly file: string;
  readonly width: number;
  readonly height: number;
  /** WebP renderings (smallest first) for a <source> with srcset; the PNG stays the fallback. */
  readonly webp?: readonly { readonly file: string; readonly width: number }[];
}

/**
 * Display width the srcset picks for: the wide window captures span the page (at most --page-max,
 * 1152px), the panel captures show at about 400px.
 */
function shotSizes(shot: Shot): string {
  return shot.width > 1200 ? "(min-width: 1200px) 1152px, 100vw" : "(min-width: 800px) 400px, 50vw";
}

function shotSrcset(root: string, shot: Shot): string {
  return (shot.webp ?? []).map((v) => `${root}shots/${v.file} ${String(v.width)}w`).join(", ");
}

/** The hero video files below video/, if the build found them. */
interface VideoVariant {
  readonly mp4: string;
  readonly webm: string | null;
  readonly poster: string;
  /** WebVTT with the burned-in captions as text, if rendered. */
  readonly vtt: string | null;
  readonly width: number;
  readonly height: number;
}

/** The English files plus one variant per page language; a page falls back to English. */
export interface Video extends VideoVariant {
  readonly byLang?: Readonly<Record<string, VideoVariant>>;
}

/** The hero video of the page language, else the English one. */
function videoFor(video: Video | null, lang: string): VideoVariant | null {
  if (video === null) return null;
  return video.byLang?.[lang] ?? video;
}

export interface PageInput {
  readonly lang: Lang;
  readonly copy: SiteCopy;
  /** Endonym of every language for the language links. */
  readonly endonyms: Readonly<Record<Lang, string>>;
  /** Capture of a view in a theme (build.ts falls back to English), null if none exists. */
  readonly shot: (view: View, theme: Theme) => Shot | null;
  readonly video: Video | null;
  /** True when build.ts found site/og.png for the social preview. */
  readonly ogImage: boolean;
  /** The app's support texts in this language (src/i18n), so site and app say the same. */
  readonly support: Translation["support"];
  /** Where the contact widget posts (site/build.ts). */
  readonly relay: RelayConfig;
  /** The installers from site/releases.json; null while there is no release. */
  readonly release: Release | null;
  /** The footer's community links from site/community.json (community.ts). */
  readonly community: readonly CommunityLink[];
  /**
   * The repository is public (`VITE_REPO_PUBLIC=1`, as for the app and the docs): only then (and
   * on the pre-launch site) the header links to GitHub.
   */
  readonly publicRepo?: boolean;
  /**
   * The pre-launch build (site/build.ts `--prelaunch`, docs/release.md "Pre-launch site"): no
   * release yet. The download section says "coming soon" and offers the contact form; the
   * repository is linked as in the public-repo build (header included).
   */
  readonly prelaunch?: boolean;
  /** The other languages' one-time hints (English root page only; client.ts picks one). */
  readonly hints?: readonly LanguageHint[];
}

/** A hint offering the page in `lang`, written in that language (`SiteCopy.languageHint`). */
interface LanguageHint {
  readonly lang: Lang;
  readonly text: string;
  readonly dismiss: string;
}

const ESCAPES: Readonly<Record<string, string>> = {
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#39;",
};

/** Escapes text for HTML content and double-quoted attributes. */
export function esc(text: string): string {
  return text.replace(/[&<>"']/g, (c) => ESCAPES[c] ?? c);
}

/** Escapes text and turns `backtick spans` of the copy into code elements. */
function rich(text: string): string {
  return esc(text).replace(/`([^`]+)`/g, '<code dir="ltr" translate="no">$1</code>');
}

/** Path of a language's page relative to the site root; English is the root page. */
export function langPath(lang: Lang): string {
  return lang === "en" ? "" : `${lang}/`;
}

/**
 * Lockup link: mark plus wordmark in one picture, in the coordinates of
 * assets/brand/gitoodo-lockup.svg, so ratio and gap match the logo file and the app (src/ui/Logo.tsx,
 * `Lockup`); never the name as live text. The link carries the accessible name.
 */
export function lockup(href: string, testid: string): string {
  return `<a class="lockup" href="${href}" aria-label="${BRAND_NAME}" data-testid="${testid}">${wordmark({ className: "lockup__art" })}</a>`;
}

const GLOBE = `<svg class="langs__globe" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c2.5 2.6 3.8 5.6 3.8 9s-1.3 6.4-3.8 9c-2.5-2.6-3.8-5.6-3.8-9S9.5 5.6 12 3z"/></svg>`;
const TICK = `<svg class="langs__tick" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="m5 12.5 4.5 4.5L19 7.5"/></svg>`;

/** What a page passes to `languageSwitcher`. */
export interface LanguageSwitchInput {
  /** The page's language; its entry is checked and carries aria-current. */
  readonly lang: Lang;
  /** "Language" in the page's language (copy.footer.language). */
  readonly label: string;
  /** Each language in its own name. */
  readonly endonyms: Readonly<Record<Lang, string>>;
  /** The same page in `lang`, relative to the current page. */
  readonly href: (lang: Lang) => string;
  /** Test id prefix, unique per page ("landing", "privacy", "docs"). */
  readonly testid: string;
}

/**
 * Compact language switcher for a page header: a globe with the current language code that
 * discloses the six languages, each in its own name. A disclosure (details/summary), not an ARIA
 * menu: the entries are plain links to the same page in another language (hreflang, lang), so it
 * works without JS and for crawlers; client.ts (`languageSwitchers`) adds arrow keys, Escape and
 * closing on outside clicks. Any page that loads client.js and renders this gets the same
 * behaviour (e.g. the docs pages). No redirect: the URL is the language.
 */
export function languageSwitcher(input: LanguageSwitchInput): string {
  const { lang, testid } = input;
  const code = (l: Lang): string => (l.split("-")[0] ?? l).toUpperCase();
  const items = SITE_LANGS.map(
    (l) =>
      `<li><a href="${esc(input.href(l))}" hreflang="${l}" lang="${l}" data-lang="${l}" data-track="language" data-track-name="${l}"${l === lang ? ' aria-current="page"' : ""} data-testid="${testid}-langs-${l}">${TICK}<span>${esc(input.endonyms[l])}</span></a></li>`,
  ).join("");
  return `<details class="langs" name="header-popover" data-langs data-testid="${testid}-langs"><summary class="langs__toggle" data-testid="${testid}-langs-toggle">${GLOBE}<span class="visually-hidden">${esc(input.label)}: </span><span class="langs__code" translate="no">${code(lang)}</span></summary>
<ul class="langs__list" aria-label="${esc(input.label)}">${items}</ul></details>`;
}

const THEME_ICONS = [
  `<svg class="theme__icon theme__icon--system" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/></svg>`,
  `<svg class="theme__icon theme__icon--light" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><circle cx="12" cy="12" r="4"/><path d="M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4"/></svg>`,
  `<svg class="theme__icon theme__icon--dark" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z"/></svg>`,
].join("");

/**
 * Theme switch beside the language switcher: one button that cycles System -> Light -> Dark and
 * shows the current choice as an icon (monitor, sun, moon). Its name states the current and the
 * next choice. Hidden without JS (nothing to switch then); client.ts (`themeSwitch`) reveals it,
 * stores the choice (THEME_KEY), sets data-theme on <html> and dispatches `themechange`.
 */
export function themeSwitcher(t: SiteCopy["nav"]["theme"], testid: string): string {
  const name = t.switch.replace("{current}", t.system).replace("{next}", t.light);
  return `<button class="theme" type="button" hidden data-theme-toggle data-choice="system" data-label="${esc(t.switch)}" data-system="${esc(t.system)}" data-light="${esc(t.light)}" data-dark="${esc(t.dark)}" aria-label="${esc(name)}" title="${esc(name)}" data-testid="${testid}-theme">${THEME_ICONS}</button>`;
}

const HEART = `<svg class="heart" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="M12 21s-7.5-4.6-9.6-9.2C.9 8.4 3 4.5 6.8 4.5c2.1 0 3.6 1.1 5.2 3 1.6-1.9 3.1-3 5.2-3 3.8 0 5.9 3.9 4.4 7.3C19.5 16.4 12 21 12 21z"/></svg>`;

/** GitHub's mark (simple-icons, CC0), for the links to the repository. */
const GITHUB = `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="M12 .3a12 12 0 0 0-3.8 23.4c.6.1.8-.3.8-.6v-2.2c-3.3.7-4-1.4-4-1.4-.6-1.4-1.4-1.8-1.4-1.8-1-.7.1-.7.1-.7 1.2.1 1.8 1.2 1.8 1.2 1 1.8 2.8 1.3 3.5 1 0-.8.4-1.3.7-1.6-2.7-.3-5.5-1.3-5.5-6 0-1.2.5-2.3 1.3-3.1-.2-.4-.6-1.6 0-3.2 0 0 1-.3 3.4 1.2a11.5 11.5 0 0 1 6 0c2.3-1.5 3.3-1.2 3.3-1.2.6 1.6.2 2.8.1 3.2.8.8 1.3 1.9 1.3 3.2 0 4.6-2.8 5.6-5.5 5.9.5.4.9 1.1.9 2.2v3.3c0 .3.1.7.8.6A12 12 0 0 0 12 .3"/></svg>`;

/** The ink check circle: "confirmed" in the brand vocabulary. */
const CHECKMARK = `<svg class="check" viewBox="0 0 20 20" aria-hidden="true" focusable="false"><path fill-rule="evenodd" d="M10 1a9 9 0 1 0 0 18 9 9 0 0 0 0-18Zm4.2 6.3-5 5.5a.9.9 0 0 1-1.3 0l-2.3-2.4 1.3-1.2 1.6 1.7 4.4-4.8 1.3 1.2Z"/></svg>`;

/**
 * A real capture. The site shows the dark captures in both appearances (the light set is not
 * recorded any more); a missing view renders nothing.
 */
function picture(input: PageInput, root: string, view: View, alt: string, eager = false): string {
  const shot = input.shot(view, "dark") ?? input.shot(view, "light");
  if (shot === null) return "";
  const loading = eager ? `fetchpriority="high"` : `loading="lazy" decoding="async"`;
  const source =
    shot.webp === undefined || shot.webp.length === 0
      ? ""
      : `<source type="image/webp" srcset="${esc(shotSrcset(root, shot))}" sizes="${shotSizes(shot)}">`;
  return `<picture class="shot">${source}<img src="${esc(`${root}shots/${shot.file}`)}" width="${String(shot.width)}" height="${String(shot.height)}" alt="${esc(alt)}" ${loading}></picture>`;
}

function hasShot(input: PageInput, view: View): boolean {
  return input.shot(view, "dark") !== null || input.shot(view, "light") !== null;
}

/** A panel-sized capture centred in a frame, or nothing. */
function framed(input: PageInput, root: string, view: View, alt: string, eager = false): string {
  const pic = picture(input, root, view, alt, eager);
  return pic === "" ? "" : `<figure class="frame frame--stage">${pic}</figure>`;
}

/** The question block of the demo, in the exact format (machine-read keywords are English by spec). */
function shareHref(copy: SiteCopy): string {
  const body = `${copy.cta.shareText}\n\n${SITE_URL}`;
  return `mailto:?subject=${encodeURIComponent(copy.cta.shareSubject)}&body=${encodeURIComponent(body)}`;
}

/**
 * The one-line installers, served beside the page (site/build.ts copies scripts/install.sh and
 * scripts/install.ps1 to the site root; their header comments name the same lines).
 */
export const INSTALL_COMMANDS = {
  mac: `curl -fsSL ${SITE_URL}install.sh | bash`,
  windows: `irm ${SITE_URL}install.ps1 | iex`,
} as const;

/**
 * Shown by local preview builds only: the public build (`--production`) refuses to run without a
 * release (site/build.ts, release.ts `publicRelease`), so visitors never see this. Not translated.
 */
export const PREVIEW_NOTICE =
  "Preview build: site/releases.json names no release, so the download buttons and the install command are left out. The public build (--production) needs a release.";

const DOWNLOAD_ICON = `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="M12 3.5v11.2m0 0-4.6-4.6m4.6 4.6 4.6-4.6M4.5 19.5h15" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>`;

const COPY_ICON = `<svg class="icon" viewBox="0 0 24 24" aria-hidden="true" focusable="false"><rect x="8.5" y="8.5" width="11" height="11" rx="2" fill="none" stroke="currentColor" stroke-width="1.8"/><path d="M15.5 5.5v-.5a1.5 1.5 0 0 0-1.5-1.5H6A1.5 1.5 0 0 0 4.5 5v8A1.5 1.5 0 0 0 6 14.5h.5" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/></svg>`;

type DesktopOs = "mac" | "windows";
const DESKTOP_OS: readonly DesktopOs[] = ["mac", "windows"];

/**
 * Download-first call to action. With a release: one installer button per system with version and
 * size; client.ts keeps only the visitor's system (body data-os), without JavaScript both stay.
 * Below them a quiet line with every download (the release page) and the source as text links.
 * Phones get "send me the link" instead of an installer they cannot run. Without a release (local
 * preview builds only) a notice takes the buttons' place, so there is never a dead download.
 */
function cta(input: PageInput, id: string, large = true): string {
  const { copy, release, lang } = input;
  const c = copy.cta;
  const size = large ? " button--large" : "";
  // Only the hero's primary action carries the brand magenta (site/TASTE.md).
  const brand = id === "hero" ? " button--brand" : "";
  const share = `<a class="button button--primary${brand}${size} cta__share" data-share href="${esc(shareHref(copy))}" data-track="cta" data-track-name="${id}:share" data-testid="landing-${id}-share">${esc(c.share)}</a>`;
  const github = `<a class="cta__source" href="${esc(REPO_URL)}" data-track="cta" data-track-name="${id}:github" data-testid="landing-${id}-github">${GITHUB}${esc(c.github)}</a>`;
  // Before launch there is nothing to install, so phones need no link for later either (the share
  // bar still offers it): one button that asks to be notified.
  if (release === null && input.prelaunch === true) {
    return `<div class="cta cta--soon" data-testid="landing-${id}-cta">
<div class="cta__buttons">
${notifyButton(input, id, `button--primary${brand}${size}`)}
</div>
<p class="cta__links">${github}</p>
<p class="cta__note">${esc(copy.soon.note)}</p>
</div>`;
  }
  if (release === null) {
    return `<div class="cta" data-testid="landing-${id}-cta">
<div class="cta__buttons">
${share}
<p class="cta__preview" lang="en" dir="ltr" data-testid="landing-${id}-preview">${esc(PREVIEW_NOTICE)}</p>
</div>
<p class="cta__links">${github}</p>
<p class="cta__note">${esc(c.note)}</p>
</div>`;
  }
  const offer = (os: DesktopOs): string => {
    const file = release[os];
    const meta = c.meta
      .replace("{version}", release.version)
      .replace("{size}", formatSize(file.size, lang));
    // Until the Windows installer is signed, SmartScreen warns on the download; say how to go on.
    // The MSIX cannot remove a background service, settings or tokens under Settings → Apps
    // (#1351): say so where the package is downloaded.
    const hint =
      os === "windows" && !file.signed
        ? `<span class="cta__hint" data-testid="landing-${id}-${os}-unsigned">${esc(c.unsigned)}</span>`
        : os === "windows" && /\.msix$/i.test(file.url)
          ? `<span class="cta__hint" data-testid="landing-${id}-${os}-remove">${esc(c.windowsRemove)}</span>`
          : "";
    return `<div class="cta__offer cta__offer--${os}" data-offer="${os}"><a class="button button--primary${brand}${size} cta__primary" href="${esc(file.url)}" data-track="cta" data-track-name="${id}:${os}" data-testid="landing-${id}-${os}">${DOWNLOAD_ICON}${esc(c[os])}</a><span class="cta__meta">${esc(meta)}</span>${hint}</div>`;
  };
  return `<div class="cta" data-cta data-testid="landing-${id}-cta">
<div class="cta__buttons">
${share}
${DESKTOP_OS.map(offer).join("\n")}
</div>
<p class="cta__links"><a href="${esc(release.page)}" data-track="cta" data-track-name="${id}:other" data-testid="landing-${id}-other">${esc(c.other)}</a><span class="cta__dot" aria-hidden="true">·</span>${github}</p>
<p class="cta__note">${esc(c.note)}</p>
</div>`;
}

/**
 * "Notify me at launch" of the pre-launch build: opens the contact form with a short message
 * filled in (contactWidget.ts); without JavaScript it is a mail with that subject.
 */
function notifyButton(input: Pick<PageInput, "copy">, id: string, classes: string): string {
  const s = input.copy.soon;
  const mailto = `mailto:${CONTACT_MAIL}?subject=${encodeURIComponent(s.message)}`;
  return `<a class="button ${classes} cta__notify" href="${esc(mailto)}" data-contact-open data-contact-message="${esc(s.message)}" data-track="cta" data-track-name="${id}:notify" data-testid="landing-${id}-notify">${esc(s.notify)}</a>`;
}

/** The install section of the docs' getting-started page in the page language. */
function installDocs(root: string, lang: Lang): string {
  // The German page has its own headings; every other language shows the English page.
  return `${root}${docsPath(lang)}getting-started/#${lang === "de" ? "installieren" : "install"}`;
}

/**
 * The one-line install below the hero's buttons: one command per system with a copy button.
 * client.ts turns the two blocks into tabs (the visitor's system first) and shows the copy
 * buttons; without JavaScript both commands stay visible and can be selected. The commands are
 * always left to right, also on the Arabic page.
 */
function installLine(input: PageInput, root: string, id: string): string {
  const release = input.release;
  if (release === null) return "";
  const t = input.copy.cta.install;
  const tabs = DESKTOP_OS.map(
    (os, i) =>
      `<button type="button" role="tab" class="install__tab" id="${id}-install-tab-${os}" aria-controls="${id}-install-${os}" aria-selected="${String(i === 0)}" data-install-tab="${os}" data-testid="landing-${id}-install-tab-${os}">${esc(t[os])}</button>`,
  ).join("");
  // scripts/install.ps1 refuses an unsigned installer, so while the Windows download is unsigned
  // its tab names the download instead of a command that would fail.
  const command = (os: DesktopOs): boolean => os === "mac" || release.windows.signed;
  const panel = (os: DesktopOs): string =>
    `<div class="install__panel" id="${id}-install-${os}" data-install-panel="${os}" data-testid="landing-${id}-install-panel-${os}">
<p class="install__os">${esc(t[os])}</p>
${
  command(os)
    ? `<div class="install__line"><pre dir="ltr" translate="no" tabindex="0" data-install-command data-testid="landing-${id}-install-${os}"><code><span class="install__prompt" aria-hidden="true">${os === "mac" ? "$" : "&gt;"}</span>${esc(INSTALL_COMMANDS[os])}</code></pre><button type="button" class="install__copy" hidden data-copy="${esc(INSTALL_COMMANDS[os])}" data-track="install" data-track-name="${id}:${os}" data-testid="landing-${id}-install-${os}-copy">${COPY_ICON}<span data-copy-label>${esc(t.copy)}</span></button></div>`
    : `<p class="install__unsigned" data-testid="landing-${id}-install-${os}-unsigned">${esc(t.windowsUnsigned)}</p>`
}
</div>`;
  return `<div class="install" data-install data-copy-text="${esc(t.copy)}" data-copied-text="${esc(t.copied)}" data-failed-text="${esc(t.copyFailed)}" data-testid="landing-${id}-install">
<p class="install__title" id="${id}-install-title">${esc(t.title)}</p>
<div class="install__tabs" role="tablist" aria-label="${esc(t.tabs)}" hidden data-install-tabs>${tabs}</div>
${DESKTOP_OS.map(panel).join("\n")}
<p class="visually-hidden" role="status" aria-live="polite" data-copy-status></p>
<p class="install__note"><a href="${esc(installDocs(root, input.lang))}" data-install-docs data-testid="landing-${id}-install-docs">${esc(t.what)}</a> · ${esc(t.checks)}</p>
</div>`;
}

const NAV = ["how", "features", "faq"] as const;

/** The docs (#745) of a language, below the site root. */
function docsPath(lang: Lang): string {
  return `docs/${langPath(lang)}`;
}

function header(
  input: Pick<PageInput, "copy" | "lang" | "endonyms" | "publicRepo" | "prelaunch">,
  root: string,
): string {
  const { copy, lang } = input;
  // The pre-launch site links the repository as the public-repo build does (docs/release.md).
  const open = input.publicRepo === true || input.prelaunch === true;
  const n = copy.nav;
  const langs = languageSwitcher({
    lang,
    label: copy.footer.language,
    endonyms: input.endonyms,
    href: (l) => `${root}${langPath(l)}` || "./",
    testid: "landing",
  });
  const items =
    NAV.map((k) => `<li><a href="#${k}" data-testid="landing-nav-${k}">${esc(n[k])}</a></li>`).join(
      "",
    ) +
    `<li><a href="${root}${docsPath(lang)}" data-testid="landing-nav-docs">${esc(DOCS_COPY[lang].title)}</a></li>`;
  return `<header class="header" data-testid="landing-header">
<div class="wrap header__inner">
${lockup(root || "./", "landing-logo")}
<nav class="nav" aria-label="${esc(n.label)}" data-testid="landing-nav"><ul>${items}</ul></nav>
<div class="header__actions">
<div class="header__prefs">${langs}${themeSwitcher(copy.nav.theme, "landing")}</div>
${open ? `<a class="button button--secondary button--small header__source" href="${esc(REPO_URL)}" data-track="cta" data-track-name="header:github" data-testid="landing-header-source">${GITHUB}GitHub</a>\n` : ""}<a class="button button--primary button--small header__download" href="#download" data-track="cta" data-track-name="header:download" data-testid="landing-header-download">${esc(input.prelaunch === true ? copy.soon.nav : n.download)}</a>
<details class="menu" name="header-popover" data-testid="landing-menu"><summary data-testid="landing-menu-toggle"><span class="menu__icon" aria-hidden="true"></span><span class="visually-hidden">${esc(n.menu)}</span></summary>
<nav aria-label="${esc(n.label)}" data-testid="landing-menu-nav"><ul>${items.replaceAll('data-testid="landing-nav-', 'data-testid="landing-menu-')}${open ? `<li><a href="${esc(REPO_URL)}" data-track="cta" data-track-name="menu:github" data-testid="landing-menu-source">GitHub</a></li>` : ""}</ul></nav></details>
</div>
</div></header>`;
}

/**
 * The language hints of the English root page as an inert template: client.ts shows at most one,
 * for the first supported browser language, after the first paint and as an overlay (no layout
 * shift); a visitor who chose or dismissed before never sees it. The page never redirects on the
 * browser language.
 */
function languageHints(input: Pick<PageInput, "endonyms" | "hints">): string {
  const hints = input.hints ?? [];
  if (hints.length === 0) return "";
  const items = hints
    .map((h) => {
      const rtl = h.lang === "ar";
      return `<aside class="lang-hint" lang="${h.lang}" dir="${rtl ? "rtl" : "ltr"}" data-hint-lang="${h.lang}" aria-labelledby="lang-hint-${h.lang}" data-testid="landing-lang-hint-${h.lang}"><p class="lang-hint__text" id="lang-hint-${h.lang}">${esc(h.text)}</p><a class="lang-hint__link" href="${langPath(h.lang)}" hreflang="${h.lang}" data-track="language" data-track-name="hint:${h.lang}" data-testid="landing-lang-hint-${h.lang}-link">${esc(input.endonyms[h.lang])}<span aria-hidden="true">${rtl ? "←" : "→"}</span></a><button type="button" class="lang-hint__close" aria-label="${esc(h.dismiss)}" title="${esc(h.dismiss)}" data-hint-dismiss data-testid="landing-lang-hint-${h.lang}-dismiss">${CLOSE_ICON}</button></aside>`;
    })
    .join("");
  return `<template id="lang-hints">${items}</template>`;
}

/** Which capture each showcase tab shows; "orchestrate" plays the product video. */
const SHOWCASE_VIEWS: Readonly<Record<Exclude<ShowcaseId, "orchestrate">, View>> = {
  overview: "15-overview",
  chat: "05-chat",
  questions: "01-questions",
  board: "02-dashboard",
  release: "16-release",
  steer: "06-workers",
};

function videoFrame(input: PageInput, root: string): string {
  const h = input.copy.hero;
  const v = videoFor(input.video, input.lang);
  if (v === null) return "";
  const src = (file: string): string => esc(`${root}video/${file}`);
  const webm = v.webm === null ? "" : `<source src="${src(v.webm)}" type="video/webm">`;
  const track =
    v.vtt === null
      ? ""
      : `<track kind="descriptions" srclang="${input.lang}" src="${src(v.vtt)}" label="${esc(h.videoLabel)}">`;
  // No autoplay attribute: client.ts plays it while it is in view and the visitor allows motion.
  // The poster is also a real <img> under the video, so the frame always shows a capture: before
  // the poster attribute is fetched, while the video loads, if it never plays, and with reduced
  // motion (client.ts only reveals the video on its first decoded frame). preload="none": nothing
  // of the video loads until client.ts wants to play it. H.264 first, the source Safari plays
  // through its native pipeline; WebM second. Without JS the native controls stay, so the video is
  // never stuck. The toggle sits in a bar below the picture, so it never covers what it shows.
  return `<figure class="frame frame--video video" data-video>
<div class="video__media"><img class="video__poster" src="${src(v.poster)}" alt="" width="${String(v.width)}" height="${String(v.height)}" loading="lazy" decoding="async" data-testid="landing-hero-video-poster">
<video class="video__el" muted playsinline loop controls preload="none" width="${String(v.width)}" height="${String(v.height)}" poster="${src(v.poster)}" aria-label="${esc(h.videoLabel)}" data-testid="landing-hero-video"><source src="${src(v.mp4)}" type="video/mp4">${webm}${track}</video></div>
<figcaption class="video__bar"><span class="video__caption">${esc(h.videoLabel)}</span><button class="video__toggle" type="button" hidden data-video-toggle data-play="${esc(h.videoPlay)}" data-pause="${esc(h.videoPause)}" data-testid="landing-hero-video-toggle"><span class="video__icon" aria-hidden="true"></span><span class="video__label">${esc(h.videoPlay)}</span></button></figcaption>
</figure>`;
}

/** The media of one showcase tab: the wide capture if recorded, else the panel capture. */
function showcaseMedia(input: PageInput, root: string, id: ShowcaseId, alt: string): string {
  if (id === "orchestrate") return videoFrame(input, root);
  const view = SHOWCASE_VIEWS[id];
  const wide: View = `wide-${view}`;
  if (hasShot(input, wide)) {
    return `<figure class="frame frame--wide">${picture(input, root, wide, alt)}</figure>`;
  }
  return framed(input, root, view, alt);
}

/**
 * Product showcase: one large frame and a tab strip. Without JS every panel is shown in a row;
 * client.ts turns the strip into an ARIA tablist (arrow keys, Home, End) and hides the others.
 */
function showcase(input: PageInput, root: string): string {
  const s = input.copy.showcase;
  const tabs = s.tabs
    .map((t) => ({ ...t, media: showcaseMedia(input, root, t.id, t.alt) }))
    .filter((t) => t.media !== "");
  if (tabs.length === 0) return "";
  const buttons = tabs
    .map(
      (t, i) =>
        `<button class="showcase__tab" type="button" id="showcase-tab-${t.id}" aria-controls="showcase-panel-${t.id}" data-showcase-tab data-testid="landing-showcase-tab-${t.id}"${i === 0 ? ' aria-selected="true"' : ""}>${esc(t.tab)}</button>`,
    )
    .join("");
  const panels = tabs
    .map(
      (t) =>
        `<div class="showcase__panel" id="showcase-panel-${t.id}" data-showcase-panel data-testid="landing-showcase-panel-${t.id}">${t.media}<p class="showcase__caption">${rich(t.caption)}</p></div>`,
    )
    .join("");
  return `<div class="wrap showcase" data-showcase>
<div class="showcase__tabs"><div class="showcase__list" aria-label="${esc(s.label)}" data-showcase-list>${buttons}</div></div>
<div class="showcase__panels">${panels}</div>
</div>`;
}

const AGENTS = ["Claude Code", "Codex", "Gemini CLI", "OpenCode", "Pi"] as const;
const FORGES = ["Forgejo", "Gitea", "GitHub", "GitLab"] as const;

function works(copy: SiteCopy): string {
  const h = copy.hero;
  const items = [...AGENTS, ...FORGES]
    .map((w) => `<li class="works__item" translate="no">${esc(w)}</li>`)
    .join("");
  return `<div class="wrap works"><p class="works__label">${esc(h.worksWithLabel)}</p><ul class="works__list">${items}</ul></div>`;
}

/** Wide capture behind the hero's question card. */
const HERO_BACK: View = "wide-02-dashboard";
/** Panel capture in front: the one moment the visitor is needed. */
const HERO_FRONT: View = "03-question-card";

/**
 * The hero's product visual: the real board as a window, the real question card laid over its
 * corner. Two captures, no drawn UI; without either capture the stack is left out.
 */
function heroStack(input: PageInput, root: string): string {
  const { copy } = input;
  const boardAlt = copy.showcase.tabs.find((t) => t.id === "board")?.alt ?? "";
  const back = picture(input, root, HERO_BACK, boardAlt, true);
  const front = picture(input, root, HERO_FRONT, copy.questions.shotAlt, true);
  if (back === "" || front === "") return "";
  return `<div class="wrap hero__visual"><div class="stack" data-testid="landing-hero-stack">
<figure class="stack__back">${back}</figure>
<figure class="stack__front">${front}</figure>
</div></div>`;
}

function hero(input: PageInput, root: string): string {
  const { copy } = input;
  const h = copy.hero;
  return `<section class="hero" aria-labelledby="hero-title" data-testid="landing-hero">
<div class="hero-3d" aria-hidden="true" data-hero-3d></div>
<div class="wrap hero__text">
<p class="eyebrow hero__eyebrow">${esc(h.eyebrow)}</p>
<h1 id="hero-title">${esc(h.headline)}</h1>
<p class="lead">${esc(h.sub)}</p>
${cta(input, "hero")}
${installLine(input, root, "hero")}
</div>
${heroStack(input, root)}
${works(copy)}
</section>
<section class="showcase-section" aria-label="${esc(copy.showcase.label)}" data-testid="landing-showcase">
${showcase(input, root)}
</section>`;
}

/**
 * The signature moment. Without JS, below 768px and with reduced motion it is a plain ordered list
 * with a full release bar; client.ts pins the card and scrubs the steps one by one.
 */
function stage(copy: SiteCopy): string {
  const s = copy.stage;
  const steps = s.steps
    .map(
      (step) =>
        `<li class="stage__step" data-stage-step><span class="stage__chip">${esc(step.title)}</span><p>${rich(step.text)}</p></li>`,
    )
    .join("");
  return `<section id="how" class="stage" aria-labelledby="stage-title" data-testid="landing-stage">
<div class="wrap"><div class="stage__card" data-stage>
<h2 class="stage__title" id="stage-title">${esc(s.label)}</h2>
<ol class="stage__steps">${steps}</ol>
<div class="stage__release" aria-hidden="true"><span class="stage__release-label">${esc(s.release)}</span><span class="stage__bar"><span class="stage__fill" data-stage-fill></span></span></div>
</div></div>
</section>`;
}

interface Row {
  readonly testid: string;
  readonly title: string;
  /** Inner HTML of the text column (already escaped). */
  readonly body: string;
  /** Inner HTML of the media column (already escaped). */
  readonly media: string;
  readonly flip?: boolean;
}

function row(r: Row): string {
  const cls = r.media === "" ? "row row--text" : r.flip === true ? "row row--flip" : "row";
  return `<article class="${cls}" aria-labelledby="${r.testid}-title" data-testid="landing-${r.testid}">
<div class="row__text"><h3 id="${r.testid}-title">${esc(r.title)}</h3>${r.body}</div>
${r.media === "" ? "" : `<div class="row__media">${r.media}</div>`}
</article>`;
}

/** The feature rows: plan in the chat, the forge decides, the agents work, you answer, you steer. */
function features(input: PageInput, root: string): string {
  const { copy } = input;
  const f = copy.features;
  const i = copy.idea;
  const g = copy.forge;
  const w = copy.flow;
  const q = copy.questions;
  const s = copy.steer;
  const rows = [
    row({
      testid: "idea",
      title: i.title,
      body: `<p>${rich(i.text)}</p><p>${rich(i.commands)}</p><p>${rich(i.plan)}</p>`,
      media: framed(input, root, "05-chat", i.shotAlt),
    }),
    row({
      testid: "forge",
      title: g.title,
      body: `<p>${rich(g.text)}</p><p>${rich(g.releases)}</p><p>${rich(g.labels)}</p>`,
      media: framed(input, root, "02-dashboard", g.shotAlt),
      flip: true,
    }),
    row({
      testid: "flow",
      title: w.title,
      body: `<p>${rich(w.text)}</p><ol class="flow">${w.steps.map((x) => `<li>${rich(x)}</li>`).join("")}</ol><p>${rich(s.text)}</p><p>${rich(s.usage)}</p><p>${rich(s.terminal)}</p>`,
      media: framed(input, root, "06-workers", w.shotAlt),
    }),
    row({
      testid: "questions",
      title: q.title,
      body: `<p>${rich(q.text)}</p><p>${rich(q.details)}</p>`,
      media: framed(input, root, "03-question-card", q.shotAlt),
      flip: true,
    }),
  ].join("\n");
  return `<section id="features" class="section" aria-labelledby="features-title" data-testid="landing-features">
<div class="wrap">
<div class="head head--center"><h2 id="features-title">${esc(f.title)}</h2><p>${rich(f.intro)}</p></div>
${rows}
</div>
</section>`;
}

/** Bento cards that show a capture on top. */
const MORE_VIEWS: Partial<Record<MoreId, View>> = {
  forward: "11-forward",
  merge: "12-settings-merge",
  setup: "13-repo-setup",
  accounts: "14-accounts",
};

function more(input: PageInput, root: string): string {
  const m = input.copy.more;
  const cards = m.items
    .map((x) => {
      const view = MORE_VIEWS[x.id];
      const pic = view === undefined ? "" : picture(input, root, view, x.alt ?? "");
      const media = pic === "" ? "" : `<div class="card__media">${pic}</div>`;
      return `<li class="card" data-testid="landing-more-${x.id}">${media}<div class="card__body"><h3>${rich(x.title)}</h3><p>${rich(x.text)}</p></div></li>`;
    })
    .join("");
  return `<section id="more" class="section" aria-labelledby="more-title" data-testid="landing-more">
<div class="wrap">
<div class="head head--split"><h2 id="more-title">${esc(m.title)}</h2><p>${rich(m.intro)}</p></div>
<ul class="bento">${cards}</ul>
</div>
</section>`;
}

function versus(copy: SiteCopy): string {
  const v = copy.versus;
  const cell = (text: string): string =>
    text === ""
      ? `<td><span aria-hidden="true">–</span><span class="visually-hidden">${esc(v.no)}</span></td>`
      : `<td>${esc(text)}</td>`;
  const rows = v.rows
    .map(
      (r) =>
        `<tr><th scope="row">${rich(r.label)}</th><td class="compare__us">${CHECKMARK}<span class="visually-hidden">${esc(v.yes)}</span></td>${cell(r.self)}${cell(r.tracker)}</tr>`,
    )
    .join("");
  return `<section id="versus" class="section" aria-labelledby="versus-title" data-testid="landing-versus">
<div class="wrap">
<div class="head head--split"><h2 id="versus-title">${esc(v.title)}</h2><p>${rich(v.intro)}</p></div>
<div class="compare" tabindex="0" role="region" aria-labelledby="versus-title" data-testid="landing-versus-table"><table>
<thead><tr><th scope="col">${esc(v.feature)}</th><th scope="col" class="compare__us">Gitoodo</th><th scope="col">${esc(v.self)}</th><th scope="col">${esc(v.tracker)}</th></tr></thead>
<tbody>${rows}</tbody>
</table></div>
</div>
</section>`;
}

function faq(copy: SiteCopy): string {
  const f = copy.faq;
  const items = f.items
    .map(
      (x, i) =>
        `<details class="faq__item" data-testid="landing-faq-item-${String(i + 1)}"><summary data-testid="landing-faq-question-${String(i + 1)}">${esc(x.q)}</summary><p>${rich(x.a)}</p></details>`,
    )
    .join("");
  return `<section id="faq" class="section" aria-labelledby="faq-title" data-testid="landing-faq">
<div class="wrap">
<div class="head head--center"><h2 id="faq-title">${esc(f.title)}</h2></div>
<div class="faq">${items}</div>
</div>
</section>`;
}

/**
 * Building from source, a fallback for developers at the end of the download section: the direct
 * build with the `gitoodo` CLI bundled (scripts/build-sidecar.sh), as in README "Build from source".
 */
const BUILD_COMMANDS = [
  `git clone ${REPO_URL}.git`,
  "cd gitoodo",
  "npm ci",
  "bash scripts/build-sidecar.sh",
  "npm run tauri build -- --config src-tauri/tauri.sidecar.conf.json",
].join("\n");

/** Version, size and checksum of each installer, so a download can be verified. */
function installers(copy: SiteCopy, release: Release, lang: Lang): string {
  const f = copy.final;
  const row = (os: "mac" | "windows", name: string): string => {
    const x = release[os];
    return `<li><span class="final__file">${esc(name)} · ${esc(formatSize(x.size, lang))}</span><span class="final__sum"><abbr title="SHA-256">SHA-256</abbr> <code dir="ltr" translate="no">${esc(x.sha256)}</code></span></li>`;
  };
  return `<div class="final__files" data-testid="landing-final-files"><p>${esc(f.version.replace("{version}", release.version))}</p><ul>${row("mac", "macOS")}${row("windows", "Windows")}</ul></div>`;
}

function final(input: PageInput): string {
  const { copy, release, lang } = input;
  const f = copy.final;
  if (release === null && input.prelaunch === true) {
    const s = copy.soon;
    return `<section id="download" class="final final--soon" aria-labelledby="final-title" data-testid="landing-final">
<div class="wrap final__inner">
<p class="final__badge" data-testid="landing-final-soon-badge">${esc(s.badge)}</p>
<h2 id="final-title">${esc(s.title)}</h2><p class="lead" data-testid="landing-final-soon">${esc(s.text)}</p>
${cta(input, "final")}
</div>
</section>`;
  }
  return `<section id="download" class="final" aria-labelledby="final-title" data-testid="landing-final">
<div class="wrap final__inner">
<h2 id="final-title">${esc(f.title)}</h2><p class="lead">${esc(f.sub)}</p>
${cta(input, "final")}
${release === null ? "" : installers(copy, release, lang)}
<details class="final__dev" data-testid="landing-final-dev"><summary data-testid="landing-final-dev-toggle">${esc(f.installLabel)}</summary>
<figure class="code final__code"><pre dir="ltr" translate="no" tabindex="0" data-testid="landing-final-build"><code>${esc(BUILD_COMMANDS)}</code></pre></figure>
<p class="final__note">${rich(f.installNote)} <a href="${esc(LINKS.build)}" data-track="cta" data-track-name="final:build-guide" data-testid="landing-final-build-guide">${esc(f.installLink)}</a></p>
</details>
</div>
</section>`;
}

/** One payment way as in the app: brand tile, name, rhythm; the label names the provider. */
function supportWay(input: PageInput, root: string, way: SupportWay): string {
  const s = input.support;
  return `<li><a class="support-way" href="${esc(SUPPORT_DESTINATIONS[way])}" data-track="support" data-track-name="${way}" aria-label="${esc(s[`${way}Label`])}" title="${esc(s.opensBrowser)}" data-testid="landing-support-${way}"><span class="support-tile support-tile--${way}" aria-hidden="true"><img src="${root}assets/support/${way}.svg" alt="" width="20" height="20"></span><span class="support-way__text"><span class="support-way__name">${esc(s[way])}</span><span class="support-way__rhythm">${esc(s[`${way}Rhythm`])}</span></span></a></li>`;
}

/** Quiet support block above the footer; the app's ways, addresses and words. */
function support(input: PageInput, root: string): string {
  const s = input.support;
  return `<section id="support" class="support" aria-labelledby="support-title" data-testid="landing-support">
<div class="wrap">
<h2 id="support-title">${HEART}<span>${esc(s.title)}</span></h2>
<p>${esc(s.intro)}</p>
<ul class="support__ways">${SUPPORT_WAYS.map((way) => supportWay(input, root, way)).join("")}</ul>
<p class="support__hint muted">${esc(s.amountHint)}</p>
<ul class="support__more">
<li><span class="muted">${esc(s.more)}:</span> <a href="${esc(SUPPORT_DESTINATIONS.bmac)}" data-track="support" data-track-name="bmac" aria-label="${esc(s.bmacLabel)}" title="${esc(s.opensBrowser)}" data-testid="landing-support-bmac">${esc(s.bmac)}</a></li>
<li><span class="muted">${esc(s.freeTitle)}:</span> <a href="${esc(REPO_URL)}" data-track="support" data-track-name="star" aria-label="${esc(s.starLabel)}" data-testid="landing-support-star">${esc(s.star)}</a></li>
</ul>
</div>
</section>`;
}

/** Brand names stay as they are; the repository's own places are translated. */
const PLATFORM_NAMES: Readonly<Record<Exclude<Platform, "issues" | "discussions">, string>> = {
  github: "GitHub",
  discord: "Discord",
  matrix: "Matrix",
  mastodon: "Mastodon",
  bluesky: "Bluesky",
  x: "X",
  linkedin: "LinkedIn",
  youtube: "YouTube",
};

function communityLabel(platform: Platform, f: SiteCopy["footer"]): string {
  if (platform === "issues") return f.issues;
  if (platform === "discussions") return f.discussions;
  return PLATFORM_NAMES[platform];
}

function footer(
  input: Pick<PageInput, "copy" | "lang" | "endonyms" | "support" | "community" | "prelaunch">,
  root: string,
  page: Page,
): string {
  const { copy, lang } = input;
  const f = copy.footer;
  const n = copy.nav;
  const home = `${root}${langPath(lang)}` || "./";
  const anchor = (id: string): string => `${page === "home" ? "" : home}#${id}`;
  type Link = readonly [id: string, label: string, href: string];
  const columns: readonly (readonly [string, string, readonly Link[]])[] = [
    [
      "product",
      f.product,
      [
        ["how", n.how, anchor("how")],
        ["features", n.features, anchor("features")],
        ["download", input.prelaunch === true ? copy.soon.nav : n.download, anchor("download")],
        ["faq", n.faq, anchor("faq")],
        ["changelog", f.changelog, LINKS.changelog],
      ],
    ],
    [
      "docs",
      f.docs,
      [
        // The docs (#745) in the page language.
        ["docs", f.guide, `${root}${docsPath(lang)}`],
        ["spec", f.spec, LINKS.spec],
        ["skill", f.skill, LINKS.skill],
      ],
    ],
    [
      "community",
      f.community,
      [
        // Only the places site/community.json lists with a URL (community.ts).
        ...input.community.map(({ platform, url }): Link => [
          platform,
          communityLabel(platform, f),
          url,
        ]),
        ["contact", f.contact, LINKS.contact],
      ],
    ],
    [
      "legal",
      f.legal,
      [
        ["imprint", f.imprint, imprintUrl(lang)],
        ["privacy", f.privacy, `${root}${privacyPath(lang)}`],
        ["app-privacy", copy.privacy.appLink, LINKS.privacy],
        ["license", f.license, LINKS.license],
      ],
    ],
  ];
  // Without JavaScript the contact widget stays hidden; its mail address sits here, in the flow.
  const mail = esc(CONTACT_MAIL);
  const noScriptMail = `<noscript><p class="contact__nojs" data-testid="contact-nojs">${esc(copy.contact.noScript)} <a href="mailto:${mail}" dir="ltr" data-testid="contact-nojs-mail">${mail}</a></p></noscript>`;
  const cols = columns
    .map(
      ([id, title, links]) =>
        `<div class="footer__col"><h2 id="footer-${id}">${esc(title)}</h2><ul aria-labelledby="footer-${id}">${links.map(([lid, label, href]) => `<li><a href="${esc(href)}"${lid === "contact" ? " data-contact-open" : ""} data-testid="landing-footer-${lid}">${esc(label)}</a></li>`).join("")}${id === "community" ? `<li><a class="footer__heart" href="${anchor("support")}" data-testid="landing-footer-heart">${HEART}<span>${esc(f.support)}</span></a></li>` : ""}</ul></div>`,
    )
    .join("");
  const langs = SITE_LANGS.map(
    (l) =>
      `<li><a href="${root}${page === "privacy" ? privacyPath(l) : page === "notFound" ? langPath(l) : langPath(l) || "./"}" hreflang="${l}" lang="${l}" data-lang="${l}" data-track="language" data-track-name="${l}"${l === lang ? ' aria-current="page"' : ""} data-testid="landing-footer-lang-${l}">${esc(input.endonyms[l])}</a></li>`,
  ).join("");
  return `<footer class="footer" data-testid="landing-footer"><div class="wrap">
<div class="footer__grid">
<div class="footer__about">${lockup(home, "landing-footer-logo")}<p>${esc(f.tagline)}</p>${noScriptMail}</div>
${cols}
</div>
<div class="footer__bottom"><p>${esc(f.license)} · ${esc(PUBLISHER_NAME)}</p>
<nav class="footer__langs" aria-label="${esc(f.language)}" data-testid="landing-footer-languages"><ul>${langs}</ul></nav></div>
<p class="footer__marks" data-testid="landing-footer-trademarks">${esc(f.trademarks).replace("{license}", `<a href="${CC_BY_SA}" rel="license" dir="ltr" data-testid="landing-footer-forgejo-license">CC BY-SA 4.0</a>`)}</p>
</div></footer>`;
}

/** Licence of the Forgejo logo among the forge marks (site/src/system/brands.ts). */
const CC_BY_SA = "https://creativecommons.org/licenses/by-sa/4.0/";

const CLOSE_ICON = `<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="M6 6l12 12M18 6 6 18"/></svg>`;

/** Speech bubble of the launcher: a rounded card with a tail, drawn as a line. */
const CHAT_ICON = `<svg viewBox="0 0 24 24" aria-hidden="true" focusable="false"><path d="M5 5.5A2.5 2.5 0 0 1 7.5 3h9A2.5 2.5 0 0 1 19 5.5v7a2.5 2.5 0 0 1-2.5 2.5H11l-4.2 3.6c-.5.4-1.3.1-1.3-.6V15A2.5 2.5 0 0 1 5 12.5z"/><path d="M9 8h6M9 11h3.5"/></svg>`;

/**
 * Contact launcher bottom right (bottom left in RTL), a one-time greeting and the panel with the
 * form. client.ts (contactWidget.ts) shows the launcher and runs the form; without JavaScript the
 * footer offers the mail address in the normal flow instead (footer()), so nothing floats over the
 * page. The relay settings come from the build (site/build.ts).
 */
function contactWidget(input: Pick<PageInput, "lang" | "copy" | "relay">, root: string): string {
  const c = input.copy.contact;
  const mail = esc(CONTACT_MAIL);
  const mailLink = `<a href="mailto:${mail}" dir="ltr" data-testid="contact-mail-link">${mail}</a>`;
  const categories = CATEGORIES.map(
    (id) =>
      `<label class="contact__chip"><input type="radio" name="category" value="${id}" data-testid="contact-category-${id}"><span>${esc(c.categories[id])}</span></label>`,
  ).join("");
  return `<div class="contact" data-contact data-relay="${esc(input.relay.url)}" data-sender="${esc(input.relay.sender)}" data-lang="${input.lang}" data-testid="contact">
<div class="contact__greeting" hidden data-contact-greeting data-testid="contact-greeting">
<button type="button" class="contact__greeting-body" aria-haspopup="dialog" aria-controls="contact-panel" data-contact-greeting-open data-testid="contact-greeting-open"><span class="contact__greeting-title">${esc(c.greetingTitle)}</span><span class="contact__greeting-text">${esc(c.greetingText)}</span><span class="contact__greeting-from">${esc(c.greetingFrom)}</span></button>
<button type="button" class="contact__icon-button contact__greeting-close" aria-label="${esc(c.greetingDismiss)}" data-contact-greeting-dismiss data-testid="contact-greeting-dismiss">${CLOSE_ICON}</button>
</div>
<button type="button" class="contact__launcher" hidden aria-label="${esc(c.launcher)}" aria-haspopup="dialog" aria-expanded="false" aria-controls="contact-panel" data-contact-launcher data-testid="contact-launcher">${CHAT_ICON}</button>
<dialog id="contact-panel" class="contact__panel" aria-labelledby="contact-title" aria-describedby="contact-intro" data-contact-panel data-testid="contact-panel">
<div class="contact__head"><h2 id="contact-title" class="contact__title">${esc(c.title)}</h2><button type="button" class="contact__icon-button" aria-label="${esc(c.close)}" data-contact-close data-testid="contact-close">${CLOSE_ICON}</button></div>
<p id="contact-intro" class="contact__intro">${esc(c.intro)}</p>
<form class="contact__form" novalidate data-contact-form data-testid="contact-form">
<fieldset class="contact__categories"><legend class="contact__label">${esc(c.category)}</legend><div class="contact__chips">${categories}</div></fieldset>
<label class="contact__label" for="contact-message">${esc(c.message)}</label>
<textarea id="contact-message" class="contact__input" name="message" rows="5" maxlength="${String(MAX_MESSAGE)}" required aria-describedby="contact-message-hint" data-testid="contact-message"></textarea>
<p id="contact-message-error" class="contact__error" hidden data-contact-error="message" data-testid="contact-message-error"></p>
<p id="contact-message-hint" class="contact__hint">${esc(c.messageHint)}</p>
<label class="contact__label" for="contact-email">${esc(c.email)}</label>
<input id="contact-email" class="contact__input" name="email" type="email" inputmode="email" autocomplete="email" maxlength="${String(MAX_EMAIL)}" dir="ltr" aria-describedby="contact-email-hint" data-testid="contact-email">
<p id="contact-email-error" class="contact__error" hidden data-contact-error="email" data-testid="contact-email-error"></p>
<p id="contact-email-hint" class="contact__hint">${esc(c.emailHint)}</p>
<div class="contact__trap" aria-hidden="true"><label for="contact-website">Website</label><input id="contact-website" name="website" type="text" tabindex="-1" autocomplete="off" data-testid="contact-website"></div>
<p class="contact__privacy">${esc(c.privacy)} <a href="${esc(`${root}${privacyPath(input.lang)}`)}" data-testid="contact-privacy">${esc(c.privacyLink)}</a></p>
<div class="contact__actions"><button type="submit" class="button button--primary contact__send" data-contact-send data-testid="contact-send">${esc(c.send)}</button></div>
</form>
<p class="contact__status" role="status" aria-live="polite" data-contact-status data-testid="contact-status"></p>
<p class="contact__mail" hidden data-contact-mail data-testid="contact-mail">${esc(c.mailFallback)} ${mailLink}</p>
<div class="contact__done" hidden data-contact-done data-testid="contact-done"><button type="button" class="button button--secondary" data-contact-again data-testid="contact-again">${esc(c.again)}</button></div>
<template data-contact-texts>${esc(JSON.stringify(c.status))}</template>
</dialog>
</div>`;
}

/** Complete HTML document of one language. */
export function renderPage(input: PageInput): string {
  const { lang, copy } = input;
  const root = lang === "en" ? "" : "../";
  const dir = lang === "ar" ? "rtl" : "ltr";
  const alternates = SITE_LANGS.map(
    (l) => `<link rel="alternate" hreflang="${l}" href="${SITE_URL}${langPath(l)}">`,
  ).join("\n");
  const og = socialMeta({ lang, translated: true, ogImage: input.ogImage });
  // The hero's board capture is the largest paint above the fold.
  const heroShot = input.shot(HERO_BACK, "dark") ?? input.shot(HERO_BACK, "light");
  const posterPreload =
    heroShot === null
      ? ""
      : heroShot.webp === undefined || heroShot.webp.length === 0
        ? `\n<link rel="preload" as="image" href="${esc(`${root}shots/${heroShot.file}`)}" fetchpriority="high">`
        : `\n<link rel="preload" as="image" type="image/webp" imagesrcset="${esc(shotSrcset(root, heroShot))}" imagesizes="${shotSizes(heroShot)}" fetchpriority="high">`;
  return `<!doctype html>
<html lang="${lang}" dir="${dir}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="${csp(input.relay)}">
<meta name="referrer" content="strict-origin-when-cross-origin">
<meta name="color-scheme" content="light dark">
${themeScriptTag()}
<title>${esc(copy.meta.title)}</title>
<meta name="description" content="${esc(copy.meta.description)}">
<link rel="canonical" href="${SITE_URL}${langPath(lang)}">
${alternates}
<link rel="alternate" hreflang="x-default" href="${SITE_URL}">
<meta property="og:title" content="${esc(copy.meta.title)}">
<meta property="og:description" content="${esc(copy.meta.description)}">
<meta property="og:url" content="${SITE_URL}${langPath(lang)}">
<meta property="og:type" content="website">
${og}
${softwareJsonLd({ lang, description: copy.meta.description, release: input.release })}
<link rel="icon" href="${root}favicon.svg" type="image/svg+xml">
<link rel="stylesheet" href="${root}assets/site.css">${posterPreload}
<link rel="preconnect" href="${MATOMO_ORIGIN}">
<script defer src="${root}assets/client.js"></script>
</head>
<body data-lang="${lang}" data-page="home" data-release="${input.release === null ? (input.prelaunch === true ? "soon" : "no") : "yes"}">
<a class="skip" href="#main" data-testid="landing-skip">${esc(copy.nav.skip)}</a>
${header(input, root)}
${languageHints(input)}
<main id="main" tabindex="-1" data-testid="landing-main">
${hero(input, root)}
${renderSystem(lang)}
${stage(copy)}
${features(input, root)}
${more(input, root)}
${versus(copy)}
${faq(copy)}
${final(input)}
${support(input, root)}
</main>
${footer(input, root, "home")}
<div class="mobilebar" data-testid="landing-mobilebar">${input.prelaunch === true ? notifyButton(input, "mobilebar", "button--primary button--large") : `<a class="button button--primary button--large" data-share href="${esc(shareHref(copy))}" data-track="cta" data-track-name="mobilebar:share" data-testid="landing-mobilebar-share">${esc(copy.cta.share)}</a>`}</div>
${contactWidget(input, root)}
</body>
</html>
`;
}

/** Postal address of the publisher (the same as in its imprint). */
const PUBLISHER = [PUBLISHER_NAME, "Pappelweg 27", "39576 Stendal", "Deutschland"] as const;
/** The GbR mailbox; the same as the default `feedbackEmail` of the app (src/core/buildConfig.ts). */
const CONTACT_MAIL = "kontakt@silvio-und-maik.de";

/** Id of the element Matomo's opt-out script fills. */
const OPT_OUT_ID = "matomo-opt-out";

/**
 * One titled section of the privacy page; the body is already escaped HTML. `anchor` is a stable
 * id other places link to (the app stores link `#phone-app`).
 */
function legalSection(id: string, title: string, body: string, anchor?: string): string {
  const target = anchor === undefined ? "" : ` id="${anchor}"`;
  return `<section class="legal__section"${target} aria-labelledby="privacy-${id}-title" data-testid="privacy-${id}"><h2 id="privacy-${id}-title">${esc(title)}</h2>${body}</section>`;
}

/** Anchor of the phone app's section: `<site>/<lang>/privacy/#phone-app` (stores, the app). */
const PHONE_APP_ANCHOR = "phone-app";

/**
 * The website's privacy page in one language: publisher, hosting, the release check, the Matomo
 * statistics with Matomo's own opt-out field, browser storage, a pointer to the app's privacy
 * document, the native phone app (`#phone-app`) and the visitor's rights. Same head, footer and script as the landing page.
 */
export function renderPrivacyPage(
  input: Pick<
    PageInput,
    "lang" | "copy" | "endonyms" | "support" | "relay" | "community" | "prelaunch"
  > & { readonly ogImage?: boolean },
): string {
  const { lang, copy } = input;
  const l = copy.legal;
  const root = lang === "en" ? "../" : "../../";
  const home = `${root}${langPath(lang)}` || "./";
  const dir = lang === "ar" ? "rtl" : "ltr";
  const alternates = SITE_LANGS.map(
    (x) => `<link rel="alternate" hreflang="${x}" href="${SITE_URL}${privacyPath(x)}">`,
  ).join("\n");
  const mail = `<a href="mailto:${CONTACT_MAIL}" dir="ltr" data-testid="privacy-mail">${CONTACT_MAIL}</a>`;
  const sections = [
    legalSection(
      "controller",
      l.controllerTitle,
      `<p>${rich(l.controllerText)}</p><p class="legal__address" dir="ltr" translate="no">${PUBLISHER.map(esc).join("<br>")}<br>${mail}</p>`,
    ),
    legalSection("hosting", l.hostingTitle, `<p>${rich(l.hostingText)}</p>`),
    legalSection("releases", l.releasesTitle, `<p>${rich(l.releasesText)}</p>`),
    legalSection(
      "analytics",
      l.analyticsTitle,
      `<p>${rich(l.analyticsWhat)}</p><p>${rich(l.analyticsWhere)}</p><p>${rich(l.analyticsCookies)}</p><p>${rich(l.analyticsRetention)}</p><p>${rich(l.analyticsOptOut)}</p>
<div id="${OPT_OUT_ID}" class="legal__optout" data-testid="privacy-optout"><p class="muted">${rich(l.analyticsOptOutFallback)}</p></div>
<script src="${esc(optOutScript(lang, OPT_OUT_ID))}"></script>`,
    ),
    legalSection(
      "contact",
      l.contactTitle,
      `<p>${rich(l.contactText)}</p><p>${rich(l.contactPath)}</p>`,
    ),
    legalSection("storage", l.storageTitle, `<p>${rich(l.storageText)}</p>`),
    legalSection(
      "app",
      l.appTitle,
      `<p>${rich(l.appText)}</p><p><a href="${esc(LINKS.privacy)}" data-testid="privacy-app-link">${esc(copy.privacy.appLink)}</a></p>`,
    ),
    legalSection(
      "phone",
      l.phoneTitle,
      l.phoneText.map((p) => `<p>${rich(p)}</p>`).join(""),
      PHONE_APP_ANCHOR,
    ),
    legalSection(
      "rights",
      l.rightsTitle,
      `<p>${rich(l.rightsText)}</p><p><a href="${esc(imprintUrl(lang))}" data-testid="privacy-imprint">${esc(l.imprint)}</a></p>`,
    ),
  ].join("\n");
  return `<!doctype html>
<html lang="${lang}" dir="${dir}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="${csp(input.relay)}">
<meta name="referrer" content="strict-origin-when-cross-origin">
<meta name="color-scheme" content="light dark">
${themeScriptTag()}
<title>${esc(l.title)} – Gitoodo</title>
<meta name="description" content="${esc(l.description)}">
<link rel="canonical" href="${SITE_URL}${privacyPath(lang)}">
${alternates}
<link rel="alternate" hreflang="x-default" href="${SITE_URL}${privacyPath("en")}">
<meta property="og:title" content="${esc(l.title)} – Gitoodo">
<meta property="og:description" content="${esc(l.description)}">
<meta property="og:url" content="${SITE_URL}${privacyPath(lang)}">
<meta property="og:type" content="website">
${socialMeta({ lang, translated: true, ogImage: input.ogImage ?? false })}
<link rel="icon" href="${root}favicon.svg" type="image/svg+xml">
<link rel="stylesheet" href="${root}assets/site.css">
<link rel="preconnect" href="${MATOMO_ORIGIN}">
<script defer src="${root}assets/client.js"></script>
</head>
<body data-lang="${lang}" data-page="privacy">
<a class="skip" href="#main" data-testid="privacy-skip">${esc(copy.nav.skip)}</a>
<header class="header" data-testid="privacy-header"><div class="wrap header__inner">
${lockup(home, "privacy-logo")}
<div class="header__actions"><div class="header__prefs">${languageSwitcher({
    lang,
    label: copy.footer.language,
    endonyms: input.endonyms,
    href: (l) => `${root}${privacyPath(l)}`,
    testid: "privacy",
  })}${themeSwitcher(copy.nav.theme, "privacy")}</div></div>
</div></header>
<main id="main" class="legal" tabindex="-1" data-testid="privacy-main">
<div class="wrap legal__inner">
<p class="legal__back"><a href="${home}" data-testid="privacy-back">${esc(l.back)}</a></p>
<h1>${esc(l.title)}</h1>
<p class="lead">${rich(l.intro)}</p>
${sections}
<p class="muted legal__updated">${esc(l.updated)}</p>
</div>
</main>
${footer(input, root, "privacy")}
${contactWidget(input, root)}
</body>
</html>
`;
}

/** "Page not found" in each language, beside the links of the 404 page. */
const NOT_FOUND: Readonly<Record<Lang, string>> = {
  en: "Page not found",
  de: "Seite nicht gefunden",
  es: "Página no encontrada",
  "zh-Hans": "页面未找到",
  hi: "पेज नहीं मिला",
  ar: "الصفحة غير موجودة",
};

/**
 * The site's 404 page (GitHub Pages serves /404.html for every missing address): the landing
 * page's header and footer, one short line and each language's home and docs. GitHub Pages serves
 * it at the missing address, so every link is absolute from the site root. Not indexed, no script
 * besides the theme; the English copy frames it, each language names itself.
 */
export function renderNotFoundPage(
  input: Pick<PageInput, "copy" | "endonyms" | "support" | "relay" | "community" | "prelaunch">,
): string {
  const lang: Lang = "en";
  const root = "/";
  const rows = SITE_LANGS.map(
    (l) =>
      `<li lang="${l}" dir="${l === "ar" ? "rtl" : "ltr"}"><span class="notfound__text">${esc(NOT_FOUND[l])}</span> <a href="${root}${langPath(l)}" hreflang="${l}" data-testid="notfound-home-${l}">${esc(input.endonyms[l])}</a> · <a href="${root}${docsPath(l)}" hreflang="${l}" data-testid="notfound-docs-${l}">${esc(DOCS_COPY[l].title)}</a></li>`,
  ).join("");
  const page = { ...input, lang };
  return `<!doctype html>
<html lang="${lang}" dir="ltr">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'self'; img-src 'self'; style-src 'self'; script-src ${THEME_SCRIPT_HASH}; object-src 'none'; base-uri 'none'; form-action 'none'">
<meta name="referrer" content="strict-origin-when-cross-origin">
<meta name="color-scheme" content="light dark">
<meta name="robots" content="noindex">
${themeScriptTag()}
<title>${esc(NOT_FOUND.en)} – Gitoodo</title>
<link rel="icon" href="${root}favicon.svg" type="image/svg+xml">
<link rel="stylesheet" href="${root}assets/site.css">
</head>
<body data-lang="${lang}" data-page="notFound">
<a class="skip" href="#main" data-testid="notfound-skip">${esc(input.copy.nav.skip)}</a>
<header class="header" data-testid="notfound-header"><div class="wrap header__inner">
${lockup(root, "notfound-logo")}
</div></header>
<main id="main" class="legal" tabindex="-1" data-testid="notfound-main">
<div class="wrap legal__inner">
<h1>${esc(NOT_FOUND.en)}</h1>
<p class="lead">This address does not exist. Choose your language for the start page or the documentation.</p>
<ul class="notfound__langs" data-testid="notfound-languages">${rows}</ul>
</div>
</main>
${footer(page, root, "notFound")}
</body>
</html>
`;
}

/**
 * /en/: every other language has a folder, so the English one is a guessed address. It sends the
 * visitor to the root page, which is the English landing page, and points search engines there.
 */
export function renderEnglishRedirect(): string {
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Gitoodo</title>
<meta name="robots" content="noindex">
<meta http-equiv="refresh" content="0; url=../">
<link rel="canonical" href="${SITE_URL}">
</head>
<body><p><a href="../" data-testid="en-home">Gitoodo</a></p></body>
</html>
`;
}
