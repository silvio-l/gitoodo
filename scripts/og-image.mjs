// Renders the social preview site/og.png (1200 x 630, og:image of every landing page): the lockup,
// the English hero eyebrow and headline (site/src/copy/en.ts) and the real board capture
// (site/shots/en-light-wide-02-dashboard.png) on the hero's teal-tinted field. Rerun it after the
// headline or the captures change; site/build.ts copies the file and adds the og:image tags.
//
// Usage: node scripts/og-image.mjs
// Needs: PUPPETEER_CORE and CHROME as for scripts/site-shots.mjs. Not part of the repo's
// dependencies on purpose.

import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const puppeteerPath = process.env.PUPPETEER_CORE;
const chrome = process.env.CHROME;
if (!puppeteerPath || !chrome) {
  console.error("og-image: set PUPPETEER_CORE and CHROME (see scripts/site-shots.mjs)");
  process.exit(1);
}
const puppeteer = createRequire(import.meta.url)(puppeteerPath);

const en = readFileSync(join(repo, "site", "src", "copy", "en.ts"), "utf8");
const hero = /hero: \{\s*eyebrow: "([^"]+)",\s*headline: "([^"]+)"/.exec(en);
if (hero === null) throw new Error("og-image: no hero eyebrow and headline in copy/en.ts");
const [, eyebrow, headline] = hero;
const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;");
const lockup = readFileSync(join(repo, "assets", "brand", "gitoodo-lockup.svg"), "utf8");
const board = pathToFileURL(join(repo, "site", "shots", "en-light-wide-02-dashboard.png")).href;

const html = `<!doctype html><html><head><meta charset="utf-8"><style>
html,body{margin:0}
body{width:1200px;height:630px;overflow:hidden;position:relative;font-family:-apple-system,system-ui,"Segoe UI",sans-serif;color:#17171a;
  background:color-mix(in oklab,#29aea9 12%,#fff);
  background-image:radial-gradient(color-mix(in oklab,#126b67 30%,transparent) 1px,transparent 1.2px);background-size:22px 22px}
.text{position:absolute;left:72px;top:72px;width:560px}
.lockup svg{width:230px;height:auto;display:block}
.eyebrow{display:inline-block;margin-top:44px;padding:7px 14px;border:1px solid #c4c4cc;border-radius:999px;background:#fff;font-size:17px;font-weight:600}
h1{margin:22px 0 0;font-size:64px;line-height:1.04;letter-spacing:-0.035em;font-weight:700}
.shot{position:absolute;left:660px;top:96px;width:760px;border-radius:14px;border:1px solid #c4c4cc;background:#fff;
  box-shadow:0 1px 2px rgb(10 40 38/8%),0 12px 32px -8px rgb(10 40 38/16%),0 48px 96px -32px rgb(10 60 56/30%)}
.shot img{display:block;width:100%;border-radius:14px}
</style></head><body>
<div class="text"><div class="lockup">${lockup}</div><div class="eyebrow">${esc(eyebrow)}</div><h1>${esc(headline)}</h1></div>
<div class="shot"><img src="${board}" alt=""></div>
</body></html>`;

const dir = mkdtempSync(join(tmpdir(), "gitoodo-og-"));
const page = join(dir, "og.html");
writeFileSync(page, html);
const browser = await puppeteer.launch({ executablePath: chrome, headless: true });
try {
  const tab = await browser.newPage();
  await tab.setViewport({ width: 1200, height: 630, deviceScaleFactor: 1 });
  await tab.goto(pathToFileURL(page).href, { waitUntil: "load" });
  await tab.screenshot({ path: join(repo, "site", "og.png"), type: "png" });
} finally {
  await browser.close();
  rmSync(dir, { recursive: true, force: true });
}
console.log("og-image: wrote site/og.png");
