// Files of a new task (#1459): which ones the dialog takes, how the description links them and
// what a failed create means. Pure, so every rule is tested without the UI. The limits mirror
// `crates/core/src/task_files.rs`; the core checks the bytes again and has the last word.

import type { ForgeKind } from "../../core/types";
import type { MessageKey } from "../../i18n";

export const MAX_FILE_BYTES = 10 * 1024 * 1024;
export const MAX_TOTAL_BYTES = 25 * 1024 * 1024;
export const MAX_FILES = 10;

/** `attachment:<id>` in the description; the core swaps it for the forge's link. */
export const LINK_SCHEME = "attachment:";

/** `AttachmentSupport` in crates/core/src/forge/attachments.rs, by forge kind. */
export type AttachmentSupport = "none" | "before_issue" | "on_issue";

export function attachmentSupport(kind: ForgeKind | undefined): AttachmentSupport {
  if (kind === "gitea") return "on_issue";
  if (kind === "gitlab") return "before_issue";
  return "none";
}

/** Office documents (#2196): ZIP containers told apart by their extension, as in the core. */
type OfficeKind = "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp";

export type FileKind = "png" | "jpeg" | "gif" | "webp" | "pdf" | "text" | OfficeKind;

const IMAGE_TYPES: Readonly<Record<string, FileKind>> = {
  "image/png": "png",
  "image/jpeg": "jpeg",
  "image/gif": "gif",
  "image/webp": "webp",
};

const EXTENSIONS: Readonly<Record<string, FileKind>> = {
  png: "png",
  jpg: "jpeg",
  jpeg: "jpeg",
  gif: "gif",
  webp: "webp",
  pdf: "pdf",
  txt: "text",
  log: "text",
  md: "text",
  json: "text",
  csv: "text",
  patch: "text",
  docx: "docx",
  xlsx: "xlsx",
  pptx: "pptx",
  odt: "odt",
  ods: "ods",
  odp: "odp",
};

/**
 * What the file pickers offer: the same kinds as `FileKind` in crates/core/src/task_files.rs.
 * Office documents go by their extension (their types differ from system to system).
 */
export const ACCEPT = [
  ...Object.keys(IMAGE_TYPES),
  "application/pdf",
  ...Object.keys(EXTENSIONS)
    .filter((ext) => !["png", "jpg", "jpeg", "gif", "webp", "pdf"].includes(ext))
    .map((ext) => `.${ext}`),
].join(",");

/** The type a dropped folder (or anything else that is no file) gets (#1838): no task takes it. */
export const NOT_A_FILE = "inode/directory";

/**
 * The kind a file is by its type or name, `null` when a task cannot take it (SVG, archives,
 * programs). A pasted screenshot has a type and no useful name; a picked file has both.
 */
export function fileKind(name: string, type: string): FileKind | null {
  if (type === NOT_A_FILE) return null;
  const byType = IMAGE_TYPES[type.toLowerCase()];
  if (byType !== undefined) return byType;
  if (type.toLowerCase() === "application/pdf") return "pdf";
  const dot = name.lastIndexOf(".");
  if (dot < 0) return null;
  return EXTENSIONS[name.slice(dot + 1).toLowerCase()] ?? null;
}

export function isImage(kind: FileKind): boolean {
  return kind === "png" || kind === "jpeg" || kind === "gif" || kind === "webp";
}

/** One file the dialog holds: `data` is base64 without a prefix, `preview` a data URL. */
export interface TaskFile {
  readonly id: string;
  readonly name: string;
  readonly size: number;
  readonly kind: FileKind;
  readonly data: string;
  /** Images only: `data:<type>;base64,…` (the CSP allows `data:`, no `blob:`). */
  readonly preview: string | null;
}

/** Why a file was not taken; also the `reason` of a core `attachment` error. */
export type FileRefusal =
  "too_large" | "total_too_large" | "too_many" | "unsupported_type" | "empty";

/** Whether a file of `size` bytes and `kind` may join `held`. */
export function refusal(
  kind: FileKind | null,
  size: number,
  held: readonly Pick<TaskFile, "size">[],
): FileRefusal | null {
  if (kind === null) return "unsupported_type";
  if (size === 0) return "empty";
  if (size > MAX_FILE_BYTES) return "too_large";
  if (held.length >= MAX_FILES) return "too_many";
  const total = held.reduce((sum, f) => sum + f.size, 0);
  if (total + size > MAX_TOTAL_BYTES) return "total_too_large";
  return null;
}

let counter = 0;

/** A short id the core accepts (letters, digits, `-`, `_`; at most 32). */
export function newFileId(): string {
  counter += 1;
  const random = Math.floor(Math.random() * 0x100000)
    .toString(36)
    .padStart(4, "0");
  return `f${counter.toString(36)}${random}`;
}

/** A pasted screenshot is called `image.png` by every system; a time makes it tellable apart. */
export function pastedName(name: string, kind: FileKind, now: Date): string {
  const generic = name === "" || /^image\.(png|jpe?g|gif|webp)$/i.test(name);
  if (!generic) return name;
  const pad = (n: number) => String(n).padStart(2, "0");
  const stamp = `${String(now.getFullYear())}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}-${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
  const ext = kind === "jpeg" ? "jpg" : kind;
  return `screenshot-${stamp}.${ext}`;
}

/**
 * Which of `files` (pasted, dropped or picked at `now`) join the `held` ones, under which name,
 * and why the others do not (#1459, #1658): the limits apply in order, a pasted screenshot gets
 * a dated name and no two files share one.
 */
export function takeFiles<
  F extends { readonly name: string; readonly type: string; readonly size: number },
>(
  files: readonly F[],
  held: readonly Pick<TaskFile, "name" | "size">[],
  now: Date,
): {
  readonly taken: readonly { readonly file: F; readonly kind: FileKind; readonly name: string }[];
  readonly refused: readonly { readonly name: string; readonly reason: FileRefusal }[];
} {
  const taken: { file: F; kind: FileKind; name: string }[] = [];
  const refused: { name: string; reason: FileRefusal }[] = [];
  let sizes: { size: number }[] = [...held];
  const names = new Set(held.map((f) => f.name));
  for (const file of files) {
    const kind = fileKind(file.name, file.type);
    if (kind === null) {
      refused.push({ name: file.name, reason: "unsupported_type" });
      continue;
    }
    const name = uniqueName(pastedName(file.name, kind, now), names);
    const reason = refusal(kind, file.size, sizes);
    if (reason !== null) {
      refused.push({ name, reason });
      continue;
    }
    sizes = [...sizes, { size: file.size }];
    names.add(name);
    taken.push({ file, kind, name });
  }
  return { taken, refused };
}

/**
 * `name`, or with `-2`, `-3` … before its extension while a held file already has it (#1658):
 * two screenshots pasted within a second would otherwise share one name.
 */
export function uniqueName(name: string, taken: ReadonlySet<string>): string {
  if (!taken.has(name)) return name;
  const dot = name.lastIndexOf(".");
  const stem = dot > 0 ? name.slice(0, dot) : name;
  const ext = dot > 0 ? name.slice(dot) : "";
  for (let n = 2; ; n += 1) {
    const next = `${stem}-${String(n)}${ext}`;
    if (!taken.has(next)) return next;
  }
}

/** The Markdown a file is linked with: an image shows inline, any other file is a link. */
export function fileReference(file: Pick<TaskFile, "id" | "name" | "kind">): string {
  const label = file.name.replace(/[[\]\\]/g, "").trim() || "file";
  const link = `[${label}](${LINK_SCHEME}${file.id})`;
  return isImage(file.kind) ? `!${link}` : link;
}

/** `text` without the lines and links that point at file `id` (the file was removed). */
export function withoutReference(text: string, id: string): string {
  const escaped = `${LINK_SCHEME}${id}`.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const link = new RegExp(`!?\\[[^\\]\\n]*\\]\\(${escaped}\\)`, "g");
  return text
    .split("\n")
    .flatMap((line) => {
      const rest = line.replace(link, "");
      // A line that held only the link goes with it; a sentence keeps its words.
      return rest.trim() === "" && line.trim() !== "" ? [] : [rest];
    })
    .join("\n");
}

/** Whether a paste carries files (a screenshot, a copied file) rather than text alone. */
export function pastedFiles(items: readonly { readonly kind: string }[]): boolean {
  return items.some((item) => item.kind === "file");
}

/** `data:` URL of base64 `data` of `kind`, for an image preview. */
export function previewUrl(kind: FileKind, data: string): string | null {
  if (!isImage(kind)) return null;
  return `data:image/${kind};base64,${data}`;
}

/** Base64 of `bytes`, in chunks so a large file never overflows the argument list. */
export function toBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

/** A failed create from the core (`CmdError`), reduced to what the dialog does with it. */
export interface CreateFailure {
  readonly text: MessageKey;
  /** The file at fault, when one is. */
  readonly file: string | null;
  /** The issue the forge already has (not ready); the retry continues it. */
  readonly issue: number | null;
}

const KIND_KEYS: Readonly<Record<string, MessageKey>> = {
  token_rejected: "detail.errorTokenRejected",
  token_forbidden: "board.newIssueForbidden",
  forge_unreachable: "detail.errorUnreachable",
  tls: "detail.errorTls",
  rate_limited: "detail.errorRateLimited",
  unknown_account: "detail.errorAccount",
};

const REASON_KEYS: Readonly<Record<string, MessageKey>> = {
  too_large: "newTask.fileTooLarge",
  total_too_large: "newTask.fileTotalTooLarge",
  too_many: "newTask.fileTooMany",
  unsupported_type: "newTask.fileUnsupported",
  empty: "newTask.fileEmpty",
  forge_unsupported: "newTask.filesUnsupportedForge",
  unreachable: "newTask.uploadUnreachable",
  forbidden: "newTask.uploadForbidden",
  rate_limited: "detail.errorRateLimited",
  failed: "newTask.uploadFailed",
};

function field(error: unknown, name: string): unknown {
  return typeof error === "object" && error !== null && name in error
    ? (error as Record<string, unknown>)[name]
    : undefined;
}

/** Translated cause only; the raw core text could carry server details. */
export function createFailure(error: unknown): CreateFailure {
  const kind = field(error, "kind");
  const reason = field(error, "reason");
  const file = field(error, "file");
  const issue = field(error, "issue");
  const text =
    kind === "attachment" && typeof reason === "string"
      ? (REASON_KEYS[reason] ?? "newTask.uploadFailed")
      : ((typeof kind === "string" ? KIND_KEYS[kind] : undefined) ?? "detail.errorFailed");
  return {
    text,
    file: typeof file === "string" ? file : null,
    issue: typeof issue === "number" ? issue : null,
  };
}

/** The message key for a file the dialog refused itself. */
export function refusalText(reason: FileRefusal): MessageKey {
  return REASON_KEYS[reason] ?? "newTask.fileUnsupported";
}
