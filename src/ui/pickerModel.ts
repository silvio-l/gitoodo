// Pure parts of the identifier picker (#728): filtering, grouping, keyboard moves, the escape
// hatch and the migration of comma-separated legacy text into chips.

/** Group an option is listed under; the order here is the order in the list. */
export type PickerGroup =
  | "trusted"
  | "account"
  | "collaborators"
  | "members"
  | "standard"
  | "labels"
  | "branches"
  | "owners"
  | "milestones"
  | "repos"
  | "recent"
  | "search";

const GROUP_ORDER: readonly PickerGroup[] = [
  "trusted",
  "account",
  "collaborators",
  "members",
  "standard",
  "labels",
  "branches",
  "owners",
  "milestones",
  "repos",
  "recent",
  "search",
];

export interface PickerOption {
  readonly value: string;
  /** What the list and the chip show instead of `value` (a repo's name for its key, #1844). */
  readonly label?: string | null;
  /** Display name beside the value (a person's name, a milestone's due date). */
  readonly name?: string | null;
  /** Label colour as `rrggbb`. */
  readonly color?: string | null;
  readonly group: PickerGroup;
}

export function sameValue(a: string, b: string): boolean {
  return a.localeCompare(b, undefined, { sensitivity: "accent" }) === 0;
}

/** Options without duplicates (the first wins, so an earlier group keeps a person). */
export function uniqueOptions(options: readonly PickerOption[]): PickerOption[] {
  const out: PickerOption[] = [];
  for (const option of options) {
    if (option.value.trim() === "") continue;
    if (!out.some((o) => sameValue(o.value, option.value))) out.push(option);
  }
  return out;
}

/**
 * Options matching `query` in value or name, minus the ones already chosen, in group order;
 * within a group word-start matches come first, the forge's order is kept otherwise.
 */
export function filterOptions(
  options: readonly PickerOption[],
  query: string,
  chosen: readonly string[],
): PickerOption[] {
  const needle = query.trim().replace(/^@/, "").toLowerCase();
  const rank = (o: PickerOption): number => {
    if (needle === "") return 0;
    const value = (o.label ?? o.value).toLowerCase();
    const name = (o.name ?? "").toLowerCase();
    const words = [value, ...name.split(/[\s._-]+/), ...value.split(/[._-]+/)];
    if (words.some((w) => w.startsWith(needle)) || name.startsWith(needle)) return 0;
    if (value.includes(needle) || name.includes(needle)) return 1;
    return -1;
  };
  const scored = uniqueOptions(options)
    .filter((o) => !chosen.some((c) => sameValue(c, o.value)))
    .map((o, i) => ({ o, i, r: rank(o) }))
    .filter(({ r }) => r >= 0);
  scored.sort(
    (a, b) =>
      GROUP_ORDER.indexOf(a.o.group) - GROUP_ORDER.indexOf(b.o.group) || a.r - b.r || a.i - b.i,
  );
  return scored.map(({ o }) => o);
}

export interface OptionGroup {
  readonly group: PickerGroup;
  readonly items: readonly { readonly option: PickerOption; readonly index: number }[];
}

/** Consecutive options of one group, with their index in the flat list. */
export function groupOptions(list: readonly PickerOption[]): OptionGroup[] {
  const out: { group: PickerGroup; items: { option: PickerOption; index: number }[] }[] = [];
  list.forEach((option, index) => {
    const last = out.at(-1);
    if (last?.group === option.group) last.items.push({ option, index });
    else out.push({ group: option.group, items: [{ option, index }] });
  });
  return out;
}

/**
 * The value the escape hatch would take over: the typed text after `normalize`, when it is not
 * already offered or chosen. `null` hides the escape hatch.
 */
export function customValue(
  query: string,
  options: readonly PickerOption[],
  chosen: readonly string[],
  normalize: (raw: string) => string | null,
): string | null {
  const value = normalize(query);
  if (value === null || value === "") return null;
  if (chosen.some((c) => sameValue(c, value))) return null;
  if (options.some((o) => sameValue(o.value, value))) return null;
  return value;
}

/** Login as typed: trimmed, a leading `@` dropped; `null` for characters no forge allows. */
export function normalizeLogin(raw: string): string | null {
  const value = raw.trim().replace(/^@/, "");
  if (value === "") return null;
  return /^[\p{L}\p{N}._-]+$/u.test(value) ? value : null;
}

/** Label, branch or path as typed: trimmed, no control characters. */
export function normalizePlain(raw: string): string | null {
  const value = raw.trim();
  if (value === "") return null;
  // eslint-disable-next-line no-control-regex -- rejecting control characters is the point
  return /[\u0000-\u001f\u007f]/.test(value) ? null : value;
}

/** Next active index for an arrow key; wraps around, `-1` stays "none" until a move. */
export function moveActive(index: number, count: number, key: "ArrowDown" | "ArrowUp"): number {
  if (count === 0) return -1;
  if (key === "ArrowDown") return index < 0 || index >= count - 1 ? 0 : index + 1;
  return index <= 0 ? count - 1 : index - 1;
}

/**
 * Legacy free text to chips: logins split at commas, blanks and new lines with a leading `@`
 * dropped; other values (labels may hold blanks) split at commas and new lines only. Duplicates
 * collapse, the first spelling wins.
 */
export function splitLegacy(text: string, logins: boolean): string[] {
  const parts = text.split(logins ? /[\s,;]+/ : /[,;\n\r]+/);
  const out: string[] = [];
  for (const part of parts) {
    const value = logins ? part.trim().replace(/^@/, "") : part.trim();
    if (value !== "" && !out.some((o) => sameValue(o, value))) out.push(value);
  }
  return out;
}

/** Initials for the avatar disc: the name's first letters, else the login's first one. */
export function initials(value: string, name?: string | null): string {
  const words = (name ?? "").trim().split(/\s+/).filter(Boolean);
  const letters =
    words.length >= 2
      ? [words[0], words.at(-1)].map((w) => Array.from(w ?? "")[0] ?? "")
      : [Array.from(words[0] ?? value)[0] ?? ""];
  return letters.join("").toUpperCase();
}

/** What the combobox knows when a key arrives. */
export interface KeyContext {
  readonly open: boolean;
  /** Active option, `-1` for none; `options` stands for the escape hatch. */
  readonly active: number;
  /** Listed options, without the escape hatch. */
  readonly options: number;
  readonly custom: boolean;
  /** Index of the option equal to the typed text, `-1` for none. */
  readonly exact: number;
  readonly query: string;
  readonly multiple: boolean;
  readonly chosen: number;
}

/** What a key does; every kind but `none` keeps the key from the surrounding form or dialog. */
export type KeyStep =
  | { readonly kind: "move"; readonly active: number }
  | { readonly kind: "pick"; readonly index: number }
  | { readonly kind: "close" }
  | { readonly kind: "clear" }
  | { readonly kind: "removeLast" }
  | { readonly kind: "hold" }
  | { readonly kind: "none" };

/**
 * The combobox keys: arrows open and move (wrapping), Enter takes the active option, the escape
 * hatch or an exact match, Escape closes the popup first and clears the text second, Backspace
 * in an empty multi field removes the last chip. Tab is left to the browser.
 */
export function keyStep(key: string, ctx: KeyContext): KeyStep {
  const count = ctx.options + (ctx.custom ? 1 : 0);
  switch (key) {
    case "ArrowDown":
    case "ArrowUp":
      if (!ctx.open) return { kind: "move", active: key === "ArrowDown" ? 0 : count - 1 };
      return { kind: "move", active: moveActive(ctx.active, count, key) };
    case "Enter":
      if (ctx.open && ctx.active >= 0 && ctx.active < count) {
        return { kind: "pick", index: ctx.active };
      }
      if (ctx.open && ctx.exact >= 0) return { kind: "pick", index: ctx.exact };
      // Typed text that matches nothing never submits the surrounding form.
      return ctx.query.trim() === "" ? { kind: "none" } : { kind: "hold" };
    case "Escape":
      if (ctx.open) return { kind: "close" };
      return ctx.query === "" ? { kind: "none" } : { kind: "clear" };
    case "Backspace":
      return ctx.query === "" && ctx.multiple && ctx.chosen > 0
        ? { kind: "removeLast" }
        : { kind: "none" };
    default:
      return { kind: "none" };
  }
}

/**
 * Whether focusing the field opens the suggestions (#1163). After a pointer press it does, as
 * before. Reached by keyboard it stays closed until Down or a typed key: VoiceOver announces an
 * opening list at once ("expanded, list, 1 item") and cut off the dialog title and the field's
 * own name, so a keyboard user never heard what the field was for.
 */
export function opensOnFocus(modality: string | undefined): boolean {
  return modality !== "keyboard";
}
