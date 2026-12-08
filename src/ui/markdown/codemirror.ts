// The Markdown editor's view (#1460), loaded on first use so the main bundle stays as it is.
// The text stays plain Markdown byte for byte; formatting is decoration only: styled spans,
// marks that hide while the cursor is on another line, task boxes and inline images.

import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import {
  Compartment,
  EditorSelection,
  EditorState,
  RangeSetBuilder,
  StateEffect,
  StateField,
  type Extension,
} from "@codemirror/state";
import {
  Decoration,
  EditorView,
  ViewPlugin,
  WidgetType,
  keymap,
  placeholder as placeholderText,
  type DecorationSet,
  type ViewUpdate,
} from "@codemirror/view";
import { enterInList, insertBlock, insertLink, toggleTask, toggleWrap, type Edit } from "./format";
import { filesOf, taken } from "./pastedFiles";
import { editing, markdownLanguage, pieces } from "./live";

export interface EditorOptions {
  readonly value: string;
  readonly onChange: (value: string) => void;
  readonly onSubmit?: () => void;
  /** Files pasted or dropped; text pastes stay with the editor. */
  readonly onFiles?: (files: File[], at: number) => void;
  /** `attachment:<id>` → data URL, so images held by the dialog show inline. */
  readonly images: Readonly<Record<string, string>>;
  readonly attributes: Readonly<Record<string, string>>;
  readonly disabled: boolean;
  readonly placeholder?: string;
  readonly checkboxLabel: string;
}

export interface EditorHandle {
  setValue(value: string): void;
  setImages(images: Readonly<Record<string, string>>): void;
  setDisabled(disabled: boolean): void;
  /** Shows `text` while the field is empty; `undefined` shows none. */
  setPlaceholder(text: string | undefined): void;
  /** Replaces the selection with `text` as lines of its own (an image reference). */
  insertBlock(text: string): void;
  focus(): void;
  destroy(): void;
}

const setImages = StateEffect.define<Readonly<Record<string, string>>>();

const images = StateField.define<Readonly<Record<string, string>>>({
  create: () => ({}),
  update: (value, tr) => {
    for (const effect of tr.effects) if (effect.is(setImages)) return effect.value;
    return value;
  },
});

/** Only data URLs render: the content policy allows no other image source, nor should it. */
function imageSource(url: string, held: Readonly<Record<string, string>>): string | null {
  if (url.startsWith("attachment:")) return held[url.slice("attachment:".length)] ?? null;
  return url.startsWith("data:image/") ? url : null;
}

class TaskBox extends WidgetType {
  constructor(
    readonly done: boolean,
    readonly at: number,
    readonly label: string,
  ) {
    super();
  }
  override eq(other: TaskBox) {
    return other.done === this.done && other.at === this.at;
  }
  toDOM(view: EditorView) {
    const box = document.createElement("input");
    box.type = "checkbox";
    box.checked = this.done;
    box.className = "md-editor__task";
    box.setAttribute("aria-label", this.label);
    box.addEventListener("mousedown", (event) => {
      event.preventDefault();
    });
    box.addEventListener("click", (event) => {
      event.preventDefault();
      if (view.state.readOnly) return;
      const text = view.state.doc.toString();
      const next = toggleTask(text, this.at);
      if (next === null) return;
      view.dispatch({
        changes: { from: this.at, to: this.at + 3, insert: next.slice(this.at, this.at + 3) },
      });
    });
    return box;
  }
  override ignoreEvent() {
    return false;
  }
}

class Picture extends WidgetType {
  constructor(
    readonly src: string,
    readonly alt: string,
  ) {
    super();
  }
  override eq(other: Picture) {
    return other.src === this.src && other.alt === this.alt;
  }
  toDOM() {
    const img = document.createElement("img");
    img.src = this.src;
    img.alt = this.alt;
    img.className = "md-editor__image";
    img.draggable = false;
    return img;
  }
}

interface Item {
  readonly from: number;
  readonly to: number;
  readonly deco: Decoration;
  /** Hides the text it covers; nothing else may start inside it. */
  readonly hides?: boolean;
}

function decorate(view: EditorView, label: string): DecorationSet {
  const state = view.state;
  const held = state.field(images);
  const found = view.visibleRanges.flatMap((r) => pieces(state, r.from, r.to));
  const items: Item[] = [];
  for (const piece of found) {
    switch (piece.kind) {
      case "line":
        items.push({
          from: piece.at,
          to: piece.at,
          deco: Decoration.line({ class: `md-editor__line--${piece.style}` }),
        });
        break;
      case "span":
        items.push({
          from: piece.from,
          to: piece.to,
          deco: Decoration.mark({ class: `md-editor__${piece.style}` }),
        });
        break;
      case "mark":
        items.push({
          from: piece.from,
          to: piece.to,
          deco: editing(state, piece.from, piece.to)
            ? Decoration.mark({ class: "md-editor__syntax" })
            : Decoration.replace({}),
          hides: !editing(state, piece.from, piece.to),
        });
        break;
      case "task":
        items.push({
          from: piece.from,
          to: piece.to,
          deco: Decoration.replace({ widget: new TaskBox(piece.done, piece.from, label) }),
          hides: true,
        });
        break;
      case "image": {
        const src = imageSource(piece.url, held);
        if (src === null) break;
        const widget = new Picture(src, piece.alt);
        items.push(
          editing(state, piece.from, piece.to)
            ? { from: piece.to, to: piece.to, deco: Decoration.widget({ widget, side: 1 }) }
            : { from: piece.from, to: piece.to, deco: Decoration.replace({ widget }), hides: true },
        );
        break;
      }
    }
  }
  // Ranges must come sorted by start, lines before marks at the same place.
  items.sort((a, b) => a.from - b.from || a.deco.startSide - b.deco.startSide);
  const builder = new RangeSetBuilder<Decoration>();
  let lastReplaceEnd = -1;
  for (const item of items) {
    // Nothing hidden or shown starts inside a hidden range; a style reaching past it (bold
    // starting at its `**`) stays.
    if (item.from < lastReplaceEnd && (item.hides === true || item.to <= lastReplaceEnd)) continue;
    builder.add(item.from, item.to, item.deco);
    if (item.hides === true) lastReplaceEnd = Math.max(lastReplaceEnd, item.to);
  }
  return builder.finish();
}

function livePlugin(label: string) {
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      constructor(view: EditorView) {
        this.decorations = decorate(view, label);
      }
      update(update: ViewUpdate) {
        if (
          update.docChanged ||
          update.selectionSet ||
          update.viewportChanged ||
          update.transactions.some((tr) => tr.effects.some((e) => e.is(setImages)))
        ) {
          this.decorations = decorate(update.view, label);
        }
      }
    },
    {
      decorations: (plugin) => plugin.decorations,
      provide: (plugin) =>
        EditorView.atomicRanges.of((view) => view.plugin(plugin)?.decorations ?? Decoration.none),
    },
  );
}

function apply(view: EditorView, edit: (text: string, from: number, to: number) => Edit | null) {
  if (view.state.readOnly) return false;
  const range = view.state.selection.main;
  const text = view.state.doc.toString();
  const out = edit(text, range.from, range.to);
  if (out === null) return false;
  // The smallest change keeps the undo history and other cursors meaningful.
  let start = 0;
  while (start < text.length && start < out.text.length && text[start] === out.text[start]) start++;
  let endOld = text.length;
  let endNew = out.text.length;
  while (endOld > start && endNew > start && text[endOld - 1] === out.text[endNew - 1]) {
    endOld--;
    endNew--;
  }
  view.dispatch({
    changes: { from: start, to: endOld, insert: out.text.slice(start, endNew) },
    selection: EditorSelection.range(out.from, out.to),
    scrollIntoView: true,
    userEvent: "input",
  });
  return true;
}

export function createEditor(parent: HTMLElement, options: EditorOptions): EditorHandle {
  const editable = new Compartment();
  const hint = new Compartment();
  let quiet = false;
  const extensions: Extension[] = [
    history(),
    markdownLanguage,
    images,
    EditorView.lineWrapping,
    EditorState.allowMultipleSelections.of(false),
    editable.of([
      EditorView.editable.of(!options.disabled),
      EditorState.readOnly.of(options.disabled),
    ]),
    EditorView.contentAttributes.of({ ...options.attributes, spellcheck: "true" }),
    keymap.of([
      {
        key: "Mod-Enter",
        run: () => {
          options.onSubmit?.();
          return options.onSubmit !== undefined;
        },
      },
      { key: "Mod-b", run: (v) => apply(v, (t, f, e) => toggleWrap(t, f, e, "**")) },
      { key: "Mod-i", run: (v) => apply(v, (t, f, e) => toggleWrap(t, f, e, "_")) },
      { key: "Mod-e", run: (v) => apply(v, (t, f, e) => toggleWrap(t, f, e, "`")) },
      { key: "Mod-k", run: (v) => apply(v, insertLink) },
      {
        key: "Enter",
        run: (v) => {
          const r = v.state.selection.main;
          return r.empty && apply(v, (t) => enterInList(t, r.from));
        },
      },
      // Tab stays with the dialog's focus order: no keyboard trap (WCAG 2.1.2).
      ...defaultKeymap.filter((b) => b.key !== "Tab" && b.key !== "Shift-Tab"),
      ...historyKeymap,
    ]),
    EditorView.domEventHandlers({
      paste: (event, view) => {
        const files = filesOf(event.clipboardData);
        if (files.length === 0 || options.onFiles === undefined) return false;
        event.preventDefault();
        const at = view.state.selection.main.head;
        const onFiles = options.onFiles;
        void taken(files).then((list) => {
          onFiles(list, at);
        });
        return true;
      },
      drop: (event, view) => {
        const files = filesOf(event.dataTransfer);
        if (files.length === 0 || options.onFiles === undefined) return false;
        event.preventDefault();
        const at = view.posAtCoords({ x: event.clientX, y: event.clientY });
        if (at !== null) view.dispatch({ selection: EditorSelection.cursor(at) });
        const where = at ?? view.state.selection.main.head;
        const onFiles = options.onFiles;
        void taken(files).then((list) => {
          onFiles(list, where);
        });
        return true;
      },
    }),
    EditorView.updateListener.of((update) => {
      if (update.docChanged && !quiet) options.onChange(update.state.doc.toString());
    }),
    livePlugin(options.checkboxLabel),
  ];
  extensions.push(
    hint.of(options.placeholder === undefined ? [] : placeholderText(options.placeholder)),
  );
  const view = new EditorView({
    parent,
    state: EditorState.create({ doc: options.value, extensions }),
  });
  view.dispatch({ effects: setImages.of(options.images) });
  return {
    setValue(value) {
      if (value === view.state.doc.toString()) return;
      quiet = true;
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: value } });
      quiet = false;
    },
    setImages(next) {
      view.dispatch({ effects: setImages.of(next) });
    },
    setDisabled(disabled) {
      view.dispatch({
        effects: editable.reconfigure([
          EditorView.editable.of(!disabled),
          EditorState.readOnly.of(disabled),
        ]),
      });
    },
    setPlaceholder(text) {
      view.dispatch({ effects: hint.reconfigure(text === undefined ? [] : placeholderText(text)) });
    },
    insertBlock(text) {
      apply(view, (all, from, to) => insertBlock(all, from, to, text));
      view.focus();
    },
    focus() {
      view.focus();
    },
    destroy() {
      view.destroy();
    },
  };
}
