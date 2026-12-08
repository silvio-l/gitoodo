// Captures the app shots of the flow video per language from the app's browser demo
// (src/platform/browser.ts, the real UI with invented data): no desktop app, no account, no
// network. Each language gets its own UI language and its own fixture texts (fixtures/<lang>.json,
// swapped into src/platform/demo/data.ts while the dev server serves it, the repo stays unchanged).
// Writes assets/shots/<lang>/<view>.png (800 x 1134, the 400 x 567 pt popover at 2x) and
// assets/shots/<lang>/boxes.json with the highlight boxes in screenshot pixels.
//
// Usage: node site/video-src/capture.mjs [lang ...]   (default: every language)
// Needs: npm ci at the repo root, PUPPETEER_CORE (path to a puppeteer-core package, e.g. from
// `npm install --prefix /tmp/pp puppeteer-core`) and CHROME (a Chrome or chrome-headless-shell
// binary, e.g. from `npx @puppeteer/browsers install chrome-headless-shell`). Not part of the
// repo's dependencies on purpose. Run render.sh afterwards.

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { createServer } from "vite";

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, "..", "..");
const LANGS = ["de", "en", "es", "ar", "hi", "zh-Hans"];
const langs = process.argv.length > 2 ? process.argv.slice(2) : LANGS;
// The status bar shows the release version, never "0.0.0-demo" (as scripts/site-shots.mjs).
const VERSION = JSON.parse(readFileSync(join(repo, "package.json"), "utf8")).version;
const W = 400;
const H = 567;
const DPR = 2;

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

/** Vite plugin: localized demo data and a scripted orchestrator chat, for this capture only. */
function demoFixture(lang, fixture) {
  const { chat } = fixture;
  const proposal = {
    id: "flow-1",
    proposal: {
      account: "demo-github",
      repo: "alex-dev/delta-worker",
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
    name: "flow-video-fixture",
    enforce: "pre",
    transform(code, id) {
      const file = id.split("?")[0] ?? id;
      if (file.endsWith("/src/platform/demo/data.ts")) {
        let out = swap(code, 'language: "en"', `language: ${JSON.stringify(lang)}`, file);
        for (const [en, local] of Object.entries(fixture.strings)) {
          const hit = literals(en).find((l) => out.includes(l));
          if (hit === undefined) throw new Error(`${file}: missing fixture text ${en}`);
          out = out.split(hit).join(JSON.stringify(local));
        }
        return out;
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
        return swap(
          local,
          "const approved = new Set<string>();",
          'const approved = new Set<string>(["ubu"]);',
          file,
        );
      }
      if (file.endsWith("/src/platform/browser.ts")) {
        let out = swap(
          code,
          'version: "0.0.0-demo",',
          `version: ${JSON.stringify(VERSION)},`,
          file,
        );
        out = swap(
          out,
          "orchestrator_chat_start: () => null,",
          `orchestrator_chat_start: () => { setTimeout(() => ${event({ type: "started", session_id: "flow", model: null, tools: [] })}, 20); return null; },`,
          file,
        );
        out = swap(
          out,
          "orchestrator_chat_send: nothing,",
          `orchestrator_chat_send: () => { setTimeout(() => { ${[
            event({ type: "text", text: chat.reply }),
            event({
              type: "tool_use",
              id: "flow-1",
              name: "mcp__gitoodo__forge_propose_change",
              input: {},
            }),
            event({ type: "tool_result", id: "flow-1", text: "proposed", is_error: false }),
            event({
              type: "turn_done",
              session_id: "flow",
              is_error: false,
              result: "",
              usage,
              cost_usd: null,
            }),
          ].join("; ")}; }, 60); return null; },`,
          file,
        );
        // The demo's own dispatcher runs (src/platform/browser.ts demoStatus, #740).
        return swap(
          out,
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

async function capture(browser, lang, url, fixture) {
  const out = join(here, "assets", "shots", lang);
  mkdirSync(out, { recursive: true });
  const page = await browser.newPage();
  await page.setViewport({ width: W, height: H, deviceScaleFactor: DPR });
  await page.emulateMediaFeatures([
    { name: "prefers-color-scheme", value: "light" },
    { name: "prefers-reduced-motion", value: "reduce" },
  ]);
  await page.evaluateOnNewDocument((l) => {
    localStorage.setItem("gitoodo.language", l);
  }, lang);
  // `?ai=ready`: the demo reports an installed agent, so no setup hint shows (#1853).
  await page.goto(`${url}?ai=ready`, { waitUntil: "networkidle0" });
  await page.waitForSelector('[data-testid="overview"]');
  await page.evaluate(() => document.fonts.ready);

  const sel = (id) => `[data-testid="${id}"]`;
  const click = async (id) => {
    await page.waitForSelector(sel(id), { visible: true });
    await page.click(sel(id));
    await sleep(500);
  };
  /** Scrolls the shell panel so the element sits `margin` pt below the panel's top. */
  const scrollTo = async (id, margin) => {
    await page.$eval(
      sel(id),
      (el, m) => {
        const panel = el.closest('[data-testid="shell-panel"]');
        if (panel === null) throw new Error("no shell panel");
        const delta = el.getBoundingClientRect().top - panel.getBoundingClientRect().top - m;
        panel.scrollTop += delta;
      },
      margin,
    );
    await sleep(300);
  };
  /** Box of the first match of a CSS selector (or of `closest` around it) in screenshot pixels. */
  const boxOf = async (css, closest = null, pad = 4) =>
    page.$eval(
      css,
      (el, c, p, d, w, h) => {
        const target = c === null ? el : el.closest(c);
        if (target === null) throw new Error(`no ${c}`);
        const r = target.getBoundingClientRect();
        // Clipped to the visible part of the scroll container around it (not under the footer).
        let view = { left: 0, top: 0, right: w, bottom: h };
        for (let n = target.parentElement; n !== null; n = n.parentElement) {
          if (
            /(auto|scroll)/.test(getComputedStyle(n).overflowY) &&
            n.scrollHeight > n.clientHeight
          ) {
            view = n.getBoundingClientRect();
            break;
          }
        }
        const left = Math.max(2, view.left + 2, r.left - p);
        const top = Math.max(2, view.top + 2, r.top - p);
        const right = Math.min(w - 2, view.right - 2, r.right + p);
        const bottom = Math.min(h - 2, view.bottom - 2, r.bottom + p);
        if (bottom <= top) throw new Error(`${c ?? "element"} is out of view`);
        return {
          x: Math.round(left * d),
          y: Math.round(top * d),
          w: Math.round((right - left) * d),
          h: Math.round((bottom - top) * d),
        };
      },
      closest,
      pad,
      DPR,
      W,
      H,
    );
  const box = async (id, closest = null, pad = 4) => boxOf(sel(id), closest, pad);
  /** Scrolls the nearest scroll container around `id` to its top or bottom. */
  const scrollEnd = async (id, toBottom) => {
    await page.$eval(
      sel(id),
      (el, bottom) => {
        for (let n = el; n !== null; n = n.parentElement) {
          const style = getComputedStyle(n);
          if (/(auto|scroll)/.test(style.overflowY) && n.scrollHeight > n.clientHeight) {
            n.scrollTop = bottom ? n.scrollHeight : 0;
            return;
          }
        }
      },
      toBottom,
    );
    await sleep(300);
  };
  const shot = async (name) => {
    await page.mouse.move(W - 1, 1);
    await sleep(250);
    await page.screenshot({ path: join(out, `${name}.png`) });
  };
  const boxes = {};

  // Overview first (the start view), before anything has been answered.
  boxes.overview = {
    // The overview is statistics only since #933: the highlight frames its key numbers.
    needs: await box("overview-kpis", null, 3),
    kpis: await box("overview-kpis", null, 3),
  };
  await shot("overview");

  // Orchestrator chat: one message, the answer and its issue proposal, in a taller window.
  await click("shell-tab-chat");
  await click("chat-start");
  await page.waitForSelector(`${sel("chat-input")}:not([disabled])`);
  await page.focus(sel("chat-input"));
  await page.keyboard.sendCharacter(fixture.chat.user);
  await click("chat-send");
  const apply = '[data-testid^="chat-proposal-"][data-testid$="-apply"]';
  await page.waitForSelector(apply, { visible: true });
  await sleep(500);
  const cardId = await page.$eval(apply, (el) => el.dataset.testid.replace(/-apply$/, ""));
  await page.$eval(sel("chat-input"), (el) => el.blur());
  await scrollEnd("chat-log", false);
  boxes.chat = {
    user: await boxOf(".chat-msg--user", null, 4),
    reply: await boxOf(".chat-msg--assistant", null, 4),
  };
  await shot("chat");
  await scrollEnd("chat-log", true);
  boxes.proposal = {
    card: await box(cardId, null, 4),
    apply: await box(`${cardId}-apply`, null, 4),
  };
  await shot("proposal");

  // Board: the repo with every readiness group.
  const repo = "alex-dev-delta-worker";
  await click("shell-tab-dashboard");
  // The board opens on "In progress"; the repo tree lives on "Issues" (#729).
  await click("dashboard-page-work");
  await scrollTo(`dashboard-orchestrator-repo-${repo}`, 4);
  boxes.ready = {
    group: await box(`dashboard-orchestrator-group-toggle-${repo}-ready`, ".board-group", 4),
  };
  await shot("ready");
  await scrollTo(`dashboard-orchestrator-group-toggle-${repo}-in-progress`, 10);
  boxes.work = {
    progress: await box(
      `dashboard-orchestrator-group-toggle-${repo}-in-progress`,
      ".board-group",
      4,
    ),
    review: await box(`dashboard-orchestrator-group-toggle-${repo}-in-review`, ".board-group", 4),
  };
  await shot("work");

  // A worker's question with a recommendation, then the answer ready to send (taller window).
  await click("shell-tab-questions");
  await click("questions-row-demo-forgejo-alex/atlas-api-41");
  await page.waitForSelector(sel("detail-view"));
  await sleep(300);
  // The question's context text pushes the options below the fold: bring the first one into view
  // with the recommendation button above it.
  await page.$eval(sel("detail-apply-recommendations"), (el) => {
    el.scrollIntoView({ block: "start" });
  });
  await sleep(300);
  boxes.question = {
    option: await box("detail-option-1-a", null, 3),
    apply: await box("detail-apply-recommendations", null, 3),
  };
  await shot("question");
  await click("detail-apply-recommendations");
  boxes.answer = { option: await box("detail-option-1-a", null, 3) };
  await shot("answer");
  await scrollEnd("detail-send", true);
  boxes.send = {
    footer: await box("detail-footer", null, 2),
    send: await box("detail-send", null, 4),
  };
  await shot("send");

  writeFileSync(join(out, "boxes.json"), `${JSON.stringify(boxes, null, 2)}\n`);
  await page.close();
}

const browser = await puppeteer.launch({ executablePath: CHROME, headless: true });
try {
  for (const lang of langs) {
    if (!LANGS.includes(lang)) throw new Error(`unknown language ${lang}`);
    const fixture = JSON.parse(readFileSync(join(here, "fixtures", `${lang}.json`), "utf8"));
    const server = await createServer({
      configFile: join(repo, "vite.config.ts"),
      root: repo,
      mode: "browser",
      logLevel: "warn",
      server: { port: 1440, strictPort: false, hmr: false },
      plugins: [demoFixture(lang, fixture)],
    });
    await server.listen();
    const url = server.resolvedUrls?.local[0];
    try {
      if (url === undefined) throw new Error("no dev server url");
      await capture(browser, lang, url, fixture);
      console.log(`shots: ${lang}`);
    } finally {
      await server.close();
    }
  }
} finally {
  await browser.close();
}
