// All pages of the site as path and HTML. Loaded by site/build.ts through Vite's module runner, so
// it may import the app's i18n (endonyms, support texts) and the TypeScript copy files directly.

import { ENDONYMS, tables } from "../../src/i18n/index";
import { type RelayConfig, resolveRelay } from "./contact";
import { parseReleases, publicRelease, siteRelease, type Release } from "./release";
import { parseCommunity, type CommunityLink } from "./community";
import { SITE_COPY } from "./copy/index";
import { SITE_LANGS } from "./logic";
import {
  langPath,
  privacyPath,
  renderEnglishRedirect,
  renderNotFoundPage,
  renderPage,
  renderPrivacyPage,
  REPO_URL,
  type Shot,
  type Theme,
  type Video,
  type View,
} from "./render";
import { renderSpecIndex, renderSpecPage, SPEC_PAGE_PATH } from "./spec";
import { themeCss } from "./themeHead";

const COPY = SITE_COPY;

export interface Page {
  /** Path below the output folder, e.g. "index.html" or "de/index.html". */
  readonly path: string;
  readonly html: string;
}

/** Pixel size of a capture file below shots/, or null if it does not exist. */
export type ShotSize = (file: string) => {
  readonly width: number;
  readonly height: number;
  /** WebP renderings for the srcset, smallest first; none means the PNG alone. */
  readonly webp?: readonly { readonly file: string; readonly width: number }[];
} | null;

export interface Media {
  /** The hero video: English files plus `byLang` (site/video/gitoodo-flow.<lang>.*). */
  readonly video: Video | null;
  readonly ogImage: boolean;
  /** Where the contact widget posts; the local test sender when left out. */
  readonly relay?: RelayConfig;
  /** The installers from site/releases.json; none when left out. */
  readonly release?: Release | null;
  /** The footer's community links from site/community.json; the repository alone when left out. */
  readonly community?: readonly CommunityLink[];
  /** `VITE_REPO_PUBLIC=1`: the header links to GitHub (off when left out, like the docs). */
  readonly publicRepo?: boolean;
  /** The pre-launch build: "coming soon" instead of downloads, no repository links. */
  readonly prelaunch?: boolean;
}

export { parseCommunity, parseReleases, publicRelease, resolveRelay, siteRelease, themeCss };

/**
 * Renders every language: the landing page and the website's privacy page. Languages without their
 * own captures show the English ones; views without any capture are left out of the page.
 */
export function renderPages(
  shotSize: ShotSize,
  media: Media = { video: null, ogImage: false },
): Page[] {
  const relay = media.relay ?? resolveRelay(false, {});
  const community = media.community ?? parseCommunity({ github: REPO_URL });
  const privacy = SITE_LANGS.map((lang) => ({
    path: `${privacyPath(lang)}index.html`,
    html: renderPrivacyPage({
      lang,
      copy: COPY[lang],
      endonyms: ENDONYMS,
      support: tables[lang].support,
      relay,
      community,
      prelaunch: media.prelaunch ?? false,
      ogImage: media.ogImage,
    }),
  }));
  // Only the English root page offers the other languages, each in its own words.
  const hints = SITE_LANGS.filter((l) => l !== "en").map((l) => ({
    lang: l,
    ...COPY[l].languageHint,
  }));
  const landing = SITE_LANGS.map((lang) => {
    const shot = (view: View, theme: Theme): Shot | null => {
      for (const file of [`${lang}-${theme}-${view}.png`, `en-${theme}-${view}.png`]) {
        const size = shotSize(file);
        if (size !== null) return { file, ...size };
      }
      return null;
    };
    return {
      path: `${langPath(lang)}index.html`,
      html: renderPage({
        lang,
        copy: COPY[lang],
        endonyms: ENDONYMS,
        shot,
        video: media.video,
        ogImage: media.ogImage,
        support: tables[lang].support,
        relay,
        release: media.release ?? null,
        community,
        publicRepo: media.publicRepo ?? false,
        prelaunch: media.prelaunch ?? false,
        hints: lang === "en" ? hints : [],
      }),
    };
  });
  return [...landing, ...privacy];
}

/**
 * The question format page at its versioned address and the redirect from the unversioned one,
 * rendered from docs/question-format.md (#703).
 */
export function renderSpecPages(specMd: string): Page[] {
  return [{ path: SPEC_PAGE_PATH, html: renderSpecPage(specMd) }, renderSpecIndex()];
}

/**
 * The pages for missing addresses: GitHub Pages' /404.html and /en/, the guessed English folder,
 * which leads to the root page. Neither is indexed or listed in the sitemap.
 */
export function renderNotFoundPages(media: Media = { video: null, ogImage: false }): Page[] {
  return [
    {
      path: "404.html",
      html: renderNotFoundPage({
        copy: COPY.en,
        endonyms: ENDONYMS,
        support: tables.en.support,
        relay: media.relay ?? resolveRelay(false, {}),
        community: media.community ?? parseCommunity({ github: REPO_URL }),
        prelaunch: media.prelaunch ?? false,
      }),
    },
    { path: "en/index.html", html: renderEnglishRedirect() },
  ];
}
