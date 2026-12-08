// Markdown to HTML for the web docs (#745). Covers what the repository's documents use: headings,
// paragraphs, nested lists, tables, fenced code, block quotes, rules, code spans, links, bold and
// italics. Raw HTML in a document always stays text. Links go through `link`, so the generator
// can turn a repository path into the page that publishes it (or into a GitHub address), and the
// link check sees every target.
//
// Anchors: GitHub-style slugs (the same as site/src/spec.ts), so `#tolerant-reading` names the same
// section in the repository and on the site; `## Heading {#id}` sets the anchor explicitly.

import { esc } from "../render";
import { slug } from "../spec";

export interface Heading {
  readonly level: number;
  readonly text: string;
  readonly id: string;
}

export interface MarkdownOptions {
  /** Rewrites a link target; returns the href to use, or null to keep only the label as text. */
  readonly link: (href: string) => string | null;
  /** Label of the copy button on code blocks. */
  readonly copy: string;
  /** Prefix of generated test ids, unique per rendered fragment on a page. */
  readonly testid: string;
}

export interface Rendered {
  /** Body without the first-level heading. */
  readonly html: string;
  /** Text of the first `#` heading, if any. */
  readonly title: string | null;
  /** Second- and third-level headings, in order. */
  readonly headings: readonly Heading[];
}

interface State {
  readonly options: MarkdownOptions;
  readonly headings: Heading[];
  readonly seen: Map<string, number>;
  title: string | null;
  links: number;
  codes: number;
}

const FENCE = /^(\s*)(`{3,}|~{3,})(.*)$/;
const HEADING = /^(#{1,6})\s+(.*?)\s*#*\s*$/;
const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const ROW = /^\s*\|.*\|\s*$/;
const DIVIDER = /^\s*\|(\s*:?-+:?\s*\|)+\s*$/;
const QUOTE = /^\s{0,3}>\s?(.*)$/;
const RULE = /^\s{0,3}([-*_])(\s*\1){2,}\s*$/;

/** Plain text of inline Markdown, as GitHub derives a heading slug from it. */
export function plain(markdown: string): string {
  return markdown
    .replace(/`+([^`]+)`+/g, "$1")
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/(^|[^\w*])\*([^*\s][^*]*)\*/g, "$1$2")
    .replace(/(^|\W)_([^_\s][^_]*)_(?=\W|$)/g, "$1$2");
}

/** Next unique id for a heading text: the slug, then "-1", "-2" … for repeats. */
function uniqueId(state: State, text: string): string {
  const base = slug(text) || "section";
  const count = state.seen.get(base) ?? 0;
  state.seen.set(base, count + 1);
  return count === 0 ? base : `${base}-${String(count)}`;
}

function link(state: State, href: string, label: string): string {
  state.links += 1;
  const target = state.options.link(href);
  if (target === null) return label;
  const external = /^[a-z][a-z0-9+.-]*:/i.test(target);
  const rel = external ? ' rel="noopener"' : "";
  return `<a href="${esc(target)}"${rel} data-testid="${state.options.testid}-link-${String(state.links)}">${label}</a>`;
}

/** Inline Markdown of a text run: code spans stay literal, everything else is escaped first. */
function inline(state: State, text: string): string {
  let out = "";
  let i = 0;
  const span = /(?<!`)(`+)(?!`)([^]*?[^`])\1(?!`)/g;
  for (const m of text.matchAll(span)) {
    out += prose(state, text.slice(i, m.index));
    const body = (m[2] ?? "").replace(/^ (.*) $/s, "$1").replace(/\n/g, " ");
    out += `<code translate="no">${esc(body)}</code>`;
    i = m.index + m[0].length;
  }
  return out + prose(state, text.slice(i));
}

/** Links, emphasis and bare https addresses of a run without code spans. */
function prose(state: State, text: string): string {
  let out = "";
  let i = 0;
  const md = /\[([^\]]+)\]\(([^)\s]+)\)|<(https:\/\/[^>\s]+)>/g;
  for (const m of text.matchAll(md)) {
    out += emphasis(state, text.slice(i, m.index));
    if (m[3] !== undefined) out += link(state, m[3], esc(m[3]));
    else out += link(state, m[2] ?? "", emphasis(state, m[1] ?? "", false));
    i = m.index + m[0].length;
  }
  return out + emphasis(state, text.slice(i));
}

function emphasis(state: State, text: string, autolink = true): string {
  let html = esc(text)
    .replace(/\*\*(?=\S)(.+?)\*\*/g, "<strong>$1</strong>")
    .replace(/(^|[^\w*])\*(?=[^*\s])([^*]*?[^*\s])\*(?![\w*])/g, "$1<em>$2</em>")
    .replace(/(^|[^\w])_(?=[^_\s])([^_]*?[^_\s])_(?!\w)/g, "$1<em>$2</em>");
  if (autolink) {
    html = html.replace(/(https:\/\/[^\s<>()]*[^\s<>().,;:!?'"])/g, (url) =>
      link(state, url.replace(/&amp;/g, "&"), url),
    );
  }
  return html;
}

function cells(row: string): string[] {
  return row
    .trim()
    .replace(/^\||\|$/g, "")
    .split(/(?<!\\)\|/)
    .map((c) => c.trim().replace(/\\\|/g, "|"));
}

function startsBlock(line: string, next: string | undefined): boolean {
  return (
    FENCE.test(line) ||
    HEADING.test(line) ||
    ITEM.test(line) ||
    QUOTE.test(line) ||
    RULE.test(line) ||
    (ROW.test(line) && next !== undefined && DIVIDER.test(next))
  );
}

function indent(line: string): number {
  return /^ */.exec(line)?.[0].length ?? 0;
}

/** A code block with its copy button (shown by the docs script; hidden without it). */
function code(state: State, info: string, body: string): string {
  state.codes += 1;
  const n = String(state.codes);
  const lang = info === "" ? "" : ` data-lang="${esc(info)}"`;
  return `<div class="docs-code"><pre dir="ltr" translate="no" tabindex="0"${lang}><code>${esc(body)}</code></pre><button type="button" class="docs-code__copy" data-copy hidden data-testid="${state.options.testid}-copy-${n}">${esc(state.options.copy)}</button></div>`;
}

function blocks(state: State, lines: readonly string[]): string {
  const out: string[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i] ?? "";
    if (line.trim() === "") {
      i += 1;
      continue;
    }
    const fence = FENCE.exec(line);
    if (fence !== null) {
      const marker = fence[2] ?? "```";
      const pad = (fence[1] ?? "").length;
      const info = (fence[3] ?? "").trim().split(/\s+/)[0] ?? "";
      const body: string[] = [];
      i += 1;
      while (i < lines.length) {
        const close = FENCE.exec(lines[i] ?? "");
        if (
          close !== null &&
          (close[2] ?? "").startsWith(marker) &&
          (close[3] ?? "").trim() === ""
        ) {
          break;
        }
        const raw = lines[i] ?? "";
        body.push(raw.slice(Math.min(pad, indent(raw))));
        i += 1;
      }
      i += 1;
      out.push(code(state, info, body.join("\n")));
      continue;
    }
    const heading = HEADING.exec(line);
    if (heading !== null) {
      const level = heading[1]?.length ?? 1;
      // A translated heading keeps the English anchor with a trailing `{#id}` (#914), so links
      // like `doc:getting-started#install` work in every language.
      const fixed = /^(.*?)\s*\{#([a-z0-9-]+)\}$/.exec(heading[2] ?? "");
      const source = fixed?.[1] ?? heading[2] ?? "";
      const text = plain(source);
      i += 1;
      if (level === 1 && state.title === null) {
        state.title = text;
        continue;
      }
      const id = fixed?.[2] ?? uniqueId(state, text);
      // The page title is the only h1; document levels shift by one at most to stay in order.
      const tag = Math.max(2, level);
      if (tag <= 3) state.headings.push({ level: tag, text, id });
      out.push(
        `<h${String(tag)} id="${esc(id)}">${inline(state, source)}<a class="docs-anchor" href="#${esc(id)}" aria-label="${esc(text)}" data-testid="${state.options.testid}-anchor-${esc(id)}">#</a></h${String(tag)}>`,
      );
      continue;
    }
    if (RULE.test(line)) {
      out.push("<hr>");
      i += 1;
      continue;
    }
    if (QUOTE.test(line)) {
      const body: string[] = [];
      while (i < lines.length && QUOTE.test(lines[i] ?? "")) {
        body.push(QUOTE.exec(lines[i] ?? "")?.[1] ?? "");
        i += 1;
      }
      out.push(`<blockquote>${blocks(state, body)}</blockquote>`);
      continue;
    }
    if (ROW.test(line) && DIVIDER.test(lines[i + 1] ?? "")) {
      const head = cells(line);
      i += 2;
      const rows: string[][] = [];
      while (i < lines.length && ROW.test(lines[i] ?? "")) {
        rows.push(cells(lines[i] ?? ""));
        i += 1;
      }
      const th = head.map((c) => `<th scope="col">${inline(state, c)}</th>`).join("");
      const tr = rows
        .map(
          (r) => `<tr>${head.map((_, k) => `<td>${inline(state, r[k] ?? "")}</td>`).join("")}</tr>`,
        )
        .join("");
      out.push(
        `<div class="docs-table" tabindex="0"><table><thead><tr>${th}</tr></thead><tbody>${tr}</tbody></table></div>`,
      );
      continue;
    }
    const first = ITEM.exec(line);
    if (first !== null) {
      const base = indent(line);
      const ordered = /\d/.test(first[2] ?? "");
      const start = ordered ? Number.parseInt(first[2] ?? "1", 10) : 1;
      const items: string[][] = [];
      while (i < lines.length) {
        const current = lines[i] ?? "";
        const item = ITEM.exec(current);
        if (item !== null && indent(current) === base && /\d/.test(item[2] ?? "") === ordered) {
          items.push([item[3] ?? ""]);
          i += 1;
          continue;
        }
        const last = items.at(-1);
        if (last === undefined) break;
        if (current.trim() === "") {
          const next = lines[i + 1] ?? "";
          if (next.trim() !== "" && indent(next) > base) {
            last.push("");
            i += 1;
            continue;
          }
          break;
        }
        if (indent(current) > base) {
          last.push(current.slice(Math.min(indent(current), base + 2)));
          i += 1;
          continue;
        }
        // A lazy continuation line of the item's paragraph.
        if (!startsBlock(current, lines[i + 1]) && last.at(-1) !== "") {
          last.push(current.trim());
          i += 1;
          continue;
        }
        break;
      }
      const tag = ordered ? "ol" : "ul";
      const startAttr = ordered && start !== 1 ? ` start="${String(start)}"` : "";
      const lis = items.map((item) => `<li>${listItem(state, item)}</li>`).join("");
      out.push(`<${tag}${startAttr}>${lis}</${tag}>`);
      continue;
    }
    const paragraph: string[] = [line.trim()];
    i += 1;
    while (i < lines.length) {
      const next = lines[i] ?? "";
      if (next.trim() === "" || startsBlock(next, lines[i + 1])) break;
      paragraph.push(next.trim());
      i += 1;
    }
    out.push(`<p>${inline(state, paragraph.join("\n"))}</p>`);
  }
  return out.join("\n");
}

function listItem(state: State, item: readonly string[]): string {
  const text: string[] = [];
  let k = 0;
  while (k < item.length) {
    const line = item[k] ?? "";
    if (line.trim() === "" || (k > 0 && startsBlock(line, item[k + 1]))) break;
    text.push(line.trim());
    k += 1;
  }
  const rest = item.slice(k);
  const nested = rest.some((l) => l.trim() !== "") ? blocks(state, rest) : "";
  return inline(state, text.join("\n")) + nested;
}

/** Renders a document; `reserved` ids (e.g. help sections on the same page) are never reused. */
export function renderMarkdown(
  markdown: string,
  options: MarkdownOptions,
  reserved: readonly string[] = [],
): Rendered {
  const state: State = {
    options,
    headings: [],
    seen: new Map(reserved.map((id) => [id, 1])),
    title: null,
    links: 0,
    codes: 0,
  };
  const html = blocks(state, markdown.replace(/\r\n?/g, "\n").split("\n"));
  return { html, title: state.title, headings: state.headings };
}
