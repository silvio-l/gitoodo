// What the phone's answer form holds per question and the answers it sends; the same answer
// shapes as the desktop card (`CoreAnswer`, crates/core/src/answer.rs).

import type { CoreAnswer } from "../core/types";
import type { Question, QuestionBlock } from "../question/types";
import type { MobileError, MobileItem, SnoozedItem, TaskText } from "./client";
import type { TextKey } from "./texts";

export type Draft =
  | { readonly kind: "choice"; readonly keys: readonly string[] }
  | { readonly kind: "yesno"; readonly yes: boolean }
  | { readonly kind: "text"; readonly text: string }
  | { readonly kind: "explain"; readonly note: string }
  /** "None of these fits": an own answer to a choice instead of its options. */
  | { readonly kind: "other"; readonly text: string };

export type Drafts = Readonly<Record<number, Draft | undefined>>;

/** Picks `key` of a choice question: single replaces, multiple toggles. */
export function pick(question: Question, draft: Draft | undefined, key: string): Draft {
  const keys = draft?.kind === "choice" ? draft.keys : [];
  if (question.kind !== "multiple") return { kind: "choice", keys: [key] };
  return {
    kind: "choice",
    keys: keys.includes(key) ? keys.filter((k) => k !== key) : [...keys, key].sort(),
  };
}

/** The answers of the filled-in questions, in question order. */
export function toAnswers(block: QuestionBlock, drafts: Drafts): readonly CoreAnswer[] {
  const answers: CoreAnswer[] = [];
  for (const question of block.questions) {
    const draft = drafts[question.number];
    const number = question.number;
    if (draft === undefined) continue;
    switch (draft.kind) {
      case "choice":
        if (draft.keys.length > 0) answers.push({ kind: "choice", number, keys: draft.keys });
        break;
      case "yesno":
        answers.push({ kind: "yesno", number, yes: draft.yes });
        break;
      case "text":
        if (draft.text.trim() !== "")
          answers.push({ kind: "text", number, text: draft.text.trim() });
        break;
      case "explain":
        answers.push(
          draft.note.trim() === ""
            ? { kind: "explain", number }
            : { kind: "explain", number, note: draft.note.trim() },
        );
        break;
      case "other":
        if (
          (question.kind === "single" || question.kind === "multiple") &&
          draft.text.trim() !== ""
        )
          answers.push({ kind: "other", number, text: draft.text.trim() });
        break;
    }
  }
  return answers;
}

/** The text a failure shows. */
export function failureText(
  error: MobileError | null,
  action: "close" | null = null,
  app = false,
): TextKey | null {
  if (action === "close") {
    // A refused close says why in the desktop's terms (#1876).
    if (error?.category === "token_forbidden") return "closeForbidden";
    if (error?.category === "close_blocked") return "closeBlocked";
  }
  switch (error?.category) {
    case undefined:
      return null;
    case "outdated":
      // The desktop no longer serves this build: the page reloads the desktop's current one,
      // the app has to be updated from its store (#1894, docs/mobile.md, "Compatibility").
      return app ? "outdatedApp" : "outdated";
    case "desktop_outdated":
      return "desktopOutdated";
    case "unsupported":
      return "unsupported";
    case "code":
      return "notACode";
    case "camera":
      return "cameraMissing";
    case "keychain":
      return "failKeychain";
    case "network":
      return "offline";
    case "local_network":
      return "localNetworkDenied";
    case "unpaired":
      return "lost";
    case "clock":
      return "clock";
    case "expired":
      return "pairExpired";
    case "pairing":
      return "pairUsed";
    default:
      return "failed";
  }
}

/**
 * Where the page pairs (#2218): `field` is the address field of the home-screen web app, `tab`
 * the browser tab that pairs from its address and explains scanning below the failure.
 */
export type PairEntry = "field" | "tab";

/** The failures of the pairing code itself, which the page words for its entry (#2218). */
const PAIR_CODE_TEXTS: Readonly<Record<string, Readonly<Record<PairEntry, TextKey>>>> = {
  code: { field: "fieldNotACode", tab: "tabNotACode" },
  expired: { field: "fieldExpired", tab: "tabExpired" },
  pairing: { field: "fieldUsed", tab: "tabUsed" },
};

/**
 * The text of a pairing code the page could not use, worded for `entry`: at the field it asks
 * for the full address below a new QR code, in the tab it only names the cause because the
 * single scan instruction follows. Null for every other failure.
 */
export function pairCodeText(error: MobileError | null, entry: PairEntry): TextKey | null {
  if (error === null) return null;
  return PAIR_CODE_TEXTS[error.category]?.[entry] ?? null;
}

/** The phone's list in the desktop's sections (#1839): questions, approvals, the other repos. */
export interface Sections {
  readonly questions: readonly MobileItem[];
  readonly approvals: readonly MobileItem[];
  readonly others: readonly MobileItem[];
}

/** Whether `item` waits for the user (a question or an approval), not one folded away. */
function waitsForUser(item: MobileItem): boolean {
  const place: string = item.place ?? "question";
  return place === "question" || place === "approval";
}

/**
 * The keys in `arrived` of items that wait for the user: they chime while the list is in the
 * front (#1898), as a notification would in the background.
 */
export function arrivedWaiting(
  items: readonly MobileItem[],
  arrived: readonly string[],
  key: (item: MobileItem) => string,
): string[] {
  const fresh = new Set(arrived);
  return items.filter((item) => fresh.has(key(item)) && waitsForUser(item)).map(key);
}

/** What the phone knew when a check brought `next` (#2113). */
export interface Arrival {
  /** The keys listed before; `null` for the first list after the start or pairing. */
  readonly before: ReadonlySet<string> | null;
  readonly next: readonly MobileItem[];
  readonly key: (item: MobileItem) => string;
  /** The setting "Sound for new questions". */
  readonly sound: boolean;
  /**
   * The app was in the background since the list before: what came in meanwhile had its
   * notification (with its sound) or waits quietly; the list only marks it "New".
   */
  readonly away: boolean;
}

/**
 * Whether a check that brought a list sounds once (#2113): a question or approval the phone had
 * not listed came in while the app was in the front and the sound is on. The first list after
 * the start or pairing, a list without anything new and many arrivals at once ring once or not.
 */
export function arrivalSounds({ before, next, key, sound, away }: Arrival): boolean {
  if (!sound || away || before === null) return false;
  const arrived = next.map(key).filter((k) => !before.has(k));
  return arrivedWaiting(next, arrived, key).length > 0;
}

/** `items` split by their place; inside a section the newest wait comes first, as on the desktop. */
export function sections(items: readonly MobileItem[]): Sections {
  const newest = (list: MobileItem[]) =>
    list.sort((a, b) => Date.parse(b.waiting_since) - Date.parse(a.waiting_since));
  // A place a newer desktop added is shown among the others rather than dropped.
  const placeOf = (item: MobileItem): string => {
    const place: string = item.place ?? "question";
    return place === "question" || place === "approval" ? place : "other";
  };
  const of = (place: string) => newest(items.filter((item) => placeOf(item) === place));
  return { questions: of("question"), approvals: of("approval"), others: of("other") };
}

/**
 * The full screen for a desktop the phone cannot talk to (docs/mobile.md, "Compatibility"): the
 * computer's Gitoodo is too old for this build, or (in the app) the app is too old for the
 * computer. The page in a browser reloads the desktop's own instead (`failureText`).
 */
export interface VersionScreen {
  readonly title: TextKey;
  readonly text: TextKey;
}

export function versionScreen(error: MobileError | null, app: boolean): VersionScreen | null {
  if (error?.category === "desktop_outdated") {
    return { title: "desktopOutdatedTitle", text: "desktopOutdated" };
  }
  if (error?.category === "outdated" && app) {
    return { title: "outdatedTitle", text: "outdatedApp" };
  }
  return null;
}

/**
 * The banner over the list when the desktop speaks a newer protocol than this build: everything
 * still works, a newer app (or, for an old page, a reload) brings the rest. `null` once dismissed.
 */
export function newerText(newer: boolean, dismissed: boolean, app: boolean): TextKey | null {
  if (!newer || dismissed) return null;
  return app ? "newerApp" : "newerPage";
}

/** What waits for an answer: the questions and approvals; the other repos count nowhere (#897). */
export function waitingCount(list: Sections): number {
  return list.questions.length + list.approvals.length;
}

/** What the install card offers (#1855): nothing, the browser's own prompt, or the steps. */
export type InstallWay = "installed" | "prompt" | "ios" | "android" | "other";

/**
 * How this phone puts the web app on its home screen: hidden once it runs from there
 * (`standalone`), the browser's install prompt where it offers one, otherwise the menu steps
 * of the phone's system. iPadOS reports a Mac, so a Mac with a touch screen counts as iOS.
 */
export function installWay(env: {
  readonly standalone: boolean;
  readonly canPrompt: boolean;
  readonly userAgent: string;
  readonly touchPoints: number;
}): InstallWay {
  if (env.standalone) return "installed";
  if (env.canPrompt) return "prompt";
  return phoneSystem(env);
}

/** The phone's system by its browser: iPadOS reports a Mac, so a Mac with touch counts as iOS. */
export function phoneSystem(env: {
  readonly userAgent: string;
  readonly touchPoints: number;
}): "ios" | "android" | "other" {
  const ua = env.userAgent;
  if (/iPhone|iPad|iPod/.test(ua) || (ua.includes("Macintosh") && env.touchPoints > 1)) {
    return "ios";
  }
  if (ua.includes("Android")) return "android";
  return "other";
}

/**
 * The note for an answer the desktop refused because the question was answered first (#1873):
 * on the computer (`host`), on another phone or on the forge. `null` for any other failure.
 */
export function alreadyAnswered(
  error: MobileError,
  host: string,
): { readonly key: TextKey; readonly vars: Readonly<Record<string, string>> } | null {
  if (error.category !== "already_answered") return null;
  const by = (error.data as { by?: { via?: unknown; name?: unknown } } | null | undefined)?.by;
  if (by?.via === "phone" && typeof by.name === "string") {
    return { key: "alreadyAnsweredDevice", vars: { device: by.name } };
  }
  if (by?.via === "forge") return { key: "alreadyAnsweredForge", vars: {} };
  return { key: "alreadyAnsweredHost", vars: { host } };
}

/** Whether `item` is still in the desktop's list: gone means answered elsewhere or changed. */
export function stillListed(items: readonly MobileItem[], item: MobileItem): boolean {
  return items.some(
    (other) =>
      other.account === item.account && other.repo === item.repo && other.number === item.number,
  );
}

/** The fixed lines of the comment that finishes a task (the tasks texts the desktop writes). */
type TaskLine = "noteDone" | "noteHandBack" | "noteHandBackWith" | "remark" | "instruction";

/**
 * The comment that finishes a task from the phone (#1876), as the desktop's task card writes it
 * (`taskComment` in src/views/detail/taskNote.ts): the fixed lead and the person's optional note,
 * a hand-back's note marked as an instruction to the worker. `line` gives the fixed words.
 */
export function taskText(
  how: "done" | "hand_back",
  note: string,
  line: (key: TaskLine) => string,
): TaskText {
  const text = note.trim() === "" ? null : note.trim();
  if (how === "done") {
    return { lead: line("noteDone"), note: text, label: text === null ? null : line("remark") };
  }
  return {
    lead: text === null ? line("noteHandBack") : line("noteHandBackWith"),
    note: text,
    label: text === null ? null : line("instruction"),
  };
}

/**
 * The snoozed questions in the order they wake up, soonest first (#2118). They count nowhere:
 * `waitingCount` knows only the sections of the list, as the desktop's counters and the app
 * icon's badge do.
 */
export function snoozedSorted(items: readonly SnoozedItem[] | undefined): readonly SnoozedItem[] {
  return [...(items ?? [])].sort((a, b) => a.until - b.until);
}
