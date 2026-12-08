// Files for worker machines in the browser demo: two chosen paths with what they amount to here,
// suggestions from the agents' instructions, and what the worker machine "ubu" holds of them (one
// file in conflict with one of its own, one copy left in place until dismissed). Typed paths count
// as small files. Nothing is read or sent anywhere.

import type { FilesEntry, FilesHostStatus, FilesList, FilesSuggestion } from "../../core/hostsApi";

type Args = Readonly<Record<string, unknown>>;

interface Facts {
  readonly kind: "file" | "folder";
  readonly files: number;
  readonly size: number;
  readonly links: number;
  readonly rels: readonly string[];
  readonly skipped?: FilesEntry["skipped"];
}

const FACTS: Readonly<Record<string, Facts>> = {
  "~/.config/deploy-tool": {
    kind: "folder",
    files: 3,
    size: 6_420,
    links: 1,
    rels: [
      ".config/deploy-tool/access.env",
      ".config/deploy-tool/settings.toml",
      ".config/deploy-tool/targets/staging.toml",
    ],
    skipped: [{ rel: ".config/deploy-tool/cache.db", reason: "too_large" }],
  },
  "~/notes/release.md": {
    kind: "file",
    files: 1,
    size: 1_830,
    links: 0,
    rels: ["notes/release.md"],
  },
};

const SUGGESTIONS: readonly FilesSuggestion[] = [
  { path: "~/.config/deploy-tool/access.env", folder: false, from: ["~/.claude/CLAUDE.md"] },
  {
    path: "~/.config/forge-cli/hosts.yml",
    folder: false,
    from: ["~/.claude/CLAUDE.md", "~/.agents/skills/release/SKILL.md"],
  },
  { path: "~/scripts", folder: true, from: ["~/AGENTS.md"] },
];

let chosen: readonly string[] = ["~/.config/deploy-tool", "~/notes/release.md"];

/** A copy that was changed on "ubu" after its path left the list; shown until dismissed. */
let kept: readonly string[] = ["notes/old-checklist.md"];

function factsOf(path: string): Facts {
  return FACTS[path] ?? { kind: "file", files: 1, size: 512, links: 0, rels: [path.slice(2)] };
}

function list(): FilesList {
  return {
    entries: chosen.map((path) => {
      const facts = factsOf(path);
      return {
        path,
        kind: facts.kind,
        files: facts.files,
        size: facts.size,
        link: false,
        links: facts.links,
        ...(facts.skipped === undefined ? {} : { skipped: facts.skipped }),
      };
    }),
    limits: { entries: 64, file: 1_048_576, files: 500, total: 16_777_216 },
  };
}

/** What the demo's worker machines hold, for the dispatcher status (`at` in seconds). */
export function demoFilesStatus(
  machines: readonly string[],
  at: number,
): Readonly<Record<string, FilesHostStatus>> {
  const rels = chosen.flatMap((path) => factsOf(path).rels);
  if (rels.length === 0 || !machines.includes("ubu")) return {};
  return {
    ubu: {
      on: true,
      at,
      ...(kept.length === 0 ? {} : { kept }),
      files: rels.map((rel) =>
        rel.endsWith("settings.toml")
          ? { rel, state: "conflict", reason: "own_file" }
          : { rel, state: "synced" },
      ),
    },
  };
}

export const satelliteFilesHandlers: Readonly<Record<string, (args: Args) => unknown>> = {
  host_files_list: () => list(),
  host_files_set: (args) => {
    const raw = args["paths"];
    chosen = Array.isArray(raw) ? raw.filter((p): p is string => typeof p === "string") : [];
    return chosen;
  },
  host_files_suggest: () => SUGGESTIONS,
  host_files_dismiss: (args) => {
    const raw = args["paths"];
    const gone = Array.isArray(raw) ? raw : [];
    kept = kept.filter((rel) => !gone.includes(rel));
    return null;
  },
};
