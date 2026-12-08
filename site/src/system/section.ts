// Static markup of the system graphic (#748): heading, the reserved aspect box with one static SVG
// per layout (the frame shown without JS, with reduced motion and without WebGL), the HTML label
// chips, the status bar with the pause control and the ordered text alternative. client.ts places
// the chips and lazily loads the WebGL scene (assets/system.js) over the SVG. The label tags (one
// per issue) and the dispatcher's slot pips start in the still frame; the scene moves them.
//
// No inline styles (the CSP has no 'unsafe-inline'): positions travel as data attributes and SVG
// geometry attributes; colours come from classes in system.css, so light and dark follow the page.

import type { Lang } from "../../../src/i18n/define";
import { BRAND_NAME, WORDMARK_RATIO, wordmark } from "../wordmark";
import { BRANDS, BRAND_VIEWBOX } from "./brands";
import { SYSTEM_COPY, type SystemCopy } from "./copy";
import {
  DASHED,
  FAINT,
  GLYPHS,
  GROUPS,
  arrowHead,
  LANE,
  LAYOUTS,
  layoutFor,
  STATIONS,
  RESOLVER_GLYPH,
  STILL,
  TOKENS,
  activeNodes,
  busySlots,
  tagAt,
  tagPlace,
  workersAt,
  WORKERS,
  axes,
  chipAnchor,
  chipPercent,
  chipPlace,
  frame,
  glyphPoint,
  node,
  project,
  statusAt,
  tokenAt,
  type Glyph,
  type Layout,
  type NodeId,
  type SceneNode,
  type Vec2,
  type Vec3,
} from "./model";

const ESCAPES: Readonly<Record<string, string>> = {
  "&": "&amp;",
  "<": "&lt;",
  ">": "&gt;",
  '"': "&quot;",
  "'": "&#39;",
};

function esc(text: string): string {
  return text.replace(/[&<>"']/g, (c) => ESCAPES[c] ?? c);
}

/** Escapes text and turns `backtick spans` into code elements, as the page copy does. */
function rich(text: string): string {
  return esc(text).replace(/`([^`]+)`/g, '<code dir="ltr" translate="no">$1</code>');
}

const n2 = (v: number): string => (Math.round(v * 100) / 100).toString();

function points(layout: Layout, pts: readonly Vec3[]): string {
  return pts
    .map((p) => project(layout.view, p))
    .map(([x, y]) => `${n2(x)},${n2(y)}`)
    .join(" ");
}

/** The visible faces of a box as SVG polygons: the sides facing the viewer, then the top. */
function box(layout: Layout, n: SceneNode, cls: string, icon?: readonly Glyph[]): string {
  const { back } = axes(layout.view);
  const x0 = n.x - n.w / 2;
  const x1 = n.x + n.w / 2;
  const z0 = n.z - n.d / 2;
  const z1 = n.z + n.d / 2;
  const y0 = n.base;
  const y1 = n.base + n.h;
  const faces: string[] = [];
  const side = (pts: Vec3[]): void => {
    faces.push(`<polygon class="sys__side" points="${points(layout, pts)}"/>`);
  };
  if (back[0] > 0)
    side([
      [x1, y0, z0],
      [x1, y0, z1],
      [x1, y1, z1],
      [x1, y1, z0],
    ]);
  else
    side([
      [x0, y0, z0],
      [x0, y0, z1],
      [x0, y1, z1],
      [x0, y1, z0],
    ]);
  if (back[2] > 0)
    side([
      [x0, y0, z1],
      [x1, y0, z1],
      [x1, y1, z1],
      [x0, y1, z1],
    ]);
  else
    side([
      [x0, y0, z0],
      [x1, y0, z0],
      [x1, y1, z0],
      [x0, y1, z0],
    ]);
  faces.push(
    `<polygon class="sys__top" points="${points(layout, [
      [x0, y1, z0],
      [x1, y1, z0],
      [x1, y1, z1],
      [x0, y1, z1],
    ])}"/>`,
  );
  return `<g class="${cls}">${faces.join("")}${glyphs(layout, n, icon)}</g>`;
}

/** A circle on a node's top face, projected (an ellipse) as a polygon. */
function circle(layout: Layout, n: SceneNode, at: Vec2, r: number): string {
  const pts: Vec3[] = [];
  for (let i = 0; i < 16; i++) {
    const a = (i / 16) * Math.PI * 2;
    pts.push(glyphPoint(n, [at[0] + Math.cos(a) * r, at[1] + Math.sin(a) * r]));
  }
  return points(layout, pts);
}

/** The line icon on a node's top face (`icon` replaces the node's own, e.g. the resolver's run). */
function glyphs(layout: Layout, n: SceneNode, icon?: readonly Glyph[]): string {
  return (icon ?? GLYPHS[n.id] ?? [])
    .map((g) => {
      if (g.kind === "line") {
        return `<polyline class="sys__glyph" points="${points(
          layout,
          g.points.map((p) => glyphPoint(n, p)),
        )}"/>`;
      }
      const cls = g.kind === "dot" ? "sys__glyph-dot" : "sys__glyph";
      return `<polygon class="${cls}" points="${circle(layout, n, g.at, g.r)}"/>`;
    })
    .join("");
}

function depth(layout: Layout, n: SceneNode): number {
  const { back } = axes(layout.view);
  return n.x * back[0] + (n.base + n.h / 2) * back[1] + n.z * back[2];
}

/** Size of a forge mark and the gap between marks in the SVG labels, in scene units. */
const MARK = 0.2;
const MARK_GAP = 0.07;
/** Height of the Gitoodo wordmark in the SVG label (scene units; the label text is 0.26). */
const WORD_H = 0.3;
/** Size of the product owner's avatar in the SVG labels and the gap to its neighbour. */
const AVATAR = 0.26;
const AVATAR_GAP = 0.08;

/** The forge marks as a row of nested SVGs, each titled with its forge's name. */
function marks(x: number, y: number): string {
  return `<g class="sys__marks-box">${BRANDS.map(
    (b, i) =>
      `<svg class="sys__mark" x="${n2(x + i * (MARK + MARK_GAP))}" y="${n2(y)}" width="${String(MARK)}" height="${String(MARK)}" viewBox="${BRAND_VIEWBOX}"><title>${esc(b.name)}</title><path d="${b.path}"/></svg>`,
  ).join("")}</g>`;
}

/**
 * The product owner (the visitor) as a line avatar: a person in a circle, in the stroke style of the
 * tile glyphs. It sits at the idea and at the Gitoodo app: both are where a human acts from outside
 * the pipeline. Decorative; the chip's accessible name says who it is (`SystemCopy.you`).
 */
const AVATAR_PATHS = `<circle class="sys__you-ring" cx="10" cy="10" r="9"/><circle cx="10" cy="8" r="3"/><path d="M4.6 16.1c1.1-2.4 3-3.6 5.4-3.6s4.3 1.2 5.4 3.6"/>`;

function avatar(x?: number, y?: number): string {
  const place =
    x === undefined || y === undefined
      ? ""
      : ` x="${n2(x)}" y="${n2(y)}" width="${String(AVATAR)}" height="${String(AVATAR)}"`;
  return `<svg class="sys__you"${place} viewBox="0 0 20 20" aria-hidden="true" focusable="false">${AVATAR_PATHS}</svg>`;
}

/**
 * Rough width of a label in the SVG frame (font size 0.26, weight 600), to place the avatar beside
 * it without measuring: CJK characters are about one em wide, joined Arabic letters under half an
 * em, others a little over half an em.
 */
function labelWidth(text: string): number {
  let w = 0;
  for (const ch of text)
    w += /[\u2e80-\u9fff\uff00-\uffef]/.test(ch)
      ? 0.26
      : /[\u0600-\u06ff]/.test(ch)
        ? 0.115
        : 0.155;
  return w;
}

/** The static frame of one layout at the still moment of the timeline. */
/** `rtl`: the avatar leads on the right, as in the chips; the wordmark itself never mirrors. */
function staticSvg(layout: Layout, copy: SystemCopy, rtl: boolean): string {
  const f = frame(layout);
  const active = activeNodes(layout, STILL);
  const workers = workersAt(STILL);
  // A worker exists only while it runs: an empty slot is a dashed outline on its machine.
  const present = (id: NodeId): boolean =>
    !(WORKERS as readonly NodeId[]).includes(id) ||
    (workers.get(id as (typeof WORKERS)[number])?.presence ?? 0) >= 0.5;
  const hosts = layout.nodes.filter((n) => n.kind === "host");
  const ghosts = layout.nodes
    .filter((n) => n.kind === "worker" && !present(n.id))
    .map((n) => {
      const x0 = n.x - n.w / 2;
      const x1 = n.x + n.w / 2;
      const z0 = n.z - n.d / 2;
      const z1 = n.z + n.d / 2;
      return `<polygon class="sys__ghost" points="${points(layout, [
        [x0, n.base, z0],
        [x1, n.base, z0],
        [x1, n.base, z1],
        [x0, n.base, z1],
      ])}"/>`;
    })
    .join("");
  const rest = layout.nodes
    .filter((n) => n.kind !== "host" && present(n.id))
    .sort((a, b) => depth(layout, a) - depth(layout, b));
  // A slot the resolver's run holds carries the resolver's hue and icon.
  const resolver = (n: SceneNode): boolean =>
    workers.get(n.id as (typeof WORKERS)[number])?.resolver === true;
  const nodeClass = (n: SceneNode): string => {
    const tone = active.get(n.id);
    const state = tone === undefined ? "" : tone === "waiting" ? " is-waiting" : " is-active";
    const group = resolver(n) ? "brain" : GROUPS[n.id];
    return `sys__node sys__node--${n.kind} sys--${group}${state}`;
  };
  const paths = layout.edges
    .map((e) => {
      const dashed = DASHED.includes(e.id);
      const faint = FAINT.includes(e.id) ? " sys__path--faint" : "";
      const cls = dashed ? `sys__path sys__path--return${faint}` : "sys__path";
      const line = `<polyline class="${cls}" points="${points(
        layout,
        e.points.map(([x, z]) => [x, LANE, z] as const),
      )}"/>`;
      if (!dashed) return line;
      const head = arrowHead(layout, e).map(([x, z]) => [x, LANE, z] as const);
      return `${line}<polygon class="sys__arrow${faint}" points="${points(layout, head)}"/>`;
    })
    .join("");
  const tokens = TOKENS.map((t) => tokenAt(layout, t, STILL))
    .filter((t) => t.visible)
    .map((t) => {
      const [x, y] = project(layout.view, t.position);
      const cls =
        t.tone === "waiting"
          ? "sys__token sys__token--waiting"
          : t.tone === "failed"
            ? "sys__token sys__token--failed"
            : "sys__token";
      return `<circle class="${cls}-halo" cx="${n2(x)}" cy="${n2(y)}" r="0.2"/><circle class="${cls}" cx="${n2(x)}" cy="${n2(y)}" r="0.09"/>`;
    })
    .join("");
  // Labels for visits without JS; with JS the HTML chips replace them (system.css).
  const labels = STATIONS.map((id) => {
    const n = layout.nodes.find((x) => x.id === id);
    if (n === undefined) return "";
    const [x, y] = project(layout.view, chipAnchor(layout, n));
    const place = chipPlace(layout, n);
    const side = place === "left" || place === "right";
    const tx = place === "left" ? x - 0.18 : place === "right" ? x + 0.18 : x;
    const ty = place === "below" ? y + 0.36 : side ? y + 0.09 : y - 0.22;
    const anchor = place === "left" ? "end" : place === "right" ? "start" : "middle";
    const station = copy.stations[id];
    const text = (layout.id === "tall" ? station.short : undefined) ?? station.label;
    const label = (lx: number, ly: number, a: string, body: string): string =>
      `<text class="sys__label" direction="ltr" x="${n2(lx)}" y="${n2(ly)}" text-anchor="${a}">${body}</text>`;
    if (id === "forge") {
      // The marks sit beside the word, next to the tile (both orders known without measuring).
      const row = BRANDS.length * MARK + (BRANDS.length - 1) * MARK_GAP;
      const start = place === "left" ? tx - row : place === "right" ? tx : x + 0.06;
      const end = place === "left" ? start - 0.1 : place === "right" ? start + row + 0.1 : x - 0.06;
      const a = place === "right" ? "start" : "end";
      return `${label(end, ty, a, esc(text))}${marks(start, ty - 0.2)}`;
    }
    // Middle of a label line: the avatar and the wordmark are centred on it.
    const mid = ty - 0.09;
    if (id === "human") {
      // The product owner's avatar and the full wordmark, centred on the anchor (widths are known).
      const word = WORD_H * WORDMARK_RATIO;
      const left = x - (AVATAR + AVATAR_GAP + word) / 2;
      // Below the card the wordmark stands taller than text: a little more room to the card's edge.
      const cy = place === "below" ? mid + 0.1 : mid;
      const [ax, wx] = rtl ? [left + word + AVATAR_GAP, left] : [left, left + AVATAR + AVATAR_GAP];
      return `${avatar(ax, cy - AVATAR / 2)}${wordmark({ className: "sys__wordmark", x: wx, y: cy - WORD_H / 2, height: WORD_H })}`;
    }
    if (id === "idea") {
      // The product owner's avatar before the word, the pair placed like any other label.
      const w = labelWidth(text);
      const pair = AVATAR + AVATAR_GAP + w;
      const left = anchor === "end" ? tx - pair : anchor === "start" ? tx : tx - pair / 2;
      const [ax, lx] = rtl ? [left + w + AVATAR_GAP, left] : [left, left + AVATAR + AVATAR_GAP];
      return `${avatar(ax, mid - AVATAR / 2)}${label(lx, ty, "start", esc(text))}`;
    }
    if (station.kind !== undefined) {
      // Two lines (what the tiles are, then where they run), so the label stays narrow.
      return `<text class="sys__label sys__label--kind" direction="ltr" x="${n2(tx)}" y="${n2(ty - 0.04)}" text-anchor="middle">${esc(station.kind)}</text>${label(tx, ty + 0.25, anchor, esc(text))}`;
    }
    return label(tx, ty, anchor, esc(text));
  }).join("");
  return `<svg class="sys__svg sys__svg--${layout.id}" viewBox="${n2(f.x)} ${n2(f.y)} ${n2(f.width)} ${n2(f.height)}" aria-hidden="true" focusable="false">${hosts
    .map((n) => box(layout, n, nodeClass(n)))
    .join("")}${ghosts}${paths}${rest
    .map((n) => box(layout, n, nodeClass(n), resolver(n) ? RESOLVER_GLYPH : undefined))
    .join("")}${tokens}${labels}</svg>`;
}

/** The label chips; client.ts positions them from the percentages of both layouts. */
/** Separator of the forge names in the Forge chip's accessible name. */
const LIST_SEP: Readonly<Record<Lang, string>> = {
  en: ", ",
  de: ", ",
  es: ", ",
  hi: ", ",
  ar: "، ",
  "zh-Hans": "、",
};

function chips(copy: SystemCopy, tallLayout: Layout, lang: Lang): string {
  return STATIONS.map((id) => {
    const [wx, wy] = chipPercent(LAYOUTS.wide, id);
    const [tx, ty] = chipPercent(tallLayout, id);
    const wide = chipPlace(LAYOUTS.wide, node(LAYOUTS.wide, id));
    const tall = chipPlace(tallLayout, node(tallLayout, id));
    const { label, short, kind } = copy.stations[id];
    // Narrow phones show the short text; the full label stays the button's accessible name.
    let text =
      short === undefined
        ? esc(label)
        : `<span class="sys__chip-long">${esc(label)}</span><span class="sys__chip-short" aria-hidden="true">${esc(short)}</span>`;
    let name = short === undefined ? "" : ` aria-label="${esc(label)}"`;
    if (id === "forge") {
      const list = BRANDS.map((b) => b.name).join(LIST_SEP[lang]);
      text = `<span>${text}</span><span class="sys__marks" aria-hidden="true">${BRANDS.map(
        (b) =>
          `<svg class="sys__mark" viewBox="${BRAND_VIEWBOX}" focusable="false"><path d="${b.path}"/></svg>`,
      ).join("")}</span>`;
      name = ` aria-label="${esc(`${label}: ${list}`)}"`;
    } else if (id === "human") {
      // The full wordmark, never the mark beside the name as text (DESIGN.md, Brand).
      text = `${avatar()}${wordmark({ className: "sys__wordmark" })}`;
      name = ` aria-label="${esc(`${BRAND_NAME} · ${copy.you}`)}"`;
    } else if (id === "idea") {
      text = `${avatar()}<span>${text}</span>`;
      name = ` aria-label="${esc(`${label} · ${copy.you}`)}"`;
    } else if (id === "dispatcher") {
      // The worker slots it fills (two per machine): one pip per running worker.
      const busy = busySlots(STILL);
      const pips = WORKERS.map((_, i) => `<i${i < busy ? ' class="is-on"' : ""}></i>`).join("");
      text = `<span>${text}</span><span class="sys__slots" aria-hidden="true" data-sys-slots data-still="${String(busy)}">${pips}</span>`;
    } else if (kind !== undefined) {
      // One line on wide screens, two (what, then where) on phones; the name reads as one line.
      text = `<span class="sys__chip-kind">${esc(kind)}</span><span class="sys__chip-sep" aria-hidden="true"> · </span><span>${text}</span>`;
      name = ` aria-label="${esc(`${kind} · ${label}`)}"`;
    }
    return `<button class="sys__chip sys__chip--${id} sys--${GROUPS[id]}" type="button" data-sys-chip="${id}" data-place-wide="${wide}" data-place-tall="${tall}" data-wide="${n2(wx)},${n2(wy)}" data-tall="${n2(tx)},${n2(ty)}"${name} aria-describedby="sys-explain-${id}" data-testid="landing-system-chip-${id}">${text}</button>`;
  }).join("");
}

/**
 * The label tags, one per issue: the scene moves them with their tokens; without the scene they
 * show the still frame (client.ts places them from both layouts' percentages, like the chips).
 */
function tags(tallLayout: Layout): string {
  return TOKENS.map((token) => {
    const at = (layout: Layout): string => {
      const fr = tokenAt(layout, token, STILL);
      const [x, y] = project(layout.view, fr.position);
      const f = frame(layout);
      return `${n2(((x - f.x) / f.width) * 100)},${n2(((y - f.y) / f.height) * 100)}`;
    };
    const tag = tagAt(LAYOUTS.wide, tokenAt(LAYOUTS.wide, token, STILL));
    const tallTag = tagAt(tallLayout, tokenAt(tallLayout, token, STILL));
    const label = tag?.label ?? "";
    const state = tag === null ? "" : ` sys__tag--${label}${tag.struck ? " is-struck" : ""}`;
    return `<span class="sys__tag${state}" aria-hidden="true" data-sys-tag="${token.id}" data-place-wide="${tagPlace(LAYOUTS.wide, tokenAt(LAYOUTS.wide, token, STILL))}" data-place-tall="${tagPlace(tallLayout, tokenAt(tallLayout, token, STILL))}" data-wide="${at(LAYOUTS.wide)}" data-tall="${at(tallLayout)}" data-still="${label}" data-still-tall="${tallTag?.label ?? ""}"${tag === null ? " hidden" : ""}><span class="sys__tag-issue">#${String(token.issue)}</span><code class="sys__tag-label" translate="no">${label}</code></span>`;
  }).join("");
}

/** The section right after the hero. */
export function renderSystem(lang: Lang): string {
  const copy = SYSTEM_COPY[lang];
  const rtl = lang === "ar";
  const tall = layoutFor("tall", rtl);
  const status = statusAt(LAYOUTS.wide, STILL);
  const waiting = ["asked", "parked", "waiting"].includes(status?.state ?? "");
  const failed = ["failed", "restart", "stalled"].includes(status?.state ?? "");
  const explanations = STATIONS.map(
    (id) => `<span id="sys-explain-${id}">${rich(copy.stations[id].explain)}</span>`,
  ).join("");
  const states = Object.entries(copy.states)
    .map(([id, text]) => `data-state-${id}="${esc(text)}"`)
    .join(" ");
  return `<section id="system" class="sys" aria-labelledby="sys-title" data-testid="landing-system" data-sys-section data-mode="static">
<div class="wrap">
<div class="head head--center"><h2 id="sys-title">${esc(copy.title)}</h2><p>${rich(copy.intro)}</p><p class="sys__role" data-testid="landing-system-role">${esc(copy.role)}</p><ul class="sys__proofs" data-testid="landing-system-proofs">${copy.proofs.map((p) => `<li>${rich(p)}</li>`).join("")}</ul></div>
<figure class="sys__figure" aria-label="${esc(copy.figure)}">
<div class="sys__stage" data-sys-stage>
${staticSvg(LAYOUTS.wide, copy, rtl)}
${staticSvg(tall, copy, rtl)}
<div class="sys__chips" data-sys-chips>${tags(tall)}${chips(copy, tall, lang)}</div>
</div>
<figcaption class="sys__bar">
<p class="sys__line${waiting ? " is-waiting" : ""}${failed ? " is-failed" : ""}" aria-hidden="true" data-sys-line ${states}><span class="sys__dot"></span><span class="sys__issue" dir="ltr" data-sys-issue>${status === null ? "" : `#${String(status.issue)}`}</span><span class="sys__text" data-sys-text>${status === null ? "" : esc(copy.states[status.state])}</span></p>
<p class="sys__explain" aria-hidden="true" data-sys-explain hidden></p>
<button class="sys__toggle" type="button" hidden data-sys-toggle data-play="${esc(copy.play)}" data-pause="${esc(copy.pause)}" aria-pressed="false" data-testid="landing-system-toggle"><span class="sys__icon" aria-hidden="true"></span><span class="sys__toggle-label">${esc(copy.pause)}</span></button>
</figcaption>
<div class="visually-hidden" data-sys-explanations>${explanations}</div>
<h3 class="visually-hidden">${esc(copy.stepsLabel)}</h3>
<ol class="visually-hidden" data-testid="landing-system-steps">${copy.steps.map((s) => `<li>${rich(s)}</li>`).join("")}</ol>
</figure>
</div>
</section>`;
}
