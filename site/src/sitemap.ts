// robots.txt and sitemap.xml of the built site, generated from the pages site/build.ts wrote (not a
// hand-kept list): every indexable page with its canonical address and the language versions it
// names itself (hreflang, x-default). Redirect pages (/en/, /spec/questions/), pages that point
// their canonical elsewhere and `noindex` pages (404.html) are left out. The checks of the built
// site (site/docs/check-links.ts, site/src/prelaunch.ts) run `crawlProblems`. Pure and without
// installed packages, so plain `node` runs it.

import { SITE_URL } from "../../src/question/specUrl.ts";

export const ROBOTS_FILE = "robots.txt";
export const SITEMAP_FILE = "sitemap.xml";

/** Every crawler may read everything; the sitemap lists the pages. */
export function robotsTxt(): string {
  return `User-agent: *\nAllow: /\n\nSitemap: ${SITE_URL}${SITEMAP_FILE}\n`;
}

/** One address of the sitemap with its language versions. */
export interface SitemapEntry {
  readonly loc: string;
  readonly alternates: readonly { readonly hreflang: string; readonly href: string }[];
}

const ENTITIES: Readonly<Record<string, string>> = {
  "&amp;": "&",
  "&quot;": '"',
  "&#39;": "'",
  "&lt;": "<",
  "&gt;": ">",
};

function unescapeHtml(text: string): string {
  return text.replace(/&(amp|quot|#39|lt|gt);/g, (all) => ENTITIES[all] ?? all);
}

function escapeXml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

/** Address of a built page: the folder of an index.html below the site root. */
function pageUrl(path: string): string {
  return `${SITE_URL}${path.slice(0, -"index.html".length)}`;
}

/**
 * The indexable pages of a built site, root first, then by address. `files` maps paths below the
 * site root to their text (at least the HTML pages).
 */
export function sitemapEntries(files: ReadonlyMap<string, string>): SitemapEntry[] {
  const entries: SitemapEntry[] = [];
  for (const [path, html] of files) {
    if (!/(?:^|\/)index\.html$/.test(path)) continue;
    if (/<meta http-equiv="refresh"/i.test(html)) continue;
    if (/<meta name="robots" content="[^"]*noindex/i.test(html)) continue;
    const loc = pageUrl(path);
    const canonical = /<link rel="canonical" href="([^"]+)">/.exec(html)?.[1];
    if (canonical === undefined || unescapeHtml(canonical) !== loc) continue;
    const alternates = [
      ...html.matchAll(/<link rel="alternate" hreflang="([^"]+)" href="([^"]+)">/g),
    ]
      .map((m) => ({ hreflang: m[1] ?? "", href: unescapeHtml(m[2] ?? "") }))
      .filter((a) => a.href.startsWith(SITE_URL));
    entries.push({ loc, alternates });
  }
  return entries.sort((a, b) =>
    a.loc === SITE_URL ? -1 : b.loc === SITE_URL ? 1 : a.loc.localeCompare(b.loc),
  );
}

/** The sitemap (sitemaps.org 0.9) with the language versions as xhtml:link alternates. */
export function sitemapXml(entries: readonly SitemapEntry[]): string {
  const urls = entries.map((e) => {
    const links = e.alternates.map(
      (a) =>
        `\n    <xhtml:link rel="alternate" hreflang="${escapeXml(a.hreflang)}" href="${escapeXml(a.href)}"/>`,
    );
    return `  <url>\n    <loc>${escapeXml(e.loc)}</loc>${links.join("")}\n  </url>`;
  });
  return `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">
${urls.join("\n")}
</urlset>
`;
}

/**
 * Problems of the crawl files of a built site: robots.txt must name the sitemap, the sitemap must
 * list the root page, and every address in it must be a page of the build.
 */
export function crawlProblems(files: ReadonlyMap<string, string>): string[] {
  const problems: string[] = [];
  const robots = files.get(ROBOTS_FILE);
  if (robots === undefined) problems.push(`  ${ROBOTS_FILE}: missing`);
  else if (!robots.includes(`Sitemap: ${SITE_URL}${SITEMAP_FILE}`)) {
    problems.push(`  ${ROBOTS_FILE}: does not name ${SITE_URL}${SITEMAP_FILE}`);
  }
  const sitemap = files.get(SITEMAP_FILE);
  if (sitemap === undefined) {
    problems.push(`  ${SITEMAP_FILE}: missing`);
    return problems;
  }
  const locs = [...sitemap.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => unescapeHtml(m[1] ?? ""));
  if (!locs.includes(SITE_URL)) problems.push(`  ${SITEMAP_FILE}: does not list ${SITE_URL}`);
  for (const loc of locs) {
    const path = loc.startsWith(SITE_URL) ? `${loc.slice(SITE_URL.length)}index.html` : null;
    if (path === null || !files.has(path)) {
      problems.push(`  ${SITEMAP_FILE}: ${loc} is not a page of the build`);
    }
  }
  return problems;
}
