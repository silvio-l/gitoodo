// The prompt library in the browser demo (#1820): kept in memory, so it starts empty (the page and
// the picker offer the examples then) and is gone on reload. There are no file dialogs in the
// browser, so import and export end as if the dialog had been cancelled.

import type { Prompt, PromptDraft } from "../../core/promptsApi";

type Args = Readonly<Record<string, unknown>>;

let library: Prompt[] = [];
let nextId = 1;

const normalized = (text: string) => text.trim().split(/\s+/).join(" ");

function titleOf(draft: PromptDraft): string {
  const title = draft.title.trim();
  if (title !== "") return title;
  return draft.text.trim().split("\n")[0]?.slice(0, 80) ?? "";
}

function tagsOf(tags: readonly string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of tags) {
    const tag = raw.trim().replace(/^#+/, "");
    if (tag === "" || seen.has(tag.toLowerCase())) continue;
    seen.add(tag.toLowerCase());
    out.push(tag);
  }
  return out.slice(0, 12);
}

function made(draft: PromptDraft): Prompt {
  return {
    id: `demo-${String(nextId++)}`,
    title: titleOf(draft),
    text: draft.text.trim(),
    tags: tagsOf(draft.tags),
  };
}

export const promptHandlers: Readonly<Record<string, (args: Args) => unknown>> = {
  prompt_library: () => library,
  prompt_save: (args) => {
    const id = args["id"] as string | null;
    const draft = args["draft"] as PromptDraft;
    if (draft.text.trim() === "") return { outcome: "refused", reason: "text_empty" };
    if (id === null) {
      const prompt = made(draft);
      library = [...library, prompt];
      return { outcome: "ok", prompts: library, id: prompt.id };
    }
    if (!library.some((p) => p.id === id)) return { outcome: "refused", reason: "unknown" };
    library = library.map((p) =>
      p.id === id
        ? { ...p, title: titleOf(draft), text: draft.text.trim(), tags: tagsOf(draft.tags) }
        : p,
    );
    return { outcome: "ok", prompts: library, id };
  },
  prompt_delete: (args) => {
    library = library.filter((p) => p.id !== args["id"]);
    return library;
  },
  prompt_used: (args) => {
    library = library.map((p) => (p.id === args["id"] ? { ...p, used_ms: Date.now() } : p));
    return null;
  },
  prompt_add_all: (args) => {
    const drafts = args["drafts"] as readonly PromptDraft[];
    const known = new Set(library.map((p) => normalized(p.text)));
    let added = 0;
    let duplicates = 0;
    let skipped = 0;
    for (const draft of drafts) {
      const key = normalized(draft.text);
      if (key === "") {
        skipped++;
        continue;
      }
      if (known.has(key)) {
        duplicates++;
        continue;
      }
      known.add(key);
      library = [...library, made(draft)];
      added++;
    }
    return { prompts: library, added: { added, duplicates, skipped } };
  },
  prompt_import_pick: () => null,
  prompt_export_save: () => null,
};
