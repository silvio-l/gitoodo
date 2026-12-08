import { useEffect, useRef, useState, type DragEvent, type RefObject } from "react";
import { feedbackAttachFile, feedbackAttachImage, subscribe } from "../../core/api";
import { formatBytes, t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { AnnotateDialog, type Annotated } from "../../ui/annotate/AnnotateDialog";
import { captureName, captureScreenshot, useCaptureSupported } from "../../ui/annotate/capture";
import {
  addScreenshot,
  MAX_SCREENSHOTS,
  MAX_SOURCE_BYTES,
  parseAttached,
  previewSource,
  replaceScreenshot,
  screenshotBytes,
  screenshotRoom,
  type Screenshot,
  type ScreenshotProblem,
} from "./model";

const PROBLEMS = {
  format: "feedback.screenshotsFormat",
  damaged: "feedback.screenshotsDamaged",
  too_large: "feedback.screenshotsTooLarge",
  too_many: "feedback.screenshotsTooMany",
} as const satisfies Readonly<Record<ScreenshotProblem, MessageKey>>;

const ACCEPT = "image/png,image/jpeg";

/** Reads a picked or pasted file as standard Base64 (without the `data:` prefix). */
function readBase64(file: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const url = typeof reader.result === "string" ? reader.result : "";
      resolve(url.slice(url.indexOf(",") + 1));
    };
    reader.onerror = () => {
      reject(new Error("read failed"));
    };
    reader.readAsDataURL(file);
  });
}

/**
 * One image to take: a file the webview holds (picker, paste), a path the shell got (drop) or a
 * PNG the app made itself (a capture, a marked-up picture; Base64).
 */
type Source = { readonly file: File } | { readonly path: string } | { readonly data: string };

/** A picture open in the annotation editor (#1857): a held screenshot or a new capture. */
interface Marking {
  /** The screenshot's place in the list, `null` for a capture not attached yet. */
  readonly index: number | null;
  readonly name: string;
  readonly data: string;
  readonly source: string;
}

async function clean(source: Source): Promise<unknown> {
  if ("path" in source) return feedbackAttachFile(source.path);
  if ("data" in source) return feedbackAttachImage(source.data);
  if (source.file.size > MAX_SOURCE_BYTES) return { kind: "invalid", reason: "too_large" };
  return feedbackAttachImage(await readBase64(source.file));
}

/** Image files of a paste; empty when the clipboard holds text as well (a text paste stays one). */
function pastedImages(event: ClipboardEvent): readonly File[] {
  const data = event.clipboardData;
  if (data === null || data.types.includes("text/plain")) return [];
  return Array.from(data.files).filter((file) => file.type.startsWith("image/"));
}

/**
 * Screenshots (#207), the first slot below the text: nothing is attached until the user picks,
 * drops or pastes an image. Every image goes through the core first, which removes its metadata;
 * the preview then shows the cleaned image, exactly what is sent. Limits (4 images, 4 MB
 * together) are checked as each image comes in, with a message that names the reason.
 */
export function Screenshots({
  id,
  shots,
  onChange,
  locked,
  pasteTarget,
}: {
  readonly id: string;
  readonly shots: readonly Screenshot[];
  readonly onChange: (shots: readonly Screenshot[]) => void;
  /** While a message is on its way its screenshots stay as sent. */
  readonly locked: boolean;
  /** The element whose pastes may carry an image (the dialog). */
  readonly pasteTarget: RefObject<HTMLElement | null>;
}) {
  const input = useRef<HTMLInputElement>(null);
  const addButton = useRef<HTMLButtonElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const count = useRef<HTMLParagraphElement>(null);
  const alert = useRef<HTMLParagraphElement>(null);
  const [problem, setProblem] = useState<ScreenshotProblem | null>(null);
  const [dragging, setDragging] = useState(false);
  const canCapture = useCaptureSupported();
  const [capturing, setCapturing] = useState(false);
  const [captureFailed, setCaptureFailed] = useState(false);
  const [marking, setMarking] = useState<Marking | null>(null);
  // The list as last handed out, so images taken one after another see each other.
  const current = useRef(shots);
  const change = useRef(onChange);
  const lockedRef = useRef(locked);
  useEffect(() => {
    current.current = shots;
    change.current = onChange;
    lockedRef.current = locked;
  }, [shots, onChange, locked]);

  const take = useRef(async (sources: readonly Source[]) => {
    if (lockedRef.current || sources.length === 0) return;
    let found: ScreenshotProblem | null = null;
    for (const source of sources) {
      if (current.current.length >= MAX_SCREENSHOTS) {
        found = "too_many";
        break;
      }
      let raw: unknown;
      try {
        raw = await clean(source);
      } catch {
        raw = null;
      }
      const attached = parseAttached(raw);
      if (attached.kind === "invalid") {
        found = attached.problem;
        continue;
      }
      const next = addScreenshot(current.current, attached.shot);
      if (next.problem !== null) {
        found = next.problem;
        continue;
      }
      current.current = next.shots;
      change.current(next.shots);
    }
    setProblem(found);
    // The dialog body scrolls: what just came in (a preview or the reason it did not) is shown.
    requestAnimationFrame(() => {
      const target = alert.current ?? (count.current?.hidden === false ? count.current : null);
      target?.scrollIntoView({ block: "nearest" });
    });
  });

  // Drops reach the shell, not the page (desktop webviews): it names the files' paths. While the
  // dialog is open a drop anywhere on the window is meant for it.
  useEffect(() => {
    const offEnter = subscribe("tauri://drag-enter", () => {
      if (!lockedRef.current) setDragging(true);
    });
    const offLeave = subscribe("tauri://drag-leave", () => {
      setDragging(false);
    });
    const offDrop = subscribe("tauri://drag-drop", (drop) => {
      setDragging(false);
      void take.current(drop.paths.map((path) => ({ path })));
    });
    return () => {
      offEnter();
      offLeave();
      offDrop();
    };
  }, []);

  // A paste with an image (and no text) anywhere in the dialog attaches it.
  useEffect(() => {
    const node = pasteTarget.current;
    if (node === null) return;
    const paste = (event: ClipboardEvent) => {
      const images = pastedImages(event);
      if (images.length === 0) return;
      event.preventDefault();
      void take.current(images.map((file) => ({ file })));
    };
    node.addEventListener("paste", paste);
    return () => {
      node.removeEventListener("paste", paste);
    };
  }, [pasteTarget]);

  const capture = () => {
    if (locked || capturing) return;
    setCapturing(true);
    setCaptureFailed(false);
    void captureScreenshot().then((result) => {
      setCapturing(false);
      if (result.kind === "ok") {
        setMarking({
          index: null,
          name: captureName(new Date()),
          data: result.data,
          source: `data:image/png;base64,${result.data}`,
        });
      } else if (result.kind === "failed") {
        setCaptureFailed(true);
      }
    });
  };

  // The marked-up picture goes through the core like any other, which cleans it again.
  const applyMarking = (result: Annotated | null) => {
    const open = marking;
    setMarking(null);
    if (open === null || lockedRef.current) return;
    const index = open.index;
    if (index === null) {
      void take.current([{ data: result?.data ?? open.data }]);
      return;
    }
    if (result === null) return;
    void (async () => {
      let raw: unknown;
      try {
        raw = await feedbackAttachImage(result.data);
      } catch {
        raw = null;
      }
      const attached = parseAttached(raw);
      if (attached.kind === "invalid") {
        setProblem(attached.problem);
        return;
      }
      const next = replaceScreenshot(current.current, index, attached.shot);
      setProblem(next.problem);
      if (next.problem !== null) return;
      current.current = next.shots;
      change.current(next.shots);
    })();
  };

  const remove = (index: number) => {
    const next = shots.filter((_, i) => i !== index);
    onChange(next);
    setProblem(null);
    // Focus goes to the screenshot now in this place, else the one before, else "Add".
    requestAnimationFrame(() => {
      const buttons = list.current?.querySelectorAll<HTMLButtonElement>("button") ?? [];
      const target = buttons[Math.min(index, buttons.length - 1)] ?? addButton.current;
      target?.focus();
    });
  };

  // In the browser demo the page itself gets the drop.
  const onDrop = (event: DragEvent) => {
    if (event.dataTransfer.files.length === 0) return;
    event.preventDefault();
    setDragging(false);
    void take.current(Array.from(event.dataTransfer.files).map((file) => ({ file })));
  };

  const full = screenshotRoom(shots) === 0;
  return (
    <fieldset
      className="feedback__group feedback__shots"
      aria-describedby={`${id}-hint`}
      data-testid="feedback-screenshots"
    >
      <legend className="feedback__label">{t("feedback.screenshots")}</legend>
      <p className="feedback__hint feedback__shots-hint" id={`${id}-hint`}>
        {t("feedback.screenshotsHint")}
      </p>
      <div
        className="feedback__drop"
        data-dragging={dragging}
        onDragOver={(event) => {
          if (event.dataTransfer.types.includes("Files")) {
            event.preventDefault();
            setDragging(true);
          }
        }}
        onDragLeave={() => {
          setDragging(false);
        }}
        onDrop={onDrop}
        data-testid="feedback-screenshots-drop"
      >
        <Button
          ref={addButton}
          variant="secondary"
          className="feedback__shots-add"
          disabled={locked || full}
          aria-describedby={`${id}-drop ${id}-count`}
          onClick={() => {
            input.current?.click();
          }}
          data-testid="feedback-screenshots-add"
        >
          <Icon name="plus" />
          {t("feedback.screenshotsAdd")}
        </Button>
        {canCapture && (
          <Button
            variant="secondary"
            className="feedback__shots-add"
            disabled={locked || full || capturing}
            title={t("annotate.captureHint")}
            onClick={capture}
            data-testid="feedback-screenshots-capture"
          >
            <Icon name="camera" />
            {t("annotate.capture")}
          </Button>
        )}
        <p className="feedback__hint" id={`${id}-drop`}>
          {dragging ? t("feedback.screenshotsDropHere") : t("feedback.screenshotsDrop")}
        </p>
        <input
          ref={input}
          type="file"
          accept={ACCEPT}
          multiple
          hidden
          tabIndex={-1}
          onChange={(event) => {
            const files = Array.from(event.target.files ?? []);
            // Cleared at once, so the same file can be picked again after removing it.
            event.target.value = "";
            void take.current(files.map((file) => ({ file })));
          }}
          data-testid="feedback-screenshots-input"
        />
      </div>
      {shots.length > 0 && (
        <ul
          ref={list}
          className="feedback__shots-list"
          aria-label={t("feedback.screenshotsList")}
          data-testid="feedback-screenshots-list"
        >
          {shots.map((shot, index) => {
            const n = String(index + 1);
            const size = formatBytes(shot.size);
            return (
              <li
                key={shot.key}
                className="feedback__shot"
                data-testid={`feedback-screenshot-${n}`}
              >
                <img
                  className="feedback__shot-image"
                  src={previewSource(shot.attachment)}
                  alt={t("feedback.screenshotLabel", { n, size })}
                  title={t("feedback.screenshotLabel", { n, size })}
                  draggable={false}
                />
                <button
                  type="button"
                  className="feedback__shot-mark"
                  aria-label={t("annotate.edit", { name: shot.attachment.name })}
                  title={t("annotate.edit", { name: shot.attachment.name })}
                  disabled={locked}
                  onClick={() => {
                    setMarking({
                      index,
                      name: shot.attachment.name,
                      data: shot.attachment.data,
                      source: previewSource(shot.attachment),
                    });
                  }}
                  data-testid={`feedback-screenshot-mark-${n}`}
                >
                  <Icon name="pencil" />
                </button>
                <button
                  type="button"
                  className="feedback__shot-remove"
                  aria-label={t("feedback.screenshotRemove", { n })}
                  title={t("feedback.screenshotRemove", { n })}
                  disabled={locked}
                  onClick={() => {
                    remove(index);
                  }}
                  data-testid={`feedback-screenshot-remove-${n}`}
                >
                  <Icon name="close" />
                </button>
              </li>
            );
          })}
        </ul>
      )}
      <p
        ref={count}
        className="feedback__hint"
        id={`${id}-count`}
        aria-live="polite"
        hidden={shots.length === 0}
        data-testid="feedback-screenshots-count"
      >
        {t("feedback.screenshotsCount", {
          count: String(shots.length),
          size: formatBytes(screenshotBytes(shots)),
        })}
      </p>
      {captureFailed && (
        <p
          className="feedback__invalid"
          role="alert"
          data-testid="feedback-screenshots-capture-failed"
        >
          {t("annotate.captureFailed")}
        </p>
      )}
      {marking !== null && (
        <AnnotateDialog
          source={marking.source}
          name={marking.name}
          onApply={applyMarking}
          onCancel={() => {
            setMarking(null);
          }}
          testId="feedback-annotate"
        />
      )}
      {problem !== null && (
        <p
          ref={alert}
          className="feedback__invalid"
          role="alert"
          data-testid="feedback-screenshots-problem"
        >
          {t(PROBLEMS[problem])}
        </p>
      )}
    </fieldset>
  );
}
