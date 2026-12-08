// The website's custom domain (GitHub Pages, gitoodo.com). Every build writes it into a `CNAME`
// file at the root: GitHub Pages reads the domain of a branch-published site from that file, so a
// force-push of the pre-launch branch without it would drop the domain. The checks of the built
// site (site/docs/check-prelaunch.ts, site/docs/check-links.ts) fail without it and on any link
// to the former Pages address. Pure and without installed packages, so plain `node` runs the checks.

import { SITE_URL } from "../../src/question/specUrl.ts";

/** Host of the website, e.g. `gitoodo.com`; the content of the `CNAME` file. */
export const SITE_HOST = new URL(SITE_URL).host;

/**
 * The address the site was published under before the custom domain: no build may link it. The
 * bare host stays allowed, it is the target of the `www` DNS record (docs/release.md).
 */
const RETIRED_ADDRESSES: readonly string[] = ["silvio-l.github.io/gitoodo", "//silvio-l.github.io"];

/** The `CNAME` file of every build. */
export function cnameFile(): string {
  return `${SITE_HOST}\n`;
}

/** Files whose text the domain check reads (the rest only counts as present). */
export function isTextFile(path: string): boolean {
  return (
    path === "CNAME" || /\.(?:html|css|js|json|svg|txt|xml|vtt|webmanifest|sh|ps1)$/i.test(path)
  );
}

/**
 * Problems of a built site with its custom domain: the `CNAME` file must name SITE_HOST, and no
 * text file may name the former address. `files` maps paths below the site root to their text.
 */
export function domainProblems(files: ReadonlyMap<string, string>): string[] {
  const problems: string[] = [];
  const cname = files.get("CNAME");
  if (cname === undefined) {
    problems.push(`  CNAME: missing, GitHub Pages would drop the custom domain ${SITE_HOST}`);
  } else if (cname.trim() !== SITE_HOST) {
    problems.push(`  CNAME: names "${cname.trim()}", not ${SITE_HOST}`);
  }
  for (const [path, text] of files) {
    const hit = RETIRED_ADDRESSES.find((address) => text.includes(address));
    if (hit !== undefined) problems.push(`  ${path}: names the former address ${hit}`);
  }
  return problems;
}
