// Files of the idea interview (#2062): images and small text files the AI reads along. Which ones
// the sheet takes, under which limits, and how they go into the task when the result is applied.
// Pure, so every rule is tested without the UI. The limits mirror
// `crates/core/src/idea_interview.rs`; the core checks the bytes again and has the last word.

import type { InterviewFile } from "../../core/api";
import type { MessageKey } from "../../i18n";
import {
  fileReference,
  newFileId,
  pastedName,
  previewUrl,
  takeFiles,
  uniqueName,
  type FileKind,
  type FileRefusal,
  type TaskFile,
} from "./taskFiles";

export const INTERVIEW_MAX_FILES = 10;
export const INTERVIEW_MAX_IMAGE_BYTES = 5_000_000;
export const INTERVIEW_MAX_TEXT_BYTES = 200_000;
export const INTERVIEW_MAX_TOTAL_BYTES = 15_000_000;

const IMAGE_TYPES: Readonly<Record<string, FileKind>> = {
  "image/png": "png",
  "image/jpeg": "jpeg",
  "image/gif": "gif",
  "image/webp": "webp",
};

const IMAGE_EXTENSIONS: Readonly<Record<string, FileKind>> = {
  png: "png",
  jpg: "jpeg",
  jpeg: "jpeg",
  gif: "gif",
  webp: "webp",
};

/** Text files by name; the same list as `TEXT_EXTENSIONS` in the core. */
const TEXT_EXTENSIONS = new Set([
  "txt",
  "md",
  "markdown",
  "json",
  "csv",
  "tsv",
  "yaml",
  "yml",
  "log",
  "patch",
]);

/** What the file picker offers. */
export const INTERVIEW_ACCEPT = [
  ...Object.keys(IMAGE_TYPES),
  ...[...TEXT_EXTENSIONS].map((ext) => `.${ext}`),
].join(",");

/** Why the sheet does not take a file. */
export type InterviewRefusal =
  | "image_too_large"
  | "text_too_large"
  | "total_too_large"
  | "too_many"
  | "unsupported_type"
  | "empty";

/** The kind a file is by its type or name; `null` when the interview cannot take it (PDF too). */
export function interviewKind(name: string, type: string): FileKind | null {
  const byType = IMAGE_TYPES[type.toLowerCase()];
  if (byType !== undefined) return byType;
  // Other images (SVG can carry scripts) and PDF stay out; the rest goes by its name.
  if (type.toLowerCase().startsWith("image/") || type.toLowerCase() === "application/pdf") {
    return null;
  }
  const dot = name.lastIndexOf(".");
  if (dot <= 0) return null;
  const ext = name.slice(dot + 1).toLowerCase();
  return IMAGE_EXTENSIONS[ext] ?? (TEXT_EXTENSIONS.has(ext) ? "text" : null);
}

/** Whether a file of `size` bytes and `kind` may join `held`. */
function interviewRefusal(
  kind: FileKind | null,
  size: number,
  held: readonly Pick<TaskFile, "size">[],
): InterviewRefusal | null {
  if (kind === null) return "unsupported_type";
  if (size === 0) return "empty";
  if (kind === "text" && size > INTERVIEW_MAX_TEXT_BYTES) return "text_too_large";
  if (kind !== "text" && size > INTERVIEW_MAX_IMAGE_BYTES) return "image_too_large";
  if (held.length >= INTERVIEW_MAX_FILES) return "too_many";
  const total = held.reduce((sum, f) => sum + f.size, 0);
  if (total + size > INTERVIEW_MAX_TOTAL_BYTES) return "total_too_large";
  return null;
}

/**
 * Which of `files` (picked, pasted or dropped at `now`) join the `held` ones, under which name,
 * and why the others do not; the same naming as the files of a task.
 */
export function takeInterviewFiles<
  F extends { readonly name: string; readonly type: string; readonly size: number },
>(
  files: readonly F[],
  held: readonly Pick<TaskFile, "name" | "size">[],
  now: Date,
): {
  readonly taken: readonly { readonly file: F; readonly kind: FileKind; readonly name: string }[];
  readonly refused: readonly { readonly name: string; readonly reason: InterviewRefusal }[];
} {
  const taken: { file: F; kind: FileKind; name: string }[] = [];
  const refused: { name: string; reason: InterviewRefusal }[] = [];
  let sizes: { size: number }[] = [...held];
  const names = new Set(held.map((f) => f.name));
  for (const file of files) {
    const kind = interviewKind(file.name, file.type);
    const name = kind === null ? file.name : uniqueName(pastedName(file.name, kind, now), names);
    const reason = interviewRefusal(kind, file.size, sizes);
    if (kind === null || reason !== null) {
      refused.push({ name, reason: reason ?? "unsupported_type" });
      continue;
    }
    sizes = [...sizes, { size: file.size }];
    names.add(name);
    taken.push({ file, kind, name });
  }
  return { taken, refused };
}

const REFUSAL_KEYS: Readonly<Record<InterviewRefusal, MessageKey>> = {
  image_too_large: "interview.fileImageTooLarge",
  text_too_large: "interview.fileTextTooLarge",
  total_too_large: "interview.fileTotalTooLarge",
  too_many: "interview.fileTooMany",
  unsupported_type: "interview.fileUnsupported",
  empty: "newTask.fileEmpty",
};

export function interviewRefusalText(reason: InterviewRefusal): MessageKey {
  return REFUSAL_KEYS[reason];
}

/** The files as a round sends them. */
export function roundFiles(files: readonly TaskFile[]): InterviewFile[] {
  return files.map((f) => ({ name: f.name, data: f.data }));
}

/**
 * The interview's files carried into the task (#2062): they join the task's own `held` files by
 * the task's rules (`takeFiles`: limits, types the forge takes, unique names), each as a new
 * task file, and the description links them at its end. The task uploads them on create like any
 * other attachment; a file the task cannot take (a YAML file, over the task's limits) is named.
 */
export function carryFiles(
  files: readonly TaskFile[],
  held: readonly Pick<TaskFile, "name" | "size">[],
  now: Date,
): {
  readonly taken: readonly TaskFile[];
  readonly refused: readonly { readonly name: string; readonly reason: FileRefusal }[];
} {
  const incoming = files.map((f) => ({
    name: f.name,
    type: f.kind === "text" ? "" : `image/${f.kind}`,
    size: f.size,
    source: f,
  }));
  const { taken, refused } = takeFiles(incoming, held, now);
  return {
    taken: taken.map(({ file, kind, name }) => ({
      id: newFileId(),
      name,
      size: file.size,
      kind,
      data: file.source.data,
      preview: previewUrl(kind, file.source.data),
    })),
    refused,
  };
}

/** `body` with links to `files` at its end, one per line. */
export function linkFiles(body: string, files: readonly TaskFile[]): string {
  if (files.length === 0) return body;
  const links = files.map(fileReference).join("\n");
  const kept = body.trimEnd();
  return kept === "" ? links : `${kept}\n\n${links}`;
}
