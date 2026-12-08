// Pure helpers of the prompt library (#1820): search, order, tags and where a picked prompt goes
// into a text field. The library itself lives in the core (src/core/promptsApi.ts).

import type { Prompt } from "../../core/promptsApi";

/** Folds case and accents, so "uberprufe" finds "Überprüfe". */
function fold(text: string): string {
  return text
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLocaleLowerCase();
}

/**
 * The prompts that hold every word of `query` in their title, tags or text; a word in the title
 * or a tag ranks the prompt before one found only in its text. A `#tag` word matches tags only.
 */
export function searchPrompts(prompts: readonly Prompt[], query: string): Prompt[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...prompts];
  const scored: { prompt: Prompt; score: number; at: number }[] = [];
  prompts.forEach((prompt, at) => {
    const title = fold(prompt.title);
    const tags = prompt.tags.map(fold);
    const text = fold(prompt.text);
    let score = 0;
    for (const word of words) {
      if (word.startsWith("#") && word.length > 1) {
        const tag = word.slice(1);
        if (!tags.some((t) => t.includes(tag))) return;
        score += 2;
        continue;
      }
      if (title.includes(word)) score += 3;
      else if (tags.some((t) => t.includes(word))) score += 2;
      else if (text.includes(word)) score += 1;
      else return;
    }
    scored.push({ prompt, score, at });
  });
  scored.sort((a, b) => b.score - a.score || a.at - b.at);
  return scored.map((s) => s.prompt);
}

/** The picker's order: recently inserted first, the rest by title. */
export function pickerOrder(prompts: readonly Prompt[]): Prompt[] {
  return [...prompts].sort((a, b) => {
    const used = (b.used_ms ?? 0) - (a.used_ms ?? 0);
    if (used !== 0) return used;
    return a.title.localeCompare(b.title, undefined, { sensitivity: "base" });
  });
}

/** The library page's order: by title. */
export function titleOrder(prompts: readonly Prompt[]): Prompt[] {
  return [...prompts].sort((a, b) =>
    a.title.localeCompare(b.title, undefined, { sensitivity: "base" }),
  );
}

/** Every tag of the library once, by name. */
export function allTags(prompts: readonly Prompt[]): string[] {
  const seen = new Map<string, string>();
  for (const prompt of prompts) {
    for (const tag of prompt.tags) {
      const key = tag.toLocaleLowerCase();
      if (!seen.has(key)) seen.set(key, tag);
    }
  }
  return [...seen.values()].sort((a, b) => a.localeCompare(b, undefined, { sensitivity: "base" }));
}

/** The tags typed into the tag field, separated by commas. */
export function parseTags(input: string): string[] {
  return input
    .split(",")
    .map((tag) => tag.trim().replace(/^#+/, "").trim())
    .filter((tag) => tag !== "");
}

/** The first lines of a prompt for a list, as one line. */
export function excerpt(text: string, max = 140): string {
  const flat = text.replace(/\s+/g, " ").trim();
  return flat.length <= max ? flat : `${flat.slice(0, max - 1).trimEnd()}…`;
}

/**
 * `draft` with `text` put in at the selection `[start, end)`: on its own lines when the draft
 * already holds text around it. Returns the new draft and where the caret goes (after the text).
 */
export function insertText(
  draft: string,
  start: number,
  end: number,
  text: string,
): { readonly value: string; readonly caret: number } {
  const from = Math.max(0, Math.min(start, draft.length));
  const to = Math.max(from, Math.min(end, draft.length));
  const before = draft.slice(0, from);
  const after = draft.slice(to);
  const lead = before === "" || before.endsWith("\n") ? "" : "\n\n";
  const tail = after === "" || after.startsWith("\n") ? "" : "\n\n";
  const value = `${before}${lead}${text}${tail}${after}`;
  return { value, caret: before.length + lead.length + text.length };
}
