// Builds the HyperFrames project for one language: index.html (composition and GSAP timeline),
// the assets it needs and a WebVTT file with the captions. render.sh renders the result.
//
//   node site/video-src/compose.mjs <lang> <project dir> <vtt file>
//
// Captions come from captions/<lang>.json, app shots and highlight boxes from
// assets/shots/<lang>/ (written by capture.mjs). A language without its own shots uses the
// English ones; the captions stay in that language.
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const [lang, dir, vttPath] = process.argv.slice(2);
if (lang === undefined || dir === undefined || vttPath === undefined) {
  throw new Error("usage: node compose.mjs <lang> <project dir> <vtt file>");
}
const cap = JSON.parse(readFileSync(join(here, "captions", `${lang}.json`), "utf8"));
const shotLang = existsSync(join(here, "assets", "shots", lang, "boxes.json")) ? lang : "en";
const boxes = JSON.parse(
  readFileSync(join(here, "assets", "shots", shotLang, "boxes.json"), "utf8"),
);
const rtl = cap.dir === "rtl";

// --- Layout (1280 x 800). The site's pause button sits at the bottom inline end of the video
// (about x > 1000, y > 670 at 620 px display width, mirrored in RTL): nothing goes there.
const W = 1280;
const H = 800;
const IMG_W = 800; // shots: 400 x 567 pt popover at 2x
const IMG_H = 1134;
const S = 0.525; // whole shot in the frame
const FW = Math.round(IMG_W * S); // 420
const FH = Math.round(IMG_H * S); // 595
const FRAME_TOP = 64;
const FRAME_X = rtl ? 96 : W - 96 - FW;
const COL_W = 600;
const COL_X = rtl ? W - 96 - COL_W : 96;

// --- Story. Times in seconds; every caption stays at least 4 s on screen.
const END = 38.4;
const T = {
  poster: [0, 4.2],
  chat: [4.2, 10.4],
  ready: [10.4, 15.4],
  work: [15.4, 20.6],
  question: [20.6, 25.4],
  answer: [25.4, 30.4],
  overview: [30.4, 35.0],
  end: [35.0, END],
};

/** Keeps compounds such as "Orchestrator-Chat" on one line (non-breaking hyphen). */
const nb = (s) => s.replace(/(\p{L})-(\p{L})/gu, "$1\u2011$2");
const esc = (s) =>
  String(s)
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");

// Shots: id, image, clip start/end (crossfades overlap by 0.5 s), highlight boxes.
const shots = [
  { id: "chat", img: "chat", t: [0, 8.6], hl: { user: boxes.chat.user, reply: boxes.chat.reply } },
  {
    id: "proposal",
    img: "proposal",
    t: [8.1, T.chat[1] + 0.5],
    hl: { apply: boxes.proposal.apply },
  },
  {
    id: "ready",
    img: "ready",
    t: [T.ready[0], T.ready[1] + 0.5],
    hl: { group: boxes.ready.group },
  },
  {
    id: "work",
    img: "work",
    t: [T.work[0], T.work[1] + 0.5],
    hl: { progress: boxes.work.progress, review: boxes.work.review },
  },
  {
    id: "question",
    img: "question",
    t: [T.question[0], T.question[1] + 0.5],
    hl: { option: boxes.question.option, apply: boxes.question.apply },
  },
  { id: "answer", img: "answer", t: [T.answer[0], 28.1], hl: { option: boxes.answer.option } },
  { id: "send", img: "send", t: [27.6, T.answer[1] + 0.5], hl: { send: boxes.send.send } },
  {
    id: "overview",
    img: "overview",
    t: [T.overview[0], T.overview[1]],
    hl: { needs: boxes.overview.needs },
  },
];

const clip = (t, track, kind = "graphics") =>
  `data-start="${t[0]}" data-duration="${+(t[1] - t[0]).toFixed(2)}" data-track-index="${track}" data-track-kind="${kind}"`;

const shotHtml = shots
  .map((s, i) => {
    const hls = Object.entries(s.hl)
      .map(
        ([k, b]) =>
          `<div id="hl-${s.id}-${k}" class="hl" style="left:${b.x}px;top:${b.y}px;width:${b.w}px;height:${b.h}px"></div>`,
      )
      .join("");
    return `<div id="shot-${s.id}" class="shot clip" data-layout-allow-overflow ${clip(s.t, i + 1)} style="z-index:${i + 1}">
          <div id="st-${s.id}" class="stage"><img src="assets/shots/${s.img}.png" alt="" />${hls}</div>
        </div>`;
  })
  .join("\n        ");

const sceneIds = ["chat", "ready", "work", "question", "answer", "overview"];
const capHtml = sceneIds
  .map((id) => {
    const c = cap.scenes[id];
    return `<div id="cap-${id}" class="cap clip" ${clip([T[id][0], T[id][1] - 0.05], 20, "captions")}>
        <div class="kicker">${esc(c.kicker)}</div>
        <div class="headline">${esc(nb(c.headline))}</div>
        <div class="sub">${esc(c.sub)}</div>
      </div>`;
  })
  .join("\n      ");

// --- Timeline
const lines = [];
const at = (n) => +n.toFixed(2);
const js = (o) => JSON.stringify(o);
const capIn = (id, t) =>
  lines.push(
    `tl.fromTo("#cap-${id} > *", { opacity: 0, y: 16 }, { opacity: 1, y: 0, duration: 0.7, ease: "power3.out", stagger: 0.12 }, ${at(t)});`,
  );
const capOut = (id, t) =>
  lines.push(
    `tl.to("#cap-${id} > *", { opacity: 0, duration: 0.35, ease: "power1.in" }, ${at(t)});`,
  );
const fadeIn = (id, t, d = 0.5) =>
  lines.push(
    `tl.fromTo("#shot-${id}", { opacity: 0 }, { opacity: 1, duration: ${d}, ease: "power1.inOut" }, ${at(t)});`,
  );
const hl = (sel, t) =>
  lines.push(
    `tl.fromTo("${sel}", { opacity: 0, scale: 1.04 }, { opacity: 1, scale: 1, duration: 0.45, ease: "power2.out" }, ${at(t)});`,
  );
const hlOut = (sel, t) =>
  lines.push(`tl.to("${sel}", { opacity: 0, duration: 0.3, ease: "power1.in" }, ${at(t)});`);
const set = (id, v) => lines.push(`gsap.set("#st-${id}", ${js(v)});`);

for (const s of shots) set(s.id, { scale: S, x: 0, y: 0 });

// No camera moves: every view stays whole and uncut in the frame; crossfades, highlights and
// captions carry the story.
const b = boxes;
// Poster (0 s): complete as it stands: lockup, title and the chat in full.
lines.push(
  `tl.to("#poster > *", { opacity: 0, duration: 0.4, ease: "power1.in" }, ${at(T.poster[1] - 0.45)});`,
);
// Chat: the message, Gitoodo's reply, then the proposal and its Apply button.
capIn("chat", T.chat[0] + 0.05);
hl("#hl-chat-user", T.chat[0] + 0.8);
hlOut("#hl-chat-user", T.chat[0] + 2.2);
hl("#hl-chat-reply", T.chat[0] + 2.3);
fadeIn("proposal", 8.1);
hl("#hl-proposal-apply", 9.0);
capOut("chat", T.chat[1] - 0.4);
// Ready: the group of ready issues.
fadeIn("ready", T.ready[0]);
capIn("ready", T.ready[0] + 0.2);
hl("#hl-ready-group", T.ready[0] + 1.2);
capOut("ready", T.ready[1] - 0.4);
// Work: in progress, then in review.
fadeIn("work", T.work[0]);
capIn("work", T.work[0] + 0.2);
hl("#hl-work-progress", T.work[0] + 1.2);
hl("#hl-work-review", T.work[0] + 2.4);
capOut("work", T.work[1] - 0.4);
// Question: the recommended option, then "Apply recommendations".
fadeIn("question", T.question[0]);
capIn("question", T.question[0] + 0.2);
hl("#hl-question-option", T.question[0] + 1.2);
hl("#hl-question-apply", T.question[0] + 2.4);
capOut("question", T.question[1] - 0.4);
// Answer: the option is picked, then the footer with Send.
fadeIn("answer", T.answer[0]);
capIn("answer", T.answer[0] + 0.2);
hl("#hl-answer-option", T.answer[0] + 0.8);
fadeIn("send", 27.6);
hl("#hl-send-send", 28.3);
capOut("answer", T.answer[1] - 0.4);
// Overview: everything that waits for you.
fadeIn("overview", T.overview[0]);
capIn("overview", T.overview[0] + 0.2);
hl("#hl-overview-needs", T.overview[0] + 1.2);
capOut("overview", T.overview[1] - 0.45);
lines.push(
  `tl.to(["#frame", "#note"], { opacity: 0, duration: 0.45, ease: "power1.in" }, ${at(T.overview[1] - 0.45)});`,
);
// End card.
lines.push(
  `tl.fromTo(["#end-logo", "#end-tag"], { opacity: 0, y: 12 }, { opacity: 1, y: 0, duration: 0.7, ease: "power3.out", stagger: 0.15 }, ${at(T.end[0] + 0.1)});`,
);

// --- Fonts: Inter for Latin; Noto for Arabic, Devanagari and Chinese (all SIL OFL 1.1).
const families = {
  ar: '"Inter", "Noto Sans Arabic", sans-serif',
  hi: '"Inter", "Noto Sans Devanagari", sans-serif',
  "zh-Hans": '"Noto Sans SC", "Inter", sans-serif',
};
const font = families[lang] ?? '"Inter", sans-serif';
const cjk = lang === "zh-Hans";

const html = `<!doctype html>
<html lang="${esc(cap.lang)}" dir="${rtl ? "rtl" : "ltr"}">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=${W}, height=${H}" />
    <!-- Generated by compose.mjs from captions/${esc(lang)}.json; do not edit. -->
    <script src="vendor/gsap.min.js"></script>
    <style>
      @font-face { font-family: "Inter"; src: url("assets/fonts/inter-latin-wght-normal.woff2") format("woff2"); font-weight: 100 900; }
      @font-face { font-family: "Noto Sans Arabic"; src: url("assets/fonts/noto-sans-arabic-arabic-wght-normal.woff2") format("woff2"); font-weight: 100 900; }
      @font-face { font-family: "Noto Sans Devanagari"; src: url("assets/fonts/noto-sans-devanagari-devanagari-wght-normal.woff2") format("woff2"); font-weight: 100 900; }
      @font-face { font-family: "Noto Sans SC"; src: url("assets/fonts/noto-sans-sc-subset.woff2") format("woff2"); font-weight: 100 900; }
      /* Tokens from src/ui/tokens.css (light). */
      :root {
        --ink: #17171a;
        --muted: #52525b;
        --surface: #f6f6f8;
        --bg: #ffffff;
        --border: #e3e3e8;
        --accent: #126b67;
        --accent-text: #116461;
        --font: ${font};
      }
      * { margin: 0; padding: 0; box-sizing: border-box; }
      html, body { width: ${W}px; height: ${H}px; overflow: hidden; background: var(--surface); }
      body { font-family: var(--font); color: var(--ink); -webkit-font-smoothing: antialiased; }
      #root { position: relative; width: ${W}px; height: ${H}px; overflow: hidden; background: var(--surface); }
      #frame {
        position: absolute; left: ${FRAME_X}px; top: ${FRAME_TOP}px; width: ${FW}px; height: ${FH}px;
        background: var(--bg); border: 1px solid var(--border); border-radius: 12px;
        box-shadow: 0 4px 16px rgb(0 0 0 / 12%); overflow: hidden;
      }
      .shot { position: absolute; inset: 0; overflow: hidden; background: var(--bg); }
      .stage { position: absolute; left: 0; top: 0; width: ${IMG_W}px; height: ${IMG_H}px; transform-origin: 0 0; }
      .stage img { display: block; width: ${IMG_W}px; height: ${IMG_H}px; }
      .hl { position: absolute; border: 5px solid var(--accent); border-radius: 14px; opacity: 0; }
      #note {
        position: absolute; top: ${FRAME_TOP - 38}px; left: ${FRAME_X}px; width: ${FW}px;
        font-size: 21px; line-height: 1.2; font-weight: 500; color: var(--muted); text-align: start;
      }
      .cap, #poster {
        position: absolute; left: ${COL_X}px; width: ${COL_W}px; top: 0; height: ${FRAME_TOP * 2 + FH}px;
        display: flex; flex-direction: column; justify-content: center; gap: 18px; text-align: start;
      }
      .kicker { font-size: 20px; font-weight: 600; color: var(--accent-text); }
      .headline {
        font-size: ${cjk ? 46 : 44}px; font-weight: 650; line-height: ${rtl || lang === "hi" ? 1.35 : 1.15};
        letter-spacing: ${cjk || rtl || lang === "hi" ? "0" : "-0.015em"}; text-wrap: balance;
      }
      .sub { font-size: 25px; font-weight: 400; line-height: 1.45; color: var(--muted); text-wrap: pretty; }
      #poster .lockup { height: 64px; width: auto; align-self: flex-start; margin-bottom: 14px; }
      #poster .headline { font-size: ${cjk ? 54 : 52}px; }
      #end { position: absolute; inset: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 30px; }
      #end-logo { height: 104px; width: auto; }
      #end-tag { font-size: 26px; font-weight: 500; color: var(--muted); }
      ${cjk ? ".headline, .sub { line-break: strict; }" : ""}
    </style>
  </head>
  <body>
    <div id="root" data-composition-id="main" data-start="0" data-duration="${END}" data-width="${W}" data-height="${H}">
      <div id="frame" class="clip" ${clip([0, T.overview[1]], 0)}>
        ${shotHtml}
      </div>
      <div id="note" class="clip" ${clip([0, T.overview[1]], 19)}>${esc(cap.note)}</div>

      <div id="poster" class="clip" ${clip([0, T.poster[1] - 0.05], 20, "captions")}>
        <img class="lockup" src="assets/lockup.svg" alt="Gitoodo" />
        <div class="headline">${esc(nb(cap.poster.headline))}</div>
        <div class="sub">${esc(cap.poster.sub)}</div>
      </div>
      ${capHtml}

      <div id="end" class="clip" ${clip(T.end, 21)}>
        <img id="end-logo" src="assets/lockup.svg" alt="Gitoodo" />
        <div id="end-tag">${esc(cap.end)}</div>
      </div>
    </div>
    <script>
      const tl = gsap.timeline({ paused: true });
      ${lines.join("\n      ")}
      window.__timelines["main"] = tl;
      tl.seek(0);
    </script>
  </body>
</html>
`;

// --- Project directory
const copy = (from, to) => {
  mkdirSync(dirname(to), { recursive: true });
  copyFileSync(from, to);
};
mkdirSync(dir, { recursive: true });
writeFileSync(join(dir, "index.html"), html);
for (const f of ["hyperframes.json", "meta.json"]) copy(join(here, f), join(dir, f));
copy(join(here, "assets", "lockup.svg"), join(dir, "assets", "lockup.svg"));
for (const f of [
  "inter-latin-wght-normal.woff2",
  "noto-sans-arabic-arabic-wght-normal.woff2",
  "noto-sans-devanagari-devanagari-wght-normal.woff2",
  "noto-sans-sc-subset.woff2",
]) {
  copy(join(here, "assets", "fonts", f), join(dir, "assets", "fonts", f));
}
for (const s of shots) {
  copy(
    join(here, "assets", "shots", shotLang, `${s.img}.png`),
    join(dir, "assets", "shots", `${s.img}.png`),
  );
}

// --- WebVTT: the burned-in captions as text (for a <track>, search and screen readers).
const ts = (s) => {
  const ms = Math.round(s * 1000);
  const p = (n, w = 2) => String(n).padStart(w, "0");
  return `${p(Math.floor(ms / 3600000))}:${p(Math.floor(ms / 60000) % 60)}:${p(Math.floor(ms / 1000) % 60)}.${p(ms % 1000, 3)}`;
};
const cues = [
  [T.poster, `${cap.poster.headline}\n${cap.poster.sub}`],
  ...sceneIds.map((id) => [T[id], `${cap.scenes[id].headline}\n${cap.scenes[id].sub}`]),
  [T.end, `Gitoodo\n${cap.end}`],
];
const vtt = `WEBVTT\n\n${cues.map(([t, text], i) => `${i + 1}\n${ts(t[0])} --> ${ts(t[1])}\n${text}`).join("\n\n")}\n`;
mkdirSync(dirname(vttPath), { recursive: true });
writeFileSync(vttPath, vtt);
console.log(`${lang}: shots ${shotLang}, ${dir}`);
