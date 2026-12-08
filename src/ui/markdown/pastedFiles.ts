// Files from a paste or a drop. The macOS web view leaves `files` empty for an image copied to
// the clipboard (a screenshot, an image copied in an app); it comes only as a file item, often
// as TIFF. Same way as the terminal paste (`clipboardImage`).

/** Image types the field takes as they are; any other image is drawn again as PNG. */
const KEPT = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);

/** The files of `data`, read while the event runs (the items empty afterwards). */
export function filesOf(data: DataTransfer | null): File[] {
  if (data === null) return [];
  const files = [...data.files];
  if (files.length > 0) return files;
  return Array.from(data.items)
    .filter((item) => item.kind === "file")
    .map((item) => item.getAsFile())
    .filter((file): file is File => file !== null);
}

/** `file`, or a PNG of it when it is an image the field does not take (TIFF from the clipboard). */
export async function asTaken(file: File): Promise<File> {
  if (!file.type.startsWith("image/") || KEPT.has(file.type)) return file;
  try {
    const bitmap = await createImageBitmap(file);
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
    bitmap.close();
    const png = await canvas.convertToBlob({ type: "image/png" });
    const stem = file.name.replace(/\.[^.]*$/, "") || "image";
    return new File([png], `${stem}.png`, { type: "image/png" });
  } catch {
    // Not drawable: the field refuses it with its type.
    return file;
  }
}

/** All of `files` as the field takes them. */
export function taken(files: readonly File[]): Promise<File[]> {
  return Promise.all(files.map(asTaken));
}

/** Input types that take no text. */
const NO_TEXT = new Set([
  "button",
  "checkbox",
  "color",
  "file",
  "radio",
  "range",
  "reset",
  "submit",
]);

/** `element` takes typed or pasted text (an input, a text area, an editable region). */
export function isTextEntry(
  element:
    | (Pick<Element, "tagName"> & { readonly type?: string; readonly isContentEditable?: boolean })
    | null,
): boolean {
  if (element === null) return false;
  const tag = element.tagName.toLowerCase();
  if (tag === "textarea") return true;
  if (tag === "input") return !NO_TEXT.has((element.type ?? "text").toLowerCase());
  return element.isContentEditable === true;
}

/** Cmd+V on macOS, Ctrl+V elsewhere, without other modifiers. */
export function isPasteKey(
  event: Pick<KeyboardEvent, "key" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">,
  mac: boolean,
): boolean {
  const mod = mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
  return mod && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "v";
}
