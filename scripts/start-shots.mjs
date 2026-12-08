// Captures the start dialog and the in-place load lines (#1421) from the browser demo with a slow
// start (`?stagger=<ms>&trouble`: the forges answer slowly, the services restart as after an
// update, one worker machine never answers). No desktop app, no account, no network.
//
// Writes docs/startup-shots/<lang>-<theme>-<shot>.png (a 1200 x 760 window at 1x): the dialog in
// each of its steps, then, after "Start now" in the dialog, the lists that still load in place
// with the status bar's chip.
//
// Usage: node scripts/start-shots.mjs [lang ...]   (default: de en)
// Needs: npm ci at the repo root, PUPPETEER_CORE (path to a puppeteer-core package, e.g. from
// `npm install --prefix /tmp/pp puppeteer-core`, then /tmp/pp/node_modules/puppeteer-core) and
// CHROME (a Chrome or chrome-headless-shell binary). Set DUMP=1 to print the visible test ids at
// each shot instead of writing files.

import { mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { createServer } from "vite";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const out = join(repo, "docs", "startup-shots");
const langs = process.argv.length > 2 ? process.argv.slice(2) : ["de", "en"];
const THEMES = (process.env.THEMES ?? "light dark").split(" ");
const SIZE = { width: 1200, height: 760 };
const DUMP = process.env.DUMP === "1";
/** The demo's base step: slow enough that every step can be seen. */
const STEP_MS = 700;

const { PUPPETEER_CORE, CHROME } = process.env;
if (!PUPPETEER_CORE || !CHROME) throw new Error("set PUPPETEER_CORE and CHROME (see the header)");
const entry = join(PUPPETEER_CORE, "lib", "esm", "puppeteer", "puppeteer-core.js");
const puppeteer = (await import(pathToFileURL(entry).href)).default;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const sel = (id) => `[data-testid="${id}"]`;

async function testids(page) {
  return page.$$eval("[data-testid]", (els) =>
    els.filter((e) => e.getClientRects().length > 0).map((e) => e.dataset.testid),
  );
}

async function shot(page, lang, theme, name) {
  if (DUMP) {
    console.log(`--- ${lang} ${theme} ${name}\n${(await testids(page)).join(" ")}`);
    return;
  }
  await page.screenshot({ path: join(out, `${lang}-${theme}-${name}.png`) });
}

/** Waits until the dialog's step `id` is in `state`. */
async function stepIn(page, id, state, timeout = 90_000) {
  await page.waitForSelector(`${sel(`start-step-${id}`)}[data-state="${state}"]`, { timeout });
  await sleep(300);
}

async function capture(browser, url, lang, theme) {
  const context = await browser.createBrowserContext();
  const page = await context.newPage();
  await page.setViewport({ ...SIZE, deviceScaleFactor: 1 });
  await page.emulateMediaFeatures([
    { name: "prefers-color-scheme", value: theme },
    { name: "prefers-reduced-motion", value: "reduce" },
  ]);
  await page.evaluateOnNewDocument((l) => {
    localStorage.setItem("gitoodo.language", l);
    // The durations of a last start, so the overall bar can say the time left from the start.
    localStorage.setItem(
      "gitoodo.startDurations",
      JSON.stringify({
        accounts: 2_000,
        repos: 9_000,
        services: 12_000,
        review: 40_000,
        machines: 8_000,
        plan: 4_000,
      }),
    );
  }, lang);
  await page.goto(`${url}?stagger=${String(STEP_MS)}&trouble`, { waitUntil: "domcontentloaded" });
  await page.waitForSelector(sel("start-dialog"), { timeout: 30_000 });
  await page.evaluate(() => document.fonts.ready);

  // 1: accounts and repositories load, the services restart.
  await stepIn(page, "repos", "running");
  await shot(page, lang, theme, "1-dialog-loading");
  // 2: the services are up, the first look through the issues runs.
  await stepIn(page, "services", "done");
  await stepIn(page, "accounts", "done");
  await shot(page, lang, theme, "2-dialog-services");
  // 3: one worker machine does not answer: a note, nothing to do.
  await stepIn(page, "machines", "warn");
  await shot(page, lang, theme, "3-dialog-machines");
  // 4: handing out the work, the last step before the window is free.
  await stepIn(page, "review", "done");
  await shot(page, lang, theme, "4-dialog-plan");
  await page.waitForSelector(sel("start-dialog"), { hidden: true, timeout: 90_000 });
  await context.close();

  // The lists in place: a fresh window, the dialog let go at once, while everything still loads.
  const second = await browser.createBrowserContext();
  const lists = await second.newPage();
  await lists.setViewport({ ...SIZE, deviceScaleFactor: 1 });
  await lists.emulateMediaFeatures([
    { name: "prefers-color-scheme", value: theme },
    { name: "prefers-reduced-motion", value: "reduce" },
  ]);
  await lists.evaluateOnNewDocument((l) => {
    localStorage.setItem("gitoodo.language", l);
  }, lang);
  await lists.goto(`${url}?stagger=${String(STEP_MS * 3)}`, { waitUntil: "domcontentloaded" });
  await lists.waitForSelector(sel("start-dialog"), { timeout: 30_000 });
  // The user goes on at once ("Start now"): the status bar's chip says how far the start is.
  await lists.click(sel("start-dialog-skip-all"));
  await lists.waitForSelector(sel("start-chip"), { timeout: 10_000 });
  // First the sidebar while accounts still list their repositories (no total yet).
  await sleep(2_500);
  await shot(lists, lang, theme, "5-inplace-overview");
  for (const [nav, name] of [
    ["shell-tab-dashboard", "6-inplace-orchestrator"],
    ["shell-tab-questions", "7-inplace-questions"],
    ["shell-status", "8-inplace-status"],
  ]) {
    const target = await lists.$(sel(nav));
    if (target === null) {
      console.log(`${lang} ${theme}: no ${nav} (${(await testids(lists)).join(" ")})`);
      continue;
    }
    await target.click();
    // Then each list once it can count: every account named its repositories.
    await lists.waitForSelector(".load-line__count", { timeout: 60_000 }).catch(() => null);
    await sleep(800);
    await shot(lists, lang, theme, name);
  }
  await second.close();

  // The next sync: a loaded window, the panel behind the sync entry, then a change that waits.
  const third = await browser.createBrowserContext();
  const synced = await third.newPage();
  await synced.setViewport({ ...SIZE, deviceScaleFactor: 1 });
  await synced.emulateMediaFeatures([
    { name: "prefers-color-scheme", value: theme },
    { name: "prefers-reduced-motion", value: "reduce" },
  ]);
  await synced.evaluateOnNewDocument((l) => {
    localStorage.setItem("gitoodo.language", l);
  }, lang);
  await synced.goto(`${url}?pollMs=30000`, { waitUntil: "domcontentloaded" });
  await synced.waitForSelector(sel("shell-sync-entry"), { timeout: 60_000 });
  await synced.evaluate(() => document.fonts.ready);
  // Past the first poll, so the panel counts down to the next one.
  await sleep(31_000);
  await synced.click(sel("shell-sync-entry"));
  await synced.waitForSelector(sel("shell-next-sync"), { timeout: 10_000 });
  await sleep(1_200);
  await shot(synced, lang, theme, "9-sync-panel");
  await synced.keyboard.press("Escape");
  await synced.evaluate(() => {
    globalThis.gitoodoDemoChange();
  });
  await synced.waitForSelector(`${sel("shell-last-sync")}[data-pending]`, { timeout: 10_000 });
  await sleep(1_200);
  await shot(synced, lang, theme, "10-sync-pending");
  await third.close();
}

mkdirSync(out, { recursive: true });
const browser = await puppeteer.launch({ executablePath: CHROME, headless: true });
const server = await createServer({
  configFile: join(repo, "vite.config.ts"),
  root: repo,
  mode: "browser",
  logLevel: "warn",
  server: { port: 1442, strictPort: false, hmr: false },
});
try {
  await server.listen();
  const url = server.resolvedUrls?.local[0];
  if (url === undefined) throw new Error("no dev server url");
  for (const lang of langs) {
    for (const theme of THEMES) {
      await capture(browser, url, lang, theme);
      console.log(`start shots: ${lang} ${theme}`);
    }
  }
} finally {
  await server.close();
  await browser.close();
}
