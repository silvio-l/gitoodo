// Files that come into a form by paste, by a drop from the desktop (the shell names their paths,
// #1838) or by a page drop (the browser): one way in for a new task (#1459, #1674) and an answer
// (#2196), so the limits and messages are the same everywhere. The form picks with its button
// itself and hands every file to `onFiles`.

import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type DragEvent,
  type RefObject,
} from "react";
import { droppedFileRead, droppedFiles, subscribe } from "../../core/api";
import {
  carriesFiles,
  fromDropped,
  fromFile,
  shellDrag,
  shellScale,
  type IncomingFile,
  type ShellDrag,
} from "../../views/overview/taskDrop";
import { filesOf, isPasteKey, isTextEntry, taken } from "../markdown/pastedFiles";

const MAC = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

export interface FileIntake {
  /** Whether a drag with files is over the form now. */
  readonly dragging: boolean;
  readonly setDragging: (dragging: boolean) => void;
  /** Spread on the form's element: page drags and drops in the browser. */
  readonly dropProps: {
    readonly onDragEnter: (event: DragEvent) => void;
    readonly onDragOver: (event: DragEvent) => void;
    readonly onDragLeave: (event: DragEvent) => void;
    readonly onDrop: (event: DragEvent) => void;
  };
}

/**
 * The files of a paste with files, unless it also carries text and no real files: an office app
 * copies a picture of the selection along with its text, and a paste into a text field then means
 * the text. Screenshots and copied files come without text or as files.
 */
export function pastedFilesOf(
  data: Pick<DataTransfer, "files" | "items" | "getData"> | null,
  intoText: boolean,
): File[] {
  if (data === null) return [];
  if (intoText && data.files.length === 0 && data.getData("text/plain").trim() !== "") return [];
  return filesOf(data as DataTransfer);
}

/**
 * Wires paste, shell drops and page drops to `onFiles` while `takes()` holds. `target` is the
 * element a drop must land on. `below` marks a form that is not a modal itself: it leaves pastes
 * and drops to a modal open above it. `pasteField` takes the focus on Cmd/Ctrl+V when no text
 * field has it, since the webviews paste only into a field.
 */
export function useFileIntake({
  target,
  takes,
  onFiles,
  pasteField,
  below = false,
}: {
  readonly target: RefObject<HTMLElement | null>;
  readonly takes: () => boolean;
  readonly onFiles: (files: readonly IncomingFile[]) => void;
  readonly pasteField?: () => void;
  readonly below?: boolean;
}): FileIntake {
  const [dragging, setDragging] = useState(false);
  const latest = useRef({ takes, onFiles, pasteField, below });
  useLayoutEffect(() => {
    latest.current = { takes, onFiles, pasteField, below };
  });
  // A modal above a form that is no modal itself gets the paste and the drop.
  const open = () =>
    latest.current.takes() && !(latest.current.below && document.querySelector(":modal") !== null);

  useEffect(() => {
    const onPaste = (event: ClipboardEvent) => {
      if (event.defaultPrevented || !open()) return;
      const node = target.current;
      // A form below others takes only pastes inside it.
      if (latest.current.below && !(event.target instanceof Node && node?.contains(event.target)))
        return;
      const files = pastedFilesOf(event.clipboardData, isTextEntry(document.activeElement));
      if (files.length === 0) return;
      event.preventDefault();
      void taken(files).then((list) => {
        latest.current.onFiles(list.map(fromFile));
      });
    };
    const onKey = (event: KeyboardEvent) => {
      const field = latest.current.pasteField;
      if (field === undefined || !open()) return;
      if (!isPasteKey(event, MAC) || isTextEntry(document.activeElement)) return;
      // A form below others takes the paste only while the focus is in it or nowhere.
      const active = document.activeElement;
      if (
        latest.current.below &&
        !(active === null || active === document.body || target.current?.contains(active) === true)
      )
        return;
      field();
    };
    // A file dropped beside the form opens nowhere: the page would show it in place of the app.
    const onStray = (event: globalThis.DragEvent) => {
      const data = event.dataTransfer;
      if (data === null || event.defaultPrevented || !carriesFiles([...data.types])) return;
      event.preventDefault();
      data.dropEffect = "none";
    };
    document.addEventListener("paste", onPaste);
    document.addEventListener("keydown", onKey, true);
    document.addEventListener("dragover", onStray);
    document.addEventListener("drop", onStray);
    return () => {
      document.removeEventListener("paste", onPaste);
      document.removeEventListener("keydown", onKey, true);
      document.removeEventListener("dragover", onStray);
      document.removeEventListener("drop", onStray);
    };
  }, [target]);

  // Files dropped from the desktop: a drag over the form shows the drop target; a drop on it
  // takes the files through the core, which reads only dropped paths.
  useEffect(() => {
    const on = (event: ShellDrag) => {
      const node = target.current;
      const rect = node !== null && open() ? node.getBoundingClientRect() : null;
      const next = shellDrag(event, rect, shellScale(navigator.platform, window.devicePixelRatio));
      setDragging(next.dragging);
      if (next.paths.length === 0) return;
      const paths = next.paths;
      droppedFiles(paths).then(
        (found) => {
          latest.current.onFiles(
            found.map((file, i) => fromDropped(paths[i] ?? "", file, droppedFileRead)),
          );
        },
        () => undefined,
      );
    };
    const offs = [
      subscribe("tauri://drag-enter", (drag) => {
        on({ kind: "enter", position: drag.position });
      }),
      subscribe("tauri://drag-over", (drag) => {
        on({ kind: "over", position: drag.position });
      }),
      subscribe("tauri://drag-leave", () => {
        on({ kind: "leave" });
      }),
      subscribe("tauri://drag-drop", (drop) => {
        on({ kind: "drop", position: drop.position, paths: drop.paths });
      }),
    ];
    return () => {
      for (const off of offs) off();
    };
  }, [target]);

  // Page drops (the browser): anywhere on the form counts, beside it does not.
  const inside = (event: DragEvent) => {
    const node = target.current;
    if (node === null) return false;
    const drag: ShellDrag = { kind: "over", position: { x: event.clientX, y: event.clientY } };
    return shellDrag(drag, node.getBoundingClientRect(), 1).dragging;
  };
  const onDrag = (event: DragEvent) => {
    if (!open() || !carriesFiles([...event.dataTransfer.types])) return;
    event.preventDefault();
    if (event.type === "dragleave") {
      // Leaving a child for another one inside the form is no leave.
      const to = event.relatedTarget;
      if (!(to instanceof Node && target.current?.contains(to) === true)) setDragging(false);
      return;
    }
    const over = inside(event);
    event.dataTransfer.dropEffect = over ? "copy" : "none";
    setDragging(over);
  };
  const onDrop = (event: DragEvent) => {
    setDragging(false);
    // A field that takes drops itself (the editor) took it already, at the drop point.
    if (!open() || event.defaultPrevented) return;
    const files = [...event.dataTransfer.files];
    if (files.length === 0) return;
    event.preventDefault();
    if (inside(event)) latest.current.onFiles(files.map(fromFile));
  };

  return {
    dragging,
    setDragging,
    dropProps: { onDragEnter: onDrag, onDragOver: onDrag, onDragLeave: onDrag, onDrop },
  };
}
