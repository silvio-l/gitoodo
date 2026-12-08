// What a paste or a drop into the session terminal sends to the agent.

import type { AgentKind } from "../../core/types";

/** Whether this session's terminal input can attach an image from a pasted file path. */
export function acceptsTerminalImages(agent: AgentKind | null | undefined, own: boolean): boolean {
  // Pi takes clipboard images through its own shortcut. The ACP wrapper of OpenCode workers
  // and custom ACP workers take terminal input as text. Native OpenCode takes pasted image paths.
  return agent !== "pi" && agent !== "acp" && (agent !== "opencode" || own);
}

/**
 * Pasted text as the agent may get it: every character kept (umlauts, emoji, box drawing), tabs
 * and line breaks too, but no control characters. An escape inside the paste could end the
 * bracketed paste early (`ESC [201~`) and run the rest as keys; other terminals drop them as well.
 */
export function pasteText(text: string): string {
  // eslint-disable-next-line no-control-regex -- the control characters are what is removed
  return text.replace(/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f\x80-\x9f]/g, "");
}

/** Image types every coding agent attaches from a pasted path, with their file extension. */
const AGENT_IMAGES: Readonly<Record<string, string>> = {
  "image/png": "png",
  "image/jpeg": "jpg",
  "image/gif": "gif",
  "image/webp": "webp",
};

/** A file for the agent: its name and its bytes as base64. */
export interface PastedFile {
  readonly name: string;
  readonly data: string;
}

interface PasteTarget {
  readonly acceptsImages: boolean;
  readonly unsupportedImage: () => void;
  readonly text: (text: string) => void;
  readonly image: (items: DataTransferItemList) => void;
}

/** Give plain text priority when the clipboard carries both text and an image. */
export function pasteClipboard(event: ClipboardEvent, target: PasteTarget): void {
  const data = event.clipboardData;
  if (data === null) return;
  const text = data.getData("text/plain");
  if (text === "" && !Array.from(data.items).some((item) => item.type.startsWith("image/"))) return;
  event.preventDefault();
  event.stopPropagation();
  if (text !== "") target.text(pasteText(text));
  else if (target.acceptsImages) target.image(data.items);
  else target.unsupportedImage();
}

const IMAGE_PATH = /\.(?:avif|bmp|gif|heic|heif|ico|jpe?g|png|svg|tiff?|webp)$/i;

/** Skip image paths in a text-only session while keeping the rest of the drop in order. */
export function droppedPaths(
  paths: readonly string[],
  acceptsImages: boolean,
  unsupportedImage: () => void,
): readonly string[] {
  if (acceptsImages) return paths;
  const remaining = paths.filter((path) => !IMAGE_PATH.test(path));
  if (remaining.length !== paths.length) unsupportedImage();
  return remaining;
}

/** Bytes as base64, in slices so a large image does not overflow the call stack. */
export function toBase64(bytes: Uint8Array): string {
  let binary = "";
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(binary);
}

/** The name a pasted image is kept under: the clipboard's own one rarely tells anything. */
export function imageName(type: string, now: Date = new Date()): string | null {
  const ext = AGENT_IMAGES[type];
  if (ext === undefined) return null;
  const two = (n: number) => String(n).padStart(2, "0");
  const day = `${now.getFullYear()}${two(now.getMonth() + 1)}${two(now.getDate())}`;
  const stamp = `${day}-${two(now.getHours())}${two(now.getMinutes())}${two(now.getSeconds())}`;
  return `image-${stamp}.${ext}`;
}

/**
 * The first image on the clipboard as a file the agents take: PNG, JPEG, GIF and WebP as they
 * are, any other image (TIFF from some apps) drawn again as PNG. `null` without an image.
 */
export async function clipboardImage(items: DataTransferItemList): Promise<PastedFile | null> {
  const item = Array.from(items).find((i) => i.kind === "file" && i.type.startsWith("image/"));
  const file = item?.getAsFile() ?? null;
  if (file === null) return null;
  const name = imageName(file.type);
  if (name !== null) return { name, data: toBase64(new Uint8Array(await file.arrayBuffer())) };
  const bitmap = await createImageBitmap(file);
  const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
  canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
  bitmap.close();
  const png = await canvas.convertToBlob({ type: "image/png" });
  return {
    name: imageName("image/png") ?? "image.png",
    data: toBase64(new Uint8Array(await png.arrayBuffer())),
  };
}

/**
 * A drop at `position` lands in `rect` (CSS pixels). The window reports the position in device
 * pixels on Windows and in points (CSS pixels) on macOS and Linux: `scale` is the factor between.
 */
export function dropsOn(
  position: { readonly x: number; readonly y: number },
  rect: Pick<DOMRect, "left" | "top" | "right" | "bottom">,
  scale: number,
): boolean {
  const x = position.x / scale;
  const y = position.y / scale;
  return x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom;
}

/** The longest clipboard text an agent may set through the terminal (base64 characters). */
const MAX_CLIPBOARD = 128 * 1024;

/**
 * The text an agent puts on the clipboard through the terminal (OSC 52, `c;<base64>`), decoded as
 * UTF-8; `null` for a request to read the clipboard (never answered), an empty or oversized text
 * or invalid base64. Agents copy a selection this way where the clipboard is out of their reach
 * (a satellite, a service without the user's session).
 */
export function clipboardWrite(data: string): string | null {
  const split = data.indexOf(";");
  if (split < 0) return null;
  const payload = data.slice(split + 1).replace(/\s/g, "");
  if (payload === "" || payload === "?" || payload.length > MAX_CLIPBOARD) return null;
  if (!/^[A-Za-z0-9+/]*={0,2}$/.test(payload)) return null;
  let binary: string;
  try {
    binary = atob(payload);
  } catch {
    return null;
  }
  const bytes = Uint8Array.from(binary, (c) => c.charCodeAt(0));
  const text = new TextDecoder("utf-8").decode(bytes);
  return text === "" ? null : text;
}
