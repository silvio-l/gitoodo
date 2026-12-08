// The prompt library (#1820): the commands of src-tauri/src/prompts.rs. The library lives in a
// file of the core; imports and exports go through the system's file dialogs there, so no path
// passes through the UI.

import { invoke, type CommandArgs } from "../platform/platform";
import { reportInvokeError } from "./log";

/** `gitoodo_core::prompts::Prompt`. */
export interface Prompt {
  readonly id: string;
  readonly title: string;
  readonly text: string;
  readonly tags: readonly string[];
  /** Unix milliseconds of the last insert. */
  readonly used_ms?: number;
}

/** A prompt before it has an id (an edit, an import). */
export interface PromptDraft {
  readonly title: string;
  readonly text: string;
  readonly tags: readonly string[];
}

export type PromptRefusal = "text_empty" | "too_long" | "full" | "unknown";

export type SaveReply =
  | { readonly outcome: "ok"; readonly prompts: readonly Prompt[]; readonly id: string }
  | { readonly outcome: "refused"; readonly reason: PromptRefusal };

export interface Added {
  readonly added: number;
  readonly duplicates: number;
  readonly skipped: number;
}

export type FileProblem = "too_large" | "not_text" | "broken" | "no_prompts" | "unreadable";

export interface ImportPreview {
  readonly prompts: readonly PromptDraft[];
  /** How many of them the library already holds; they are left out. */
  readonly known: number;
  readonly files: readonly {
    readonly name: string;
    readonly found: number;
    readonly problem: FileProblem | null;
  }[];
}

export type ExportFormat = "json" | "markdown" | "csv";

async function call<T>(command: string, args?: CommandArgs): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}

export function promptLibrary(): Promise<readonly Prompt[]> {
  return call("prompt_library");
}

/** Saves a new prompt (`id` `null`) or changes the one with `id`. */
export function promptSave(id: string | null, draft: PromptDraft): Promise<SaveReply> {
  return call("prompt_save", { id, draft });
}

export function promptDelete(id: string): Promise<readonly Prompt[]> {
  return call("prompt_delete", { id });
}

/** Notes an insert; the pickers list recently used prompts first. */
export function promptUsed(id: string): Promise<void> {
  return call("prompt_used", { id });
}

export function promptAddAll(
  drafts: readonly PromptDraft[],
): Promise<{ readonly prompts: readonly Prompt[]; readonly added: Added }> {
  return call("prompt_add_all", { drafts });
}

/** Opens the file dialog; `null` when it was cancelled. Texts come translated. */
export function promptImportPick(title: string, filter: string): Promise<ImportPreview | null> {
  return call("prompt_import_pick", { title, filter });
}

/**
 * Opens the save dialog and writes the prompts with `ids` (all for `null`); the number written,
 * `null` when the dialog was cancelled. `fileName` comes without extension.
 */
export function promptExportSave(
  texts: { readonly title: string; readonly filter: string; readonly fileName: string },
  format: ExportFormat,
  ids: readonly string[] | null,
): Promise<number | null> {
  return call("prompt_export_save", { ...texts, format, ids });
}
