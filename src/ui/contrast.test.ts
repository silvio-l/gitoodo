/// <reference types="node" />
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { GEMINI_BLUE } from "./AgentLogo";

// Guards the colour roles of src/ui/tokens.css (#489): WCAG 2 contrast in light, dark, every
// accent and high contrast. The file is parsed as is, so a changed token value is checked at once.

const tokensCss = readFileSync(new URL("./tokens.css", import.meta.url), "utf8");

interface Rule {
  selectors: string[];
  decls: Map<string, string>;
}

function parseRules(css: string): Rule[] {
  const src = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const rules: Rule[] = [];
  const walk = (text: string) => {
    let i = 0;
    while (i < text.length) {
      const open = text.indexOf("{", i);
      if (open < 0) break;
      let depth = 1;
      let j = open + 1;
      while (depth > 0 && j < text.length) {
        if (text[j] === "{") depth++;
        else if (text[j] === "}") depth--;
        j++;
      }
      const head = text.slice(i, open).trim();
      const body = text.slice(open + 1, j - 1);
      if (head.startsWith("@")) {
        if (head.includes("prefers-color-scheme: dark")) walk(body);
      } else {
        const decls = new Map<string, string>();
        for (const m of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g)) {
          if (m[1] !== undefined && m[2] !== undefined) decls.set(m[1], m[2].trim());
        }
        rules.push({ selectors: head.split(",").map((s) => s.trim()), decls });
      }
      i = j;
    }
  };
  walk(src);
  return rules;
}

const RULES = parseRules(tokensCss);

const ACCENTS = ["teal", "blue", "violet", "green", "orange", "graphite"];
const accentSel = (a: string) => (a === "teal" ? [] : [`:root[data-accent="${a}"]`]);
const SYSTEM_DARK = [":root:not([data-theme])", ':root:not([data-theme])[data-contrast="more"]'];

/** Resolved custom properties for a set of active selectors, applied in file order. */
function scope(selectors: string[]): Map<string, string> {
  const active = new Set([":root", ...selectors]);
  const vars = new Map<string, string>();
  for (const r of RULES) {
    if (r.selectors.some((s) => active.has(s))) for (const [k, v] of r.decls) vars.set(k, v);
  }
  return vars;
}

type Rgba = [number, number, number, number];

function color(vars: Map<string, string>, name: string, depth = 0): Rgba {
  const raw = vars.get(name);
  if (raw === undefined || depth > 8) throw new Error(`unresolved ${name}`);
  const ref = /^var\((--[\w-]+)\)$/.exec(raw)?.[1];
  if (ref !== undefined) return color(vars, ref, depth + 1);
  const hex = /^#([0-9a-f]{6})$/i.exec(raw)?.[1];
  if (hex !== undefined) {
    const n = parseInt(hex, 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255, 1];
  }
  const fn = /^rgb\((\d+) (\d+) (\d+)(?: \/ (\d+)%)?\)$/.exec(raw);
  if (fn) {
    const [, r = "0", g = "0", b = "0", a] = fn;
    return [+r, +g, +b, a === undefined ? 1 : +a / 100];
  }
  throw new Error(`cannot parse ${name}: ${raw}`);
}

const over = (fg: Rgba, bg: Rgba): Rgba => {
  const [r, g, b, a] = fg;
  return [r * a + bg[0] * (1 - a), g * a + bg[1] * (1 - a), b * a + bg[2] * (1 - a), 1];
};

const lum = ([r, g, b]: Rgba) => {
  const lin = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
};

function ratio(vars: Map<string, string>, fg: string, bg: string, base = "--color-bg"): number {
  const ground = over(color(vars, base), [255, 255, 255, 1]);
  const back = over(color(vars, bg), ground);
  const front = over(color(vars, fg), back);
  const [hi, lo] = [lum(front), lum(back)].sort((a, b) => b - a) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
}

// [foreground, background, minimum]; background roles that are not grounds are painted on bg.
const GROUNDS = ["--color-bg", "--color-surface"];
const ON_GROUNDS: [string, number][] = [
  ["--color-text", 4.5],
  ["--color-text-muted", 4.5],
  ["--color-accent-text", 4.5],
  ["--color-waiting", 4.5],
  // The marker of triage and the resolver (text and icon).
  ["--color-kind-resolver", 4.5],
  ["--color-kind-triage", 4.5],
  ["--color-danger", 4.5],
  ["--color-signal-stale", 4.5],
  ["--color-success", 4.5],
  ["--color-accent", 3],
  ["--color-focus", 3],
  ["--color-field-border", 3],
  ["--color-check", 3],
  // Sidebar icons (#337), non-text: WCAG 1.4.11.
  ["--color-icon-favorite", 3],
  ["--color-icon-group", 3],
  ["--color-icon-repo", 3],
  // The agents' marks in their brand colours (#966), non-text: WCAG 1.4.11.
  ["--color-agent-claude", 3],
  ["--agent-gemini", 3],
  ["--color-error-bg", 3],
];
const PAIRS: [string, string, number][] = [
  ["--color-on-accent", "--color-accent", 4.5],
  ["--color-on-primary", "--color-primary-bg", 4.5],
  ["--color-on-waiting", "--color-waiting", 4.5],
  ["--color-on-error", "--color-error-bg", 4.5],
  // The switch knob on its on track (#1052), non-text: WCAG 1.4.11.
  ["--color-bg", "--color-accent", 3],
];
const HC_ON_GROUNDS = ["--color-text", "--color-text-muted"];

interface Scenario {
  name: string;
  sel: string[];
  hc: boolean;
}
const base: Scenario[] = [
  { name: "light", sel: [], hc: false },
  { name: "dark", sel: [':root[data-theme="dark"]'], hc: false },
  { name: "dark-system", sel: [":root:not([data-theme])"], hc: false },
  { name: "light high-contrast", sel: [':root[data-contrast="more"]'], hc: true },
  {
    name: "dark high-contrast",
    sel: [':root[data-theme="dark"]', ':root[data-theme="dark"][data-contrast="more"]'],
    hc: true,
  },
  { name: "dark-system high-contrast", sel: SYSTEM_DARK, hc: true },
];
const SCENARIOS = base.flatMap((s) =>
  ACCENTS.map((a) => ({ ...s, name: `${s.name} / ${a}`, sel: [...accentSel(a), ...s.sel] })),
);

describe("token contrast (WCAG 2)", () => {
  it("parses the scopes it relies on", () => {
    expect(RULES.length).toBeGreaterThan(10);
    for (const a of ACCENTS) {
      const v = scope(accentSel(a));
      expect(v.get("--accent-l"), a).toBeDefined();
    }
  });

  it.each(SCENARIOS.map((s) => [s.name, s] as const))("%s", (_n, s) => {
    const vars = scope(s.sel);
    // Gemini's blue is no token: the same in every theme.
    vars.set("--agent-gemini", GEMINI_BLUE);
    const fails: string[] = [];
    const check = (fg: string, bg: string, min: number, baseGround = "--color-bg") => {
      const r = ratio(vars, fg, bg, baseGround);
      if (r < min) fails.push(`${fg} on ${bg}: ${r.toFixed(2)} < ${min}`);
    };
    for (const g of GROUNDS) {
      for (const [fg, min] of ON_GROUNDS) {
        check(
          fg,
          g,
          fg === "--color-error-bg" ? min : s.hc && HC_ON_GROUNDS.includes(fg) ? 7 : min,
        );
      }
      // The focus ring of a hovered list item or menu entry (#1055), non-text: WCAG 1.4.11.
      check("--color-focus", "--color-hover", 3, g);
      // A pressed toggle's or chosen segment's edge (#1096), non-text: WCAG 1.4.11, against the
      // ground around it and against its own tint.
      check("--color-pressed-edge", g, 3);
      check("--color-pressed-edge", "--color-pressed-bg", 3, g);
      // Accent text on its own soft selected ground.
      check("--color-accent-text", "--color-accent-soft", 4.5, g);
      // Triage's and the resolver's tiles and rows are tinted whole: their text, muted text and
      // marker stay AA on the tint, and the marker's pill doubles it.
      for (const kind of ["--color-kind-resolver", "--color-kind-triage"]) {
        const soft = `${kind}-soft`;
        const min = s.hc ? 7 : 4.5;
        check("--color-text", soft, min, g);
        check("--color-text-muted", soft, 4.5, g);
        check(kind, soft, 4.5, g);
      }
    }
    for (const [fg, bg, min] of PAIRS) check(fg, bg, min);
    expect(fails).toEqual([]);
  });
});

// The overview's heat map (#485): its five steps as OverviewView.css mixes them, in sRGB. The
// steps must read as a scale in every theme: each one further from the page than the last, the
// top one a non-text contrast of 3:1 (WCAG 1.4.11), and neighbours visibly apart.
const overviewCss = readFileSync(
  new URL("../views/overview/OverviewView.css", import.meta.url),
  "utf8",
);

const mix = (a: Rgba, b: Rgba, p: number): Rgba => {
  // color-mix() interpolates premultiplied colours.
  const alpha = a[3] * p + b[3] * (1 - p);
  if (alpha === 0) return [0, 0, 0, 0];
  const ch = (i: 0 | 1 | 2) => (a[i] * a[3] * p + b[i] * b[3] * (1 - p)) / alpha;
  return [ch(0), ch(1), ch(2), alpha];
};

const contrast = (a: Rgba, b: Rgba) => {
  const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x) as [number, number];
  return (hi + 0.05) / (lo + 0.05);
};

function heatSteps(vars: Map<string, string>): { page: Rgba; steps: Rgba[] } {
  const page = over(color(vars, "--color-bg"), [255, 255, 255, 1]);
  const text = color(vars, "--color-text");
  const accent = color(vars, "--color-accent");
  const empty = mix(text, page, 0.11);
  const steps = [
    over(mix(text, [0, 0, 0, 0], 0.11), page),
    mix(accent, empty, 0.4),
    mix(accent, page, 0.65),
    mix(accent, page, 0.85),
    over(accent, page),
  ];
  return { page, steps };
}

describe("heat map steps (#485)", () => {
  it("are the mixes this test computes", () => {
    for (const rule of [
      "color-mix(in srgb, var(--color-text) 11%, transparent)",
      "var(--color-accent) 40%,\n    color-mix(in srgb, var(--color-text) 11%, var(--color-bg))",
      "color-mix(in srgb, var(--color-accent) 65%, var(--color-bg))",
      "color-mix(in srgb, var(--color-accent) 85%, var(--color-bg))",
    ]) {
      expect(overviewCss).toContain(rule);
    }
  });

  it.each(SCENARIOS.map((s) => [s.name, s] as const))("%s", (_n, s) => {
    const { page, steps } = heatSteps(scope(s.sel));
    const fromPage = steps.map((c) => contrast(c, page));
    const apart = steps.slice(1).map((c, i) => contrast(c, steps[i] ?? page));
    // Each step further from the page than the one below it.
    expect(fromPage.slice(1).every((r, i) => r > (fromPage[i] ?? Infinity))).toBe(true);
    // A day with any activity stands out from an empty one, the top step reaches 3:1.
    expect(fromPage[1]).toBeGreaterThanOrEqual(2);
    expect(fromPage[4]).toBeGreaterThanOrEqual(3);
    // Neighbouring steps stay apart (measured at least 1.29 in every theme and accent).
    expect(Math.min(...apart)).toBeGreaterThanOrEqual(1.25);
  });
});
