// Markdown field with visible formatting (#1460): headings, bold, lists, task boxes, code, links
// and images show formatted while the text stays plain Markdown. The editor loads on first use;
// until then (and should it fail to load) a plain text area takes the same text.

import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { t } from "../i18n";
import type { EditorHandle } from "./markdown/codemirror";
import { insertBlock } from "./markdown/format";
import { filesOf, taken } from "./markdown/pastedFiles";
import "./MarkdownEditor.css";

type Loader = typeof import("./markdown/codemirror");

let loading: Promise<Loader> | null = null;

function loadEditor(): Promise<Loader> {
  loading ??= import("./markdown/codemirror").catch((err: unknown) => {
    loading = null;
    throw err;
  });
  return loading;
}

/** What a dialog may do with the field besides typing. */
export interface MarkdownEditorApi {
  /** Puts `text` (an image reference) at the cursor, on lines of its own. */
  insertBlock(text: string): void;
  focus(): void;
}

export interface MarkdownEditorProps {
  readonly id: string;
  readonly value: string;
  readonly onChange: (value: string) => void;
  /** Cmd/Ctrl+Enter. */
  readonly onSubmit?: () => void;
  /** Files pasted or dropped into the field; without it they are ignored. */
  readonly onFiles?: (files: File[]) => void;
  /** `attachment:<id>` → data URL of an image the field shows inline. */
  readonly images?: Readonly<Record<string, string>>;
  readonly disabled?: boolean;
  /** The visible label's id (a `<label htmlFor={id}>`). */
  readonly labelledBy: string;
  readonly describedBy?: string;
  readonly autoFocus?: boolean;
  readonly placeholder?: string;
  /** `md-editor--compact` for a comment field. */
  readonly compact?: boolean;
  readonly testId: string;
  readonly apiRef?: RefObject<MarkdownEditorApi | null>;
}

const NO_IMAGES: Readonly<Record<string, string>> = {};

export function MarkdownEditor(props: MarkdownEditorProps) {
  const {
    id,
    value,
    disabled = false,
    images = NO_IMAGES,
    describedBy,
    autoFocus = false,
    compact = false,
    testId,
    apiRef,
  } = props;
  const host = useRef<HTMLDivElement>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  const editor = useRef<EditorHandle | null>(null);
  const [ready, setReady] = useState(false);
  // The host stays `hidden` until the render after `setReady`, and a hidden editor does not take
  // the focus: in a dialog it stayed on the first control `showModal()` picked (#1598).
  const focusOnReady = useRef(false);
  // The newest callbacks, so the editor made once never calls stale ones.
  const latest = useRef(props);
  useLayoutEffect(() => {
    latest.current = props;
  });

  useEffect(() => {
    let gone = false;
    loadEditor().then(
      ({ createEditor }) => {
        const node = host.current;
        if (gone || node === null) return;
        const focused = document.activeElement === area.current;
        const p = latest.current;
        const attributes: Record<string, string> = {
          id: `${p.id}-editor`,
          "aria-labelledby": p.labelledBy,
          "data-testid": p.testId,
        };
        if (p.describedBy !== undefined) attributes["aria-describedby"] = p.describedBy;
        editor.current = createEditor(node, {
          value: latest.current.value,
          onChange: (next) => {
            latest.current.onChange(next);
          },
          onSubmit: () => latest.current.onSubmit?.(),
          onFiles: (files) => latest.current.onFiles?.(files),
          images: latest.current.images ?? NO_IMAGES,
          attributes,
          disabled: latest.current.disabled ?? false,
          ...(latest.current.placeholder === undefined
            ? {}
            : { placeholder: latest.current.placeholder }),
          checkboxLabel: t("newTask.editorCheckbox"),
        });
        focusOnReady.current = focused || p.autoFocus === true;
        setReady(true);
      },
      () => undefined,
    );
    return () => {
      gone = true;
      editor.current?.destroy();
      editor.current = null;
    };
    // Made once per field; value, images and disabled follow below.
  }, []);

  useEffect(() => {
    if (!ready || !focusOnReady.current) return;
    focusOnReady.current = false;
    editor.current?.focus();
  }, [ready]);

  useEffect(() => {
    editor.current?.setValue(value);
  }, [value, ready]);
  useEffect(() => {
    editor.current?.setImages(images);
  }, [images, ready]);
  useEffect(() => {
    editor.current?.setDisabled(disabled);
  }, [disabled, ready]);
  // The placeholder follows the field's purpose, e.g. the new-task dialog's task and bug forms.
  const placeholder = props.placeholder;
  useEffect(() => {
    editor.current?.setPlaceholder(placeholder);
  }, [placeholder, ready]);

  useEffect(() => {
    if (apiRef === undefined) return;
    apiRef.current = {
      insertBlock: (text) => {
        if (editor.current !== null) {
          editor.current.insertBlock(text);
          return;
        }
        const node = area.current;
        const from = node?.selectionStart ?? latest.current.value.length;
        const to = node?.selectionEnd ?? from;
        latest.current.onChange(insertBlock(latest.current.value, from, to, text).text);
      },
      focus: () => {
        if (editor.current !== null) editor.current.focus();
        else area.current?.focus();
      },
    };
    return () => {
      apiRef.current = null;
    };
  }, [apiRef]);

  return (
    <div
      className={`md-editor${compact ? " md-editor--compact" : ""}${disabled ? " md-editor--disabled" : ""}`}
    >
      <div ref={host} className="md-editor__host" hidden={!ready} />
      {!ready && (
        <textarea
          ref={area}
          id={id}
          className="input md-editor__fallback"
          rows={compact ? 4 : 6}
          value={value}
          disabled={disabled}
          autoFocus={autoFocus}
          aria-describedby={describedBy}
          placeholder={props.placeholder}
          onChange={(event) => {
            props.onChange(event.target.value);
          }}
          onPaste={(event) => {
            const files = filesOf(event.clipboardData);
            const onFiles = props.onFiles;
            if (files.length === 0 || onFiles === undefined) return;
            event.preventDefault();
            void taken(files).then(onFiles);
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {
              event.preventDefault();
              props.onSubmit?.();
            }
          }}
          data-testid={testId}
        />
      )}
    </div>
  );
}
