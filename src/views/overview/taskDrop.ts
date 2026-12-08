// Files dropped on the new-task dialog (#1838). In the browser the page gets the drop with the
// files themselves; the desktop webviews hand it to the shell, which names the files' paths and
// the point of the drop (`tauri://drag-*`). Either way the dialog takes them like a picked or
// pasted file (`takeFiles`, `NewTaskDialog.addFiles`). Pure, so every rule is tested without the UI.

import type { DroppedFile } from "../../core/api";
import { dropsOn } from "../dashboard/terminalPaste";
import { NOT_A_FILE, toBase64 } from "./taskFiles";

/** A file on its way into the dialog: what `takeFiles` judges it by and how to read it. */
export interface IncomingFile {
  readonly name: string;
  readonly type: string;
  readonly size: number;
  /** The content in base64; rejects when it cannot be read. */
  readonly read: () => Promise<string>;
}

/** A picked, pasted or dropped `File` the webview holds. */
export function fromFile(file: File): IncomingFile {
  return {
    name: file.name,
    type: file.type,
    size: file.size,
    read: () => file.arrayBuffer().then((buffer) => toBase64(new Uint8Array(buffer))),
  };
}

/** A path the shell got, read through the core only when the dialog takes it. */
export function fromDropped(
  path: string,
  found: DroppedFile,
  read: (path: string) => Promise<string | null>,
): IncomingFile {
  return {
    name: found.name,
    type: found.file ? "" : NOT_A_FILE,
    size: found.size,
    read: () =>
      read(path).then((data) => {
        if (data === null) throw new Error("unreadable");
        return data;
      }),
  };
}

interface Point {
  readonly x: number;
  readonly y: number;
}
type Rect = Pick<DOMRect, "left" | "top" | "right" | "bottom">;

/** One drag event of the shell (`tauri://drag-enter`, `-over`, `-leave`, `-drop`). */
export type ShellDrag =
  | { readonly kind: "enter" | "over"; readonly position: Point }
  | { readonly kind: "leave" }
  | { readonly kind: "drop"; readonly position: Point; readonly paths: readonly string[] };

/**
 * What a shell drag means for the dialog at `rect` (`null`: not shown, or it takes no files):
 * whether the drop target shows, and the paths to take. Only a drag over the dialog counts; a
 * drop beside it takes nothing. `scale` is the factor between the shell's and CSS pixels.
 */
export function shellDrag(
  event: ShellDrag,
  rect: Rect | null,
  scale: number,
): { readonly dragging: boolean; readonly paths: readonly string[] } {
  if (event.kind === "leave" || rect === null) return { dragging: false, paths: [] };
  const inside = dropsOn(event.position, rect, scale);
  if (event.kind === "drop") return { dragging: false, paths: inside ? event.paths : [] };
  return { dragging: inside, paths: [] };
}

/** The shell reports device pixels on Windows and CSS pixels on macOS and Linux. */
export function shellScale(platform: string, devicePixelRatio: number): number {
  return platform.startsWith("Win") ? devicePixelRatio : 1;
}

/** Whether a page drag carries files (not text or a link from the page). */
export function carriesFiles(types: readonly string[]): boolean {
  return types.includes("Files");
}
