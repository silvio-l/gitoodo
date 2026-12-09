// Operations shared by the browser and native phone clients.
import type { ChecklistItem, CoreAnswer, IssueKind, QuestionEntry } from "../core/types";
import type { MergeBlockEntry } from "../core/api";
import type { Protocol } from "./protocol";
import type { Route } from "./route";

/**
 * Where "Fragen an mich" lists an item (`ListPlace` in crates/core/src/sync/counts.rs, #1839):
 * the list, the approvals' bundle or the repos without the autopilot.
 */
type ListPlace = "question" | "approval" | "other";

/** A question entry with the account it belongs to and its place in the list. */
export type MobileItem = QuestionEntry & {
  readonly account: string;
  /** Missing from a desktop before #1839: it listed everything as a question. */
  readonly place?: ListPlace;
};

/** An item hidden by "Later" with the time it wakes up (unix seconds, #2118). */
export type SnoozedItem = MobileItem & { readonly until: number };

/** A failure the page explains: `network`, `unpaired`, `clock`, `pairing`, `expired` or a desktop category. */
export class MobileError extends Error {
  /** What the desktop adds to some refusals, e.g. `{"by": …}` on `already_answered` (#1873). */
  readonly data: unknown;
  constructor(
    readonly category: string,
    data?: unknown,
  ) {
    super(category);
    this.name = "MobileError";
    this.data = data;
  }
}

/** A name for the desktop's list: the phone's system and browser, as far as the browser says. */
export function deviceName(userAgent: string): string {
  const first = (names: readonly string[]): string =>
    names.find((name) => userAgent.includes(name)) ?? "";
  const systems: Record<string, string> = { "Mac OS X": "Mac" };
  const system = first(["iPhone", "iPad", "Android", "Windows", "Mac OS X", "Linux"]);
  const browsers: Record<string, string> = { CriOS: "Chrome", FxiOS: "Firefox", EdgA: "Edge" };
  const browser = first([
    "EdgA",
    "Edg",
    "SamsungBrowser",
    "FxiOS",
    "Firefox",
    "CriOS",
    "Chrome",
    "Safari",
  ]);
  const shownSystem = system === "" ? "Phone" : (systems[system] ?? system);
  const shownBrowser = browsers[browser] ?? (browser === "Edg" ? "Edge" : browser);
  return shownBrowser === "" ? shownSystem : `${shownSystem} · ${shownBrowser}`;
}

/** The native app's name for the desktop's list: the phone's system and "App" (#1894). */
export function appDeviceName(userAgent: string): string {
  const [system] = deviceName(userAgent).split(" · ");
  return `${system ?? "Phone"} · App`;
}

/** A call the phone sends; the desktop's `Op` in crates/core/src/mobile/mod.rs. */
export type Op =
  | { readonly op: "sync"; readonly args: { readonly since: string | null } }
  | {
      readonly op: "answer";
      readonly args: {
        readonly account: string;
        readonly repo: string;
        readonly number: number;
        readonly kind: IssueKind;
        readonly block: string;
        readonly answers: readonly CoreAnswer[];
        readonly note: string | null;
      };
    }
  | { readonly op: "comment"; readonly args: ItemArgs & { readonly body: string } }
  | { readonly op: "close"; readonly args: ItemArgs & { readonly reason: string | null } }
  | {
      readonly op: "finish";
      readonly args: ItemArgs & {
        readonly finish: TaskFinish;
        readonly lead: string;
        readonly note: string | null;
        readonly label: string | null;
      };
    }
  | {
      readonly op: "tick";
      readonly args: ItemArgs & {
        readonly index: number;
        readonly text: string;
        readonly checked: boolean;
      };
    }
  | {
      readonly op: "snooze";
      readonly args: Omit<ItemArgs, "kind"> & { readonly until: number };
    }
  | { readonly op: "unsnooze"; readonly args: Omit<ItemArgs, "kind"> }
  | { readonly op: "repos" }
  | { readonly op: "relay" }
  | { readonly op: "sessions"; readonly args: RepoArgs }
  | { readonly op: "autopilot"; readonly args: RepoArgs & { readonly on: boolean } }
  /** The desktop's status page in short, in the phone's language (#2115). */
  | { readonly op: "status"; readonly args: { readonly lang: string } }
  /** The current release of every repository with its progress and issues (#2060). */
  | { readonly op: "releases" }
  /** The desktop's overview page in short, in the phone's language (#2060). */
  | { readonly op: "overview"; readonly args: { readonly lang: string } }
  | {
      readonly op: "item";
      readonly args: Omit<ItemArgs, "kind"> & { readonly before: number | null };
    }
  | { readonly op: "feedback"; readonly args: FeedbackArgs }
  /** An action on the card of a merge held back (#3032); the reply is the cards afterwards. */
  | {
      readonly op: "merge_block";
      readonly args: {
        readonly account: string;
        readonly repo: string;
        readonly pull: number;
        readonly action: MergeBlockAction;
      };
    }
  /** A decision on one "Remember?" entry (#2236); `text` only with an edited one. */
  | {
      readonly op: "remember";
      readonly args: {
        readonly id: number;
        readonly decision: MemoryDecision;
        readonly text?: string;
      };
    };

/** What a person asks of the card of a merge held back (#3032); `MergeBlockAction` in core. */
export type MergeBlockAction = "rerun" | "waive" | "retry";

/** The card of a merge held back, as the desktop's `merge_blocks` lists it (#3032). */
export type PhoneMergeBlock = MergeBlockEntry;

/**
 * What a person decides about a proposed memory entry: `remove` archives it (kept, no longer given
 * to workers), `restore` undoes that.
 */
export type MemoryDecision = "remember" | "remove" | "restore";

/** One proposed memory entry on a "Remember?" card (`Entry` in crates/core/src/memory). */
export interface PhoneMemoryEntry {
  readonly id: number;
  readonly text: string;
  readonly kind: "fact" | "procedure" | "preference" | "location";
  readonly tokens: number;
}

/**
 * A "Remember?" card (#2236): the global proposals of one worker run, with the issue they came
 * from (`Card` in crates/core/src/memory/inbox.rs).
 */
export interface PhoneMemoryCard {
  readonly key: string;
  readonly issue: {
    readonly account: string;
    readonly repo: string;
    readonly number: number;
    readonly url: string | null;
  } | null;
  readonly entries: readonly PhoneMemoryEntry[];
  readonly tokens: number;
}

/** The cards after a decision, and why it did nothing (the desktop's memory refusal code). */
export interface MemoryDecided {
  readonly cards: readonly PhoneMemoryCard[];
  readonly refused: { readonly code: string } | null;
}

/** A message from the phone (#2116); built only by `reportArgs` in ./report. */
export interface FeedbackArgs {
  readonly id: string;
  readonly category: "problem" | "idea" | "other" | null;
  readonly text: string;
  readonly email: string | null;
  readonly app_version: string | null;
  readonly system: "ios" | "android" | "other";
  readonly client: "app" | "browser";
}

/** The repository an orchestrator op goes to (#1895). */
interface RepoArgs {
  readonly account: string;
  readonly repo: string;
}

/** The item an action goes to. */
interface ItemArgs {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  readonly kind: IssueKind;
}

/** How a task ends (`Finish` in crates/core/src/human_task.rs). */
export type TaskFinish = { readonly done: { readonly close: boolean } } | "hand_back";

/** The comment that finishes a task, as the desktop's task card writes it. */
export interface TaskText {
  readonly lead: string;
  readonly note: string | null;
  readonly label: string | null;
}

function itemArgs(item: MobileItem): ItemArgs {
  return { account: item.account, repo: item.repo, number: item.number, kind: item.kind };
}

/** A paired desktop and the way to call it, from the page or from the native app. */
export interface Session {
  /** The desktop's name. */
  readonly host: string;
  /** Runs one op on the desktop; rejects with a `MobileError`. */
  readonly call: <T>(op: Op) => Promise<T>;
  /** The way the last call reached the desktop, for the header's hint. */
  readonly route: () => Promise<Route>;
}

/** The list with its version (#1873); `items` is missing when the phone already shows `since`. */
export interface SyncedList {
  readonly version: string;
  readonly items?: readonly MobileItem[];
  /**
   * The version of the orchestrator part (`repos`, `sessions`, #1895): ask those again when it
   * changed. Missing in direct mode.
   */
  readonly orchestrator?: string;
  /** What "Later" hides, with its wake-up time; sent with every reply, missing when none. */
  readonly snoozed?: readonly SnoozedItem[];
  /**
   * The "Remember?" cards (#2236), sent with every reply, missing when none waits or from a
   * desktop without the `memory` capability.
   */
  readonly memory?: readonly PhoneMemoryCard[];
  /**
   * The cards of merges held back that wait for a person (#3032), sent with every reply, missing
   * when none waits or from a desktop without the `merge_blocks` capability.
   */
  readonly merge_blocks?: readonly PhoneMergeBlock[];
  /**
   * The version of the status page (`status`, #2115): ask it again when it changed. Missing from
   * a desktop without the `status` capability.
   */
  readonly status?: string;
  /**
   * The versions of the releases and the overview (`releases`, `overview`, #2060): ask them again
   * when they changed. Missing from a desktop without the `releases` capability and in direct mode.
   */
  readonly releases?: string;
  readonly overview?: string;
  /** The desktop's protocol range; missing from a desktop before the compatibility window. */
  readonly protocol?: Protocol;
  /**
   * What the desktop offers beyond the base ops; missing from a desktop before the window, whose
   * version implies them (`capabilitiesOf` in ./protocol). May hold names this build does not know.
   */
  readonly caps?: readonly string[];
}

/** Asks for the list unless it is still the version `since` the phone shows. */
export function syncQuestions(session: Session, since: string | null): Promise<SyncedList> {
  return session.call<SyncedList>({ op: "sync", args: { since } });
}

export function sendAnswer(
  session: Session,
  item: MobileItem,
  block: string,
  answers: readonly CoreAnswer[],
  note: string,
): Promise<unknown> {
  return session.call({
    op: "answer",
    args: {
      account: item.account,
      repo: item.repo,
      number: item.number,
      kind: item.kind,
      block,
      answers,
      note: note.trim() === "" ? null : note.trim(),
    },
  });
}

export function sendComment(session: Session, item: MobileItem, body: string): Promise<unknown> {
  return session.call({ op: "comment", args: { ...itemArgs(item), body } });
}

/** Closes the item's issue as the desktop does, posting a non-empty reason first (#1876). */
export function closeItem(session: Session, item: MobileItem, reason: string): Promise<unknown> {
  const text = reason.trim();
  return session.call({
    op: "close",
    args: { ...itemArgs(item), reason: text === "" ? null : text },
  });
}

/** Finishes a task: done (optionally closed) or back to the orchestrator (#1876). */
export function finishItem(
  session: Session,
  item: MobileItem,
  finish: TaskFinish,
  text: TaskText,
): Promise<unknown> {
  return session.call({ op: "finish", args: { ...itemArgs(item), finish, ...text } });
}

/** Ticks or unticks one checklist item of a task; returns the new checklist (#1876). */
export function tickItem(
  session: Session,
  item: MobileItem,
  row: ChecklistItem,
  checked: boolean,
): Promise<readonly ChecklistItem[]> {
  return session.call<readonly ChecklistItem[]>({
    op: "tick",
    args: { ...itemArgs(item), index: row.index, text: row.text, checked },
  });
}

/** A comment of the detail page's history (`PageComment` in crates/core/src/mobile/history.rs). */
export interface PageComment {
  readonly id: number;
  readonly author: string;
  /** Markdown (untrusted; rendered sanitized). */
  readonly body: string;
  /** The desktop cut a long text; the rest is on the forge. */
  readonly cut?: boolean;
  /** RFC 3339. */
  readonly created_at: string;
  readonly html_url: string;
}

/** One page of an item's history (`ItemPage` in crates/core/src/mobile/history.rs, #2114). */
export interface ItemPage {
  /** The issue or pull request text; only on the first page. */
  readonly body?: string;
  readonly body_cut?: boolean;
  /** Oldest first. */
  readonly comments: readonly PageComment[];
  /** How many older comments the desktop still has before this page. */
  readonly older: number;
}

/**
 * The page of the item's history before the comment `before` (the oldest one shown), or the
 * newest page with the item's text; only from a desktop that lists `history`.
 */
export function itemPage(
  session: Session,
  item: MobileItem,
  before: number | null,
): Promise<ItemPage> {
  return session.call<ItemPage>({
    op: "item",
    args: { account: item.account, repo: item.repo, number: item.number, before },
  });
}

/** Hides a question until `until` (unix seconds), as the desktop's "Later" (#1876). */
export function snoozeItem(session: Session, item: MobileItem, until: number): Promise<unknown> {
  return session.call({
    op: "snooze",
    args: { account: item.account, repo: item.repo, number: item.number, until },
  });
}

/**
 * Decides one proposed memory entry, as the desktop's "Remember?" card (#2236): remember it
 * (with `text` when edited), remove it (archived) or restore it (Undo after a removal). Only from a
 * desktop that lists `memory`.
 */
export function decideMemory(
  session: Session,
  id: number,
  decision: MemoryDecision,
  text: string | null,
): Promise<MemoryDecided> {
  return session.call<MemoryDecided>({
    op: "remember",
    args: text === null ? { id, decision } : { id, decision, text },
  });
}

/**
 * "Run the check", "Merge anyway" or "Try again" on the card of a merge held back (#3032), as the
 * desktop's card; resolves with the cards afterwards. Only to a desktop that lists `merge_blocks`.
 */
export function actOnMergeBlock(
  session: Session,
  card: PhoneMergeBlock,
  action: MergeBlockAction,
): Promise<readonly PhoneMergeBlock[]> {
  return session.call<readonly PhoneMergeBlock[]>({
    op: "merge_block",
    args: { account: card.account, repo: card.repo, pull: card.pull, action },
  });
}

/** Brings a snoozed question back at once, as the desktop's "Show again" (#2118). */
export function unsnoozeItem(session: Session, item: MobileItem): Promise<unknown> {
  return session.call({
    op: "unsnooze",
    args: { account: item.account, repo: item.repo, number: item.number },
  });
}
