// Captures the landing page's app shots from the browser demo (src/platform/browser.ts: the real
// UI with invented data), the same pipeline as the hero video (site/video-src/capture.mjs): no
// desktop app, no window on screen, no account, no network. Every site language gets its own UI
// language and the video's fixture texts (site/video-src/fixtures/<lang>.json), in light and
// dark. The status bar shows the version from package.json, never a commit or "-dirty".
//
// Writes site/shots/<lang>-<theme>-<view>.png (the 400 x 567 pt popover at 2x) and, for the
// showcase tabs, site/shots/<lang>-<theme>-wide-<view>.png (a 1200 x 760 pt window at 2x).
//
// Usage: node scripts/site-shots.mjs [lang ...]   (default: every site language)
// Then run node scripts/site-shots-webp.mjs for the WebP renderings the site serves.
// Needs: npm ci at the repo root, PUPPETEER_CORE (path to a puppeteer-core package, e.g. from
// `npm install --prefix /tmp/pp puppeteer-core`, then /tmp/pp/node_modules/puppeteer-core) and
// CHROME (a Chrome or chrome-headless-shell binary). Not part of the repo's dependencies on purpose.
// Set DUMP=1 to print the test ids of each step instead of writing files, VIEWS="15-overview" to
// write only the named views.

import { mkdirSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { createServer } from "vite";

const repo = join(dirname(fileURLToPath(import.meta.url)), "..");
const out = join(repo, "site", "shots");
const LANGS = ["de", "en", "es", "ar", "hi", "zh-Hans"];
const langs = process.argv.length > 2 ? process.argv.slice(2) : LANGS;
const THEMES = (process.env.THEMES ?? "light dark").split(" ");
const NARROW = { width: 400, height: 567 };
const WIDE = { width: 1200, height: 760 };
const DPR = 2;
const DUMP = process.env.DUMP === "1";
/** VIEWS="15-overview ..." writes only these views (the others are still stepped through). */
const VIEWS = process.env.VIEWS?.split(" ").filter((v) => v !== "") ?? [];
const VERSION = JSON.parse(readFileSync(join(repo, "package.json"), "utf8")).version;

const { PUPPETEER_CORE, CHROME } = process.env;
if (!PUPPETEER_CORE || !CHROME) throw new Error("set PUPPETEER_CORE and CHROME (see the header)");
const entry = join(PUPPETEER_CORE, "lib", "puppeteer", "puppeteer-core.js");
const puppeteer = (await import(pathToFileURL(entry).href)).default;

/** Replaces `from` in `code` and fails when the demo source no longer contains it. */
function swap(code, from, to, file) {
  if (!code.includes(from)) throw new Error(`${file}: missing ${from.slice(0, 60)}`);
  return code.split(from).join(to);
}

/** A JS string literal of `text` in double quotes and in backticks, as the source may write it. */
function literals(text) {
  const quoted = JSON.stringify(text);
  return [quoted, `\`${quoted.slice(1, -1)}\``];
}

/**
 * Vite plugin: localized demo data, a scripted orchestrator chat with one issue proposal, a
 * running dispatcher and the release version (the same story as the hero video).
 */
function demoFixture(lang, fixture) {
  const { chat } = fixture;
  const proposal = {
    id: "site-1",
    proposal: {
      account: "demo-github",
      repo: "acme-labs/atlas-mobile",
      number: null,
      item_kind: "issue",
      change: {
        kind: "create_issue",
        title: chat.issueTitle,
        body: chat.issueBody,
        labels: ["status/ready", "kind/feature"],
      },
    },
    state: { phase: "pending" },
    preview: { title: null, before: null, after: { open: true, labels: ["status/ready"] } },
    preview_error: null,
  };
  const event = (payload) => `emit("orchestrator-chat-event", ${JSON.stringify(payload)})`;
  const usage = {
    input_tokens: 0,
    output_tokens: 0,
    cache_read_tokens: 0,
    cache_creation_tokens: 0,
  };
  return {
    name: "site-shots-fixture",
    enforce: "pre",
    transform(code, id) {
      const file = id.split("?")[0] ?? id;
      if (file.endsWith("/src/platform/demo/data.ts")) {
        let result = swap(code, 'language: "en"', `language: ${JSON.stringify(lang)}`, file);
        for (const [en, local] of Object.entries(fixture.strings)) {
          const hit = literals(en).find((l) => result.includes(l));
          if (hit === undefined) throw new Error(`${file}: missing fixture text ${en}`);
          result = result.split(hit).join(JSON.stringify(local));
        }
        return result;
      }
      // The demo's missing macOS grants (#1451, here and on the worker computer) are support
      // cases, not the product: grant them for the shots.
      if (file.endsWith("/src/platform/demo/desktop.ts")) {
        const local = swap(
          code,
          'const granted = new Set<string>(["screen_recording"]);',
          'const granted = new Set<string>(["screen_recording", "accessibility"]);',
          file,
        );
        const approvedHosts = swap(
          local,
          "const approved = new Set<string>();",
          'const approved = new Set<string>(["ubu"]);',
          file,
        );
        // The Windows worker computer's hung session (its recovery steps fill the top of every
        // view) is a support case as well.
        return swap(approvedHosts, "let stuck = true;", "let stuck = false;", file);
      }
      if (file.endsWith("/src/platform/browser.ts")) {
        let result = swap(
          code,
          'version: "0.0.0-demo",',
          `version: ${JSON.stringify(VERSION)},`,
          file,
        );
        result = swap(
          result,
          "orchestrator_chat_start: () => null,",
          `orchestrator_chat_start: () => { setTimeout(() => ${event({ type: "started", session_id: "site", model: null, tools: [] })}, 20); return null; },`,
          file,
        );
        result = swap(
          result,
          "orchestrator_chat_send: nothing,",
          `orchestrator_chat_send: () => { setTimeout(() => { ${[
            event({ type: "text", text: chat.reply }),
            event({
              type: "tool_use",
              id: "site-1",
              name: "mcp__gitoodo__forge_propose_change",
              input: {},
            }),
            event({ type: "tool_result", id: "site-1", text: "proposed", is_error: false }),
            event({
              type: "turn_done",
              session_id: "site",
              is_error: false,
              result: "",
              usage,
              cost_usd: null,
            }),
          ].join("; ")}; }, 60); return null; },`,
          file,
        );
        return swap(
          result,
          "orchestrator_chat_proposal: nothing,",
          `orchestrator_chat_proposal: () => (${JSON.stringify(proposal)}),`,
          file,
        );
      }
      return null;
    },
  };
}

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const sel = (id) => `[data-testid="${id}"]`;

/**
 * Opens the demo in `size`, theme and language set before the first paint. Every window gets its
 * own browser context: the dev servers share one origin, so a shared localStorage would carry an
 * answer draft (and the other kept state) from one capture into the next.
 */
async function open(browser, url, lang, theme, size) {
  const context = await browser.createBrowserContext();
  const page = await context.newPage();
  await page.setViewport({ ...size, deviceScaleFactor: DPR });
  await page.emulateMediaFeatures([
    { name: "prefers-color-scheme", value: theme },
    { name: "prefers-reduced-motion", value: "reduce" },
  ]);
  await page.evaluateOnNewDocument((l) => {
    localStorage.setItem("gitoodo.language", l);
  }, lang);
  // `?ai=ready`: the demo reports an installed agent, so no setup hint shows (#1853).
  await page.goto(`${url}?ai=ready`, { waitUntil: "networkidle0" });
  // The app opens on its start page, the statistics overview.
  await page.waitForSelector(sel("shell-panel"));
  await page.evaluate(() => document.fonts.ready);
  return page;
}

/** Steps of one window: each brings the UI into a state and names the shot. */
function steps(page) {
  const click = async (id) => {
    await page.waitForSelector(sel(id), { visible: true });
    await page.click(sel(id));
    await sleep(500);
  };
  const scrollTo = async (id, margin) => {
    await page.$eval(
      sel(id),
      (el, m) => {
        for (let n = el.parentElement; n !== null; n = n.parentElement) {
          if (
            /(auto|scroll)/.test(getComputedStyle(n).overflowY) &&
            n.scrollHeight > n.clientHeight
          ) {
            n.scrollTop += el.getBoundingClientRect().top - n.getBoundingClientRect().top - m;
            return;
          }
        }
      },
      margin,
    );
    await sleep(300);
  };
  const scrollEnd = async (id, toBottom) => {
    await page.$eval(
      sel(id),
      (el, bottom) => {
        for (let n = el; n !== null; n = n.parentElement) {
          if (
            /(auto|scroll)/.test(getComputedStyle(n).overflowY) &&
            n.scrollHeight > n.clientHeight
          ) {
            n.scrollTop = bottom ? n.scrollHeight : 0;
            return;
          }
        }
      },
      toBottom,
    );
    await sleep(300);
  };
  return { click, scrollTo, scrollEnd };
}

async function testids(page) {
  return page.$$eval("[data-testid]", (els) =>
    els.filter((e) => e.getClientRects().length > 0).map((e) => e.dataset.testid),
  );
}

async function capture(browser, url, lang, theme, size, prefix) {
  const page = await open(browser, url, lang, theme, size);
  const { click, scrollTo, scrollEnd } = steps(page);
  const shot = async (view) => {
    await page.mouse.move(size.width - 1, 1);
    await sleep(250);
    if (DUMP) {
      console.log(`--- ${lang} ${theme} ${prefix}${view}\n${(await testids(page)).join(" ")}`);
      return;
    }
    if (VIEWS.length > 0 && !VIEWS.includes(view)) return;
    await page.screenshot({ path: join(out, `${lang}-${theme}-${prefix}${view}.png`) });
  };

  // The start page (#933): statistics only, the throughput and utilisation strips, the activity
  // and the achievements; the navigation's first entry opens it. The worker-account entry in the
  // footer is a one-time setup prompt, not part of the story (#919).
  await page.evaluate(async () => {
    const hint = await import("/src/views/workerAccount/WorkerHint.tsx");
    hint.endWorkerHint();
  });
  await click("shell-tab-home");
  await scrollEnd("overview", false);
  await shot("15-overview");

  await click("shell-tab-questions");
  // The questions themselves: the demo's merge block and stuck issues (#919) above them fill the
  // window, so the list starts at its heading.
  await scrollTo("questions-heading", 12);
  await shot("01-questions");
  await scrollEnd("questions-heading", false);

  await click("shell-tab-dashboard");
  // "All repositories" is split into subpages (#729, #880, #933): "Issues" with its quick filters
  // (held merges, failing checks, blocked, stalled, up next) is the hero: it tells the orchestrator
  // story better than the overview at this size. "Sessions" shows the sessions of every
  // repository as tiles.
  await click("dashboard-page-work");
  await shot("02-dashboard");
  await click("dashboard-page-sessions");
  await shot("06-workers");
  // The release page (#1148): the next release with its issues, later releases and the rule
  // suggestions under their repository.
  await click("dashboard-page-release");
  // The tree opens with the repositories closed: open the first repository and its next release,
  // so the capture shows a release with its issues instead of a list of names.
  for (const level of ["2", "3"]) {
    const node = `[role="treeitem"][data-level="${level}"][aria-expanded="false"]`;
    if ((await page.$(node)) !== null) {
      await page.click(node);
      await sleep(500);
    }
  }
  // The narrow window would end at the search field: start at it, so the releases show.
  if (size === NARROW) await scrollTo("release-search", 8);
  await shot("16-release");

  await click("shell-tab-questions");
  await click("questions-row-demo-forgejo-alex/atlas-api-41");
  await page.waitForSelector(sel("detail-view"));
  await sleep(300);
  await shot("03-question-card");
  // In the panel the sticky answer bar can cover the button, and a click there would hit the bar.
  await scrollTo("detail-apply-recommendations", 80);
  await click("detail-apply-recommendations");
  await page.waitForSelector(`${sel("detail-send")}:not([disabled])`, { timeout: 5000 });
  await scrollEnd("detail-send", true);
  await shot("04-answer-ready");
  await page.keyboard.press("Escape");
  await sleep(400);

  await click("shell-tab-chat");
  await click("chat-start");
  await page.waitForSelector(`${sel("chat-input")}:not([disabled])`);
  await page.focus(sel("chat-input"));
  await page.keyboard.sendCharacter(fixture(lang).chat.user);
  await click("chat-send");
  await page.waitForSelector('[data-testid^="chat-proposal-"][data-testid$="-apply"]', {
    visible: true,
  });
  await sleep(500);
  await page.$eval(sel("chat-input"), (el) => el.blur());
  // The narrow window shows the proposal card; the wide one the whole exchange from the top.
  if (size === NARROW) await scrollEnd("chat-log", true);
  else await scrollTo("chat-message-0", 8);
  await shot("05-chat");
  await page.browserContext().close();
}

const fixtures = new Map();
function fixture(lang) {
  if (!fixtures.has(lang)) {
    const file = join(repo, "site", "video-src", "fixtures", `${lang}.json`);
    fixtures.set(lang, JSON.parse(readFileSync(file, "utf8")));
  }
  return fixtures.get(lang);
}

mkdirSync(out, { recursive: true });
const browser = await puppeteer.launch({ executablePath: CHROME, headless: true });
try {
  for (const lang of langs) {
    if (!LANGS.includes(lang)) throw new Error(`unknown language ${lang}`);
    const server = await createServer({
      configFile: join(repo, "vite.config.ts"),
      root: repo,
      mode: "browser",
      logLevel: "warn",
      server: { port: 1441, strictPort: false, hmr: false },
      plugins: [demoFixture(lang, fixture(lang))],
    });
    await server.listen();
    const url = server.resolvedUrls?.local[0];
    try {
      if (url === undefined) throw new Error("no dev server url");
      for (const theme of THEMES) {
        await capture(browser, url, lang, theme, NARROW, "");
        await capture(browser, url, lang, theme, WIDE, "wide-");
      }
      console.log(`site shots: ${lang}`);
    } finally {
      await server.close();
    }
  }
} finally {
  await browser.close();
}
