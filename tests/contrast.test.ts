// Contrast guard (#489): resolves the colour roles of tokens.css for every appearance (light, dark,
// each accent, high contrast) and checks the WCAG ratios of the pairs the views draw. Reads the
// stylesheet itself, so a token edit that breaks AA fails here.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

interface Block {
  readonly selector: string;
  readonly media: string | null;
  readonly props: ReadonlyMap<string, string>;
  readonly order: number;
}

const css = readFileSync("src/ui/tokens.css", "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

/** The accents the settings offer, read from `ACCENTS` in src/ui/theme.ts. */
const ACCENTS = [
  ...(
    /export const ACCENTS[^=]*=\s*\[([^\]]*)\]/.exec(
      readFileSync("src/ui/theme.ts", "utf8"),
    )?.[1] ?? ""
  ).matchAll(/"(\w+)"/g),
].map((m) => m[1] ?? "");

/** Top-level and one-level-nested (@media) rule blocks with their custom properties. */
function parseBlocks(source: string): Block[] {
  const blocks: Block[] = [];
  const rule = /([^{}]+)\{([^{}]*)\}/g;
  const media = /@media([^{]+)\{((?:[^{}]*\{[^{}]*\})*[^{}]*)\}/g;
  const add = (selectors: string, body: string, at: string | null, offset: number) => {
    const props = new Map<string, string>();
    for (const m of body.matchAll(/(--[\w-]+)\s*:\s*([^;]+);/g))
      props.set(m[1] ?? "", (m[2] ?? "").trim());
    for (const selector of selectors.split(",")) {
      blocks.push({ selector: selector.trim(), media: at, props, order: offset });
    }
  };
  let plain = source;
  for (const m of source.matchAll(media)) {
    const at = (m[1] ?? "").trim();
    for (const r of (m[2] ?? "").matchAll(rule)) add(r[1] ?? "", r[2] ?? "", at, m.index + r.index);
    plain = plain.replace(m[0], " ".repeat(m[0].length));
  }
  for (const r of plain.matchAll(rule)) add(r[1] ?? "", r[2] ?? "", null, r.index);
  return blocks.filter((b) => b.props.size > 0).sort((a, b) => a.order - b.order);
}

interface Scenario {
  readonly name: string;
  readonly attrs: Readonly<Record<string, string>>;
  readonly systemDark: boolean;
}

/** Whether a `:root…` selector applies to <html> with these attributes. */
function matches(selector: string, s: Scenario): boolean {
  if (!selector.startsWith(":root")) return false;
  let rest = selector.slice(":root".length);
  const not = /:not\(\[([\w-]+)\]\)/g;
  for (const m of rest.matchAll(not)) if (s.attrs[m[1] ?? ""] !== undefined) return false;
  rest = rest.replace(not, "");
  for (const m of rest.matchAll(/\[([\w-]+)(?:="([^"]*)")?\]/g)) {
    const value = s.attrs[m[1] ?? ""];
    if (value === undefined || (m[2] !== undefined && value !== m[2])) return false;
  }
  return rest.replace(/\[[^\]]*\]/g, "").trim() === "";
}

function specificity(selector: string): number {
  return (selector.match(/\[/g) ?? []).length + 1;
}

function mediaApplies(media: string | null, s: Scenario): boolean {
  if (media === null) return true;
  if (media.includes("prefers-color-scheme: dark")) return s.systemDark;
  return false;
}

const BLOCKS = parseBlocks(css);

function resolveAll(s: Scenario): Map<string, string> {
  const winners = BLOCKS.filter((b) => mediaApplies(b.media, s) && matches(b.selector, s)).sort(
    (a, b) => specificity(a.selector) - specificity(b.selector) || a.order - b.order,
  );
  const props = new Map<string, string>();
  for (const b of winners) for (const [k, v] of b.props) props.set(k, v);
  return props;
}

type Rgba = readonly [number, number, number, number];

function color(props: ReadonlyMap<string, string>, name: string, depth = 0): Rgba {
  const raw = props.get(name);
  if (raw === undefined || depth > 8) throw new Error(`unresolved ${name}`);
  const ref = /^var\((--[\w-]+)\)$/.exec(raw);
  if (ref !== null) return color(props, ref[1] ?? "", depth + 1);
  const hex = /^#([0-9a-f]{6})$/i.exec(raw);
  if (hex !== null) {
    const n = Number.parseInt(hex[1] ?? "", 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255, 1];
  }
  const rgb = /^rgb\((\d+) (\d+) (\d+)(?: \/ (\d+)%)?\)$/.exec(raw);
  if (rgb !== null) {
    return [
      Number(rgb[1]),
      Number(rgb[2]),
      Number(rgb[3]),
      rgb[4] === undefined ? 1 : Number(rgb[4]) / 100,
    ];
  }
  throw new Error(`unparsed colour ${name}: ${raw}`);
}

function over(top: Rgba, ground: Rgba): Rgba {
  const a = top[3];
  return [0, 1, 2].map((i) => (top[i] ?? 0) * a + (ground[i] ?? 0) * (1 - a)) as unknown as Rgba;
}

function luminance(c: Rgba): number {
  const lin = (v: number) => {
    const x = v / 255;
    return x <= 0.03928 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
}

function ratio(a: Rgba, b: Rgba): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return ((hi ?? 0) + 0.05) / ((lo ?? 0) + 0.05);
}

const SCENARIOS: Scenario[] = [];
for (const accent of ACCENTS) {
  for (const contrast of [false, true]) {
    const extra: Record<string, string> = accent === "teal" ? {} : { "data-accent": accent };
    if (contrast) extra["data-contrast"] = "more";
    const tag = `${accent}${contrast ? " high-contrast" : ""}`;
    SCENARIOS.push({
      name: `light ${tag}`,
      attrs: { "data-theme": "light", ...extra },
      systemDark: false,
    });
    SCENARIOS.push({
      name: `dark ${tag}`,
      attrs: { "data-theme": "dark", ...extra },
      systemDark: false,
    });
    SCENARIOS.push({ name: `system-dark ${tag}`, attrs: extra, systemDark: true });
  }
}

/** [foreground, ground, minimum]; grounds with alpha are laid over `--color-surface`. */
const TEXT = 4.5;
const MARK = 3;
const PAIRS: readonly (readonly [string, string, number])[] = [
  ["--color-text", "--color-bg", TEXT],
  ["--color-text", "--color-surface", TEXT],
  ["--color-text", "--color-accent-soft", TEXT],
  ["--color-text-muted", "--color-bg", TEXT],
  ["--color-text-muted", "--color-surface", TEXT],
  ["--color-text-muted", "--color-hover", TEXT],
  ["--color-text-muted", "--color-accent-soft", TEXT],
  ["--color-waiting", "--color-bg", TEXT],
  ["--color-waiting", "--color-surface", TEXT],
  ["--color-on-waiting", "--color-waiting", TEXT],
  ["--color-danger", "--color-bg", TEXT],
  ["--color-danger", "--color-surface", TEXT],
  ["--color-signal-stale", "--color-surface", TEXT],
  ["--color-success", "--color-bg", TEXT],
  ["--color-success", "--color-surface", TEXT],
  ["--color-accent-text", "--color-bg", TEXT],
  ["--color-accent-text", "--color-surface", TEXT],
  ["--color-accent-text", "--color-accent-soft", TEXT],
  ["--color-on-accent", "--color-accent", TEXT],
  ["--color-on-primary", "--color-primary-bg", TEXT],
  ["--color-accent", "--color-bg", MARK],
  ["--color-accent", "--color-surface", MARK],
  ["--color-focus", "--color-bg", MARK],
  ["--color-focus", "--color-surface", MARK],
];

const HIGH: readonly (readonly [string, string])[] = [
  ["--color-text", "--color-bg"],
  ["--color-text", "--color-surface"],
  ["--color-text-muted", "--color-bg"],
  ["--color-text-muted", "--color-surface"],
];

function ground(props: ReadonlyMap<string, string>, name: string): Rgba {
  const surface = color(props, "--color-surface");
  const c = color(props, name);
  return c[3] < 1 ? over(c, surface) : c;
}

describe("token contrast", () => {
  it.each(SCENARIOS)("$name meets WCAG AA", (scenario) => {
    const props = resolveAll(scenario);
    const failures = PAIRS.flatMap(([fg, bg, min]) => {
      const back = ground(props, bg);
      const value = ratio(over(color(props, fg), back), back);
      return value < min ? [`${fg} on ${bg}: ${value.toFixed(2)} < ${String(min)}`] : [];
    });
    if (scenario.attrs["data-contrast"] === "more") {
      for (const [fg, bg] of HIGH) {
        const value = ratio(color(props, fg), ground(props, bg));
        if (value < 7) failures.push(`${fg} on ${bg}: ${value.toFixed(2)} < 7 (high contrast)`);
      }
    }
    expect(failures).toEqual([]);
  });

  it("covers every accent with its own palette", () => {
    const light = new Set(
      ACCENTS.map((accent) =>
        resolveAll({ name: accent, attrs: { "data-accent": accent }, systemDark: false }).get(
          "--accent-l",
        ),
      ),
    );
    expect(light.size).toBe(ACCENTS.length);
  });
});
