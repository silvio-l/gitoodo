// The memory page in the browser demo (#2075): a small memory with every kind and status, one
// optimisation run with an applied, a waiting and a reported change and a rule cut, kept in
// memory and changed like the core would (`gitoodo_core::memory::page`). `?memory=empty` starts
// without entries and runs.

import {
  estimateTokens,
  MAX_NOTE_CHARS,
  type MemoryBatchChange,
  type MemoryCard,
  type MemoryDocument,
  type MemoryDocumentInput,
  type AdoptedDocument,
  type FolderFile,
  type ScanProposal,
  type DiscoveredProposal,
  type MemoryInboxReply,
  type MemoryInboxRequest,
  type MemoryEntry,
  type MemoryKind,
  type MemoryReply,
  type MemoryRequest,
  type MemoryScope,
  type MemoryVersion,
  type OptimizeChange,
  type OptimizeRun,
} from "../../core/memoryApi";

type Args = Readonly<Record<string, unknown>>;

const APP: MemoryScope = { type: "repo", account: "github", repo: "acme/web-app" };
const API: MemoryScope = { type: "repo", account: "github", repo: "acme/billing-api" };
const REPOS: readonly MemoryScope[] = [APP, API];

const DAY = 86_400_000;
const iso = (daysAgo: number) => new Date(Date.now() - daysAgo * DAY).toISOString();

interface Stored {
  entry: MemoryEntry;
  history: MemoryVersion[];
}

let entries: Stored[] = [];
let runs: OptimizeRun[] = [];
let requested = false;
let nextId = 1;
/** The worker run each proposal came from, as the core records it (#2236). */
let runOf = new Map<number, string>();
/** Reference documents (internal-notes) and whether the scan is still offered. */
let documents: MemoryDocument[] = [];
let nextDocument = 1;
let scanOffered = true;
/** The entry that only points to a file this computer cannot read, and that file. */
let pointer: { id: number; target: string } | null = null;
/** Paths the person dismissed in "Find proposals"; they stay out (`discover::dismiss`). */
let dismissed: string[] = [];

function documentOf(input: MemoryDocumentInput, id: number, at: string): MemoryDocument {
  return {
    id,
    title: input.title.trim(),
    summary: input.summary.trim(),
    aliases: input.aliases,
    text: input.text.trim(),
    source: input.source ?? null,
    origin: "human",
    status: "active",
    use_count: 0,
    last_used: null,
    created: at,
    updated: at,
    version: 1,
    tokens: estimateTokens(input.text),
  };
}

/** `documents::validate` as far as the demo needs it. */
function checkDocument(input: MemoryDocumentInput, id: number | undefined): MemoryReply["refused"] {
  const title = input.title.trim();
  if (title === "") return { code: "no_title" };
  if (Array.from(title).length > 120) {
    return { code: "title_too_long", chars: Array.from(title).length, max: 120 };
  }
  const summary = input.summary.trim();
  if (summary === "") return { code: "no_summary" };
  if (Array.from(summary).length > 300) {
    return { code: "summary_too_long", chars: Array.from(summary).length, max: 300 };
  }
  if (input.text.trim() === "") return { code: "empty" };
  const chars = Array.from(input.text.trim()).length;
  if (chars > 50_000) return { code: "too_long", chars, max: 50_000 };
  if (SECRET.test(input.text)) return { code: "secret", kind: "token_prefix" };
  const names = [title, ...input.aliases].map((n) => n.toLowerCase());
  const clash = documents.find(
    (d) =>
      d.id !== id &&
      d.status === "active" &&
      [d.title, ...d.aliases].some((n) => names.includes(n.toLowerCase())),
  );
  return clash === undefined ? null : { code: "duplicate_document", name: clash.title };
}

/** What "Find proposals" turns up in the demo: made-up paths, no one's real documents. */
const DISCOVERED: readonly DiscoveredProposal[] = [
  {
    path: "~/standards/quality",
    kind: "folder",
    chain: ["~/.claude/CLAUDE.md", "~/standards/design.md", "~/standards/quality"],
    size: 18_400,
    files: 6,
    title: "Quality standards",
    problem: null,
  },
  {
    path: "~/notes/glossary.md",
    kind: "file",
    chain: ["~/code/acme/web-app/AGENTS.md", "~/notes/glossary.md"],
    size: 3_100,
    files: 0,
    title: "Glossary",
    problem: null,
  },
  {
    path: "~/notes/release-checklist.md",
    kind: "file",
    chain: ["~/.claude/CLAUDE.md", "~/notes/release-checklist.md"],
    size: 72_000,
    files: 0,
    title: "Release checklist",
    problem: { code: "too_long", chars: 71_500, max: 50_000 },
  },
  {
    path: "~/.agents/skills/premium-check",
    kind: "folder",
    chain: ["~/.claude/skills", "~/.agents/skills/premium-check"],
    size: 9_800,
    files: 3,
    title: "premium-check",
    problem: null,
    skill: true,
  },
];

/** A typed folder like `~/.config`: notes beside what looks like credentials (made-up names). */
const CONFIG_FILES: readonly FolderFile[] = [
  { path: "cloudflare/api.env", heading: "", size: 0, tokens: 0, skipped: "secret_name" },
  {
    path: "editor/conventions.md",
    heading: "Editor conventions",
    size: 2_400,
    tokens: 600,
  },
  { path: "gcloud/", heading: "", size: 0, tokens: 0, skipped: "secret_name" },
  { path: "release/signing.key", heading: "", size: 0, tokens: 0, skipped: "secret_name" },
  { path: "shell/aliases.md", heading: "Shell aliases", size: 1_200, tokens: 300 },
  { path: "standards/premium.md", heading: "What premium means", size: 3_600, tokens: 900 },
];

/** Subfolders the demo offers instead of the home folder. */
const HOME_CHOICES = ["~/notes", "~/standards"] as const;

/** The base name of a typed path. */
function baseName(path: string): string {
  return path.replace(/\/+$/u, "").split("/").at(-1) ?? path;
}

/** The files of the demo's quality folder: relative name and first heading. */
const QUALITY_FILES = [
  ["accessibility.md", "Accessibility"],
  ["copy.md", "How we write"],
  ["layout/spacing.md", "Spacing and grids"],
  ["layout/type.md", "Type scale"],
  ["premium.md", "What premium means"],
  ["release.md", "Before a release"],
] as const;

function discovered(): DiscoveredProposal[] {
  const known = documents.flatMap((d) => [d.source, d.folder ?? null]);
  return DISCOVERED.filter((p) => !known.includes(p.path) && !dismissed.includes(p.path));
}

/** What `adopt` gives back in the demo: the refusal, or the document it added. */
interface AdoptOutcome {
  readonly refused: MemoryReply["refused"];
  readonly adopted?: AdoptedDocument;
}

/** `discover::adopt` as far as the demo needs it. */
function adopt(path: string, title: string | undefined, aliases: readonly string[]): AdoptOutcome {
  const typed = path.trim().replace(/\/+$/u, "");
  if (typed === "~" || typed === "" || typed === "/" || /^\/(Users|home)\/[^/]+$/u.test(typed)) {
    return {
      refused: { code: "not_adoptable", reason: "too_broad", choices: [...HOME_CHOICES] },
    };
  }
  const credentials = typed.split("/").find((part) => [".ssh", ".aws", ".gnupg"].includes(part));
  if (credentials !== undefined) {
    return {
      refused: {
        code: "not_adoptable",
        reason: "secret",
        rule: { rule: "credential_folder", name: credentials },
      },
    };
  }
  if (
    /(^|\/)(\.env[^/]*|[^/]+\.(env|key|pem|p8|p12)|[^/]*[_-]?token(\.txt|\.json)?)$/u.test(typed)
  ) {
    return {
      refused: {
        code: "not_adoptable",
        reason: "secret",
        rule: { rule: "secret_name", name: baseName(typed) },
      },
    };
  }
  if (typed === "~/.config") return adoptConfig(title, aliases);
  if ((HOME_CHOICES as readonly string[]).includes(typed)) {
    return adoptPlainFolder(typed, title, aliases);
  }
  return { refused: adoptProposal(path, title, aliases) };
}

/** A typed folder that holds what looks like credentials: taken without them. */
function adoptConfig(title: string | undefined, aliases: readonly string[]): AdoptOutcome {
  const name = title === undefined || title.trim() === "" ? "config" : title.trim();
  const readable = CONFIG_FILES.filter((f) => f.skipped === undefined);
  const input = {
    title: name,
    summary: `Folder of ${readable.length} files: ${readable.map((f) => f.heading).join("; ")}`,
    aliases: [...aliases],
    text: [
      `Folder with ${readable.length} files. A file's full text: \`gitoodo knowledge show "${name}/<file>"\`.`,
      ...readable.map((f) => `- ${f.path}: ${f.heading} [≈ ${f.tokens} tokens]`),
      `(${CONFIG_FILES.length - readable.length} files skipped: too large, no text, or what looks like a secret.)`,
    ].join("\n"),
    source: "~/.config",
  };
  const refused = checkDocument(input, undefined);
  if (refused !== null) return { refused };
  const doc: MemoryDocument = {
    ...documentOf(input, nextDocument++, new Date().toISOString()),
    folder: "/home/you/.config",
    files: CONFIG_FILES,
  };
  documents.push(doc);
  const leftOut = CONFIG_FILES.filter((f) => f.skipped !== undefined).map((f) => f.path);
  return { refused: null, adopted: { id: doc.id, title: doc.title, left_out: leftOut } };
}

/** One of the offered subfolders: a small folder without anything left out. */
function adoptPlainFolder(
  path: string,
  title: string | undefined,
  aliases: readonly string[],
): AdoptOutcome {
  const name = title === undefined || title.trim() === "" ? baseName(path) : title.trim();
  const files: FolderFile[] = [
    { path: "overview.md", heading: `About ${name}`, size: 1_800, tokens: 450 },
    { path: "terms.md", heading: "Terms we use", size: 2_200, tokens: 550 },
  ];
  const input = {
    title: name,
    summary: `Folder of 2 files: ${files.map((f) => f.heading).join("; ")}`,
    aliases: [...aliases],
    text: files.map((f) => `- ${f.path}: ${f.heading}`).join("\n"),
    source: path,
  };
  const refused = checkDocument(input, undefined);
  if (refused !== null) return { refused };
  const doc: MemoryDocument = {
    ...documentOf(input, nextDocument++, new Date().toISOString()),
    folder: path.replace(/^~/u, "/home/you"),
    files,
  };
  documents.push(doc);
  return { refused: null, adopted: { id: doc.id, title: doc.title, left_out: [] } };
}

/** A discovered proposal taken over. */
function adoptProposal(
  path: string,
  title: string | undefined,
  aliases: readonly string[],
): MemoryReply["refused"] {
  const p = DISCOVERED.find((d) => d.path === path.trim());
  if (p === undefined) return { code: "not_adoptable", reason: "missing" };
  if (p.problem?.code === "too_long") {
    return { code: "too_long", chars: p.problem.chars, max: p.problem.max };
  }
  const at = new Date().toISOString();
  const name = title === undefined || title.trim() === "" ? p.title : title.trim();
  if (p.skill === true) {
    const files: FolderFile[] = [
      { path: "SKILL.md", heading: "Premium check", size: 4_200, tokens: 1_050 },
      { path: "references/bar.md", heading: "The premium bar", size: 3_900, tokens: 975 },
      { path: "references/checklist.md", heading: "Checklist", size: 1_700, tokens: 425 },
    ];
    const input = {
      title: name,
      summary: "What premium means for our apps and how to check a screen against it.",
      aliases: [...aliases],
      text: files.map((f) => `- ${f.path}: ${f.heading}`).join("\n"),
      source: p.path,
    };
    const refused = checkDocument(input, undefined);
    if (refused !== null) return refused;
    documents.push({
      ...documentOf(input, nextDocument++, at),
      folder: "/home/you/.agents/skills/premium-check",
      files,
    });
    return null;
  }
  if (p.kind === "folder") {
    const files = QUALITY_FILES.map(([file, heading]) => ({
      path: file,
      heading,
      size: 3_000,
      tokens: 750,
    }));
    const text = [
      `Index of the reference folder "${name}" (${files.length} files):`,
      ...files.map((f) => `- ${f.path}: ${f.heading}`),
      `Read one with: gitoodo knowledge show "${name}/<file>"`,
    ].join("\n");
    const input = {
      title: name,
      summary: `Folder of ${files.length} files: ${files.map((f) => f.heading).join("; ")}`.slice(
        0,
        300,
      ),
      aliases: [...aliases, "quality"],
      text,
      source: p.path,
    };
    const refused = checkDocument(input, undefined);
    if (refused !== null) return refused;
    documents.push({
      ...documentOf(input, nextDocument++, at),
      folder: "/home/you/standards/quality",
      files,
    });
    return null;
  }
  const input = {
    title: name,
    summary: "The words this team uses and what they mean.",
    aliases: [...aliases],
    text: "# Glossary\n\nPremium: a release that passes every check in the quality standards.",
    source: p.path,
  };
  const refused = checkDocument(input, undefined);
  if (refused !== null) return refused;
  documents.push(documentOf(input, nextDocument++, at));
  return null;
}

const PROPOSALS: readonly ScanProposal[] = [
  {
    source: "~/.claude/CLAUDE.md",
    found_as: "instructions",
    title: "Personal instructions (CLAUDE.md)",
    summary: "Answer in German; keep commits small.",
    aliases: [],
    text: "# Personal notes\n\nAnswer in German; keep commits small.\nThe design standard is in ~/standards/design.md.",
    tokens: 30,
    known: false,
    problem: null,
  },
  {
    source: "~/standards/design.md",
    found_as: "referenced",
    title: "Design standard",
    summary: "What every app of ours must meet before a release.",
    aliases: [],
    text: "# Design standard\n\nWhat every app of ours must meet before a release.",
    tokens: 25,
    known: false,
    problem: null,
  },
];

function version(
  entry: MemoryEntry,
  change: MemoryVersion["change"],
  origin: MemoryVersion["origin"],
  at: string,
): MemoryVersion {
  return {
    version: entry.version,
    at,
    change,
    origin,
    scope: entry.scope,
    kind: entry.kind,
    text: entry.text,
    status: entry.status,
    pinned: entry.pinned,
    note: null,
  };
}

function seed(
  scope: MemoryScope,
  kind: MemoryKind,
  text: string,
  more: Partial<MemoryEntry> & { readonly daysAgo: number },
): Stored {
  const at = iso(more.daysAgo);
  const entry: MemoryEntry = {
    id: nextId++,
    scope,
    kind,
    text,
    origin: "worker",
    status: "active",
    pinned: false,
    use_count: 0,
    last_used: null,
    created: at,
    updated: at,
    version: 1,
    tokens: estimateTokens(text),
    note: null,
    seen_in: 1,
    ...more,
  };
  return { entry, history: [version({ ...entry, version: 1 }, "created", entry.origin, at)] };
}

/** Adds the global entry that only points to a file this computer cannot read. */
function seedPointer(): void {
  const stored = seed(
    { type: "global" },
    "location",
    "The design standard for every app is in ~/standards/design.md.",
    { origin: "human", use_count: 3, last_used: iso(4), daysAgo: 40 },
  );
  entries.push(stored);
  pointer = { id: stored.entry.id, target: "~/standards/design.md" };
}

function reset(): void {
  nextId = 1;
  requested = false;
  runOf = new Map();
  nextDocument = 1;
  scanOffered = true;
  pointer = null;
  dismissed = [];
  const search = typeof location === "undefined" ? "" : location.search;
  if (new URLSearchParams(search).get("memory") === "empty") {
    entries = [];
    runs = [];
    documents = [];
    return;
  }
  documents = [
    {
      ...documentOf(
        {
          title: "House style",
          summary: "How texts in apps, docs and issues are written.",
          aliases: ["Schreibstil", "writing style"],
          text: "Short sentences, active voice, no filler. Address the reader directly.",
          source: "house-style.md",
        },
        nextDocument++,
        iso(10),
      ),
      use_count: 4,
      last_used: iso(1),
    },
  ];
  entries = [
    seed(
      { type: "global" },
      "location",
      "Dev forge token: login keychain, service `forge-dev`, account `ci`.",
      { origin: "human", pinned: true, use_count: 42, last_used: iso(0.2), daysAgo: 30 },
    ),
    seed(
      { type: "global" },
      "preference",
      "Merges into dev are fast-forward only: rebase the branch onto origin/dev first.",
      { origin: "human", use_count: 31, last_used: iso(1), daysAgo: 25 },
    ),
    seed(APP, "procedure", "On Windows, check installer path handling in a clean test profile.", {
      use_count: 6,
      last_used: iso(3),
      daysAgo: 12,
    }),
    seed(APP, "fact", "The e2e tests need the dev forge on port 3300.", {
      use_count: 9,
      last_used: iso(2),
      daysAgo: 20,
    }),
    seed(
      API,
      "procedure",
      "Run `npm run db:reset` before the integration tests; they expect an empty schema.",
      { status: "proposed", seen_in: 2, daysAgo: 2 },
    ),
    seed(
      { type: "global" },
      "procedure",
      "Signing fails without network: build unsigned for local checks, sign only in the release job.",
      { status: "proposed", daysAgo: 1 },
    ),
    seed(
      { type: "global" },
      "fact",
      "UI checks need the lab Mac; start the test app there, never on the main machine.",
      { status: "proposed", daysAgo: 1 },
    ),
    seed(API, "fact", "The staging database is reset every night at 02:00.", {
      status: "disputed",
      note: "github/acme/billing-api#311: staging is no longer reset since the move to the new host",
      use_count: 4,
      last_used: iso(9),
      daysAgo: 60,
    }),
    seed({ type: "global" }, "location", "The old test server answers on port 8080.", {
      status: "archived",
      use_count: 1,
      last_used: iso(150),
      daysAgo: 200,
      origin: "worker",
    }),
  ];
  const wordy = entries[3]?.entry;
  const pinned = entries[0]?.entry;
  const old = entries[8]?.entry;
  seedPointer();
  // Both global proposals came from one worker run (#2236): one "Remember?" card.
  runOf = new Map(
    entries
      .filter((s) => s.entry.status === "proposed" && s.entry.scope.type === "global")
      .map((s) => [s.entry.id, "run:demo-412"]),
  );
  const before = (e: MemoryEntry | undefined) =>
    e === undefined
      ? []
      : [
          {
            id: e.id,
            version: e.version,
            text: e.text,
            status: e.status,
            pinned: e.pinned,
            human: e.origin === "human",
          },
        ];
  const changes: OptimizeChange[] = [
    {
      index: 1,
      action: "archive",
      entries: before(old).map((b) => ({ ...b, status: "active" })),
      text: null,
      reason: "Not used for 150 days; the server was switched off.",
      tokens_before: old?.tokens ?? 0,
      tokens_after: 0,
      protected: false,
      state: "applied",
      note: null,
      diff: `- ${old?.text ?? ""}`,
    },
    {
      index: 2,
      action: "shorten",
      entries: before(pinned),
      text: "Dev forge token: login keychain `forge-dev` / `ci`.",
      reason: "Same location in fewer words.",
      tokens_before: pinned?.tokens ?? 0,
      tokens_after: estimateTokens("Dev forge token: login keychain `forge-dev` / `ci`."),
      protected: true,
      state: "pending",
      note: null,
      diff: `- ${pinned?.text ?? ""}\n+ Dev forge token: login keychain \`forge-dev\` / \`ci\`.`,
    },
    {
      index: 3,
      action: "conflict",
      entries: before(wordy),
      text: null,
      reason: "Another entry says the e2e forge listens on port 3000.",
      tokens_before: 0,
      tokens_after: 0,
      protected: false,
      state: "reported",
      note: null,
      diff: "",
    },
  ];
  const ruleBefore =
    "When you need a human decision, run `gitoodo ask` instead of guessing; it reads one JSON object on stdin.";
  const ruleAfter = "Need a human decision? Run `gitoodo ask` (one JSON object on stdin).";
  runs = [
    {
      id: 1,
      at: iso(0.5),
      changes,
      cuts: [
        {
          index: 1,
          rule: "ask",
          text: ruleAfter,
          reason: "Same instruction, fewer words.",
          tokens_before: estimateTokens(ruleBefore),
          tokens_after: estimateTokens(ruleAfter),
          diff: `- ${ruleBefore}\n+ ${ruleAfter}`,
          state: "proposed",
        },
      ],
      skipped: ["change 4: entries of different scopes are not merged"],
      savings: { applied: 0, pending: 0, cuts: 0 },
    },
  ];
}

function savings(run: OptimizeRun): OptimizeRun["savings"] {
  const sum = (state: OptimizeChange["state"]) =>
    run.changes
      .filter((c) => c.state === state)
      .reduce((n, c) => n + c.tokens_before - c.tokens_after, 0);
  return {
    applied: sum("applied"),
    pending: sum("pending"),
    cuts: run.cuts
      .filter((c) => c.state === "proposed")
      .reduce((n, c) => n + c.tokens_before - c.tokens_after, 0),
  };
}

function view(): MemoryReply["view"] {
  const order = [...entries].sort(
    (a, b) => Number(b.entry.pinned) - Number(a.entry.pinned) || a.entry.id - b.entry.id,
  );
  const live = pointer;
  const inUse = (s: Stored) => s.entry.status === "active" || s.entry.status === "proposed";
  const pointed =
    live === null ? [] : entries.filter((s) => s.entry.id === live.id && inUse(s)).map(() => live);
  return {
    entries: order.map((s) => s.entry),
    runs: [...runs].reverse().map((r) => ({ ...r, savings: savings(r) })),
    requested,
    job_off: false,
    repos: REPOS,
    documents: [...documents].sort(
      (a, b) => Number(a.status === "archived") - Number(b.status === "archived") || a.id - b.id,
    ),
    pointers: pointed,
    scan_offered: scanOffered,
  };
}

function find(id: number): Stored | undefined {
  return entries.find((s) => s.entry.id === id);
}

/** Writes `fields` as a new version, as `Store::edit` does; nothing new records nothing. */
function write(
  stored: Stored,
  fields: Partial<Pick<MemoryEntry, "scope" | "kind" | "text" | "status" | "pinned">>,
  change: MemoryVersion["change"] | null,
  origin: MemoryVersion["origin"] = "human",
): void {
  const old = stored.entry;
  const next = { ...old, ...fields };
  if (
    JSON.stringify([next.scope, next.kind, next.text, next.status, next.pinned]) ===
    JSON.stringify([old.scope, old.kind, old.text, old.status, old.pinned])
  ) {
    return;
  }
  const at = new Date().toISOString();
  const kind =
    change ??
    (old.status === next.status
      ? "edited"
      : next.status === "archived"
        ? "archived"
        : old.status === "archived" || old.status === "disputed"
          ? "restored"
          : old.status === "proposed" && next.status === "active"
            ? "approved"
            : "edited");
  stored.entry = {
    ...next,
    note: next.status === "disputed" ? old.note : null,
    // A note for the optimisation goes with an entry that leaves use.
    review: next.status === "archived" ? null : (old.review ?? null),
    tokens: estimateTokens(next.text),
    updated: at,
    version: old.version + 1,
  };
  stored.history.push(version(stored.entry, kind, origin, at));
}

const SECRET =
  /(ghp_|github_pat_|glpat-|sk-ant-)\w+|-----BEGIN [A-Z ]*PRIVATE KEY-----|(password|token|secret)\s*[:=]\s*\S{6,}/i;

function checkText(text: string): MemoryReply["refused"] {
  const trimmed = text.trim();
  if (trimmed === "") return { code: "empty" };
  const chars = Array.from(trimmed).length;
  if (chars > 2000) return { code: "too_long", chars, max: 2000 };
  if (SECRET.test(trimmed)) return { code: "secret", kind: "token_prefix" };
  return null;
}

function apply(
  request: MemoryRequest,
): Pick<MemoryReply, "refused" | "history" | "extracted" | "proposals" | "discovered" | "adopted"> {
  const none = { refused: null, history: null };
  const gone = (id: number) => ({ refused: { code: "not_found", id } as const, history: null });
  const newestFirst = (s: Stored) => [...s.history].reverse();
  switch (request.action) {
    case "list":
      return none;
    case "add": {
      const refused = checkText(request.text);
      if (refused !== null) return { refused, history: null };
      const stored = seed(request.scope, request.kind, request.text.trim(), {
        origin: "human",
        pinned: request.pinned,
        daysAgo: 0,
      });
      entries.push(stored);
      return none;
    }
    case "edit": {
      const stored = find(request.id);
      if (stored === undefined) return gone(request.id);
      if (request.text !== undefined) {
        const refused = checkText(request.text);
        if (refused !== null) return { refused, history: null };
      }
      write(
        stored,
        {
          ...(request.scope === undefined ? {} : { scope: request.scope }),
          ...(request.kind === undefined ? {} : { kind: request.kind }),
          ...(request.text === undefined ? {} : { text: request.text.trim() }),
          ...(request.status === undefined ? {} : { status: request.status }),
          ...(request.pinned === undefined ? {} : { pinned: request.pinned }),
        },
        null,
      );
      return none;
    }
    case "batch":
      return { refused: changeMany(request.ids, request), history: null };
    case "delete": {
      for (const id of request.ids) {
        const stored = find(id);
        if (stored === undefined) return gone(id);
        if (stored.entry.status !== "archived") {
          return { refused: { code: "not_archived", id }, history: null };
        }
      }
      entries = entries.filter((s) => !request.ids.includes(s.entry.id));
      return none;
    }
    case "history": {
      const stored = find(request.id);
      return stored === undefined
        ? gone(request.id)
        : { refused: null, history: newestFirst(stored) };
    }
    case "revert": {
      const stored = find(request.id);
      if (stored === undefined) return gone(request.id);
      const old = stored.history.find((v) => v.version === request.version);
      if (old === undefined) {
        return {
          refused: { code: "no_version", id: request.id, version: request.version },
          history: null,
        };
      }
      write(
        stored,
        {
          scope: old.scope,
          kind: old.kind,
          text: old.text,
          status: old.status,
          pinned: old.pinned,
        },
        "reverted",
      );
      return { refused: null, history: newestFirst(stored) };
    }
    case "optimize":
      requested = true;
      return none;
    case "approve":
    case "reject":
    case "undo":
      return request.cut === undefined ? runAction(request) : cutAction(request, request.cut);
    case "remove_entries":
      return { refused: removeEntries(request.run, request.change), history: null };
    case "review":
      return { refused: review(request.ids, request.text), history: null };
    case "save_document": {
      const refused = checkDocument(request.document, request.id);
      if (refused !== null) return { refused, history: null };
      const at = new Date().toISOString();
      if (request.id === undefined) {
        documents.push(documentOf(request.document, nextDocument++, at));
      } else {
        const old = documents.find((d) => d.id === request.id);
        if (old === undefined) return gone(request.id);
        documents = documents.map((d) =>
          d === old
            ? {
                ...documentOf(request.document, old.id, old.created),
                use_count: old.use_count,
                last_used: old.last_used,
                updated: at,
                version: old.version + 1,
              }
            : d,
        );
      }
      if (request.replaces !== undefined) {
        const stored = find(request.replaces);
        if (stored !== undefined) write(stored, { status: "archived" }, null);
      }
      return none;
    }
    case "document_status": {
      const doc = documents.find((d) => d.id === request.id);
      if (doc === undefined) return gone(request.id);
      const status = request.active ? "active" : "archived";
      documents = documents.map((d) => (d === doc ? { ...d, status } : d));
      return none;
    }
    case "delete_document": {
      const doc = documents.find((d) => d.id === request.id);
      if (doc === undefined) return gone(request.id);
      if (doc.status !== "archived") {
        return { refused: { code: "not_archived", id: request.id }, history: null };
      }
      documents = documents.filter((d) => d !== doc);
      return none;
    }
    case "read_pdf":
      // The demo has no PDF reader: the app reads the PDF's text in the core.
      return { refused: { code: "no_pdf_text" }, history: null };
    case "scan": {
      const known = documents.map((d) => d.source);
      return {
        refused: null,
        history: null,
        proposals: PROPOSALS.map((p) => ({ ...p, known: known.includes(p.source) })),
      };
    }
    case "scan_done":
      scanOffered = false;
      return none;
    case "discover":
      return { ...none, discovered: discovered() };
    case "adopt": {
      const outcome = adopt(request.path, request.title, request.aliases ?? []);
      if (outcome.refused !== null) return { refused: outcome.refused, history: null };
      return {
        ...none,
        discovered: discovered(),
        ...(outcome.adopted === undefined ? {} : { adopted: outcome.adopted }),
      };
    }
    case "dismiss":
      if (!dismissed.includes(request.path)) dismissed.push(request.path);
      return { ...none, discovered: discovered() };
  }
}

/** `Store::review_entries`: a note on entries in use; their waiting proposals are set aside. */
function review(ids: readonly number[], text: string): MemoryReply["refused"] {
  const note = text.trim();
  const chars = Array.from(note).length;
  if (chars > MAX_NOTE_CHARS) return { code: "note_too_long", chars, max: MAX_NOTE_CHARS };
  if (SECRET.test(note)) return { code: "secret", kind: "token_prefix" };
  const chosen: Stored[] = [];
  for (const id of ids) {
    const stored = find(id);
    if (stored === undefined) return { code: "not_found", id };
    const inUse = stored.entry.status === "active" || stored.entry.status === "proposed";
    if (note !== "" && !inUse) return { code: "not_in_use", id };
    chosen.push(stored);
  }
  for (const stored of chosen)
    stored.entry = { ...stored.entry, review: note === "" ? null : note };
  if (note === "") return null;
  runs = runs.map((r) => ({
    ...r,
    changes: r.changes.map((c) =>
      c.state === "pending" && c.entries.some((e) => ids.includes(e.id))
        ? { ...c, state: "revisit", review: note }
        : c,
    ),
  }));
  return null;
}

/** `Store::remove_change`: archives the change's entries in place of its proposal. */
function removeEntries(runId: number, index: number): MemoryReply["refused"] {
  const run = runs.find((r) => r.id === runId);
  if (run === undefined) return { code: "no_run", run: runId };
  const change = run.changes.find((c) => c.index === index);
  if (change === undefined) return { code: "no_change", run: runId, index };
  const open =
    change.state === "pending" ||
    change.state === "revisit" ||
    (change.state === "reported" && change.action === "keep");
  if (!open) return { code: "change_state", index, state: change.state };
  for (const e of change.entries) {
    const stored = find(e.id);
    if (stored !== undefined && stored.entry.status !== "archived") {
      write(stored, { status: "archived" }, null);
    }
  }
  runs = runs.map((r) =>
    r === run
      ? {
          ...r,
          changes: r.changes.map((c) =>
            c === change ? { ...c, state: "removed", was: change.state } : c,
          ),
        }
      : r,
  );
  return null;
}

/** `Store::apply_cut`, `undo_cut` and a cut's reject: the demo's own rule texts never change. */
function cutAction(
  request: Extract<MemoryRequest, { action: "approve" | "reject" | "undo" }>,
  index: number,
): Pick<MemoryReply, "refused" | "history"> {
  const run = runs.find((r) => r.id === request.run);
  if (run === undefined) return { refused: { code: "no_run", run: request.run }, history: null };
  const cut = run.cuts.find((c) => c.index === index);
  if (cut === undefined) {
    return { refused: { code: "no_change", run: request.run, index }, history: null };
  }
  const open = cut.state === "proposed" || cut.state === "undone";
  const fits = request.action === "undo" ? cut.state === "applied" : open;
  if (!fits) return { refused: { code: "cut_state", index, state: cut.state }, history: null };
  const state =
    request.action === "approve" ? "applied" : request.action === "undo" ? "undone" : "rejected";
  runs = runs.map((r) => ({
    ...r,
    cuts: r.cuts.map((c) => {
      if (r === run && c === cut) return { ...c, state };
      // A later cut of the same rule replaces the one in use.
      if (state === "applied" && c.rule === cut.rule && c.state === "applied") {
        return { ...c, state: "undone" };
      }
      return c;
    }),
  }));
  return { refused: null, history: null };
}

/** The status before the last removal, as `batch::status_before_removal`. */
function beforeRemoval(stored: Stored): MemoryEntry["status"] {
  return [...stored.history].reverse().find((v) => v.status !== "archived")?.status ?? "active";
}

/** `Store::change_many`: every entry or none. */
function changeMany(ids: readonly number[], change: MemoryBatchChange): MemoryReply["refused"] {
  const chosen: Stored[] = [];
  for (const id of ids) {
    const stored = find(id);
    if (stored === undefined) return { code: "not_found", id };
    if (change.change === "restore" && stored.entry.status !== "archived") {
      return { code: "not_archived", id };
    }
    chosen.push(stored);
  }
  for (const stored of chosen) {
    if (change.change === "scope") write(stored, { scope: change.scope }, null);
    else {
      const status =
        change.change === "remember"
          ? "active"
          : change.change === "remove"
            ? "archived"
            : beforeRemoval(stored);
      write(stored, { status }, null);
    }
  }
  return null;
}

function runAction(
  request: Extract<MemoryRequest, { action: "approve" | "reject" | "undo" }>,
): Pick<MemoryReply, "refused" | "history"> {
  const run = runs.find((r) => r.id === request.run);
  if (run === undefined) return { refused: { code: "no_run", run: request.run }, history: null };
  if (request.action === "reject" && request.cut !== undefined) {
    const cuts = run.cuts.map((c) =>
      c.index === request.cut ? { ...c, state: "rejected" as const } : c,
    );
    runs = runs.map((r) => (r === run ? { ...r, cuts } : r));
    return { refused: null, history: null };
  }
  const need = request.action === "undo" ? "applied" : "pending";
  const chosen = run.changes.filter(
    (c) =>
      (c.state === need ||
        (request.action === "undo" && request.change !== undefined && c.state === "removed")) &&
      (request.change === undefined || c.index === request.change),
  );
  if (request.change !== undefined && chosen.length === 0) {
    const state = run.changes.find((c) => c.index === request.change)?.state ?? "applied";
    return { refused: { code: "change_state", index: request.change, state }, history: null };
  }
  const changes = run.changes.map((c): OptimizeChange => {
    if (!chosen.includes(c)) return c;
    if (request.action === "reject") return { ...c, state: "rejected" };
    if (c.state === "removed") {
      for (const e of c.entries) {
        const stored = find(e.id);
        if (stored !== undefined) write(stored, { status: e.status }, null);
      }
      return { ...c, state: c.was ?? "pending" };
    }
    for (const e of c.entries) {
      const stored = find(e.id);
      if (stored === undefined) continue;
      if (request.action === "undo") {
        write(stored, { text: e.text, status: e.status, pinned: e.pinned }, "reverted", "human");
      } else if (c.action === "archive") write(stored, { status: "archived" }, null, "human");
      else if (c.text !== null) write(stored, { text: c.text }, null, "human");
    }
    return { ...c, state: request.action === "undo" ? "undone" : "applied" };
  });
  runs = runs.map((r) => (r === run ? { ...r, changes } : r));
  return { refused: null, history: null };
}

reset();

/** The "Remember?" cards as `gitoodo_core::memory::inbox` makes them: global proposals by run. */
function cards(): MemoryCard[] {
  const out: MemoryCard[] = [];
  for (const { entry } of entries) {
    if (entry.status !== "proposed" || entry.scope.type !== "global") continue;
    const key = runOf.get(entry.id) ?? `entry:${String(entry.id)}`;
    const card = out.find((c) => c.key === key);
    if (card === undefined) {
      out.push({
        key,
        issue: key.startsWith("run:")
          ? {
              account: "github",
              repo: "acme/web-app",
              number: 412,
              url: "https://github.com/acme/web-app/issues/412",
            }
          : null,
        entries: [entry],
        tokens: entry.tokens,
      });
    } else {
      out[out.indexOf(card)] = {
        ...card,
        entries: [...card.entries, entry],
        tokens: card.tokens + entry.tokens,
      };
    }
  }
  return out;
}

function decide(request: MemoryInboxRequest): MemoryInboxReply["refused"] {
  if (request.action === "list") return null;
  if (request.action === "batch") {
    if (request.change !== "restore") {
      for (const id of request.ids) {
        const stored = find(id);
        if (stored === undefined) return { code: "not_found", id };
        if (stored.entry.status !== "proposed") return { code: "decided", id };
      }
    }
    return changeMany(request.ids, request);
  }
  const stored = find(request.id);
  if (stored === undefined) return { code: "not_found", id: request.id };
  if (request.decision === "restore") return changeMany([request.id], { change: "restore" });
  if (stored.entry.status !== "proposed") return { code: "decided", id: request.id };
  if (request.decision === "remove") {
    write(stored, { status: "archived" }, null);
    return null;
  }
  if (request.text !== undefined) {
    const refused = checkText(request.text);
    if (refused !== null) return refused;
  }
  write(
    stored,
    { status: "active", ...(request.text === undefined ? {} : { text: request.text.trim() }) },
    null,
  );
  return null;
}

export const memoryHandlers: Readonly<Record<string, (args: Args) => unknown>> = {
  memory: (args): MemoryReply => {
    const result = apply(args["request"] as MemoryRequest);
    return { view: view(), ...result };
  },
  memory_inbox: (args): MemoryInboxReply => {
    const refused = decide(args["request"] as MemoryInboxRequest);
    return { cards: cards(), refused, repos: REPOS };
  },
};

/** Starts the demo memory again (tests). */
export function resetDemoMemory(): void {
  reset();
}
