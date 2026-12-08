// Markdown edits behind the editor's shortcuts (#1460): pure text in, text and selection out, so
// the editor and the plain-text fallback do the same and every rule is tested without a DOM.

export interface Edit {
  readonly text: string;
  /** Selection after the edit. */
  readonly from: number;
  readonly to: number;
}

/**
 * Wraps the selection in `mark` (`**`, `_`, `` ` ``), or unwraps it when it is wrapped already.
 * Without a selection the marks go in pairs with the cursor between them.
 */
export function toggleWrap(text: string, from: number, to: number, mark: string): Edit {
  const n = mark.length;
  const inner = text.slice(from, to);
  // `**word**` selected as a whole.
  if (inner.length >= 2 * n && inner.startsWith(mark) && inner.endsWith(mark)) {
    const bare = inner.slice(n, inner.length - n);
    return { text: text.slice(0, from) + bare + text.slice(to), from, to: from + bare.length };
  }
  // `word` selected inside `**word**`.
  if (text.slice(from - n, from) === mark && text.slice(to, to + n) === mark) {
    return {
      text: text.slice(0, from - n) + inner + text.slice(to + n),
      from: from - n,
      to: to - n,
    };
  }
  return {
    text: text.slice(0, from) + mark + inner + mark + text.slice(to),
    from: from + n,
    to: to + n,
  };
}

/** `[selection](url)` with `url` selected, so typing replaces it; a selected address is the link. */
export function insertLink(text: string, from: number, to: number): Edit {
  const inner = text.slice(from, to);
  if (/^https?:\/\/\S+$/.test(inner)) {
    const out = `[](${inner})`;
    return { text: text.slice(0, from) + out + text.slice(to), from: from + 1, to: from + 1 };
  }
  const out = `[${inner}](url)`;
  const urlAt = from + inner.length + 3;
  return { text: text.slice(0, from) + out + text.slice(to), from: urlAt, to: urlAt + 3 };
}

const ITEM = /^(\s*)([-*+]|(\d{1,9})([.)]))(\s+)(\[[ xX]\]\s+)?/;

/**
 * What Enter at the end of list line `line` does: the next item's prefix (`- `, `2. `, `- [ ] `),
 * `""` to end the list when the item is empty, or `null` when `line` is no list item.
 */
export function continueList(line: string): string | null {
  const match = ITEM.exec(line);
  if (match === null) return null;
  const [whole, indent = "", bullet = "", digits, delim = "", gap = "", task] = match;
  if (line.slice(whole.length).trim() === "") return "";
  const next = digits === undefined ? bullet : `${String(Number(digits) + 1)}${delim}`;
  return `${indent}${next}${gap}${task === undefined ? "" : "[ ] "}`;
}

/**
 * Enter in `text` with the cursor at `at`: continues or ends the list the line belongs to, or
 * `null` to let the editor insert a plain line break.
 */
export function enterInList(text: string, at: number): Edit | null {
  const start = text.lastIndexOf("\n", at - 1) + 1;
  const end = text.indexOf("\n", at);
  const lineEnd = end < 0 ? text.length : end;
  // Only at the end of the line; Enter in the middle splits it as usual.
  if (at !== lineEnd) return null;
  const line = text.slice(start, lineEnd);
  const prefix = continueList(line);
  if (prefix === null) return null;
  if (prefix === "") {
    // An empty item ends the list: its marker goes, the line stays empty.
    return { text: text.slice(0, start) + text.slice(lineEnd), from: start, to: start };
  }
  const insert = `\n${prefix}`;
  const cursor = at + insert.length;
  return { text: text.slice(0, at) + insert + text.slice(at), from: cursor, to: cursor };
}

/**
 * Puts `insert` in place of `from`…`to` on lines of its own, so an image never sticks to the
 * word before it; the cursor goes after it.
 */
export function insertBlock(text: string, from: number, to: number, insert: string): Edit {
  const before = text.slice(0, from);
  const after = text.slice(to);
  const lead = before === "" || before.endsWith("\n") ? "" : "\n";
  const tail = after.startsWith("\n") ? "" : "\n";
  const middle = `${lead}${insert}${tail}`;
  const cursor = before.length + middle.length;
  return { text: before + middle + after, from: cursor, to: cursor };
}

/** `- [ ]` ↔ `- [x]` at the task marker that starts at `at` (the `[`). */
export function toggleTask(text: string, at: number): string | null {
  const marker = text.slice(at, at + 3);
  if (marker === "[ ]") return `${text.slice(0, at)}[x]${text.slice(at + 3)}`;
  if (marker === "[x]" || marker === "[X]") return `${text.slice(0, at)}[ ]${text.slice(at + 3)}`;
  return null;
}
