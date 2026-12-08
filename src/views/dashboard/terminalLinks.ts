// Links in the terminal (#1833): OSC 8 hyperlinks the agents print and plain http(s) URLs open in
// the default browser through the app's `open_url`, never through xterm's default handler, which
// asks with `window.confirm` and opens with `window.open` and so does nothing in the app's
// webview. A plain click opens, Cmd/Ctrl-click too; a drag that selects text, a double or triple
// click (word and line selection) and Option/Alt-click (forced selection) never do. Hovering a
// link shows its target, for an OSC 8 link the address it goes to, not its text. Only http and
// https open, like `open_url` itself allows.

import type { IBufferRange, IDisposable, ILink, ILinkHandler, Terminal } from "@xterm/xterm";
import { openUrl } from "../../core/api";
import { reportProblem } from "../../core/log";

/** A plain URL found in a text: `start` inclusive, `end` exclusive (UTF-16 indices). */
export interface FoundUrl {
  readonly start: number;
  readonly end: number;
  readonly url: string;
}

// A URL runs until whitespace, quotes and angle brackets, a backtick or box drawing (the frames
// agents draw around their output).
const CANDIDATE = /\bhttps?:\/\/[^\s<>"`─-╿]+/giu;
// Punctuation that ends a sentence or wraps a URL in Markdown more often than it ends a URL.
const TRAILING = new Set([".", ",", ":", ";", "!", "?", "'", "*", "_", "~"]);
const CLOSING: Readonly<Record<string, string>> = { ")": "(", "]": "[", "}": "{", ">": "<" };

const count = (text: string, char: string): number => text.split(char).length - 1;

/** The candidate without the punctuation after it and closing brackets it never opened. */
function trimEnd(candidate: string): string {
  let url = candidate;
  for (;;) {
    const last = url.at(-1);
    if (last === undefined) return url;
    const open = CLOSING[last];
    if (TRAILING.has(last) || (open !== undefined && count(url, last) > count(url, open))) {
      url = url.slice(0, -1);
    } else {
      return url;
    }
  }
}

/** The URL as it may be opened: http or https with a host, else null. */
export function safeLinkUrl(url: string): string | null {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return null;
  }
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return null;
  if (parsed.hostname === "") return null;
  return parsed.href;
}

/** The http(s) URLs in a line of terminal text. */
export function findUrls(text: string): FoundUrl[] {
  const found: FoundUrl[] = [];
  for (const match of text.matchAll(CANDIDATE)) {
    const url = trimEnd(match[0]);
    if (safeLinkUrl(url) === null) continue;
    found.push({ start: match.index, end: match.index + url.length, url });
  }
  return found;
}

// The parts of xterm's buffer the detection reads (structural, so tests need no terminal).
interface CellLike {
  getChars(): string;
  getWidth(): number;
}
interface LineLike {
  readonly isWrapped: boolean;
  readonly length: number;
  getCell(x: number): CellLike | undefined;
}
export interface BufferLike {
  readonly length: number;
  getLine(y: number): LineLike | undefined;
}

/** A row-long URL beyond this many rows is not followed further (a flood of text, no URL). */
const MAX_ROWS = 40;

interface Place {
  readonly row: number;
  readonly x: number;
  readonly width: number;
}

/**
 * The plain URLs on a buffer row (0-based), with their buffer ranges (1-based, end inclusive, as
 * xterm counts). A URL the terminal wrapped onto the next rows is found from each of them as one
 * link.
 */
export function urlsOnRow(
  buffer: BufferLike,
  row: number,
): { readonly url: string; readonly range: IBufferRange }[] {
  if (buffer.getLine(row) === undefined) return [];
  let first = row;
  while (first > 0 && row - first < MAX_ROWS && buffer.getLine(first)?.isWrapped === true) {
    first -= 1;
  }
  let last = row;
  while (last - row < MAX_ROWS && buffer.getLine(last + 1)?.isWrapped === true) last += 1;

  let text = "";
  const places: Place[] = [];
  for (let y = first; y <= last; y += 1) {
    const line = buffer.getLine(y);
    if (line === undefined) break;
    for (let x = 0; x < line.length; x += 1) {
      const cell = line.getCell(x);
      if (cell === undefined) continue;
      const width = cell.getWidth();
      // The second half of a wide character.
      if (width === 0) continue;
      const chars = cell.getChars() || " ";
      text += chars;
      // One place per UTF-16 unit, as the text is indexed.
      const place = { row: y, x, width };
      places.push(...new Array<Place>(chars.length).fill(place));
    }
  }

  const links: { url: string; range: IBufferRange }[] = [];
  for (const found of findUrls(text)) {
    const start = places[found.start];
    const end = places[found.end - 1];
    if (start === undefined || end === undefined) continue;
    if (row < start.row || row > end.row) continue;
    links.push({
      url: found.url,
      range: {
        start: { x: start.x + 1, y: start.row + 1 },
        end: { x: end.x + end.width, y: end.row + 1 },
      },
    });
  }
  return links;
}

/** How far the pointer may move between press and release for a click (CSS pixels). */
const CLICK_SLOP = 4;

export interface PointerDown {
  readonly clientX: number;
  readonly clientY: number;
}

export interface PointerUp extends PointerDown {
  readonly button: number;
  readonly detail: number;
  readonly altKey: boolean;
}

/**
 * Whether a release on a link opens it: a primary click that stayed put, with or without Cmd or
 * Ctrl; never a drag, a double or triple click, an Option/Alt-click, or while text is selected.
 */
export function clickOpens(
  down: PointerDown | null,
  up: PointerUp,
  hasSelection: boolean,
): boolean {
  if (down === null || hasSelection) return false;
  if (up.button !== 0 || up.detail > 1 || up.altKey) return false;
  return Math.hypot(up.clientX - down.clientX, up.clientY - down.clientY) <= CLICK_SLOP;
}

export interface LinkActions {
  /** Opens an http(s) URL in the default browser. */
  readonly open: (url: string) => Promise<void>;
  readonly hasSelection: () => boolean;
  /** Where the last primary press on the terminal was. */
  readonly lastDown: () => PointerDown | null;
}

/** Opens a link on a click when `clickOpens` allows it and the URL is http(s); true if it did. */
export function activateLink(actions: LinkActions, event: PointerUp, url: string): boolean {
  if (!clickOpens(actions.lastDown(), event, actions.hasSelection())) return false;
  const target = safeLinkUrl(url);
  if (target === null) return false;
  actions.open(target).catch(() => {
    reportProblem("terminal: opening a link in the browser failed");
  });
  return true;
}

/**
 * Lets the terminal's links open in the browser: OSC 8 links through the link handler, plain URLs
 * through a link provider, both with the target shown on hover. Returns the clean-up.
 */
export function attachTerminalLinks(
  term: Terminal,
  open: (url: string) => Promise<void> = openUrl,
): IDisposable {
  let down: PointerDown | null = null;
  const element = term.element;
  const press = (event: MouseEvent) => {
    down = event.button === 0 ? { clientX: event.clientX, clientY: event.clientY } : null;
  };
  element?.addEventListener("mousedown", press, true);

  const actions: LinkActions = {
    open,
    hasSelection: () => term.hasSelection(),
    lastDown: () => down,
  };

  // The target in a quiet label at the terminal's lower edge, or its upper one while the pointer
  // is in the lower half, like a browser's status line. `xterm-hover` keeps the pointer over it
  // from reaching the links below.
  let label: HTMLElement | null = null;
  const show = (event: MouseEvent, url: string) => {
    if (element === undefined) return;
    const target = safeLinkUrl(url) ?? url;
    if (label === null) {
      label = document.createElement("div");
      label.className = "xterm-hover term-link-target";
      label.setAttribute("aria-hidden", "true");
      label.dataset["testid"] = "terminal-link-target";
      element.append(label);
    }
    label.textContent = target;
    const box = element.getBoundingClientRect();
    label.classList.toggle("term-link-target--top", event.clientY > box.top + box.height / 2);
  };
  const hide = () => {
    label?.remove();
    label = null;
  };

  const handler: ILinkHandler = {
    activate: (event, url) => {
      activateLink(actions, event, url);
    },
    hover: (event, url) => {
      show(event, url);
    },
    leave: () => {
      hide();
    },
    allowNonHttpProtocols: false,
  };
  term.options.linkHandler = handler;

  const provider = term.registerLinkProvider({
    provideLinks: (line, callback) => {
      const links: ILink[] = urlsOnRow(term.buffer.active, line - 1).map(({ url, range }) => ({
        range,
        text: url,
        decorations: { pointerCursor: true, underline: true },
        activate: (event, text) => {
          activateLink(actions, event, text);
        },
        hover: (event, text) => {
          show(event, text);
        },
        leave: () => {
          hide();
        },
      }));
      callback(links.length === 0 ? undefined : links);
    },
  });

  return {
    dispose: () => {
      provider.dispose();
      element?.removeEventListener("mousedown", press, true);
      hide();
    },
  };
}
