// Link check of the built site (#745): every relative link, image and script of an HTML page must
// name a file of the build, and every anchor an element id on the target page. External addresses
// (https:, mailto:) are not fetched; the build needs no network. site/docs/build.ts runs it after
// writing the pages and fails the build on any problem; `npm run site:links` checks site/dist again.

export interface LinkProblem {
  /** Page with the link, below the site root. */
  readonly page: string;
  readonly href: string;
  readonly reason: string;
}

const ENTITIES: Readonly<Record<string, string>> = {
  "&amp;": "&",
  "&quot;": '"',
  "&#39;": "'",
  "&lt;": "<",
  "&gt;": ">",
};

function unescape(text: string): string {
  return text.replace(/&(amp|quot|#39|lt|gt);/g, (all) => ENTITIES[all] ?? all);
}

/** Every link-like attribute value of the page: href, src and the URLs of a srcset. */
export function linksOf(html: string): string[] {
  const out: string[] = [];
  // Only real tags: text inside <code> or <pre> is escaped and never matches.
  for (const tag of html.matchAll(/<(a|link|img|script|source|video|track)\b[^>]*>/gi)) {
    const text = tag[0];
    for (const attr of text.matchAll(/\s(href|src|poster)="([^"]*)"/gi)) out.push(attr[2] ?? "");
    const srcset = /\ssrcset="([^"]*)"/i.exec(text)?.[1];
    if (srcset !== undefined) {
      for (const part of srcset.split(",")) {
        const url = part.trim().split(/\s+/)[0];
        if (url !== undefined && url !== "") out.push(url);
      }
    }
  }
  return out.map(unescape);
}

/** Ids a page defines (anchors may point at any of them). */
export function idsOf(html: string): Set<string> {
  const ids = new Set<string>();
  for (const m of html.matchAll(/\sid="([^"]+)"/g)) ids.add(unescape(m[1] ?? ""));
  for (const m of html.matchAll(/<a\b[^>]*\sname="([^"]+)"/g)) ids.add(unescape(m[1] ?? ""));
  return ids;
}

/**
 * Problems of the links on `pages` (HTML file paths below the site root), resolved against
 * `files`: every file of the build, HTML files with their content (for anchors), others empty.
 */
export function checkLinks(
  files: ReadonlyMap<string, string>,
  pages: Iterable<string>,
): LinkProblem[] {
  const problems: LinkProblem[] = [];
  const idCache = new Map<string, Set<string>>();
  const ids = (path: string): Set<string> => {
    let found = idCache.get(path);
    if (found === undefined) {
      found = idsOf(files.get(path) ?? "");
      idCache.set(path, found);
    }
    return found;
  };
  for (const page of pages) {
    const html = files.get(page) ?? "";
    for (const href of linksOf(html)) {
      if (href === "") {
        problems.push({ page, href, reason: "empty link" });
        continue;
      }
      // External addresses and protocol-relative ones are not part of the build.
      if (/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith("//")) continue;
      const url = new URL(href, `https://site.invalid/${page}`);
      if (url.host !== "site.invalid") continue;
      let path: string;
      try {
        path = decodeURIComponent(url.pathname.slice(1));
      } catch {
        problems.push({ page, href, reason: "malformed address" });
        continue;
      }
      if (path === "" || path.endsWith("/")) path = `${path}index.html`;
      if (!files.has(path)) {
        const folder = files.has(`${path}/index.html`) ? " (add a trailing slash)" : "";
        problems.push({ page, href, reason: `no file ${path}${folder}` });
        continue;
      }
      const anchor = url.hash.slice(1);
      if (anchor === "" || !path.endsWith(".html")) continue;
      const id = decodeURIComponent(anchor);
      if (!ids(path).has(id)) problems.push({ page, href, reason: `no id "${id}" in ${path}` });
    }
  }
  return problems;
}

/** One line per problem, for the build log. */
export function formatProblems(problems: readonly LinkProblem[]): string {
  return problems.map((p) => `  ${p.page}: ${p.href} → ${p.reason}`).join("\n");
}
