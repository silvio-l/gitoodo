// Types of the question format. The single source of truth is docs/question-format.md.

export const FORMAT_VERSION = 2;
export const MAX_QUESTIONS = 4;
export const MAX_CONTEXT_LINES = 3;
export const MIN_OPTIONS = 2;

export const OPTION_KEYS = ["a", "b", "c", "d"] as const;
export type OptionKey = (typeof OPTION_KEYS)[number];

type YesNo = "yes" | "no";

export const BLOCK_KINDS = ["worker", "approval", "clarification"] as const;
/** Who asks and why; set by the `kind` attribute of the opening marker. */
export type BlockKind = (typeof BLOCK_KINDS)[number];

export interface QuestionOption {
  readonly key: OptionKey;
  readonly label: string;
  /** Text after the dash, describing what happens if this option is chosen. */
  readonly consequence: string | undefined;
}

interface QuestionBase {
  /** 1-based position inside the block; answers refer to it. */
  readonly number: number;
  readonly text: string;
  /** Recommended option keys, `yes`/`no`, or empty if the question has no recommendation. */
  readonly recommended: readonly string[];
}

interface ChoiceQuestion extends QuestionBase {
  readonly kind: "single" | "multiple";
  readonly options: readonly QuestionOption[];
}

interface YesNoQuestion extends QuestionBase {
  readonly kind: "yesno";
}

interface TextQuestion extends QuestionBase {
  readonly kind: "text";
}

export type Question = ChoiceQuestion | YesNoQuestion | TextQuestion;

/** How a block was recognised: exact block, marked block with slips, or question list in running text. */
type Origin = "strict" | "tolerant" | "unmarked";

export interface QuestionBlock {
  readonly version: number;
  /** Identifies the block inside its issue; the answer comment repeats it. */
  readonly id: string;
  readonly kind: BlockKind;
  readonly origin: Origin;
  /** Login of the addressed human (without `@`), if the header line is present. */
  readonly mention: string | undefined;
  readonly addressee: string | undefined;
  readonly context: readonly string[];
  /** ISO date (YYYY-MM-DD) from an optional `Deadline:` line. */
  readonly deadline: string | undefined;
  readonly questions: readonly Question[];
}

export type AnswerValue =
  | { readonly kind: "choice"; readonly keys: readonly OptionKey[] }
  | { readonly kind: "yesno"; readonly value: YesNo }
  | { readonly kind: "text"; readonly text: string }
  /** "Explain in more detail": the question is sent back; `note` says what is unclear (may be empty). */
  | { readonly kind: "explain"; readonly note: string }
  /** "None of these fits": the human's own answer to a single or multiple choice. */
  | { readonly kind: "other"; readonly text: string };

export interface AnswerEntry {
  readonly number: number;
  readonly value: AnswerValue;
}

export interface ParsedAnswer {
  readonly blockId: string;
  readonly entries: readonly AnswerEntry[];
  readonly freeText: string;
}
