import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import type {
  DiscoveredProposal,
  MemoryDocument,
  MemoryEntry,
  MemoryReply,
} from "../../core/memoryApi";
import { inLanguage } from "../../i18n";
import { memoryHandlers, resetDemoMemory } from "../../platform/demo/memory";
import {
  adoptedNote,
  chainText,
  DiscoveredRow,
  DiscoverPanel,
  DocumentEditor,
  DocumentsSection,
  draftOf,
  fileKind,
  firstLine,
  folderFileCount,
  parseAliases,
  pointerFlags,
  PointerFlagRow,
  sizeText,
  titleFromFileName,
  toBase64,
} from "./MemoryDocuments";
import { leftOutFiles, refusalText, secretRuleText } from "./memoryModel";

const nothing = () => undefined;

function entry(more: Partial<MemoryEntry> = {}): MemoryEntry {
  return {
    id: 7,
    scope: { type: "global" },
    kind: "location",
    text: "The design standard is in ~/standards/design.md.",
    origin: "human",
    status: "active",
    pinned: false,
    use_count: 3,
    last_used: null,
    created: "2026-11-01T00:00:00Z",
    updated: "2026-11-01T00:00:00Z",
    version: 1,
    tokens: 12,
    note: null,
    seen_in: 1,
    ...more,
  };
}

function doc(more: Partial<MemoryDocument> = {}): MemoryDocument {
  return {
    id: 3,
    title: "House style",
    summary: "How texts are written.",
    aliases: ["Schreibstil"],
    text: "Short sentences.",
    source: "style.md",
    origin: "human",
    status: "active",
    use_count: 0,
    last_used: null,
    created: "2026-11-01T00:00:00Z",
    updated: "2026-11-01T00:00:00Z",
    version: 1,
    tokens: 4,
    ...more,
  };
}

describe("document editor helpers", () => {
  it("splits aliases at commas and lines, once each", () => {
    expect(parseAliases(" Premium-Qualität, premium-qualität\nPremium  apps ,, ")).toEqual([
      "Premium-Qualität",
      "Premium apps",
    ]);
    expect(parseAliases("")).toEqual([]);
  });

  it("reads text, Markdown and PDF files and nothing else", () => {
    expect(fileKind({ name: "premium.md", type: "" })).toBe("text");
    expect(fileKind({ name: "notes.TXT", type: "" })).toBe("text");
    expect(fileKind({ name: "x", type: "text/plain" })).toBe("text");
    expect(fileKind({ name: "Premium.pdf", type: "" })).toBe("pdf");
    expect(fileKind({ name: "x", type: "application/pdf" })).toBe("pdf");
    expect(fileKind({ name: "photo.png", type: "image/png" })).toBeNull();
  });

  it("starts the title and summary from the file", () => {
    expect(titleFromFileName("premium_definition-v2.md")).toBe("premium definition v2");
    expect(firstLine("\n# Premium\n\nMore")).toBe("Premium");
    expect(firstLine("   \n")).toBe("");
  });

  it("encodes bytes as base64", () => {
    expect(toBase64(new TextEncoder().encode("%PDF-1.4"))).toBe(btoa("%PDF-1.4"));
    const big = new Uint8Array(100_000).fill(65);
    expect(atob(toBase64(big))).toHaveLength(100_000);
  });

  it("opens an existing document with all its fields", () => {
    const draft = draftOf(doc());
    expect(draft.id).toBe(3);
    expect(draft.input).toEqual({
      title: "House style",
      summary: "How texts are written.",
      aliases: ["Schreibstil"],
      text: "Short sentences.",
      source: "style.md",
    });
  });

  it("renders the editor with the document's fields, the file picker and the count", () => {
    const html = inLanguage("en", () =>
      renderToStaticMarkup(
        createElement(DocumentEditor, {
          draft: draftOf(doc()),
          send: () => Promise.resolve(null),
          onDone: nothing,
          onClose: nothing,
        }),
      ),
    );
    expect(html).toContain('value="House style"');
    expect(html).toContain('value="Schreibstil"');
    expect(html).toContain("Short sentences.");
    expect(html).toContain('type="file"');
    expect(html).toContain("application/pdf");
    expect(html).toContain("settings-memory-documents-editor-count");
  });
});

describe("the pointer flag", () => {
  it("flags only the pointer entries still listed", () => {
    const flags = pointerFlags(
      [entry(), entry({ id: 8 })],
      [
        { id: 7, target: "~/standards/design.md" },
        { id: 99, target: "~/gone.md" },
      ],
    );
    expect(flags.map((f) => [f.entry.id, f.target])).toEqual([[7, "~/standards/design.md"]]);
  });

  it("asks whether to take the content over", () => {
    for (const [lang, words] of [
      ["en", "Target not readable"],
      ["de", "Ziel nicht lesbar"],
    ] as const) {
      const html = inLanguage(lang, () =>
        renderToStaticMarkup(
          createElement(PointerFlagRow, {
            flag: { entry: entry(), target: "~/standards/design.md" },
            busy: false,
            onTake: nothing,
          }),
        ),
      );
      expect(html).toContain(words);
      expect(html).toContain("~/standards/design.md");
      expect(html).toContain("settings-memory-documents-pointer-7-take");
    }
  });

  it("shows flags, the scan offer and the documents in the section", () => {
    const html = inLanguage("en", () =>
      renderToStaticMarkup(
        createElement(DocumentsSection, {
          documents: [doc(), doc({ id: 4, title: "Old", status: "archived" })],
          flags: [{ entry: entry(), target: "~/x.md" }],
          scanOffered: true,
          busy: false,
          act: nothing,
          send: () => Promise.resolve({ refused: null }),
          onEdit: nothing,
        }),
      ),
    );
    expect(html).toContain("settings-memory-documents-pointer-7");
    expect(html).toContain("settings-memory-documents-scan-start");
    expect(html).toContain("settings-memory-documents-3-archive");
    expect(html).toContain("settings-memory-documents-4-restore");
    expect(html).toContain("settings-memory-documents-4-delete");
    expect(html).not.toContain("settings-memory-documents-3-delete");
  });
});

describe("the demo's documents", () => {
  const call = (request: unknown) => memoryHandlers["memory"]?.({ request }) as MemoryReply;

  beforeEach(() => {
    resetDemoMemory();
  });

  it("adds, refuses a duplicate, replaces a pointer and finishes the scan once", () => {
    const first = call({ action: "list" });
    const pointer = first.view?.pointers?.[0];
    if (pointer === undefined) throw new Error("the demo has a pointer entry");
    expect(first.view?.scan_offered).toBe(true);
    const added = call({
      action: "save_document",
      replaces: pointer.id,
      document: {
        title: "Design standard",
        summary: "What every app meets.",
        aliases: ["design"],
        text: "The person's own text.",
        source: pointer.target,
      },
    });
    expect(added.refused).toBeNull();
    expect(added.view?.documents?.some((d) => d.title === "Design standard")).toBe(true);
    expect(added.view?.pointers).toEqual([]);
    const twice = call({
      action: "save_document",
      document: { title: "design", summary: "s", aliases: [], text: "t" },
    });
    expect(twice.refused).toEqual({ code: "duplicate_document", name: "Design standard" });
    expect(call({ action: "scan" }).proposals?.length).toBeGreaterThan(0);
    expect(call({ action: "scan_done" }).view?.scan_offered).toBe(false);
  });
});

describe("folders and found proposals", () => {
  const folderDoc = () =>
    doc({
      id: 5,
      title: "Quality standards",
      source: "~/standards/quality",
      folder: "/home/you/standards/quality",
      text: 'Index of the reference folder "Quality standards" (2 files):\n- premium.md: What premium means',
      files: [
        { path: "premium.md", heading: "What premium means", size: 900, tokens: 200 },
        { path: "keys.md", heading: "", size: 40, tokens: 0, skipped: "secret" },
      ],
    });

  const found: DiscoveredProposal = {
    path: "~/standards/quality",
    kind: "folder",
    chain: ["~/.claude/CLAUDE.md", "~/standards/design.md", "~/standards/quality"],
    size: 18_400,
    files: 6,
    title: "Quality standards",
    problem: null,
  };

  it("joins the chain, formats the size and counts only readable files", () => {
    expect(chainText(["a", "b", "c"])).toBe("a → b → c");
    expect(inLanguage("en", () => sizeText(18_400))).toBe("18 kB");
    expect(folderFileCount(folderDoc())).toBe(1);
  });

  it("shows a folder document as a folder and its index read-only in the editor", () => {
    const draft = draftOf(folderDoc());
    expect(draft.folder).toBe(true);
    const html = inLanguage("de", () =>
      renderToStaticMarkup(
        createElement(DocumentEditor, {
          draft,
          send: () => Promise.resolve(null),
          onDone: nothing,
          onClose: nothing,
        }),
      ),
    );
    expect(html).toContain("settings-memory-documents-editor-index");
    expect(html).toContain("premium.md: What premium means");
    expect(html).not.toContain("<textarea");
    expect(html).toContain("~/standards/quality");
    const row = inLanguage("en", () =>
      renderToStaticMarkup(
        createElement(DocumentsSection, {
          documents: [folderDoc()],
          flags: [],
          scanOffered: false,
          busy: false,
          act: nothing,
          send: () => Promise.resolve({ refused: null }),
          onEdit: nothing,
        }),
      ),
    );
    expect(row).toContain("settings-memory-documents-5-folder");
    expect(row).toContain("Folder, files: 1");
    expect(row).toContain("settings-memory-documents-discover");
    expect(row).toContain("Find proposals");
  });

  it("lists a found folder with its chain, take over, dismiss and the path field", () => {
    for (const [lang, via, take] of [
      ["en", "Found via ~/.claude/CLAUDE.md → ~/standards/design.md", "Take over …"],
      ["de", "Gefunden über ~/.claude/CLAUDE.md → ~/standards/design.md", "Übernehmen …"],
    ] as const) {
      const html = inLanguage(lang, () =>
        renderToStaticMarkup(
          createElement(DiscoverPanel, {
            found: [found],
            busy: false,
            send: () => Promise.resolve({ refused: null }),
            onList: nothing,
            onClose: nothing,
          }),
        ),
      );
      expect(html).toContain(via);
      expect(html).toContain(take);
      expect(html).toContain("settings-memory-documents-found--standards-quality-dismiss");
      expect(html).toContain("settings-memory-documents-add-path");
      expect(html).toContain('data-kind="folder"');
    }
  });

  it("offers no take over for a proposal with a problem", () => {
    const html = inLanguage("en", () =>
      renderToStaticMarkup(
        createElement(DiscoveredRow, {
          proposal: {
            ...found,
            kind: "file",
            problem: { code: "too_long", chars: 71_500, max: 50_000 },
          },
          busy: false,
          onAdopt: nothing,
          onDismiss: nothing,
        }),
      ),
    );
    expect(html).toContain("-problem");
    expect(html).not.toContain("-take");
    expect(html).toContain("-dismiss");
  });

  it("explains why a path cannot be taken over", () => {
    expect(
      inLanguage("en", () => refusalText({ code: "not_adoptable", reason: "too_broad" })),
    ).toContain("too broad");
    expect(
      inLanguage("de", () => refusalText({ code: "not_adoptable", reason: "secret" })),
    ).toContain("Zugangsdaten");
  });
});

describe("the demo's discovery", () => {
  const call = (request: unknown) => memoryHandlers["memory"]?.({ request }) as MemoryReply;

  beforeEach(() => {
    resetDemoMemory();
  });

  it("finds, takes over a folder, dismisses for good and refuses an unknown path", () => {
    const first = call({ action: "discover" }).discovered ?? [];
    expect(first.map((p) => p.path)).toContain("~/standards/quality");
    const adopted = call({ action: "adopt", path: "~/standards/quality", aliases: ["Qualität"] });
    expect(adopted.refused).toBeNull();
    const folder = adopted.view?.documents?.find((d) => d.title === "Quality standards");
    expect(folder?.folder).toBeTruthy();
    expect(folder?.aliases).toContain("Qualität");
    expect(adopted.discovered?.map((p) => p.path)).not.toContain("~/standards/quality");
    const dismissed = call({ action: "dismiss", path: "~/notes/glossary.md" });
    expect(dismissed.discovered?.map((p) => p.path)).not.toContain("~/notes/glossary.md");
    expect(call({ action: "discover" }).discovered?.map((p) => p.path)).not.toContain(
      "~/notes/glossary.md",
    );
    expect(call({ action: "adopt", path: "~/nowhere" }).refused).toEqual({
      code: "not_adoptable",
      reason: "missing",
    });
  });
});

describe("folders with secrets and installed skills", () => {
  const call = (request: unknown) => memoryHandlers["memory"]?.({ request }) as MemoryReply;

  beforeEach(() => {
    resetDemoMemory();
  });

  it("names the rule a refused path matched, in every language", () => {
    const name = {
      code: "not_adoptable",
      reason: "secret",
      rule: { rule: "secret_name", name: "api.env" },
    } as const;
    expect(inLanguage("en", () => refusalText(name))).toContain("api.env");
    expect(inLanguage("de", () => refusalText(name))).toContain("api.env");
    expect(
      inLanguage("en", () => secretRuleText({ rule: "credential_folder", name: ".ssh" })),
    ).toContain(".ssh");
    expect(
      inLanguage("en", () =>
        secretRuleText({ rule: "checkout_source", path: "~/.config/x/api.env" }),
      ),
    ).toContain("~/.config/x/api.env");
    for (const lang of ["de", "en", "es", "hi", "zh-Hans", "ar"] as const) {
      expect(inLanguage(lang, () => secretRuleText({ rule: "gitoodo" }))).not.toBe("");
      expect(inLanguage(lang, () => refusalText(name))).toContain("api.env");
    }
  });

  it("lists only what was left out as a secret, and says so on the document", () => {
    expect(
      leftOutFiles([
        { path: "a.md", heading: "A", size: 1, tokens: 1 },
        { path: "big.md", heading: "", size: 1, tokens: 0, skipped: "too_large" },
        { path: "api.env", heading: "", size: 0, tokens: 0, skipped: "secret_name" },
        { path: ".ssh/", heading: "", size: 0, tokens: 0, skipped: "secret_name" },
        { path: "checkout/", heading: "", size: 0, tokens: 0, skipped: "protected" },
        { path: "keys.md", heading: "", size: 0, tokens: 0, skipped: "secret" },
      ]),
    ).toEqual(["api.env", ".ssh/", "checkout/", "keys.md"]);
    expect(leftOutFiles(undefined)).toEqual([]);
    expect(inLanguage("en", () => adoptedNote(undefined, "Notes"))).toContain("Notes");
    const note = inLanguage("en", () =>
      adoptedNote({ id: 1, title: "config", left_out: ["cloudflare/api.env", "gcloud/"] }, "x"),
    );
    expect(note).toContain("config");
    expect(note).toContain("cloudflare/api.env, gcloud/");
  });

  it("takes a folder with secrets without them and keeps the list on the document", () => {
    const reply = call({ action: "adopt", path: "~/.config" });
    expect(reply.refused).toBeNull();
    expect(reply.adopted?.left_out).toEqual([
      "cloudflare/api.env",
      "gcloud/",
      "release/signing.key",
    ]);
    const added = reply.view?.documents?.find((d) => d.id === reply.adopted?.id);
    expect(added?.text).not.toContain("api.env");
    const html = inLanguage("en", () =>
      renderToStaticMarkup(
        createElement(DocumentsSection, {
          documents: added === undefined ? [] : [added],
          flags: [],
          scanOffered: false,
          busy: false,
          act: nothing,
          send: () => Promise.resolve({ refused: null }),
          onEdit: nothing,
        }),
      ),
    );
    expect(html).toContain("-left-out");
    expect(html).toContain("cloudflare/api.env");
  });

  it("refuses a secret file and the home folder, offering clean subfolders instead", () => {
    expect(call({ action: "adopt", path: "~/.config/cloudflare/api.env" }).refused).toEqual({
      code: "not_adoptable",
      reason: "secret",
      rule: { rule: "secret_name", name: "api.env" },
    });
    const home = call({ action: "adopt", path: "~" }).refused;
    expect(home).toMatchObject({ code: "not_adoptable", reason: "too_broad" });
    const choices = home?.code === "not_adoptable" ? (home.choices ?? []) : [];
    expect(choices.length).toBeGreaterThan(0);
    const picked = call({ action: "adopt", path: choices[0] });
    expect(picked.refused).toBeNull();
    expect(picked.adopted?.left_out).toEqual([]);
  });

  it("proposes an installed skill with its name and takes it over", () => {
    const skill = (call({ action: "discover" }).discovered ?? []).find((p) => p.skill === true);
    expect(skill?.title).toBe("premium-check");
    if (skill === undefined) return;
    const html = inLanguage("en", () =>
      renderToStaticMarkup(
        createElement(DiscoveredRow, {
          proposal: skill,
          busy: false,
          onAdopt: nothing,
          onDismiss: nothing,
        }),
      ),
    );
    expect(html).toContain("-skill");
    const taken = call({ action: "adopt", path: skill.path });
    expect(taken.refused).toBeNull();
    expect(taken.view?.documents?.some((d) => d.title === "premium-check")).toBe(true);
  });
});
