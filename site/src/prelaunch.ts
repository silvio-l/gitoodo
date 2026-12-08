// The check of a built pre-launch site (docs/release.md, "Pre-launch site"), as a pure function
// of its files so it is tested without a build; site/docs/check-prelaunch.ts runs it on site/dist.
// Links into the repository are allowed: the pre-launch site links it like the public-repo build.
// Pure and without installed packages, so plain `node` runs the check.

import { checkLinks, formatProblems } from "./docs/links.ts";
import { domainProblems } from "./domain.ts";
import { crawlProblems } from "./sitemap.ts";

/** Installers stay off the site until the first release. */
const INSTALLERS = ["install.sh", "install.ps1", "uninstall.sh", "uninstall.ps1"] as const;

export interface PrelaunchReport {
  /** HTML pages checked. */
  readonly pages: number;
  /** Broken internal links or anchors. */
  readonly broken: number;
  /** Problems with the `CNAME` file or links to the former address. */
  readonly domain: number;
  /** Every problem, one line each; empty when the site may be published. */
  readonly errors: readonly string[];
}

/**
 * Problems of a built pre-launch site. `files` maps paths below the site root to their text (at
 * least the HTML pages, the `CNAME`, robots.txt and sitemap.xml). Fails on a landing page that is
 * not a pre-launch build, on installers, on any broken internal link or anchor of any page, on
 * domain problems and on a missing or wrong robots.txt or sitemap.xml.
 */
export function prelaunchProblems(files: ReadonlyMap<string, string>): PrelaunchReport {
  const pages = [...files.keys()].filter((p) => p.endsWith(".html"));
  const errors: string[] = [];
  const landings = pages.filter(
    (p) => /(?:^|\/)index\.html$/.test(p) && files.get(p)?.includes('data-page="home"') === true,
  );
  for (const page of landings) {
    if (files.get(page)?.includes('data-release="soon"') !== true) {
      errors.push(`  ${page}: not a pre-launch page (build with --prelaunch)`);
    }
  }
  if (landings.length === 0) errors.push("  no landing page found");
  for (const script of INSTALLERS) {
    if (files.has(script)) errors.push(`  ${script}: installers are not served before the release`);
  }
  const domain = domainProblems(files);
  errors.push(...domain);
  errors.push(...crawlProblems(files));
  const broken = checkLinks(files, pages);
  if (broken.length > 0) errors.push(formatProblems(broken));
  return { pages: pages.length, broken: broken.length, domain: domain.length, errors };
}
