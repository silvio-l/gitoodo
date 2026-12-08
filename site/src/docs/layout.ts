// The frame of every docs page (#745): header with search and version badge, the left navigation of
// both sections, the article with its table of contents, previous/next and the "Edit on GitHub"
// link, and the footer with the languages. Static HTML; site/src/docs/client.ts adds search, copy
// buttons and the narrow-screen menu. No tracking and no third origin: the docs load only their own
// stylesheet, script and search index.

import type { Lang } from "../../../src/i18n/define";
import { ENDONYMS } from "../../../src/i18n/index";
import { SITE_URL } from "../../../src/question/specUrl";
import { SITE_LANGS } from "../logic";
import { SITE_COPY } from "../copy/index";
import {
  esc,
  languageSwitcher,
  langPath,
  lockup,
  privacyPath,
  socialMeta,
  themeSwitcher,
} from "../render";
import { THEME_SCRIPT_HASH, themeScriptTag } from "../themeHead";
import { DOCS_COPY, fill } from "./copy";
import type { Heading } from "./markdown";
import { homePath, relative } from "./registry";
import type { DocsVersion } from "./version";

const REPO_URL = "https://github.com/silvio-l/gitoodo";
/** Branch the "Edit on GitHub" links open: the public repository has `main` (docs/release.md, export). */
const EDIT_URL = `${REPO_URL}/edit/main/`;

const CSP = [
  "default-src 'self'",
  "img-src 'self'",
  "style-src 'self'",
  `script-src 'self' ${THEME_SCRIPT_HASH}`,
  "connect-src 'self'",
  "object-src 'none'",
  "base-uri 'none'",
  "form-action 'none'",
].join("; ");

/** One link of the left navigation. */
export interface NavLink {
  readonly title: string;
  /** Folder below the site root. */
  readonly folder: string;
}

export interface NavSection {
  readonly id: string;
  readonly title: string;
  /** Start page of the section. */
  readonly folder: string;
  readonly groups: readonly { readonly title: string; readonly links: readonly NavLink[] }[];
}

export interface Frame {
  /** Language of the frame (navigation, notes). */
  readonly lang: Lang;
  /** Language of the article body: English for the developer docs and untranslated pages. */
  readonly contentLang: Lang;
  /** Folder of this page below the site root, e.g. "docs/de/board/". */
  readonly folder: string;
  readonly title: string;
  readonly description: string;
  /** Group label above the title, if any. */
  readonly eyebrow: string | null;
  readonly body: string;
  readonly headings: readonly Heading[];
  readonly nav: readonly NavSection[];
  readonly previous: NavLink | null;
  readonly next: NavLink | null;
  /** Repository path of the page's source, for "Edit on GitHub". */
  readonly source: string | null;
  /** Folder of this page in each language, for the language links; null for English-only pages. */
  readonly languages: Readonly<Record<Lang, string>> | null;
  /** The body is the English text of a page without a translation. */
  readonly fallback: boolean;
  /** Parts of the body (text written for the docs) are English, the rest is translated. */
  readonly partial: boolean;
  /**
   * The repository is public (`VITE_REPO_PUBLIC=1`, the switch of the app's GitHub links): only then
   * the frame links to GitHub (header, "Edit on GitHub", licence); before that those would be 404s.
   */
  readonly publicRepo: boolean;
  /** site/og.png is beside the pages: the shared social preview image (off when left out). */
  readonly ogImage?: boolean;
  readonly version: DocsVersion;
}

function testid(text: string): string {
  return text
    .replace(/[^A-Za-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .toLowerCase();
}

function versionBadge(frame: Frame): string {
  const copy = DOCS_COPY[frame.lang];
  const v = frame.version;
  const title = v.released
    ? fill(copy.versionRelease, { release: v.label })
    : v.after === null
      ? copy.versionPrelaunch
      : fill(copy.versionDev, { release: v.after });
  return `<span class="docs-version" title="${esc(title)}" data-version="${esc(v.label)}"><span class="visually-hidden">${esc(copy.version)}: </span><span dir="ltr">${esc(v.label)}</span><span class="visually-hidden"> (${esc(title)})</span></span>`;
}

/** Folder of this page in `lang`; English-only pages (developer docs) offer each docs home. */
function languageFolder(frame: Frame, lang: Lang): string {
  return relative(frame.folder, frame.languages?.[lang] ?? homePath(lang));
}

function header(frame: Frame, root: string): string {
  const copy = DOCS_COPY[frame.lang];
  const site = `${root}${langPath(frame.lang)}` || "./";
  const home = relative(frame.folder, homePath(frame.lang));
  // The landing page's language and theme switch (render.ts), so both headers behave the same.
  const langs = languageSwitcher({
    lang: frame.lang,
    label: copy.language,
    endonyms: ENDONYMS,
    href: (l) => languageFolder(frame, l),
    testid: "docs",
  });
  const prefs = `<div class="header__prefs">${langs}${themeSwitcher(SITE_COPY[frame.lang].nav.theme, "docs")}</div>`;
  return `<header class="docs-header" data-testid="docs-header"><div class="docs-header__inner">
${lockup(site, "docs-logo")}
<a class="docs-header__title" href="${home}" data-testid="docs-home">${esc(copy.title)}</a>
${versionBadge(frame)}
<div class="docs-header__tools">
<div class="docs-search" role="search" data-testid="docs-search">
<label class="visually-hidden" for="docs-search-input">${esc(copy.search)}</label>
<input id="docs-search-input" class="docs-search__input" type="search" placeholder="${esc(copy.searchPlaceholder)}" autocomplete="off" spellcheck="false" aria-describedby="docs-search-hint" aria-controls="docs-search-results" aria-expanded="false" role="combobox" aria-autocomplete="list" data-testid="docs-search-input">
<p id="docs-search-hint" class="visually-hidden">${esc(copy.searchHint)}</p>
<div id="docs-search-results" class="docs-search__results" role="listbox" aria-label="${esc(copy.search)}" hidden data-empty="${esc(copy.searchEmpty)}" data-testid="docs-search-results"></div>
<p id="docs-search-status" class="visually-hidden" role="status" aria-live="polite" aria-atomic="true" data-count="${esc(copy.searchCount)}" data-testid="docs-search-status"></p>
</div>
${prefs}
<button type="button" class="docs-menu" aria-controls="docs-nav" aria-expanded="false" hidden data-testid="docs-menu">${esc(copy.menu)}</button>
</div>
${frame.publicRepo ? `<a class="docs-header__link" href="${REPO_URL}" data-testid="docs-github">GitHub</a>` : ""}
${installLink(frame, root)}
</div></header>`;
}

/**
 * The pre-launch site (docs/release.md, "Pre-launch site"): no release yet, so the docs version
 * follows none (version.ts). The landing page then offers "Get notified" instead of the installers.
 */
function isPrelaunch(version: DocsVersion): boolean {
  return !version.released && version.after === null;
}

/**
 * The way from the docs to the download (MKT-045): a quiet header button to the landing page's
 * download section in the page's language, labelled like the landing page's own header button
 * ("Install", on the pre-launch site "Get notified"). Ink, never the hero's magenta (DESIGN.md →
 * Brand, site/TASTE.md); a plain link, so the docs still load no tracker.
 */
function installLink(frame: Frame, root: string): string {
  const nav = SITE_COPY[frame.lang];
  const label = isPrelaunch(frame.version) ? nav.soon.nav : nav.nav.download;
  return `<a class="docs-install" href="${root}${langPath(frame.lang)}#download" data-testid="docs-install">${esc(label)}</a>`;
}

function nav(frame: Frame): string {
  const copy = DOCS_COPY[frame.lang];
  const sections = frame.nav
    .map((section) => {
      const groups = section.groups
        .map((group, g) => {
          const id = `docs-nav-${section.id}-${String(g)}`;
          const links = group.links
            .map((link) => {
              const current = link.folder === frame.folder ? ' aria-current="page"' : "";
              return `<li><a href="${relative(frame.folder, link.folder)}"${current} data-testid="docs-nav-${testid(link.folder)}">${esc(link.title)}</a></li>`;
            })
            .join("");
          return `<p class="docs-nav__group" id="${id}">${esc(group.title)}</p><ul aria-labelledby="${id}">${links}</ul>`;
        })
        .join("");
      const current = section.folder === frame.folder ? ' aria-current="page"' : "";
      return `<div class="docs-nav__section"><p class="docs-nav__title"><a href="${relative(frame.folder, section.folder)}"${current} data-testid="docs-nav-section-${section.id}">${esc(section.title)}</a></p>${groups}</div>`;
    })
    .join("");
  return `<nav id="docs-nav" class="docs-nav" aria-label="${esc(copy.navLabel)}" data-testid="docs-nav">${sections}</nav>`;
}

function toc(frame: Frame, inline: boolean): string {
  const copy = DOCS_COPY[frame.lang];
  if (frame.headings.length < 2) return "";
  const items = frame.headings
    .map(
      (h) =>
        `<li class="docs-toc__l${String(h.level)}"><a href="#${esc(h.id)}" data-testid="docs-toc-${inline ? "inline-" : ""}${esc(h.id)}">${esc(h.text)}</a></li>`,
    )
    .join("");
  if (inline) {
    return `<details class="docs-toc-inline" data-testid="docs-toc-inline"><summary data-testid="docs-toc-inline-toggle">${esc(copy.onThisPage)}</summary><ol>${items}</ol></details>`;
  }
  return `<aside class="docs-toc" aria-labelledby="docs-toc-title" data-testid="docs-toc"><h2 id="docs-toc-title">${esc(copy.onThisPage)}</h2><ol>${items}</ol></aside>`;
}

function pager(frame: Frame): string {
  const copy = DOCS_COPY[frame.lang];
  if (frame.previous === null && frame.next === null) return "";
  const link = (kind: "previous" | "next", target: NavLink | null) =>
    target === null
      ? "<span></span>"
      : `<a class="docs-pager__${kind}" href="${relative(frame.folder, target.folder)}" rel="${kind === "previous" ? "prev" : "next"}" data-testid="docs-pager-${kind}"><span class="docs-pager__label">${esc(kind === "previous" ? copy.previous : copy.next)}</span><span class="docs-pager__title">${esc(target.title)}</span></a>`;
  return `<nav class="docs-pager" aria-label="${esc(`${copy.previous} / ${copy.next}`)}" data-testid="docs-pager">${link("previous", frame.previous)}${link("next", frame.next)}</nav>`;
}

function footer(frame: Frame, root: string): string {
  const copy = DOCS_COPY[frame.lang];
  const langs =
    frame.languages === null
      ? `<p class="docs-muted">${esc(copy.devEnglish)}</p>`
      : `<nav class="docs-footer__langs" aria-label="${esc(copy.language)}" data-testid="docs-languages"><ul>${SITE_LANGS.map(
          (l) =>
            `<li><a href="${languageFolder(frame, l)}" hreflang="${l}" lang="${l}" data-lang="${l}"${l === frame.lang ? ' aria-current="page"' : ""} data-testid="docs-lang-${l}">${esc(ENDONYMS[l])}</a></li>`,
        ).join("")}</ul></nav>`;
  return `<footer class="docs-footer" data-testid="docs-footer"><div class="docs-footer__inner">
${langs}
<ul class="docs-footer__links">
<li><a href="${root}${langPath(frame.lang)}" data-testid="docs-footer-site">${esc(copy.website)}</a></li>
<li><a href="${root}${privacyPath(frame.lang)}" data-testid="docs-footer-privacy">${esc(copy.pages.privacy)}</a></li>
<li>${frame.publicRepo ? `<a href="${REPO_URL}/blob/main/LICENSE" data-testid="docs-footer-license">MIT</a>` : "MIT"}</li>
</ul>
</div></footer>`;
}

/** Complete HTML document of one docs page. */
export function renderFrame(frame: Frame): string {
  const copy = DOCS_COPY[frame.lang];
  const root = relative(frame.folder, "");
  const docsRoot = relative(frame.folder, "docs/");
  const dir = frame.lang === "ar" ? "rtl" : "ltr";
  const bodyDir = frame.contentLang === "ar" ? "rtl" : "ltr";
  const alternates =
    frame.languages === null
      ? ""
      : `${SITE_LANGS.map((l) => `<link rel="alternate" hreflang="${l}" href="${SITE_URL}${frame.languages?.[l] ?? ""}">`).join("\n")}\n<link rel="alternate" hreflang="x-default" href="${SITE_URL}${frame.languages.en}">`;
  const contentAttrs =
    frame.contentLang === frame.lang ? "" : ` lang="${frame.contentLang}" dir="${bodyDir}"`;
  const note = frame.fallback
    ? `<p class="docs-note" role="note" data-testid="docs-fallback">${esc(fill(copy.fallback, { language: ENDONYMS[frame.lang] }))}</p>`
    : frame.partial
      ? `<p class="docs-note" role="note" data-testid="docs-fallback-partial">${esc(fill(copy.fallbackPartial, { language: ENDONYMS[frame.lang] }))}</p>`
      : "";
  const eyebrow = frame.eyebrow === null ? "" : `<p class="docs-eyebrow">${esc(frame.eyebrow)}</p>`;
  const edit =
    frame.source === null || !frame.publicRepo
      ? ""
      : `<a class="docs-edit" href="${esc(EDIT_URL + frame.source)}" data-testid="docs-edit">${esc(copy.edit)}</a>`;
  const meta = `<div class="docs-meta">${edit}<span class="docs-meta__version">${esc(copy.version)}: <span dir="ltr">${esc(frame.version.label)}</span></span></div>`;
  const pageTitle =
    frame.title === copy.title ? `${copy.title} – Gitoodo` : `${frame.title} – Gitoodo`;
  return `<!doctype html>
<html lang="${frame.lang}" dir="${dir}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="${CSP}">
<meta name="referrer" content="strict-origin-when-cross-origin">
<meta name="color-scheme" content="light dark">
${themeScriptTag()}
<title>${esc(pageTitle)}</title>
<meta name="description" content="${esc(frame.description)}">
<meta name="docs-version" content="${esc(frame.version.label)}">
<link rel="canonical" href="${SITE_URL}${frame.folder}">
${alternates}
<meta property="og:title" content="${esc(pageTitle)}">
<meta property="og:description" content="${esc(frame.description)}">
<meta property="og:url" content="${SITE_URL}${frame.folder}">
<meta property="og:type" content="article">
${socialMeta({ lang: frame.lang, translated: frame.languages !== null, ogImage: frame.ogImage ?? false })}
<link rel="icon" href="${root}favicon.svg" type="image/svg+xml">
<link rel="stylesheet" href="${root}assets/docs.css">
<script defer src="${root}assets/docs.js"></script>
</head>
<body class="docs" data-lang="${frame.lang}" data-docs-root="${docsRoot}" data-search-index="${docsRoot}search/${frame.lang}.json" data-copied="${esc(copy.copied)}">
<a class="skip" href="#main" data-testid="docs-skip">${esc(copy.skip)}</a>
${header(frame, root)}
<div class="docs-layout">
${nav(frame)}
<main id="main" class="docs-main" tabindex="-1" data-testid="docs-main">
<article class="docs-article">
${eyebrow}<h1>${esc(frame.title)}</h1>
${note}${toc(frame, true)}
<div class="docs-body"${contentAttrs}>
${frame.body}
</div>
${meta}
</article>
${pager(frame)}
</main>
${toc(frame, false)}
</div>
${footer(frame, root)}
</body>
</html>
`;
}
