// What the Markdown editor shows formatted (#1460): from the syntax tree, the spans that get a
// style (heading, bold, code …), the marks that hide while the cursor is on another line, task
// boxes and images. Kept apart from the view, so it runs (and is tested) without a DOM.

import { Language, defineLanguageFacet, syntaxTree } from "@codemirror/language";
import type { EditorState } from "@codemirror/state";
import { GFM, parser as baseParser } from "@lezer/markdown";

const gfmParser = baseParser.configure(GFM);

/** GFM Markdown without the HTML, CSS and script languages a full Markdown mode loads. */
export const markdownLanguage = new Language(defineLanguageFacet(), gfmParser, [], "markdown");

export type Piece =
  /** A styled span: `style` is the CSS modifier (`strong`, `em`, `code`, `link`, `strike`). */
  | { readonly kind: "span"; readonly from: number; readonly to: number; readonly style: string }
  /** A whole line styled (`h1`…`h6`, `quote`, `codeblock`, `rule`). */
  | { readonly kind: "line"; readonly at: number; readonly style: string }
  /** Syntax that hides while the cursor is elsewhere (`**`, `# `, `](url)`). */
  | { readonly kind: "mark"; readonly from: number; readonly to: number }
  /** `[ ]` or `[x]` of a task item. */
  | { readonly kind: "task"; readonly from: number; readonly to: number; readonly done: boolean }
  /** `![alt](url)`: `url` as written. */
  | {
      readonly kind: "image";
      readonly from: number;
      readonly to: number;
      readonly alt: string;
      readonly url: string;
    };

const SPANS: Readonly<Record<string, string>> = {
  StrongEmphasis: "strong",
  Emphasis: "em",
  InlineCode: "code",
  Strikethrough: "strike",
  Link: "link",
};

const MARKS = new Set(["EmphasisMark", "CodeMark", "StrikethroughMark", "HeaderMark"]);

/** Every piece of `state` between `from` and `to` (the visible part), in document order. */
export function pieces(state: EditorState, from = 0, to = state.doc.length): Piece[] {
  const out: Piece[] = [];
  const doc = state.doc;
  syntaxTree(state).iterate({
    from,
    to,
    enter: (node) => {
      const name = node.name;
      const heading = /^(?:ATX|Setext)Heading(\d)$/.exec(name);
      if (heading !== null) {
        out.push({ kind: "line", at: doc.lineAt(node.from).from, style: `h${heading[1] ?? "1"}` });
        return;
      }
      if (name === "Blockquote" || name === "FencedCode" || name === "CodeBlock") {
        const style = name === "Blockquote" ? "quote" : "codeblock";
        for (let line = doc.lineAt(node.from); ; line = doc.line(line.number + 1)) {
          out.push({ kind: "line", at: line.from, style });
          if (line.to >= node.to || line.number === doc.lines) break;
        }
        // Code keeps its marks (```), a quote its `>`: both are part of the text's look.
        return name === "Blockquote";
      }
      if (name === "HorizontalRule") {
        out.push({ kind: "line", at: doc.lineAt(node.from).from, style: "rule" });
        return false;
      }
      const span = SPANS[name];
      if (span !== undefined) {
        out.push({ kind: "span", from: node.from, to: node.to, style: span });
        if (name === "Link") {
          // `[text](url)`: everything after the text hides; `[` too.
          const close = node.node.getChildren("LinkMark");
          const open = close[0];
          const textEnd = close[1];
          if (open !== undefined && textEnd !== undefined) {
            out.push({ kind: "mark", from: open.from, to: open.to });
            out.push({ kind: "mark", from: textEnd.from, to: node.to });
          }
          return false;
        }
        return;
      }
      if (MARKS.has(name)) {
        // `# ` hides with the space after it, so the heading starts where the text does.
        const end =
          name === "HeaderMark" && doc.sliceString(node.to, node.to + 1) === " "
            ? node.to + 1
            : node.to;
        if (end > node.from) out.push({ kind: "mark", from: node.from, to: end });
        return;
      }
      if (name === "TaskMarker") {
        const text = doc.sliceString(node.from, node.to);
        // The box is the item's marker: `- ` before it hides like any other mark.
        const bullet = node.node.parent?.parent?.getChild("ListMark");
        if (bullet !== null && bullet !== undefined && bullet.to < node.from) {
          out.push({ kind: "mark", from: bullet.from, to: node.from });
        }
        out.push({ kind: "task", from: node.from, to: node.to, done: /x/i.test(text) });
        return;
      }
      if (name === "Image") {
        const text = doc.sliceString(node.from, node.to);
        const match = /^!\[([^\]]*)\]\(\s*<?([^\s)>]+)>?(?:\s+"[^"]*")?\s*\)$/.exec(text);
        if (match !== null) {
          out.push({
            kind: "image",
            from: node.from,
            to: node.to,
            alt: match[1] ?? "",
            url: match[2] ?? "",
          });
        }
        return false;
      }
      return;
    },
  });
  return out;
}

/** Whether a selection touches the lines of `from`…`to`; there the marks show for editing. */
export function editing(state: EditorState, from: number, to: number): boolean {
  const doc = state.doc;
  const first = doc.lineAt(from).from;
  const last = doc.lineAt(to).to;
  return state.selection.ranges.some((r) => r.from <= last && r.to >= first);
}
