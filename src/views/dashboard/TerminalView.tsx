// Live terminal of a dispatcher worker (#306): the current screen first, then live output, with
// scrollback. Typing into it is the intervention (#944): while the terminal has the focus every key
// goes to the agent, Esc, Shift-Tab, Tab and Ctrl-C included (only the clipboard chords, the
// maximize chord and Shift-Esc stay with the app, see `terminalKeyAction`); a click outside or
// Shift-Esc leaves it. Outside the terminal Esc goes back. The session view opens with the focus in
// the terminal (`autoFocus`), so keys reach the agent at once. The worker's terminal follows this
// view's size (#869), and this view draws at the worker's size, applied where it changed in the
// output (`TerminalStream`), so the grid and the agent never disagree. The view follows new
// output while it shows the end; scrolled up it stays put and offers a way back to the latest
// line. Leaving detaches only; the worker keeps running. Maximize (button or Cmd/Ctrl-Shift-M,
// also inside the terminal) lets the view take the window but a slim title bar; the same chord
// restores, and outside the terminal Esc restores before it goes back; inside, Esc stays the
// agent's. Shared by the board's "Terminal" button and the session view.

import { Unicode11Addon } from "@xterm/addon-unicode11";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import type { AgentKind, WorkerModelChoice } from "../../core/types";
import { sessionModelText } from "./sessionModel";
import { reportProblem } from "../../core/log";
import { copyText } from "../../core/share";
import {
  dispatcherAttach,
  dispatcherDetach,
  dispatcherInput,
  dispatcherInteractive,
  dispatcherPasteFile,
  dispatcherPastePaths,
  dispatcherResize,
  subscribe,
} from "../../core/api";
import { t, type MessageKey } from "../../i18n";
import { isTypingTarget, matchShortcut } from "../../ui/shortcuts";
import { isMacPlatform } from "../settings/shortcut";
import { attachTerminalLinks } from "./terminalLinks";
import { applyTerminalStrings } from "./terminalStrings";
import {
  afterRetry,
  attachFailure,
  decodeOutput,
  fillHeight,
  type FlowTree,
  gridFor,
  isFinal,
  isFollowing,
  isMaximized,
  nextStatus,
  retryDelay,
  holdKeysInTerminal,
  setMaximized,
  spaceBelow,
  terminalKeyAction,
  terminalKeyBytes,
  type AttachFailure,
  type OptionContext,
  type OptionSide,
  type Grid,
  type SessionStatus,
} from "./terminal";
import {
  acceptsTerminalImages,
  clipboardImage,
  clipboardWrite,
  droppedPaths,
  dropsOn,
  pasteClipboard,
  pasteText,
} from "./terminalPaste";
import { PromptButton } from "../prompts/PromptButton";
import { exposeProbe, TerminalProbe } from "./terminalProbe";
import { animationFrames, TerminalStream } from "./terminalStream";
import { subscribeTerminalScreenReader, terminalScreenReader } from "./terminalReader";
import { TERMINAL_FONT, terminalTheme, watchTheme } from "./terminalTheme";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import "./TerminalView.css";

const FAILURE_TEXT: Readonly<Record<AttachFailure, MessageKey>> = {
  offline: "dashboard.termOffline",
  unsupported: "dashboard.termUnsupported",
  failed: "dashboard.termFailed",
};

/** Font size of the full terminal; line height 1 keeps box drawing and rules seamless. */
const FONT_SIZE = 13;
/** Room the overlay scroll bar takes at the right edge (xterm's default). */
const SCROLLBAR = 14;
const MAC = isMacPlatform(navigator.platform);

/**
 * The renderer's cell in CSS pixels: its device-pixel cell divided by the pixel ratio, which
 * depends on the font alone (not on the grid drawn so far, as a measured screen width would).
 * xterm keeps it in its render service, which is no public API: without it (another xterm
 * version) the cell comes from measuring the font, and the log says so once.
 */
function cellSize(term: Terminal): { width: number; height: number } {
  const core = (
    term as unknown as {
      _core?: {
        _renderService?: {
          dimensions?: { device: { cell: { width: number; height: number } } };
        };
      };
    }
  )._core;
  const service = core?._renderService;
  const cell = service?.dimensions?.device.cell;
  if (cell !== undefined && cell.width > 0 && cell.height > 0) {
    const ratio = window.devicePixelRatio || 1;
    return { width: cell.width / ratio, height: cell.height / ratio };
  }
  if (service === undefined && !cellFallbackReported) {
    cellFallbackReported = true;
    reportProblem("terminal: the renderer's cell size is not available, measuring the font");
  }
  return measuredCell(term);
}

let cellFallbackReported = false;

/** Characters measured for the fallback cell; more of them average out subpixel rounding. */
const CELL_PROBE = 32;

/** The cell of the terminal's font, measured on a run of characters in its element. */
function measuredCell(term: Terminal): { width: number; height: number } {
  const box = term.element;
  if (box === undefined) return { width: 0, height: 0 };
  const probe = document.createElement("span");
  probe.style.cssText = "position:absolute;visibility:hidden;white-space:pre;line-height:normal";
  probe.style.fontFamily = term.options.fontFamily ?? TERMINAL_FONT;
  probe.style.fontSize = `${String(term.options.fontSize ?? FONT_SIZE)}px`;
  probe.textContent = "W".repeat(CELL_PROBE);
  box.appendChild(probe);
  const rect = probe.getBoundingClientRect();
  probe.remove();
  const lineHeight = term.options.lineHeight ?? 1;
  return { width: rect.width / CELL_PROBE, height: Math.ceil(rect.height * lineHeight) };
}

/** The browser's keyboard layout map where it has one (not every engine does); empty otherwise. */
async function readLayoutMap(): Promise<[string, string][]> {
  const keyboard = (
    navigator as { keyboard?: { getLayoutMap?: () => Promise<Iterable<[string, string]>> } }
  ).keyboard;
  try {
    const map = await keyboard?.getLayoutMap?.();
    return map === undefined ? [] : Array.from(map);
  } catch {
    return [];
  }
}

/** The nearest ancestor of `node` that scrolls vertically, whether or not it overflows now. */
function scrollParent(node: HTMLElement): HTMLElement | null {
  for (let pane = node.parentElement; pane !== null; pane = pane.parentElement) {
    const { overflowY } = getComputedStyle(pane);
    if (overflowY === "auto" || overflowY === "scroll") return pane;
  }
  return null;
}

/**
 * Sizes `screen` so its pane needs no scroll bar of its own (#944): the terminal takes the room
 * the page leaves, the page around it does not scroll on top of the terminal's scrollback.
 */
function fitToPane(screen: HTMLElement, view: HTMLElement): void {
  const pane = scrollParent(view);
  if (pane === null) return;
  const paneTop = pane.getBoundingClientRect().top;
  const rect = screen.getBoundingClientRect();
  const style = getComputedStyle(pane);
  const above = rect.top - paneTop + pane.scrollTop - parseFloat(style.borderTopWidth || "0");
  const below = spaceBelow<Element>(screen, pane, domFlow);
  const zoomAbove = rect.top - view.getBoundingClientRect().top;
  const height = fillHeight(pane.clientHeight, above, zoomAbove, below);
  const value = `${String(height)}px`;
  if (screen.style.height === value) return;
  screen.style.height = value;
  // Sized for the session view alone, but its end out of sight (the window grew while the pane
  // kept its scroll position): the view's top goes back to the pane's top, as on opening.
  const paneBottom = pane.getBoundingClientRect().bottom;
  if (rect.top + height > paneBottom + 1) {
    const shift = view.getBoundingClientRect().top - paneTop;
    if (shift > 0) pane.scrollTop += shift;
  }
}

const px = (value: string): number => {
  const n = parseFloat(value);
  return Number.isFinite(n) ? n : 0;
};

/** The DOM as `spaceBelow` walks it. */
const domFlow: FlowTree<Element> = {
  parent: (node) => node.parentElement,
  children: (node) => Array.from(node.children),
  box: (node) => {
    const rect = node.getBoundingClientRect();
    const style = getComputedStyle(node);
    const flex = /flex|grid/.test(style.display);
    return {
      top: rect.top,
      bottom: rect.bottom,
      marginTop: px(style.marginTop),
      marginBottom: px(style.marginBottom),
      paddingBottom: px(style.paddingBottom),
      borderBottom: px(style.borderBottomWidth),
      gap: flex ? px(style.rowGap) : 0,
      inFlow:
        style.display !== "none" && style.position !== "absolute" && style.position !== "fixed",
    };
  },
};

function statusText(status: SessionStatus): string {
  switch (status.kind) {
    case "connecting":
    case "reconnecting":
      return t("dashboard.termConnecting");
    case "live":
      return t("dashboard.termLive");
    case "exited":
      return status.code === null
        ? t("dashboard.termExitedPlain")
        : t("dashboard.termExited", { code: status.code });
    case "refused":
      return t("dashboard.termRefused");
    case "ended":
      return t("dashboard.termEnded");
    case "failed":
      return t(FAILURE_TEXT[status.reason]);
  }
}

/** What the controls outside the effect reach: the session and the xterm instance. */
interface Live {
  session: number | null;
  toBottom: () => void;
  blur: () => void;
  focus: () => void;
  /** The worker ended: it takes no keys any more. */
  end: () => void;
  /** Text into the agent's input as one paste, not sent (#1820, a prompt from the library). */
  insert: (text: string) => void;
}

export function TerminalView({
  issueKey,
  label,
  title,
  modelChoice,
  agent,
  meta,
  actions,
  backLabel,
  fill = false,
  listed = false,
  autoFocus: focusOnOpen = false,
  shell = false,
  onClose,
}: {
  /** `account/owner/name#n`, the dispatcher's worker key. */
  readonly issueKey: string;
  /** `owner/name #n`, shown as the headline. */
  readonly label: string;
  readonly title: string;
  readonly agent?: AgentKind | null | undefined;
  readonly modelChoice?: WorkerModelChoice | undefined;
  /** Machine, running time and state, when the caller knows them. */
  readonly meta?: ReactNode;
  /** Park/stop controls, when steering is available. */
  readonly actions?: ReactNode;
  /** Where closing leads back to ("All workers"); without it the button reads "Detach". */
  readonly backLabel?: string;
  /** The terminal takes the height its scrolling pane leaves (the session view, #944). */
  readonly fill?: boolean;
  /**
   * The dispatcher's list still names this worker: a failed attach is tried again (a dispatcher
   * that restarts), instead of reading as the worker's end.
   */
  readonly listed?: boolean;
  /** The focus goes into the terminal when the view opens (the session view). */
  readonly autoFocus?: boolean;
  /** A plain shell, no agent (#1645): the keys go to the shell. */
  readonly shell?: boolean;
  readonly onClose: () => void;
}) {
  const view = useRef<HTMLElement>(null);
  const isListed = useRef(listed);
  const acceptsImages = acceptsTerminalImages(agent, issueKey.startsWith("own:"));
  const imageInput = useRef(acceptsImages);
  useEffect(() => {
    isListed.current = listed;
    imageInput.current = acceptsImages;
  });
  const screen = useRef<HTMLDivElement>(null);
  const backButton = useRef<HTMLButtonElement>(null);
  const live = useRef<Live>({
    session: null,
    toBottom: () => undefined,
    blur: () => undefined,
    focus: () => undefined,
    end: () => undefined,
    insert: () => undefined,
  });
  const autoFocus = useRef(focusOnOpen);
  const hintId = useId();
  // While the terminal has the focus a quiet line says how to leave it (no keyboard trap).
  const [focused, setFocused] = useState(false);
  const [status, setStatus] = useState<SessionStatus>({ kind: "connecting" });
  const [following, setFollowing] = useState(true);
  const [imageNoticeFor, setImageNoticeFor] = useState<string | null>(null);
  const final = isFinal(status);
  // Maximized, the view takes the window but a slim title bar; remembered per session while the
  // app runs. The terminal's own size watch re-fits the grid and tells the agent the new size.
  const [maxFor, setMaxFor] = useState(() => ({ key: issueKey, on: isMaximized(issueKey) }));
  const max = maxFor.key === issueKey ? maxFor.on : isMaximized(issueKey);
  const toggleMax = () => {
    setMaxFor({ key: issueKey, on: setMaximized(issueKey, !max) });
  };

  useEffect(() => {
    const host = screen.current;
    if (host === null) return undefined;
    applyTerminalStrings();
    const term = new Terminal({
      allowProposedApi: true,
      fontFamily: TERMINAL_FONT,
      fontSize: FONT_SIZE,
      fontWeight: "400",
      fontWeightBold: "600",
      lineHeight: 1,
      // Steady (#905): agents move and hide the cursor on every frame they draw, a blink on top
      // of that reads as flicker. Without the focus the agent's own drawing is enough.
      cursorBlink: false,
      cursorStyle: "block",
      cursorInactiveStyle: "none",
      // Symbols wider than their cell (agent spinners, record dots) are scaled into it instead
      // of spilling over the next one (#905).
      rescaleOverlappingGlyphs: true,
      // Option is Meta for the agents and still types the layout's characters (@, [, ] on many
      // layouts) where they need it: `terminalKeyBytes` decides per key (`optionKeyBytes`).
      macOptionIsMeta: false,
      macOptionClickForcesSelection: true,
      disableStdin: true,
      scrollback: 5000,
      scrollSensitivity: 1.15,
      fastScrollSensitivity: 5,
      drawBoldTextInBrightColors: true,
      // Dim and coloured output stays readable on the terminal colour (WCAG AA, #337).
      minimumContrastRatio: 4.5,
      // Rows reach the accessibility tree only in this mode (#1385): on while the system reports
      // assistive technology or the setting asks for it, and switched along while open.
      screenReaderMode: terminalScreenReader(),
      theme: terminalTheme(host),
    });
    term.open(host);
    // Links open in the browser on a click (#1833); xterm's own handler cannot in the webview.
    const links = attachTerminalLinks(term);
    // Wide symbols (spinners, emoji) take the cells the agent counts with.
    term.loadAddon(new Unicode11Addon());
    term.unicode.activeVersion = "11";
    // The GPU renderer draws box drawing and block glyphs itself, without gaps; the DOM renderer
    // takes over when WebGL is missing or its context is lost.
    let gl: WebglAddon | null = null;
    try {
      const addon = new WebglAddon();
      addon.onContextLoss(() => {
        addon.dispose();
        gl = null;
        // The DOM renderer measures its own cell; the grid follows it.
        proposed = "";
        layout();
      });
      term.loadAddon(addon);
      gl = addon;
    } catch {
      // DOM renderer.
    }
    const input = term.textarea;
    input?.setAttribute("data-testid", "terminal-input");
    input?.setAttribute("aria-describedby", hintId);
    // Every key is the agent's (#944) but the clipboard chords and Shift-Esc, which hands the
    // keys back to the app (no keyboard trap, WCAG 2.1.2). Keys the terminal encodes otherwise
    // than the agents expect (Shift-Enter, the macOS line and word chords) go as the agents'
    // bytes.
    // What this keyboard layout types per key (for Option as Meta: Option-Z sends ESC y on a
    // German layout) and which Option key is held. The layout is learnt from the keys typed and,
    // where the browser offers it, read from its layout map.
    const layoutKeys = new Map<string, string>();
    void readLayoutMap().then((map) => {
      for (const [code, key] of map) if (!layoutKeys.has(code)) layoutKeys.set(code, key);
    });
    let optionSide: OptionSide = null;
    const option: OptionContext = {
      base: (code) => layoutKeys.get(code),
      get side() {
        return optionSide;
      },
    };
    term.attachCustomKeyEventHandler((event) => {
      if (event.key === "Alt") {
        optionSide = event.type === "keyup" ? null : event.location === 2 ? "right" : "left";
      } else if (!event.altKey) {
        optionSide = null;
      }
      if (
        event.type === "keydown" &&
        !event.altKey &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.shiftKey &&
        Array.from(event.key).length === 1
      ) {
        layoutKeys.set(event.code, event.key);
      }
      // An input method composes (Japanese, Chinese, accents): its keys belong to it, the
      // terminal sends the composed text.
      // eslint-disable-next-line @typescript-eslint/no-deprecated -- WebKit marks an input method's first key by keyCode 229 alone
      if (event.isComposing || event.keyCode === 229) return true;
      const action = terminalKeyAction(event, MAC, term.hasSelection());
      if (action === "agent") {
        const bytes = terminalKeyBytes(event, MAC, option);
        if (bytes === null) return true;
        if (event.type === "keydown") {
          event.preventDefault();
          term.input(bytes, true);
        }
        return false;
      }
      // Nothing selected: the clipboard keeps what it has.
      if (action === "copy" && event.type === "keydown" && term.hasSelection()) {
        event.preventDefault();
        void copyText(term.getSelection());
      }
      // Paste: the browser's paste event follows (`paste` below). Leave and maximize bubble up
      // to the view.
      return false;
    });
    let imageNoticeTimer: ReturnType<typeof setTimeout> | undefined;
    const showImageNotice = () => {
      setImageNoticeFor(issueKey);
      clearTimeout(imageNoticeTimer);
      imageNoticeTimer = setTimeout(() => {
        setImageNoticeFor(null);
      }, 6_000);
    };
    const paste = (event: ClipboardEvent) => {
      pasteClipboard(event, {
        acceptsImages: imageInput.current,
        unsupportedImage: () => {
          if (session !== null && typing && !ended) showImageNotice();
        },
        text: (text) => {
          term.paste(text);
        },
        image: (items) => {
          const id = session;
          if (id === null || !typing || ended) return;
          void clipboardImage(items)
            .then((image) =>
              image === null ? false : dispatcherPasteFile(id, image.name, image.data),
            )
            .catch(() => undefined);
        },
      });
    };
    input?.addEventListener("paste", paste, true);
    // The app's own shortcuts never act on a key typed into the agent.
    const releaseKeys =
      input === undefined
        ? () => undefined
        : holdKeysInTerminal(input, MAC, () => term.hasSelection());

    let alive = true;
    const probe = new TerminalProbe();
    exposeProbe(probe);
    // Output and size changes in the worker terminal's order (#905): one write per animation
    // frame shows finished frames, and a size change applies exactly where it happened in the
    // output, so the grid always has the size the agent draws for.
    const stream = new TerminalStream(
      {
        get cols() {
          return term.cols;
        },
        get rows() {
          return term.rows;
        },
        write: (data, done) => {
          term.write(data, done);
        },
        resize: (cols, rows) => {
          term.resize(cols, rows);
        },
        reset: () => {
          term.reset();
        },
      },
      animationFrames,
      () => {
        probe.frame(performance.now());
      },
    );
    const renderSub = term.onRender(() => {
      probe.painted(performance.now());
    });
    let session: number | null = null;
    let typing = false;
    let ended = false;
    let frame = 0;
    let proposed = "";
    // The grid this view asks the worker's terminal for, and whether the worker said its size.
    let wanted: Grid | null = null;
    let sized = false;

    const measure = (): Grid | null => {
      const box = term.element;
      if (box === undefined) return null;
      const style = getComputedStyle(box);
      const px = (name: string) => parseFloat(style.getPropertyValue(name)) || 0;
      const width = box.clientWidth - px("padding-left") - px("padding-right");
      const height = box.clientHeight - px("padding-top") - px("padding-bottom");
      return gridFor(width, height, cellSize(term), term.options.scrollback === 0 ? 0 : SCROLLBAR);
    };
    const askSize = () => {
      if (session !== null && wanted !== null) {
        void dispatcherResize(session, wanted.cols, wanted.rows).catch(() => undefined);
      }
    };

    // The grid that fills the box goes to the worker's terminal, once the box stayed the same for
    // a frame (a window drag does not send the agent a storm of size changes). The view's own
    // grid follows the worker's size from the stream, not the box: before the worker has the new
    // size, the output still is for the old one.
    const layout = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const grid = measure();
        if (grid === null) return;
        const key = `${String(grid.cols)}x${String(grid.rows)}`;
        if (key !== proposed) {
          proposed = key;
          layout();
          return;
        }
        if (wanted?.cols === grid.cols && wanted.rows === grid.rows) return;
        wanted = grid;
        // Nothing from the worker yet: the empty grid fits the box meanwhile.
        if (!sized && (term.cols !== grid.cols || term.rows !== grid.rows)) {
          term.resize(grid.cols, grid.rows);
        }
        askSize();
      });
    };
    layout();
    // The font's metrics settle once it is loaded: the GPU renderer draws its glyphs again (it
    // keeps them as pictures, also those a fallback font drew meanwhile) and the grid follows.
    const fontsLoaded = () => {
      if (!alive) return;
      term.clearTextureAtlas();
      proposed = "";
      layout();
    };
    void document.fonts.ready.then(fontsLoaded);
    document.fonts.addEventListener("loadingdone", fontsLoaded);

    // Following new output is xterm's own: it scrolls along only while the end shows. The view
    // mirrors that to offer the way back once the user scrolled up.
    const follow = () => {
      const buffer = term.buffer.active;
      setFollowing(isFollowing(buffer.viewportY, buffer.baseY));
    };
    const scrollSub = term.onScroll(follow);
    const writeSub = term.onWriteParsed(follow);
    // Over a terminal with scrollback the wheel scrolls only the terminal, never the page too.
    const wheel = (event: WheelEvent) => {
      if (term.buffer.active.baseY > 0) event.preventDefault();
    };
    host.addEventListener("wheel", wheel, { passive: false });

    // Keys reach the worker only while the terminal has the focus (#944); the dispatcher keeps
    // the session read-only otherwise.
    // The last switch to typing: an inserted prompt waits for it, so its keys are not dropped.
    let interactive: Promise<unknown> = Promise.resolve();
    const setTyping = (on: boolean) => {
      const next = on && !ended;
      if (next === typing) return;
      typing = next;
      term.options.disableStdin = !next;
      setFocused(next);
      if (session !== null) {
        interactive = dispatcherInteractive(session, next).catch(() => undefined);
        if (next) askSize();
      }
    };
    const onFocus = () => {
      setTyping(true);
    };
    const onBlur = () => {
      setTyping(false);
    };
    input?.addEventListener("focus", onFocus);
    input?.addEventListener("blur", onBlur);

    const unwatch = watchTheme(() => {
      term.options.theme = terminalTheme(host);
    });
    const unreader = subscribeTerminalScreenReader((on) => {
      term.options.screenReaderMode = on;
    });
    const resizeWatch = new ResizeObserver(layout);
    resizeWatch.observe(host);
    // An agent copies its selection through the terminal as well (OSC 52): onto this computer's
    // clipboard while the user works in the terminal, never read back.
    const clipboardSub = term.parser.registerOscHandler(52, (data) => {
      const text = typing ? clipboardWrite(data) : null;
      if (text !== null) void copyText(text);
      return true;
    });
    const dataSub = term.onData((data) => {
      if (typing && session !== null) void dispatcherInput(session, data).catch(() => undefined);
    });
    // Files dropped on the terminal: the agent gets their paths, as from a drop in other
    // terminals (an image path it attaches); the terminal takes the focus, so typing goes on.
    const unDrop = subscribe("tauri://drag-drop", (drop) => {
      const id = session;
      // A modal on top (the feedback dialog takes screenshots, #207) gets the drop, not the terminal.
      if (
        id === null ||
        ended ||
        drop.paths.length === 0 ||
        document.querySelector(":modal") !== null
      )
        return;
      const scale = navigator.platform.startsWith("Win") ? window.devicePixelRatio : 1;
      if (!dropsOn(drop.position, host.getBoundingClientRect(), scale)) return;
      term.focus();
      const paths = droppedPaths(drop.paths, imageInput.current, showImageNotice);
      if (paths.length === 0) return;
      void dispatcherInteractive(id, true)
        .then(() => dispatcherPastePaths(id, paths))
        .catch(() => undefined);
    });

    live.current = {
      session: null,
      toBottom: () => {
        term.scrollToBottom();
      },
      blur: () => {
        term.blur();
      },
      focus: () => {
        term.focus();
      },
      end: () => {
        ended = true;
        setTyping(false);
      },
      insert: (text) => {
        if (ended) return;
        term.focus();
        void interactive.then(() => {
          if (typing && !ended && session !== null) term.paste(pasteText(text));
        });
      },
    };

    // A stream that closes without the worker's end (the dispatcher is updated or restarted,
    // #965) is attached again every few seconds; the current screen then redraws it.
    let lostAt: number | null = null;
    let attempt = 0;
    let redraw = false;
    let retry: ReturnType<typeof setTimeout> | undefined;
    // Each attach has its own number; events of an earlier one are ignored.
    let generation = 0;
    const again = () => {
      redraw = true;
      retry = setTimeout(attach, retryDelay(attempt));
      attempt += 1;
    };
    // Far behind (a flood of output while the view could not keep up): the worker's current
    // screen is worth more than drawing everything in between.
    const catchUp = () => {
      const old = session;
      session = null;
      live.current.session = null;
      if (old !== null) void dispatcherDetach(old).catch(() => undefined);
      redraw = true;
      attach();
    };
    const attach = () => {
      generation += 1;
      const mine = generation;
      let closed = false;
      // Attaching again: the worker sends its size and then its whole screen. The terminal is
      // cleared in the stream's order, before both (#905).
      if (redraw) {
        redraw = false;
        stream.reset();
      }
      dispatcherAttach(
        issueKey,
        (event) => {
          if (!alive || closed || mine !== generation) return;
          if (event.kind === "size") {
            // The worker's grid from here on: the screen and the output after it are drawn for
            // it. A focused view whose size the worker did not take (another viewer's came
            // later) asks again.
            sized = true;
            stream.size(event.cols, event.rows);
            if (typing && (wanted?.cols !== event.cols || wanted.rows !== event.rows)) {
              askSize();
            }
          }
          if (event.kind === "output") {
            probe.arrived(performance.now());
            stream.output(decodeOutput(event.data));
            if (stream.overflowed) {
              catchUp();
              return;
            }
          }
          if (event.kind === "output" || event.kind === "size") {
            lostAt = null;
            attempt = 0;
          }
          if (event.kind === "closed") {
            closed = true;
            session = null;
            live.current.session = null;
            lostAt ??= Date.now();
            const after = afterRetry("offline", Date.now() - lostAt, isListed.current);
            if (after !== "retry") {
              setStatus(after);
              return;
            }
            again();
          }
          setStatus((current) => {
            const next = nextStatus(current, event);
            if (isFinal(next)) clearTimeout(retry);
            return next;
          });
        },
        { sizing: true },
      ).then(
        (id) => {
          if (!alive || mine !== generation) {
            void dispatcherDetach(id).catch(() => undefined);
            return;
          }
          session = id;
          live.current.session = id;
          // The worker draws for this view from now on; it repaints at the new size.
          askSize();
          // Clicked in before the session was there: the keys go to the worker now.
          if (typing) interactive = dispatcherInteractive(id, true).catch(() => undefined);
        },
        (err: unknown) => {
          if (!alive || mine !== generation) return;
          const reason = attachFailure(err);
          if (lostAt === null) {
            setStatus({ kind: "failed", reason });
            return;
          }
          const after = afterRetry(reason, Date.now() - lostAt, isListed.current);
          if (after === "retry") again();
          else setStatus(after);
        },
      );
    };
    attach();
    // The session view opens ready to type: keys go to the agent at once, Shift-Esc leaves.
    if (autoFocus.current) term.focus();

    return () => {
      alive = false;
      clearTimeout(retry);
      clearTimeout(imageNoticeTimer);
      cancelAnimationFrame(frame);
      stream.close();
      if (session !== null) void dispatcherDetach(session).catch(() => undefined);
      unwatch();
      unreader();
      resizeWatch.disconnect();
      document.fonts.removeEventListener("loadingdone", fontsLoaded);
      host.removeEventListener("wheel", wheel);
      input?.removeEventListener("focus", onFocus);
      input?.removeEventListener("blur", onBlur);
      input?.removeEventListener("paste", paste, true);
      unDrop();
      releaseKeys();
      scrollSub.dispose();
      writeSub.dispose();
      renderSub.dispose();
      dataSub.dispose();
      clipboardSub.dispose();
      links.dispose();
      gl?.dispose();
      term.dispose();
    };
  }, [issueKey, hintId]);

  useEffect(() => {
    if (final) live.current.end();
  }, [final]);

  // The session view takes the height its pane leaves, so only the terminal scrolls (#944).
  useEffect(() => {
    const box = view.current;
    const target = screen.current;
    if (!fill || box === null || target === null) return undefined;
    // Maximized, the stylesheet sizes the screen to the window.
    if (max) {
      target.style.height = "";
      return undefined;
    }
    let frame = 0;
    const measure = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        fitToPane(target, box);
      });
    };
    const watch = new ResizeObserver(measure);
    const pane = scrollParent(box);
    // The pane's size and every box between it and the view with their siblings (#1935): the
    // pane's first child is the prompts strip, not the page, so a notice or header above the view
    // that changed left the terminal at its old height. A box added later (a notice that comes)
    // is picked up by the mutation watch, which observes the boxes again. The measured height is
    // stable, so the content's own change settles after one round.
    const observe = () => {
      watch.disconnect();
      for (const part of Array.from(box.children)) {
        if (!part.contains(target)) watch.observe(part);
      }
      if (pane === null) return;
      watch.observe(pane);
      let node: Element = box;
      for (let parent = node.parentElement; parent !== null; parent = parent.parentElement) {
        for (const part of Array.from(parent.children)) {
          if (part !== node) watch.observe(part);
        }
        if (parent === pane) break;
        watch.observe(parent);
        node = parent;
      }
    };
    const changes = new MutationObserver(() => {
      observe();
      measure();
    });
    if (pane !== null) {
      for (let parent = box.parentElement; parent !== null; parent = parent.parentElement) {
        changes.observe(parent, { childList: true });
        if (parent === pane) break;
      }
    }
    observe();
    measure();
    return () => {
      cancelAnimationFrame(frame);
      watch.disconnect();
      changes.disconnect();
    };
  }, [fill, max]);

  const onKeyDown = (event: KeyboardEvent) => {
    const inside = screen.current?.contains(event.target as Node) === true;
    const id = matchShortcut(event, "terminal", {
      mac: MAC,
      typing: isTypingTarget(event.target),
    });
    if (id === "terminal.leave" && inside) {
      event.preventDefault();
      event.stopPropagation();
      live.current.blur();
      backButton.current?.focus();
      return;
    }
    // The maximize chord works inside the terminal too; the agent never sees it.
    if (id === "terminal.maximize") {
      event.preventDefault();
      event.stopPropagation();
      toggleMax();
      return;
    }
    // Inside the terminal Esc is the agent's (it interrupts); xterm keeps it from bubbling.
    if (id !== "terminal.back" || inside) return;
    event.stopPropagation();
    // Outside the terminal Esc restores a maximized view first, then goes back.
    if (max) toggleMax();
    else onClose();
  };

  const maxLabel = t(max ? "dashboard.termRestore" : "dashboard.termMaximize");
  const maxChord = MAC ? "⌘⇧M" : "Ctrl+Shift+M";

  return (
    <section
      ref={view}
      className={`term${fill ? " term--fill" : ""}${max ? " term--max" : ""}`}
      aria-labelledby="terminal-headline"
      data-testid="terminal"
      onKeyDown={onKeyDown}
    >
      <header className="term__head" data-testid="terminal-head">
        <div className="term__titles">
          <h2 className="term__headline" id="terminal-headline" data-testid="terminal-headline">
            {label}
          </h2>
          <p className="term__subtitle" title={title}>
            {title}
          </p>
          {modelChoice && (
            <p className="worker-model" data-testid="workers-zoom-model">
              {sessionModelText(modelChoice, agent)}
            </p>
          )}
          {meta}
        </div>
        <span
          className={`term__status term__status--${status.kind}`}
          role="status"
          data-testid="terminal-status"
        >
          {statusText(status)}
        </span>
        <span
          id={hintId}
          className={`term__hint${focused ? " term__hint--shown" : ""}`}
          data-testid="terminal-keys-hint"
        >
          {t(shell ? "dashboard.termKeysHintShell" : "dashboard.termKeysHint", {
            chord: MAC ? "⇧Esc" : "Shift+Esc",
          })}
        </span>
        {!final && !shell && (
          <PromptButton
            target="terminal"
            className="term__prompts"
            onInsert={(text) => {
              live.current.insert(text);
            }}
            testId="terminal-prompts"
          />
        )}
        {actions}
        <Button
          variant="secondary"
          className="term__max"
          onClick={toggleMax}
          aria-label={maxLabel}
          aria-keyshortcuts={MAC ? "Meta+Shift+M" : "Control+Shift+M"}
          title={`${maxLabel} (${maxChord})`}
          data-testid="terminal-maximize"
        >
          <Icon name={max ? "restore" : "maximize"} />
        </Button>
        <Button
          ref={backButton}
          variant="secondary"
          className="term__detach"
          onClick={onClose}
          title={final ? undefined : t("dashboard.termDetachHint")}
          data-testid="terminal-detach"
        >
          {backLabel !== undefined ? (
            <>
              <Icon name="back" />
              <span className="term__detach-label">{backLabel}</span>
            </>
          ) : (
            t(final ? "dashboard.termClose" : "dashboard.termDetach")
          )}
        </Button>
        <p className="term__image-notice" role="status" data-testid="terminal-image-notice">
          {!final && imageNoticeFor === issueKey && t("dashboard.termImagesUnsupported")}
        </p>
      </header>
      <div className="term__frame">
        <div
          ref={screen}
          className="term__screen"
          dir="ltr"
          role="region"
          aria-label={t("dashboard.termRegion", { issue: label })}
          // Focus target when the view opens with its header scrolled away; not a tab stop. The
          // focus goes on into the terminal, where the keys reach the agent.
          tabIndex={-1}
          onFocus={(event) => {
            if (event.target === event.currentTarget) live.current.focus();
          }}
          data-testid="terminal-screen"
        />
        {!following && (
          <button
            type="button"
            className="term__latest"
            // The terminal keeps the focus: typing goes on after the jump.
            onMouseDown={(event) => {
              event.preventDefault();
            }}
            onClick={() => {
              live.current.toBottom();
            }}
            data-testid="terminal-latest"
          >
            <Icon name="down" />
            <span>{t("workers.jumpLatest")}</span>
          </button>
        )}
      </div>
    </section>
  );
}
