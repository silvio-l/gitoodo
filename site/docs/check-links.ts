// `npm run site:links`: checks the links and anchors of the built docs in site/dist again, without
// rebuilding (site:build already runs the same check and fails on a problem). Exit code 1 on any
// broken link, a missing or wrong `CNAME` or a link to the former Pages address
// (site/src/domain.ts), and on a missing or wrong robots.txt or sitemap.xml (site/src/sitemap.ts);
// needs no network.

import { existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { domainProblems, isTextFile, SITE_HOST } from "../src/domain.ts";
import { crawlProblems } from "../src/sitemap.ts";
import { docsLinkProblems, loadDocs } from "./build.ts";
import { siteFiles } from "./files.ts";

const root = dirname(dirname(dirname(fileURLToPath(import.meta.url))));
const out = join(root, "site", "dist");
if (!existsSync(join(out, "docs", "index.html"))) {
  console.error("site:links: site/dist/docs is missing, run `npm run site:build` first");
  process.exit(1);
}
const problems = docsLinkProblems(await loadDocs(root), out);
if (problems !== null) {
  console.error(problems);
  process.exit(1);
}
const text = siteFiles(out, isTextFile);
const domain = domainProblems(text);
if (domain.length > 0) {
  console.error(`site:links: ${String(domain.length)} domain problems\n${domain.join("\n")}`);
  process.exit(1);
}
const crawl = crawlProblems(text);
if (crawl.length > 0) {
  console.error(`site:links: ${String(crawl.length)} crawl file problems\n${crawl.join("\n")}`);
  process.exit(1);
}
console.log(
  `site:links: every link and anchor of the docs resolves, CNAME ${SITE_HOST}, robots.txt and sitemap.xml`,
);
