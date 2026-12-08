// Code spans in a plain one-line text such as a question or an option label (#1645): `git log`
// in backticks shows as code, like in the issue's Markdown, instead of with literal backticks.

/** One piece of a text: plain, or the content of a code span. */
export interface TextPiece {
  readonly text: string;
  readonly code: boolean;
  /** Where the piece starts in the text (with a code span: its opening backticks). */
  readonly start: number;
}

/**
 * Splits `text` into plain pieces and code spans. A run of backticks opens a span that the next
 * run of the same length closes (as in Markdown); one space on each side of the content goes,
 * when both are there and the content is not only spaces. A run without its closing run stays
 * plain text, backticks included.
 */
export function codeSpans(text: string): TextPiece[] {
  const pieces: TextPiece[] = [];
  let plainFrom = 0;
  let at = text.indexOf("`");
  while (at !== -1) {
    const run = runLength(text, at);
    const close = closingRun(text, at + run, run);
    if (close === -1) {
      at = text.indexOf("`", at + run);
      continue;
    }
    if (at > plainFrom) {
      pieces.push({ text: text.slice(plainFrom, at), code: false, start: plainFrom });
    }
    pieces.push({ text: trimOneSpace(text.slice(at + run, close)), code: true, start: at });
    plainFrom = close + run;
    at = text.indexOf("`", plainFrom);
  }
  if (plainFrom < text.length) {
    pieces.push({ text: text.slice(plainFrom), code: false, start: plainFrom });
  }
  return pieces;
}

/** How many backticks follow each other from `at`. */
function runLength(text: string, at: number): number {
  let length = 0;
  while (text.charAt(at + length) === "`") length += 1;
  return length;
}

/** Where the next run of exactly `run` backticks from `from` starts, `-1` without one. */
function closingRun(text: string, from: number, run: number): number {
  let at = text.indexOf("`", from);
  while (at !== -1) {
    const length = runLength(text, at);
    if (length === run) return at;
    at = text.indexOf("`", at + length);
  }
  return -1;
}

function trimOneSpace(content: string): string {
  if (content.length >= 2 && content.startsWith(" ") && content.endsWith(" ") && content.trim()) {
    return content.slice(1, -1);
  }
  return content;
}
