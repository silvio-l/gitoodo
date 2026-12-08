// The question format as a public page (#703). site/build.ts passes docs/question-format.md, the
// single source; nothing of it is copied by hand. The renderer covers the Markdown the document
// uses (headings, paragraphs, nested lists, tables, fenced code, code spans, bold) and escapes
// everything else, so raw HTML in the document always stays text.
//
// Anchor scheme: every heading gets the GitHub-style slug of its text (lowercase, punctuation
// dropped, spaces to hyphens, "-1", "-2" … for repeats), so `#tolerant-reading` points to the same
// section in the repository and on the site.

import { QUESTION_FORMAT_URL, SITE_URL } from "../../src/question/specUrl";
import { BLOB, esc, lockup } from "./render";
import { THEME_SCRIPT_HASH, themeScriptTag } from "./themeHead";

/** Output path of the page below site/dist, derived from the one URL constant. */
export const SPEC_PAGE_PATH = `${specPath()}index.html`;

function specPath(): string {
  if (!QUESTION_FORMAT_URL.startsWith(SITE_URL)) {
    throw new Error(`${QUESTION_FORMAT_URL} is not below ${SITE_URL}`);
  }
  return QUESTION_FORMAT_URL.slice(SITE_URL.length);
}

/** Relative path from the spec page back to the site root, e.g. "../../../". */
const ROOT = "../".repeat(specPath().split("/").filter(Boolean).length);

/** A heading of the rendered document, in order. */
interface SpecHeading {
  readonly level: number;
  readonly text: string;
  readonly id: string;
}

/** GitHub-style slug of a heading text (without the repeat suffix). */
export function slug(text: string): string {
  return text
    .trim()
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s_-]/gu, "")
    .replace(/\s/g, "-");
}

/** Plain text of a heading as GitHub derives its slug: code spans and bold lose their markers. */
function headingText(markdown: string): string {
  return markdown.replace(/`+([^`]+)`+/g, "$1").replace(/\*\*([^*]+)\*\*/g, "$1");
}

/** Inline Markdown: code spans stay literal, `**bold**` becomes strong, everything is escaped. */
function inline(text: string): string {
  let out = "";
  let i = 0;
  const span = /(?<!`)(`+)(?!`)([^]*?[^`])\1(?!`)/g;
  for (const m of text.matchAll(span)) {
    out += prose(text.slice(i, m.index));
    const body = (m[2] ?? "").replace(/^ (.*) $/s, "$1").replace(/\n/g, " ");
    out += `<code translate="no">${esc(body)}</code>`;
    i = m.index + m[0].length;
  }
  return out + prose(text.slice(i));
}

function prose(text: string): string {
  return esc(text)
    .replace(/\*\*(?=\S)(.+?)\*\*/g, "<strong>$1</strong>")
    .replace(/(https:\/\/[^\s<>()]*[^\s<>().,;:!?'"])/g, '<a href="$1">$1</a>');
}

const FENCE = /^(\s*)(`{3,}|~{3,})(.*)$/;
const HEADING = /^(#{1,6})\s+(.*?)\s*#*\s*$/;
const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const ROW = /^\s*\|.*\|\s*$/;
const DIVIDER = /^\s*\|(\s*:?-+:?\s*\|)+\s*$/;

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
    (ROW.test(line) && next !== undefined && DIVIDER.test(next))
  );
}

function indent(line: string): number {
  return /^ */.exec(line)?.[0].length ?? 0;
}

interface Doc {
  readonly html: string;
  readonly headings: SpecHeading[];
}

/** Renders the Markdown of the document to HTML and collects its headings. */
export function renderSpecMarkdown(markdown: string): Doc {
  const headings: SpecHeading[] = [];
  const seen = new Map<string, number>();
  const html = blocks(markdown.replace(/\r\n?/g, "\n").split("\n"), headings, seen);
  return { html, headings };
}

function blocks(lines: readonly string[], headings: SpecHeading[], seen: Map<string, number>) {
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
        body.push(lines[i] ?? "");
        i += 1;
      }
      i += 1;
      const lang = info === "" ? "" : ` data-lang="${esc(info)}"`;
      out.push(
        `<pre class="spec__code" dir="ltr" translate="no"${lang}><code>${esc(body.join("\n"))}</code></pre>`,
      );
      continue;
    }
    const heading = HEADING.exec(line);
    if (heading !== null) {
      const level = heading[1]?.length ?? 1;
      const source = heading[2] ?? "";
      const text = headingText(source);
      const base = slug(text);
      const count = seen.get(base) ?? 0;
      seen.set(base, count + 1);
      const id = count === 0 ? base : `${base}-${String(count)}`;
      headings.push({ level, text, id });
      const anchor =
        level === 1
          ? ""
          : ` <a class="spec__anchor" href="#${esc(id)}" aria-label="${esc(`Link to ${text}`)}" data-testid="spec-anchor-${esc(id)}">#</a>`;
      out.push(`<h${String(level)} id="${esc(id)}">${inline(source)}${anchor}</h${String(level)}>`);
      i += 1;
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
      const th = head.map((c) => `<th scope="col">${inline(c)}</th>`).join("");
      const tr = rows
        .map((r) => `<tr>${head.map((_, k) => `<td>${inline(r[k] ?? "")}</td>`).join("")}</tr>`)
        .join("");
      out.push(
        `<div class="spec__table"><table><thead><tr>${th}</tr></thead><tbody>${tr}</tbody></table></div>`,
      );
      continue;
    }
    const first = ITEM.exec(line);
    if (first !== null) {
      const base = indent(line);
      const ordered = /\d/.test(first[2] ?? "");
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
          // A blank line ends the list unless the next line still belongs to it.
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
        break;
      }
      const tagName = ordered ? "ol" : "ul";
      const lis = items.map((item) => `<li>${listItem(item, headings, seen)}</li>`).join("");
      out.push(`<${tagName}>${lis}</${tagName}>`);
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
    out.push(`<p>${inline(paragraph.join("\n"))}</p>`);
  }
  return out.join("\n");
}

/** One list item: its own text inline, nested blocks (lists, code) rendered recursively. */
function listItem(item: readonly string[], headings: SpecHeading[], seen: Map<string, number>) {
  const text: string[] = [];
  let k = 0;
  while (k < item.length) {
    const line = item[k] ?? "";
    if (line.trim() === "" || (k > 0 && startsBlock(line, item[k + 1]))) break;
    text.push(line.trim());
    k += 1;
  }
  const rest = item.slice(k);
  const nested = rest.some((l) => l.trim() !== "") ? blocks(rest, headings, seen) : "";
  return inline(text.join("\n")) + nested;
}

/** Complete HTML document of the specification page, with a link to its source file. */
export function renderSpecPage(markdown: string): string {
  const doc = renderSpecMarkdown(markdown);
  let links = 0;
  const html = doc.html.replace(/<a href="https:/g, () => {
    links += 1;
    return `<a data-testid="spec-link-${String(links)}" href="https:`;
  });
  const headings = doc.headings;
  const title = headings.find((h) => h.level === 1)?.text ?? "Gitoodo question format";
  const toc = headings
    .filter((h) => h.level === 2)
    .map(
      (h) =>
        `<li><a href="#${esc(h.id)}" data-testid="spec-toc-${esc(h.id)}">${esc(h.text)}</a></li>`,
    )
    .join("");
  const description =
    "The open, versioned format in which coding agents ask a human a question in a forge issue, and the answer comment that comes back.";
  return `<!doctype html>
<html lang="en" dir="ltr">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'self'; img-src 'self'; style-src 'self'; script-src ${THEME_SCRIPT_HASH}; object-src 'none'; base-uri 'none'; form-action 'none'">
<meta name="referrer" content="strict-origin-when-cross-origin">
<meta name="color-scheme" content="light dark">
${themeScriptTag()}
<title>${esc(title)}</title>
<meta name="description" content="${esc(description)}">
<link rel="canonical" href="${esc(QUESTION_FORMAT_URL)}">
<meta property="og:title" content="${esc(title)}">
<meta property="og:description" content="${esc(description)}">
<meta property="og:url" content="${esc(QUESTION_FORMAT_URL)}">
<meta property="og:type" content="article">
<link rel="icon" href="${ROOT}favicon.svg" type="image/svg+xml">
<link rel="stylesheet" href="${ROOT}assets/site.css">
</head>
<body class="spec-page" data-spec-version="2">
<a class="skip" href="#main" data-testid="spec-skip">Skip to content</a>
<header class="header" data-testid="spec-header"><div class="wrap header__inner">
${lockup(ROOT, "spec-header-logo")}
<span class="spec__version">Question format v2</span>
</div></header>
<div class="wrap spec">
<nav class="spec__toc" aria-label="Contents" data-testid="spec-toc"><ol>${toc}</ol></nav>
<main id="main" tabindex="-1" class="spec__body" data-testid="spec-main">
<p class="spec__meta">Stable URL: <a href="${esc(QUESTION_FORMAT_URL)}" data-testid="spec-permalink">${esc(QUESTION_FORMAT_URL)}</a> · Source: <a href="${esc(`${BLOB}docs/question-format.md`)}" data-testid="spec-source">docs/question-format.md</a></p>
${html}
</main>
</div>
<footer class="footer" data-testid="spec-footer"><div class="wrap footer__inner">
${lockup(ROOT, "spec-footer-logo")}
</div></footer>
</body>
</html>
`;
}

/** Redirect from the unversioned address to the current version. */
export function renderSpecIndex(): { path: string; html: string } {
  const parts = specPath().split("/").filter(Boolean);
  const version = `${parts.pop() ?? ""}/`;
  const parent = parts.map((p) => `${p}/`).join("");
  return {
    path: `${parent}index.html`,
    html: `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>Gitoodo question format</title>
<meta http-equiv="refresh" content="0; url=${version}">
<link rel="canonical" href="${esc(QUESTION_FORMAT_URL)}">
</head>
<body><p><a href="${version}" data-testid="spec-latest">Gitoodo question format, version 2</a></p></body>
</html>
`,
  };
}
