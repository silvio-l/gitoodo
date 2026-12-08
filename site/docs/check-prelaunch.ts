// `npm run site:links:prelaunch`: checks the pre-launch build in site/dist (docs/release.md,
// "Pre-launch site") before it is published: any broken internal link or anchor of any page (not
// only the docs), a site/dist that is not a pre-launch build, installers, and a missing or wrong
// `CNAME` or a link to the former Pages address (site/src/domain.ts). Links into the repository
// are fine (site/src/prelaunch.ts). Needs no network and no installed packages, so
// scripts/publish-site-prelaunch.sh can run it on its own.

import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { isTextFile, SITE_HOST } from "../src/domain.ts";
import { prelaunchProblems } from "../src/prelaunch.ts";
import { siteFiles } from "./files.ts";

const root = dirname(dirname(dirname(fileURLToPath(import.meta.url))));
const out = process.argv[2] ?? join(root, "site", "dist");
if (!existsSync(join(out, "index.html"))) {
  console.error(`site:links:prelaunch: ${out}/index.html is missing, build the site first`);
  process.exit(1);
}
const report = prelaunchProblems(siteFiles(out, isTextFile));
if (report.errors.length > 0) {
  console.error(
    `site:links:prelaunch: ${String(report.broken)} broken links, ${String(report.domain)} domain problems\n${report.errors.join("\n")}`,
  );
  process.exit(1);
}
console.log(
  `site:links:prelaunch: ${String(report.pages)} pages, every link and anchor resolves, CNAME ${SITE_HOST}`,
);
