// Build-time side of the theme choice (System, Light, Dark). The site follows prefers-color-scheme;
// an explicit choice is stored under THEME_KEY (src/logic.ts) and set as data-theme on <html>
// before the first paint by THEME_SCRIPT, an inline script allowed by its sha256 hash in the CSP
// (never 'unsafe-inline'). themeCss turns every dark media block of site.css into rules that follow
// the media query unless data-theme="light", and always apply with data-theme="dark".

import { createHash } from "node:crypto";

import { THEME_KEY } from "./logic";

/** Applies a stored explicit theme before the first paint; "system" stores nothing. */
export const THEME_SCRIPT = `try{var t=localStorage.getItem(${JSON.stringify(THEME_KEY)});if(t==="light"||t==="dark")document.documentElement.setAttribute("data-theme",t)}catch(e){}`;

/** CSP source for THEME_SCRIPT. */
export const THEME_SCRIPT_HASH = `'sha256-${createHash("sha256").update(THEME_SCRIPT).digest("base64")}'`;

/** The inline script tag for the <head>, before the stylesheet. */
export function themeScriptTag(): string {
  return `<script>${THEME_SCRIPT}</script>`;
}

const DARK_MEDIA = "@media (prefers-color-scheme: dark) {";
const SYSTEM = ':not([data-theme="light"])';
const FORCED = '[data-theme="dark"]';

/** One selector under a theme condition, with the specificity it had (`:where`). */
function scoped(selector: string, condition: string): string {
  const s = selector.trim();
  if (s.startsWith(":root")) return `:root:where(${condition})${s.slice(":root".length)}`;
  return `:where(:root${condition}) ${s}`;
}

function rules(body: string, condition: string): string {
  return body.replace(/([^{}]+)\{([^{}]*)\}/g, (_match, selectors: string, decls: string) => {
    const list = selectors
      .split(",")
      .map((s) => scoped(s, condition))
      .join(",\n");
    return `\n${list} {${decls}}`;
  });
}

/**
 * Rewrites each `@media (prefers-color-scheme: dark)` block: inside the media query its rules
 * apply unless the visitor chose light; a copy outside applies whenever the visitor chose dark.
 * Throws on nested blocks, which the rewrite does not handle.
 */
export function themeCss(css: string): string {
  let out = "";
  let rest = css;
  for (;;) {
    const at = rest.indexOf(DARK_MEDIA);
    if (at < 0) return out + rest;
    let depth = 1;
    let i = at + DARK_MEDIA.length;
    for (; i < rest.length && depth > 0; i++) {
      if (rest[i] === "{") depth++;
      else if (rest[i] === "}") depth--;
    }
    if (depth !== 0) throw new Error("site.css: unbalanced dark media block");
    const body = rest.slice(at + DARK_MEDIA.length, i - 1);
    if (/\{[^{}]*\{/.test(body)) throw new Error("site.css: nested block in a dark media block");
    out += `${rest.slice(0, at)}${DARK_MEDIA}${rules(body, SYSTEM)}\n}\n${rules(body, FORCED).trimStart()}\n`;
    rest = rest.slice(i);
  }
}
