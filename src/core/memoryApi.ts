// The memory page (#2075): one Tauri command, `memory` (src-tauri/src/memory.rs), which hands each
// request to `gitoodo_core::memory::page`. The types mirror that module and `memory/mod.rs`.

import { invoke } from "../platform/platform";
import { reportInvokeError } from "./log";

/** `memory::Scope`. */
export type MemoryScope =
  | { readonly type: "global" }
  | { readonly type: "repo"; readonly account: string; readonly repo: string };

export const MEMORY_KINDS = ["fact", "procedure", "preference", "location"] as const;
export type MemoryKind = (typeof MEMORY_KINDS)[number];

export const MEMORY_STATUSES = ["active", "proposed", "disputed", "archived"] as const;
export type MemoryStatus = (typeof MEMORY_STATUSES)[number];

type MemoryOrigin = "human" | "worker" | "optimization";

type MemoryChange =
  | "created"
  | "edited"
  | "approved"
  | "archived"
  | "restored"
  | "reverted"
  | "confirmed"
  | "disputed";

/** `memory::Entry`; times are RFC 3339 (UTC). */
export interface MemoryEntry {
  readonly id: number;
  readonly scope: MemoryScope;
  readonly kind: MemoryKind;
  readonly text: string;
  readonly origin: MemoryOrigin;
  readonly status: MemoryStatus;
  readonly pinned: boolean;
  readonly use_count: number;
  readonly last_used: string | null;
  readonly created: string;
  readonly updated: string;
  readonly version: number;
  readonly tokens: number;
  /** Which worker disputed it and why, while it is disputed. */
  readonly note: string | null;
  /** Issues whose workers proposed it. */
  readonly seen_in: number;
  /** A person's note for the next optimisation run, until a run answers it. */
  readonly review?: string | null;
}

/** `memory::Version`: what the entry was after `change`. */
export interface MemoryVersion {
  readonly version: number;
  readonly at: string;
  readonly change: MemoryChange;
  readonly origin: MemoryOrigin;
  readonly scope: MemoryScope;
  readonly kind: MemoryKind;
  readonly text: string;
  readonly status: MemoryStatus;
  readonly pinned: boolean;
  readonly note: string | null;
}

/** `rewrite` and `keep` answer a person's note on an entry. */
export type OptimizeAction = "merge" | "shorten" | "archive" | "conflict" | "rewrite" | "keep";
/**
 * `revisit`: set aside by a person's note, the next run proposes anew; `removed`: a person deleted
 * (archived) its entries instead, Undo brings them and the change back.
 */
export type OptimizeState =
  "applied" | "pending" | "rejected" | "undone" | "reported" | "stale" | "revisit" | "removed";

/** `optimize::Change`. */
export interface OptimizeChange {
  readonly index: number;
  readonly action: OptimizeAction;
  readonly entries: readonly {
    readonly id: number;
    readonly version: number;
    readonly text: string;
    readonly status: MemoryStatus;
    readonly pinned: boolean;
    readonly human: boolean;
  }[];
  readonly text: string | null;
  readonly reason: string;
  readonly tokens_before: number;
  readonly tokens_after: number;
  /** Touches a pinned entry or one a person wrote: waits for a person. */
  readonly protected: boolean;
  readonly state: OptimizeState;
  readonly note: string | null;
  /** Line diff: `- ` before, `+ ` after, two spaces for lines that stay. */
  readonly diff: string;
  /** The person's note this change answers, or that set it aside. */
  readonly review?: string;
  /** The state before a removal, which its Undo returns to. */
  readonly was?: OptimizeState;
}

/**
 * `applied`: this installation's worker briefs carry the shorter text; `stale`: Gitoodo's own text
 * of the rule changed since, so the cut no longer applies.
 */
export type OptimizeCutState = "proposed" | "rejected" | "applied" | "undone" | "stale";

/** `optimize::Cut`: a shorter worker rule text a person can apply on this installation. */
export interface OptimizeCut {
  readonly index: number;
  readonly rule: string;
  readonly text: string;
  readonly reason: string;
  readonly tokens_before: number;
  readonly tokens_after: number;
  readonly diff: string;
  readonly state: OptimizeCutState;
  /** Why it went stale or was replaced. */
  readonly note?: string;
}

/** `page::RunView`. */
export interface OptimizeRun {
  readonly id: number;
  readonly at: string;
  readonly changes: readonly OptimizeChange[];
  readonly cuts: readonly OptimizeCut[];
  readonly skipped: readonly string[];
  readonly savings: { readonly applied: number; readonly pending: number; readonly cuts: number };
}

/** `page::View`. */
export interface MemoryView {
  readonly entries: readonly MemoryEntry[];
  readonly runs: readonly OptimizeRun[];
  /** A run was asked for and has not happened yet. */
  readonly requested: boolean;
  /** The optimisation automation is switched off. */
  readonly job_off: boolean;
  /** Repositories an entry can apply to. */
  readonly repos: readonly MemoryScope[];
  /** The reference documents, active ones first (absent from an older app core). */
  readonly documents?: readonly MemoryDocument[];
  /** Entries in use that only point to a file this computer cannot read. */
  readonly pointers?: readonly MemoryPointer[];
  /** The one-time scan of the instruction files is offered. */
  readonly scan_offered?: boolean;
}

/** `documents::Document`: a reference document (internal-notes). */
export interface MemoryDocument {
  readonly id: number;
  readonly title: string;
  /** One line for the glossary every AI step gets. */
  readonly summary: string;
  /** Other names a task may use; matched as whole words, ignoring case. */
  readonly aliases: readonly string[];
  readonly text: string;
  /** Where it was imported from, if anywhere. */
  readonly source: string | null;
  readonly origin: MemoryOrigin;
  readonly status: "active" | "archived";
  /** How often its full text went into a prompt. */
  readonly use_count: number;
  readonly last_used: string | null;
  readonly created: string;
  readonly updated: string;
  readonly version: number;
  readonly tokens: number;
  /** A folder document's absolute path on this computer; `text` is then its index. */
  readonly folder?: string | null;
  /** A folder document's files. */
  readonly files?: readonly FolderFile[];
}

/** `folder::FolderFile`: one file of a folder document. */
export interface FolderFile {
  /** Relative to the folder; a credential folder left out ends in `/`. */
  readonly path: string;
  readonly heading: string;
  readonly size: number;
  readonly tokens: number;
  /**
   * Why it is not in the index. `secret`: its text looks like a secret; `secret_name`: its name
   * (or a credential folder); `protected`: a checkout-file source or Gitoodo's folder. Those three
   * are never read into the document.
   */
  readonly skipped?: "secret" | "secret_name" | "protected" | "too_large" | "no_text";
}

/** `discover::Proposal`: a file or folder the instruction files lead to. */
export interface DiscoveredProposal {
  /** `~/…` below the home folder. */
  readonly path: string;
  readonly kind: "file" | "folder";
  /** The references that led here, the instruction file first. */
  readonly chain: readonly string[];
  readonly size: number;
  readonly files: number;
  readonly title: string;
  readonly problem: ScanProblem | null;
  /** An installed agent skill (a folder with a `SKILL.md`). */
  readonly skill?: boolean;
}

/** `discover::AdoptProblem`: why a path cannot become a reference document. */
type AdoptProblem = "missing" | "secret" | "not_text" | "too_broad" | "empty_folder";

/** `discover::SecretRule`: the rule by which a path looks like a secret, and what it matched. */
export type SecretRule =
  | { readonly rule: "secret_name"; readonly name: string }
  | { readonly rule: "credential_folder"; readonly name: string }
  | { readonly rule: "checkout_source"; readonly path: string }
  | { readonly rule: "gitoodo" };

/** `page::Adopted`: the document `adopt` added, and what of the folder it left out unread. */
export interface AdoptedDocument {
  readonly id: number;
  readonly title: string;
  readonly left_out: readonly string[];
}

/** `documents::DocumentInput`: what the editor saves. */
export interface MemoryDocumentInput {
  readonly title: string;
  readonly summary: string;
  readonly aliases: readonly string[];
  readonly text: string;
  readonly source?: string | null;
}

/** `page::Pointer`: an entry that only names a file this computer cannot read. */
export interface MemoryPointer {
  readonly id: number;
  readonly target: string;
}

/** `scan::Problem`: why a proposal cannot be taken over as it is. */
export type ScanProblem =
  | { readonly code: "too_long"; readonly chars: number; readonly max: number }
  | { readonly code: "secret"; readonly kind: SecretKind };

/** `scan::Proposal`: a document the scan of the instruction files found. */
export interface ScanProposal {
  /** Where it was found, `~/…`. */
  readonly source: string;
  readonly found_as: "instructions" | "referenced";
  readonly title: string;
  readonly summary: string;
  readonly aliases: readonly string[];
  readonly text: string;
  readonly tokens: number;
  /** A document from this source exists already. */
  readonly known: boolean;
  readonly problem: ScanProblem | null;
}

type SecretKind =
  | "token_prefix"
  | "private_key"
  | "access_key"
  | "web_token"
  | "url_password"
  | "assignment"
  | "random_string";

/** `page::Refusal`: why a request did nothing; the page words it. */
export type MemoryRefusal =
  | { readonly code: "empty" }
  | { readonly code: "too_long"; readonly chars: number; readonly max: number }
  | { readonly code: "secret"; readonly kind: SecretKind }
  | { readonly code: "invalid_scope" }
  | { readonly code: "not_found"; readonly id: number }
  | { readonly code: "not_archived"; readonly id: number }
  | { readonly code: "no_version"; readonly id: number; readonly version: number }
  | { readonly code: "corrupt" }
  | { readonly code: "newer_schema" }
  | { readonly code: "no_run"; readonly run: number }
  | { readonly code: "no_change"; readonly run: number; readonly index: number }
  | { readonly code: "change_state"; readonly index: number; readonly state: string }
  | { readonly code: "not_undone"; readonly indexes: readonly number[] }
  | { readonly code: "job_off" }
  | { readonly code: "not_in_use"; readonly id: number }
  | { readonly code: "note_too_long"; readonly chars: number; readonly max: number }
  | { readonly code: "cut_state"; readonly index: number; readonly state: string }
  | { readonly code: "cut_stale"; readonly index: number }
  | { readonly code: "decided"; readonly id: number }
  | { readonly code: "no_title" }
  | { readonly code: "title_too_long"; readonly chars: number; readonly max: number }
  | { readonly code: "no_summary" }
  | { readonly code: "summary_too_long"; readonly chars: number; readonly max: number }
  | { readonly code: "too_many_aliases"; readonly max: number }
  | { readonly code: "alias_too_long"; readonly chars: number; readonly max: number }
  | { readonly code: "duplicate_document"; readonly name: string }
  | { readonly code: "no_pdf_text" }
  | {
      readonly code: "not_adoptable";
      readonly reason: AdoptProblem;
      /** Why the path looks like a secret. */
      readonly rule?: SecretRule;
      /** Subfolders to pick instead of a folder too broad. */
      readonly choices?: readonly string[];
    }
  | { readonly code: "failed"; readonly detail: string };

/**
 * `batch::BatchChange` (#2236): one change for the ticked entries. `remove` archives (kept with its
 * history, no longer given to workers); `restore` undoes it.
 */
export type MemoryBatchChange =
  | { readonly change: "remember" }
  | { readonly change: "remove" }
  | { readonly change: "restore" }
  | { readonly change: "scope"; readonly scope: MemoryScope };

export interface MemoryReply {
  /** Absent only when the memory file cannot be opened. */
  readonly view: MemoryView | null;
  readonly refused: MemoryRefusal | null;
  /** Newest first, after `history` and `revert`. */
  readonly history: readonly MemoryVersion[] | null;
  /** The text of a PDF, after `read_pdf`. */
  readonly extracted?: string;
  /** The scan's proposals, after `scan`. */
  readonly proposals?: readonly ScanProposal[];
  /** The discovered files and folders, after `discover`, `adopt` and `dismiss`. */
  readonly discovered?: readonly DiscoveredProposal[];
  /** The document `adopt` added. */
  readonly adopted?: AdoptedDocument;
}

export type MemoryRequest =
  | { readonly action: "list" }
  | {
      readonly action: "add";
      readonly scope: MemoryScope;
      readonly kind: MemoryKind;
      readonly text: string;
      readonly pinned: boolean;
    }
  | {
      readonly action: "edit";
      readonly id: number;
      readonly scope?: MemoryScope;
      readonly kind?: MemoryKind;
      readonly text?: string;
      readonly status?: MemoryStatus;
      readonly pinned?: boolean;
    }
  | ({ readonly action: "batch"; readonly ids: readonly number[] } & MemoryBatchChange)
  | { readonly action: "delete"; readonly ids: readonly number[] }
  | { readonly action: "history"; readonly id: number }
  | { readonly action: "revert"; readonly id: number; readonly version: number }
  | { readonly action: "optimize" }
  | {
      readonly action: "approve";
      readonly run: number;
      readonly change?: number;
      readonly cut?: number;
    }
  | {
      readonly action: "reject";
      readonly run: number;
      readonly change?: number;
      readonly cut?: number;
    }
  | {
      readonly action: "undo";
      readonly run: number;
      readonly change?: number;
      readonly cut?: number;
    }
  | { readonly action: "remove_entries"; readonly run: number; readonly change: number }
  | { readonly action: "review"; readonly ids: readonly number[]; readonly text: string }
  | {
      readonly action: "save_document";
      /** Absent: a new document. */
      readonly id?: number;
      readonly document: MemoryDocumentInput;
      /** A pointer entry the document takes the place of: archived in the same step. */
      readonly replaces?: number;
    }
  | { readonly action: "document_status"; readonly id: number; readonly active: boolean }
  | { readonly action: "delete_document"; readonly id: number }
  | { readonly action: "read_pdf"; readonly data: string }
  | { readonly action: "scan" }
  | { readonly action: "scan_done" }
  | { readonly action: "discover" }
  | {
      readonly action: "adopt";
      /** `~/…` or absolute. */
      readonly path: string;
      readonly title?: string;
      readonly aliases?: readonly string[];
    }
  | { readonly action: "dismiss"; readonly path: string };

/** Longest text an entry takes (`memory::MAX_TEXT_CHARS`). */
export const MAX_TEXT_CHARS = 2000;

/** A reference document's limits (`memory::documents`). */
export const MAX_DOCUMENT_CHARS = 50_000;
export const MAX_DOC_TITLE_CHARS = 120;
export const MAX_DOC_SUMMARY_CHARS = 300;

/** Longest note for the optimisation (`optimize::MAX_NOTE_CHARS`). */
export const MAX_NOTE_CHARS = 500;

/** The core's estimate (`memory::estimate_tokens`): a quarter of the characters, at least one per word. */
export function estimateTokens(text: string): number {
  const trimmed = text.trim();
  if (trimmed === "") return 0;
  return Math.max(Math.ceil(Array.from(trimmed).length / 4), trimmed.split(/\s+/u).length);
}

/** Applies `request` and returns the memory afterwards, or the core's refusal. */
export async function memory(request: MemoryRequest): Promise<MemoryReply> {
  const command = "memory";
  try {
    return await invoke<MemoryReply>(command, { request });
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}

/** `inbox::IssueRef`: the issue a card's proposals came from. */
interface MemoryCardIssue {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  /** The issue's web page; `null` when its account is gone. */
  readonly url: string | null;
}

/** `inbox::Card` (#2236): the proposals of one worker run under "Asked of me". */
export interface MemoryCard {
  /** Stable while the card waits. */
  readonly key: string;
  readonly issue: MemoryCardIssue | null;
  /** Proposed global entries, oldest first. */
  readonly entries: readonly MemoryEntry[];
  readonly tokens: number;
}

/** What a person decides about one proposed entry. */
export type MemoryDecision =
  | { readonly decision: "remember"; readonly text?: string }
  | { readonly decision: "remove" }
  | { readonly decision: "restore" };

export type MemoryInboxRequest =
  | { readonly action: "list" }
  | ({ readonly action: "decide"; readonly id: number } & MemoryDecision)
  | ({ readonly action: "batch"; readonly ids: readonly number[] } & MemoryBatchChange);

export interface MemoryInboxReply {
  readonly cards: readonly MemoryCard[];
  readonly refused: MemoryRefusal | null;
  /** The configured repositories, for Change scope. */
  readonly repos: readonly MemoryScope[];
}

/** The "Remember?" cards (`memory_inbox`, src-tauri/src/memory.rs): lists them or decides one entry or the ticked ones. */
export async function memoryInbox(request: MemoryInboxRequest): Promise<MemoryInboxReply> {
  const command = "memory_inbox";
  try {
    return await invoke<MemoryInboxReply>(command, { request });
  } catch (err) {
    reportInvokeError(command, err);
    throw err;
  }
}
