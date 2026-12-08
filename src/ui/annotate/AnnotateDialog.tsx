// The annotation editor (#1857): a modal over the dialog that holds the picture (new task,
// feedback). Marks are drawn at the picture's own resolution; "Apply" hands back a PNG (or
// `null` when nothing was marked), "Cancel" and Escape drop the edit.

import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
} from "react";
import { t, type MessageKey } from "../../i18n";
import { Button } from "../Button";
import { Icon, type IconName } from "../Icon";
import { showLayerWithOpener } from "../modalDialog";
import {
  addShape,
  clampRect,
  clearCrop,
  COLORS,
  EMPTY_HISTORY,
  edited,
  fontSize,
  historyKey,
  largeEnough,
  longEnough,
  nextCounter,
  PAINT,
  rectBetween,
  redo,
  setCrop,
  TOOL_KEYS,
  TOOLS,
  toolForKey,
  undo,
  type History,
  type MarkColor,
  type Point,
  type Shape,
  type Tool,
} from "./model";
import { drawCrop, drawMarks, exportPng } from "./render";
import "./AnnotateDialog.css";

const MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);
const MOD = MAC ? "⌘" : "Ctrl+";

const TOOL_TEXT: Readonly<Record<Tool, MessageKey>> = {
  arrow: "annotate.toolArrow",
  rect: "annotate.toolRect",
  marker: "annotate.toolMarker",
  text: "annotate.toolText",
  counter: "annotate.toolCounter",
  conceal: "annotate.toolConceal",
  crop: "annotate.toolCrop",
};

const TOOL_ICON: Readonly<Record<Tool, IconName>> = {
  arrow: "markArrow",
  rect: "markRect",
  marker: "markMarker",
  text: "markText",
  counter: "markCounter",
  conceal: "markConceal",
  crop: "markCrop",
};

const COLOR_TEXT: Readonly<Record<MarkColor, MessageKey>> = {
  red: "annotate.colorRed",
  orange: "annotate.colorOrange",
  green: "annotate.colorGreen",
  blue: "annotate.colorBlue",
  black: "annotate.colorBlack",
};

/** The edited picture: PNG as Base64 without prefix, and its size in bytes. */
export interface Annotated {
  readonly data: string;
  readonly size: number;
}

/** A drag in progress: where it started and where the pointer is now. */
interface Drag {
  readonly from: Point;
  readonly to: Point;
}

/** Text being typed at a point of the picture. */
interface Typing {
  readonly at: Point;
  readonly value: string;
}

function shapeFor(tool: Tool, from: Point, to: Point, color: MarkColor): Shape | null {
  switch (tool) {
    case "arrow":
      return { kind: "arrow", from, to, color };
    case "rect":
      return { kind: "rect", rect: rectBetween(from, to), color };
    case "marker":
      return { kind: "marker", rect: rectBetween(from, to), color };
    case "conceal":
      return { kind: "conceal", rect: rectBetween(from, to) };
    default:
      return null;
  }
}

function usable(shape: Shape): boolean {
  if (shape.kind === "arrow") return longEnough(shape.from, shape.to);
  if (shape.kind === "rect" || shape.kind === "marker" || shape.kind === "conceal") {
    return largeEnough(shape.rect);
  }
  return true;
}

export function AnnotateDialog({
  source,
  name,
  onApply,
  onCancel,
  testId = "annotate",
}: {
  /** The picture as a `data:` URL. */
  readonly source: string;
  /** File name, for the title. */
  readonly name: string;
  /** The marked picture; `null` when nothing was marked (the picture stays as it is). */
  readonly onApply: (result: Annotated | null) => void;
  readonly onCancel: () => void;
  readonly testId?: string;
}) {
  const ids = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const textField = useRef<HTMLTextAreaElement>(null);
  const [image, setImage] = useState<HTMLImageElement | null>(null);
  const [failed, setFailed] = useState<"open" | "save" | null>(null);
  const [tool, setTool] = useState<Tool>("arrow");
  const [color, setColor] = useState<MarkColor>("red");
  const [history, setHistory] = useState<History>(EMPTY_HISTORY);
  const [drag, setDrag] = useState<Drag | null>(null);
  const [typing, setTyping] = useState<Typing | null>(null);
  const [saving, setSaving] = useState(false);
  // CSS pixels per image pixel, for placing the text field over the picture.
  const [scale, setScale] = useState(1);
  const done = useRef({ onApply, onCancel });
  useLayoutEffect(() => {
    done.current = { onApply, onCancel };
  });

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showLayerWithOpener(node);
  }, []);

  useEffect(() => {
    let live = true;
    const img = new Image();
    img.onload = () => {
      if (live) setImage(img);
    };
    img.onerror = () => {
      if (live) setFailed("open");
    };
    img.src = source;
    return () => {
      live = false;
    };
  }, [source]);

  const w = image?.naturalWidth ?? 0;
  const h = image?.naturalHeight ?? 0;
  const marks = history.present;

  // Draws the picture, the marks and the shape being dragged; the crop is shown, not applied.
  useEffect(() => {
    const node = canvas.current;
    if (node === null || image === null) return;
    if (node.width !== w) node.width = w;
    if (node.height !== h) node.height = h;
    const ctx = node.getContext("2d", { willReadFrequently: true });
    if (ctx === null) return;
    const cropping = drag !== null && tool === "crop";
    const draft = drag === null || cropping ? null : shapeFor(tool, drag.from, drag.to, color);
    drawMarks(ctx, image, marks, w, h, draft);
    const crop = cropping ? clampRect(rectBetween(drag.from, drag.to), w, h) : marks.crop;
    if (crop !== null) drawCrop(ctx, crop, w, h);
  }, [image, marks, drag, tool, color, w, h]);

  useEffect(() => {
    const node = canvas.current;
    if (node === null || w === 0) return;
    const measure = () => {
      const width = node.getBoundingClientRect().width;
      if (width > 0) setScale(width / w);
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => {
      observer.disconnect();
    };
  }, [w]);

  // A new text field takes the keyboard at once.
  const typingOpen = typing !== null;
  useEffect(() => {
    if (typingOpen) textField.current?.focus();
  }, [typingOpen]);

  const cancel = () => {
    done.current.onCancel();
  };

  const toImage = (event: PointerEvent): Point => {
    const node = canvas.current;
    if (node === null) return { x: 0, y: 0 };
    const rect = node.getBoundingClientRect();
    const x = ((event.clientX - rect.left) / rect.width) * w;
    const y = ((event.clientY - rect.top) / rect.height) * h;
    return { x: Math.max(0, Math.min(w, x)), y: Math.max(0, Math.min(h, y)) };
  };

  const commitText = (current: Typing | null = typing) => {
    setTyping(null);
    if (current === null) return;
    const text = current.value.replace(/\s+$/, "");
    if (text.trim() === "") return;
    setHistory((hist) => addShape(hist, { kind: "text", at: current.at, text, color }));
  };

  const onPointerDown = (event: PointerEvent<HTMLCanvasElement>) => {
    if (image === null || event.button !== 0 || saving) return;
    event.preventDefault();
    const at = toImage(event);
    if (typing !== null) {
      commitText();
      if (tool === "text") return;
    }
    if (tool === "text") {
      setTyping({ at, value: "" });
      return;
    }
    if (tool === "counter") {
      setHistory((hist) =>
        addShape(hist, { kind: "counter", at, n: nextCounter(hist.present.shapes), color }),
      );
      return;
    }
    event.currentTarget.setPointerCapture(event.pointerId);
    setDrag({ from: at, to: at });
  };

  const onPointerMove = (event: PointerEvent<HTMLCanvasElement>) => {
    if (drag === null) return;
    setDrag({ from: drag.from, to: toImage(event) });
  };

  const onPointerUp = (event: PointerEvent<HTMLCanvasElement>) => {
    if (drag === null) return;
    const to = toImage(event);
    setDrag(null);
    if (tool === "crop") {
      setHistory((hist) => setCrop(hist, clampRect(rectBetween(drag.from, to), w, h)));
      return;
    }
    const shape = shapeFor(tool, drag.from, to, color);
    if (shape !== null && usable(shape)) setHistory((hist) => addShape(hist, shape));
  };

  const apply = () => {
    if (image === null || saving) return;
    const current = typing;
    let marksNow = history.present;
    if (current !== null && current.value.trim() !== "") {
      const text = current.value.replace(/\s+$/, "");
      marksNow = addShape(history, { kind: "text", at: current.at, text, color }).present;
    }
    if (!edited(marksNow)) {
      done.current.onApply(null);
      return;
    }
    setSaving(true);
    exportPng(image, marksNow, w, h).then(
      (result) => {
        done.current.onApply(result);
      },
      () => {
        setSaving(false);
        setFailed("save");
      },
    );
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    // Nothing here reaches the dialog below (it closes on Escape) or the app's single keys.
    event.stopPropagation();
    if (event.key === "Escape") {
      event.preventDefault();
      if (typing !== null) {
        setTyping(null);
        return;
      }
      cancel();
      return;
    }
    if (event.target === textField.current) return;
    const step = historyKey(event, MAC);
    if (step !== null) {
      event.preventDefault();
      setHistory((hist) => (step === "undo" ? undo(hist) : redo(hist)));
      return;
    }
    const target = event.target as HTMLElement;
    if (target.tagName === "BUTTON" && (event.key === "Enter" || event.key === " ")) return;
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      apply();
      return;
    }
    const picked = toolForKey(event);
    if (picked !== null) {
      event.preventDefault();
      setTool(picked);
    }
  };

  const textSize = fontSize(w, h) * scale;
  // A layer over the dialog that opened it, not a second modal: WebKit leaves the whole page out
  // of the accessibility tree while two modal dialogs are open.
  return (
    <div className="dialog-layer" data-testid={`${testId}-layer`}>
      <dialog
        ref={dialog}
        className="annotate"
        aria-labelledby={`${ids}-title`}
        aria-describedby={`${ids}-hint`}
        aria-busy={saving}
        onCancel={(event) => {
          event.preventDefault();
        }}
        onKeyDown={onKeyDown}
        data-testid={`${testId}-dialog`}
      >
        <header className="annotate__head" data-testid={`${testId}-head`}>
          <h2 className="annotate__title" id={`${ids}-title`}>
            {t("annotate.title")}
          </h2>
          <bdi className="annotate__name">{name}</bdi>
        </header>
        <div className="annotate__bar">
          <div
            className="annotate__group"
            role="toolbar"
            aria-label={t("annotate.tools")}
            data-testid={`${testId}-tools`}
          >
            {TOOLS.map((item) => {
              const label = t(TOOL_TEXT[item]);
              const key = TOOL_KEYS[item].toUpperCase();
              return (
                <button
                  key={item}
                  type="button"
                  className="annotate__tool"
                  aria-pressed={tool === item}
                  aria-label={label}
                  aria-keyshortcuts={key}
                  title={`${label} (${key})`}
                  onClick={() => {
                    commitText();
                    setTool(item);
                  }}
                  data-testid={`${testId}-tool-${item}`}
                >
                  <Icon name={TOOL_ICON[item]} />
                </button>
              );
            })}
          </div>
          <div
            className="annotate__group"
            role="radiogroup"
            aria-label={t("annotate.color")}
            data-testid={`${testId}-colors`}
          >
            {COLORS.map((item) => (
              <button
                key={item}
                type="button"
                role="radio"
                className="annotate__color"
                aria-checked={color === item}
                aria-label={t(COLOR_TEXT[item])}
                title={t(COLOR_TEXT[item])}
                onClick={() => {
                  setColor(item);
                }}
                data-testid={`${testId}-color-${item}`}
              >
                <span className="annotate__swatch" style={{ background: PAINT[item] }} />
              </button>
            ))}
          </div>
          <div className="annotate__group">
            <button
              type="button"
              className="annotate__tool"
              disabled={history.past.length === 0}
              aria-label={t("annotate.undo")}
              title={`${t("annotate.undo")} (${MOD}Z)`}
              onClick={() => {
                setHistory(undo);
              }}
              data-testid={`${testId}-undo`}
            >
              <Icon name="undo" />
            </button>
            <button
              type="button"
              className="annotate__tool"
              disabled={history.future.length === 0}
              aria-label={t("annotate.redo")}
              title={`${t("annotate.redo")} (${MAC ? "⇧⌘Z" : "Ctrl+Y"})`}
              onClick={() => {
                setHistory(redo);
              }}
              data-testid={`${testId}-redo`}
            >
              <Icon name="redo" />
            </button>
          </div>
        </div>
        <p className="annotate__hint" id={`${ids}-hint`}>
          {t("annotate.hint")}
        </p>
        <div className="annotate__stage" data-tool={tool}>
          {failed === "open" ? (
            <p className="annotate__problem" role="alert" data-testid={`${testId}-failed`}>
              {t("annotate.openFailed")}
            </p>
          ) : (
            <div
              className="annotate__frame"
              role="group"
              aria-label={t("annotate.canvas", { name })}
              data-testid={`${testId}-frame`}
            >
              <canvas
                ref={canvas}
                className="annotate__canvas"
                aria-hidden="true"
                onPointerDown={onPointerDown}
                onPointerMove={onPointerMove}
                onPointerUp={onPointerUp}
                onPointerCancel={() => {
                  setDrag(null);
                }}
                data-testid={`${testId}-canvas`}
              />
              {typing !== null && (
                <textarea
                  ref={textField}
                  className="annotate__text"
                  aria-label={t("annotate.textLabel")}
                  rows={1}
                  value={typing.value}
                  style={{
                    left: `${String(typing.at.x * scale)}px`,
                    top: `${String(typing.at.y * scale)}px`,
                    fontSize: `${String(Math.max(12, textSize))}px`,
                    color: PAINT[color],
                  }}
                  onChange={(event) => {
                    setTyping({ at: typing.at, value: event.target.value });
                  }}
                  onKeyDown={(event) => {
                    if (event.key === "Enter" && !event.shiftKey) {
                      event.preventDefault();
                      event.stopPropagation();
                      commitText();
                    }
                  }}
                  data-testid={`${testId}-text`}
                />
              )}
            </div>
          )}
        </div>
        {failed === "save" && (
          <p className="annotate__problem" role="alert" data-testid={`${testId}-save-failed`}>
            {t("annotate.saveFailed")}
          </p>
        )}
        <div className="annotate__actions">
          {marks.crop !== null && (
            <Button
              variant="secondary"
              className="annotate__uncrop"
              onClick={() => {
                setHistory(clearCrop);
              }}
              data-testid={`${testId}-uncrop`}
            >
              {t("annotate.cropReset")}
            </Button>
          )}
          <Button variant="secondary" onClick={cancel} data-testid={`${testId}-cancel`}>
            {t("annotate.cancel")}
          </Button>
          <Button
            variant="primary"
            busy={saving}
            disabled={image === null}
            onClick={apply}
            data-testid={`${testId}-apply`}
          >
            {t("annotate.apply")}
          </Button>
        </div>
      </dialog>
    </div>
  );
}
