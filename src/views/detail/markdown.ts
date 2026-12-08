// Small, safe Markdown subset for issue texts and comments. The text is untrusted: it is parsed
// into a tree that React renders as plain elements. Of raw HTML only the few tags the forges show
// and Gitoodo's own notes use become elements (`details` with its `summary`, `sub`, `sup`, `br`,
// `kbd`, `b`/`strong`, `i`/`em`, `code`; never an attribute, and an inline tag only with its closing
// tag), comments are hidden and every other tag stays literal text. Links survive
// only with an http(s) target, and nothing is ever injected as HTML.

export type Inline =
  | { readonly type: "text"; readonly text: string }
  | { readonly type: "code" | "kbd"; readonly text: string }
  | { readonly type: "strong"; readonly children: readonly Inline[] }
  | { readonly type: "em"; readonly children: readonly Inline[] }
  | { readonly type: "link"; readonly href: string; readonly children: readonly Inline[] }
  | { readonly type: "sub" | "sup"; readonly children: readonly Inline[] }
  | { readonly type: "break" };

export type Block =
  | { readonly type: "paragraph"; readonly children: readonly Inline[] }
  | { readonly type: "heading"; readonly level: number; readonly children: readonly Inline[] }
  | { readonly type: "code"; readonly text: string }
  | { readonly type: "quote"; readonly children: readonly Block[] }
  | {
      readonly type: "list";
      readonly ordered: boolean;
      readonly items: readonly (readonly Inline[])[];
      /**
       * Per item of a task list (`- [ ] …`, `- [x] …`) whether it is ticked, `null` for a plain
       * item; absent when no item of the list is a task.
       */
      readonly tasks?: readonly (boolean | null)[];
    }
  | { readonly type: "rule" }
  | {
      readonly type: "details";
      /** The `summary`; empty when the block has none (the view names it then). */
      readonly summary: readonly Inline[];
      readonly children: readonly Block[];
    };

/** Deeper quotes and emphasis are flattened to text; keeps hostile input from recursing. */
const MAX_DEPTH = 4;

/** Longer texts are cut; the full text is one click away in the browser. */
const MAX_CHARS = 20_000;

const QUESTION_BLOCK_RE =
  /<!--\s*gitoodo:questions\b(?:(?!<!--|-->)[^])*-->[^]*?(?:<!--\s*\/gitoodo:questions\s*-->|$)/g;
const COMMENT_RE = /<!--[^]*?(?:-->|$)/g;

/**
 * Removes HTML comments. With `withoutQuestions` the question blocks go entirely, because the
 * card shows them already; otherwise only their comment markers disappear.
 */
export function prepareText(markdown: string, withoutQuestions: boolean): string {
  const text = markdown.slice(0, MAX_CHARS).replace(/\r\n?/g, "\n");
  const rest = withoutQuestions ? text.replace(QUESTION_BLOCK_RE, "") : text;
  return rest.replace(COMMENT_RE, "").trim();
}

/**
 * What an issue body has to show beside its question card: its own text, nothing at all, or
 * only question blocks (which the card shows already).
 */
export function bodyKind(markdown: string): "text" | "empty" | "questionsOnly" {
  if (prepareText(markdown, true) !== "") return "text";
  return prepareText(markdown, false) === "" ? "empty" : "questionsOnly";
}

/** The URL if it is an absolute http(s) link, else `undefined`. */
export function safeHref(raw: string): string | undefined {
  try {
    const url = new URL(raw.trim());
    return url.protocol === "http:" || url.protocol === "https:" ? url.href : undefined;
  } catch {
    return undefined;
  }
}

// ---------------------------------------------------------------------------------------------
// Inline

const INLINE_RE =
  /\\([\\`*_[\]()<>#!-])|(`+)([^]*?[^`])\2(?!`)|\*\*(?=\S)([^]*?\S)\*\*|__(?=\S)([^]*?\S)__|\*(?=[^\s*])([^]*?[^\s*])\*|(?<![\w])_(?=\S)([^]*?\S)_(?![\w])|!?\[([^\]]*)\]\(\s*<?([^\s<>)]*)>?(?:\s+"[^"]*")?\s*\)|<(https?:\/\/[^\s<>]+)>|(https?:\/\/[^\s<>()]*[^\s<>().,;:!?'"])|<(sub|sup|kbd|strong|b|em|i|code)>([^]*?)<\/\12\s*>|<br\s*\/?>|( {2,}|\\)?\n/iy;

function pushText(out: Inline[], text: string) {
  if (text === "") return;
  const last = out.at(-1);
  if (last?.type === "text") out[out.length - 1] = { type: "text", text: last.text + text };
  else out.push({ type: "text", text });
}

export function parseInline(text: string, depth = 0): Inline[] {
  const out: Inline[] = [];
  let i = 0;
  let plainFrom = 0;
  while (i < text.length) {
    INLINE_RE.lastIndex = i;
    const m = INLINE_RE.exec(text);
    if (m === null) {
      i += 1;
      continue;
    }
    pushText(out, text.slice(plainFrom, i));
    const [
      whole,
      escaped,
      ,
      code,
      strongA,
      strongB,
      emA,
      emB,
      label,
      target,
      angle,
      bare,
      tag,
      inner,
    ] = m;
    const nested = (inner: string): Inline[] =>
      depth >= MAX_DEPTH ? [{ type: "text", text: inner }] : parseInline(inner, depth + 1);
    if (escaped !== undefined) {
      pushText(out, escaped);
    } else if (code !== undefined) {
      out.push({ type: "code", text: code.replace(/\n/g, " ").trim() });
    } else if (strongA !== undefined || strongB !== undefined) {
      out.push({ type: "strong", children: nested(strongA ?? strongB ?? "") });
    } else if (emA !== undefined || emB !== undefined) {
      out.push({ type: "em", children: nested(emA ?? emB ?? "") });
    } else if (label !== undefined) {
      const href = safeHref(target ?? "");
      const children = nested(label);
      // Images are never loaded; they show as their link (or alt text).
      if (href === undefined) {
        for (const child of children) {
          if (child.type === "text") pushText(out, child.text);
          else out.push(child);
        }
      } else out.push({ type: "link", href, children });
    } else if (angle !== undefined || bare !== undefined) {
      const raw = angle ?? bare ?? "";
      const href = safeHref(raw);
      if (href === undefined) pushText(out, whole);
      else out.push({ type: "link", href, children: [{ type: "text", text: raw }] });
    } else if (tag !== undefined) {
      const name = tag.toLowerCase();
      const content = inner ?? "";
      if (name === "code" || name === "kbd") out.push({ type: name, text: content.trim() });
      else if (name === "sub" || name === "sup")
        out.push({ type: name, children: nested(content) });
      else if (name === "b" || name === "strong")
        out.push({ type: "strong", children: nested(content) });
      else out.push({ type: "em", children: nested(content) });
    } else {
      // A line break: `<br>`, two trailing spaces or a backslash before the newline.
      out.push({ type: "break" });
    }
    i += whole.length;
    plainFrom = i;
  }
  pushText(out, text.slice(plainFrom));
  return out;
}

// ---------------------------------------------------------------------------------------------
// Blocks

const FENCE_RE = /^ {0,3}(`{3,}|~{3,})/;
const HEADING_RE = /^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
const QUOTE_RE = /^ {0,3}> ?(.*)$/;
const ITEM_RE = /^\s*([-*+]|\d{1,9}[.)])\s+(.*)$/;
const TASK_RE = /^\[([ xX])\](?:\s+|$)/;
const RULE_RE = /^ {0,3}([-*_])(?:\s*\1){2,}\s*$/;
/** A `details` block starts with its tag at the line's start; attributes such as `open` are dropped. */
const DETAILS_OPEN_RE = /^\s*<details(?:\s[^<>]*)?>/i;
const DETAILS_CLOSE_RE = /<\/details\s*>/i;
const SUMMARY_RE = /^\s*<summary(?:\s[^<>]*)?>([^]*?)<\/summary\s*>/i;

function startsBlock(line: string): boolean {
  return (
    DETAILS_OPEN_RE.test(line) ||
    DETAILS_CLOSE_RE.test(line) ||
    FENCE_RE.test(line) ||
    HEADING_RE.test(line) ||
    QUOTE_RE.test(line) ||
    ITEM_RE.test(line) ||
    RULE_RE.test(line)
  );
}

export function parseMarkdown(markdown: string, depth = 0): Block[] {
  const lines = markdown.replace(/\r\n?/g, "\n").split("\n");
  const blocks: Block[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i] ?? "";
    if (line.trim() === "") {
      i += 1;
      continue;
    }
    const open = DETAILS_OPEN_RE.exec(line);
    if (open !== null) {
      // Up to the matching `</details>`, nested ones included; an open end runs to the text's end.
      const inner: string[] = [];
      let rest = line.slice(open[0].length);
      let level = 1;
      i += 1;
      for (;;) {
        const opened = DETAILS_OPEN_RE.test(rest);
        const close = DETAILS_CLOSE_RE.exec(rest);
        if (opened) level += 1;
        if (close !== null && level === 1) {
          inner.push(rest.slice(0, close.index));
          const after = rest.slice(close.index + close[0].length);
          if (after.trim() !== "") lines[--i] = after;
          break;
        }
        if (close !== null) level -= 1;
        inner.push(rest);
        if (i >= lines.length) break;
        rest = lines[i] ?? "";
        i += 1;
      }
      let body = inner.join("\n");
      const summary = SUMMARY_RE.exec(body);
      if (summary !== null) body = body.slice(summary[0].length);
      blocks.push({
        type: "details",
        summary: parseInline((summary?.[1] ?? "").trim()),
        children:
          depth >= MAX_DEPTH
            ? [{ type: "paragraph", children: [{ type: "text", text: body.trim() }] }]
            : parseMarkdown(body, depth + 1),
      });
      continue;
    }
    // A closing tag without its opening one is markup, not text.
    if (/^\s*<\/(?:details|summary)\s*>\s*$/i.test(line)) {
      i += 1;
      continue;
    }
    const fence = FENCE_RE.exec(line);
    if (fence !== null) {
      const marker = fence[1] ?? "```";
      const body: string[] = [];
      i += 1;
      while (i < lines.length && !(lines[i] ?? "").trimStart().startsWith(marker)) {
        body.push(lines[i] ?? "");
        i += 1;
      }
      i += 1;
      blocks.push({ type: "code", text: body.join("\n") });
      continue;
    }
    if (RULE_RE.test(line)) {
      blocks.push({ type: "rule" });
      i += 1;
      continue;
    }
    const heading = HEADING_RE.exec(line);
    if (heading !== null) {
      const level = heading[1]?.length ?? 1;
      blocks.push({ type: "heading", level, children: parseInline(heading[2] ?? "") });
      i += 1;
      continue;
    }
    if (QUOTE_RE.test(line)) {
      const inner: string[] = [];
      while (i < lines.length) {
        const quoted = QUOTE_RE.exec(lines[i] ?? "");
        if (quoted === null) break;
        inner.push(quoted[1] ?? "");
        i += 1;
      }
      const text = inner.join("\n");
      blocks.push({
        type: "quote",
        children:
          depth >= MAX_DEPTH
            ? [{ type: "paragraph", children: [{ type: "text", text }] }]
            : parseMarkdown(text, depth + 1),
      });
      continue;
    }
    const firstItem = ITEM_RE.exec(line);
    if (firstItem !== null) {
      const ordered = /\d/.test(firstItem[1] ?? "");
      const items: string[] = [];
      while (i < lines.length) {
        const current = lines[i] ?? "";
        const item = ITEM_RE.exec(current);
        if (item !== null && /\d/.test(item[1] ?? "") === ordered) {
          items.push(item[2] ?? "");
        } else if (
          item === null &&
          current.trim() !== "" &&
          /^\s/.test(current) &&
          items.length > 0
        ) {
          items[items.length - 1] = `${items.at(-1) ?? ""}\n${current.trim()}`;
        } else {
          break;
        }
        i += 1;
      }
      const tasks = items.map((item) => {
        const box = TASK_RE.exec(item);
        return box === null ? null : box[1] !== " ";
      });
      const texts = items.map((item) => item.replace(TASK_RE, ""));
      blocks.push(
        tasks.some((task) => task !== null)
          ? { type: "list", ordered, items: texts.map((item) => parseInline(item)), tasks }
          : { type: "list", ordered, items: items.map((item) => parseInline(item)) },
      );
      continue;
    }
    const paragraph: string[] = [line.trim()];
    i += 1;
    while (i < lines.length) {
      const next = lines[i] ?? "";
      if (next.trim() === "" || startsBlock(next)) break;
      paragraph.push(next.trim());
      i += 1;
    }
    blocks.push({ type: "paragraph", children: parseInline(paragraph.join("\n")) });
  }
  return blocks;
}
