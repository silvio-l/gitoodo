// Images and files for a dialog that hands them to the AI (#2368): pasted anywhere in the open
// dialog, dropped on it (page or shell drop) or picked, with the interview's limits and texts
// (`interviewFiles`). The interview keeps its own copy because it also carries files into a task.

import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type DragEvent,
  type RefObject,
} from "react";
import { droppedFileRead, droppedFiles, subscribe } from "../../core/api";
import { formatBytes, t } from "../../i18n";
import { filesOf, taken } from "../../ui/markdown/pastedFiles";
import {
  INTERVIEW_MAX_FILES,
  INTERVIEW_MAX_IMAGE_BYTES,
  INTERVIEW_MAX_TEXT_BYTES,
  INTERVIEW_MAX_TOTAL_BYTES,
  interviewRefusalText,
  takeInterviewFiles,
} from "./interviewFiles";
import { newFileId, previewUrl, type TaskFile } from "./taskFiles";
import {
  carriesFiles,
  fromDropped,
  fromFile,
  shellDrag,
  shellScale,
  type IncomingFile,
  type ShellDrag,
} from "./taskDrop";

export interface FileIntake {
  readonly files: readonly TaskFile[];
  readonly problem: readonly string[];
  readonly dragging: boolean;
  readonly add: (incoming: readonly IncomingFile[]) => void;
  readonly remove: (file: TaskFile) => void;
  readonly onDrag: (event: DragEvent) => void;
  readonly onDrop: (event: DragEvent) => void;
}

/** Takes files while `open`; `dialog` bounds the shell drops. */
export function useFileIntake(dialog: RefObject<HTMLElement | null>, open: boolean): FileIntake {
  const [files, setFiles] = useState<readonly TaskFile[]>([]);
  const [problem, setProblem] = useState<readonly string[]>([]);
  const [dragging, setDragging] = useState(false);
  const held = useRef(files);
  useLayoutEffect(() => {
    held.current = files;
  }, [files]);

  const add = (incoming: readonly IncomingFile[]) => {
    if (incoming.length === 0) return;
    const { taken: accepted, refused } = takeInterviewFiles(incoming, held.current, new Date());
    setProblem(
      refused.map(({ name, reason }) =>
        t("newTask.fileProblem", {
          name: name || "?",
          problem: t(interviewRefusalText(reason), {
            image: formatBytes(INTERVIEW_MAX_IMAGE_BYTES),
            text: formatBytes(INTERVIEW_MAX_TEXT_BYTES),
            total: formatBytes(INTERVIEW_MAX_TOTAL_BYTES),
            max: String(INTERVIEW_MAX_FILES),
          }),
        }),
      ),
    );
    for (const { file, kind, name } of accepted) {
      file.read().then(
        (data) => {
          const entry: TaskFile = {
            id: newFileId(),
            name,
            size: file.size,
            kind,
            data,
            preview: previewUrl(kind, data),
          };
          setFiles((list) => [...list, entry]);
        },
        () => {
          setProblem((lines) => [
            ...lines,
            t("newTask.fileProblem", { name, problem: t("newTask.fileUnreadable") }),
          ]);
        },
      );
    }
  };

  // Document-wide listeners read the newest handler and state through refs.
  const incoming = useRef(add);
  const live = useRef(open);
  useLayoutEffect(() => {
    incoming.current = add;
    live.current = open;
  });
  useEffect(() => {
    const onPaste = (event: ClipboardEvent) => {
      if (event.defaultPrevented || !live.current) return;
      const pasted = filesOf(event.clipboardData);
      if (pasted.length === 0) return;
      event.preventDefault();
      void taken(pasted).then((list) => {
        incoming.current(list.map(fromFile));
      });
    };
    const onShell = (event: ShellDrag) => {
      const node = dialog.current;
      const rect = node !== null && live.current ? node.getBoundingClientRect() : null;
      const next = shellDrag(event, rect, shellScale(navigator.platform, window.devicePixelRatio));
      setDragging(next.dragging);
      if (next.paths.length === 0) return;
      const paths = next.paths;
      droppedFiles(paths).then(
        (found) => {
          incoming.current(
            found.map((file, i) => fromDropped(paths[i] ?? "", file, droppedFileRead)),
          );
        },
        () => undefined,
      );
    };
    document.addEventListener("paste", onPaste);
    const offs = [
      subscribe("tauri://drag-enter", (drag) => {
        onShell({ kind: "enter", position: drag.position });
      }),
      subscribe("tauri://drag-over", (drag) => {
        onShell({ kind: "over", position: drag.position });
      }),
      subscribe("tauri://drag-leave", () => {
        onShell({ kind: "leave" });
      }),
      subscribe("tauri://drag-drop", (drop) => {
        onShell({ kind: "drop", position: drop.position, paths: drop.paths });
      }),
    ];
    return () => {
      document.removeEventListener("paste", onPaste);
      for (const off of offs) off();
    };
  }, [dialog]);

  const onDrag = (event: DragEvent) => {
    if (!carriesFiles([...event.dataTransfer.types])) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.type === "dragleave") {
      const to = event.relatedTarget;
      if (!(to instanceof Node && dialog.current?.contains(to) === true)) setDragging(false);
      return;
    }
    event.dataTransfer.dropEffect = open ? "copy" : "none";
    setDragging(open);
  };
  const onDrop = (event: DragEvent) => {
    setDragging(false);
    if (event.defaultPrevented) return;
    const dropped = [...event.dataTransfer.files];
    if (dropped.length === 0) return;
    event.preventDefault();
    event.stopPropagation();
    if (open) add(dropped.map(fromFile));
  };

  const remove = (file: TaskFile) => {
    setFiles((list) => list.filter((f) => f.id !== file.id));
    setProblem([]);
  };

  return { files, problem, dragging, add, remove, onDrag, onDrop };
}
