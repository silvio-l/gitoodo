import { describe, expect, it } from "vitest";
import {
  ACCEPT,
  MAX_FILE_BYTES,
  MAX_FILES,
  MAX_TOTAL_BYTES,
  attachmentSupport,
  createFailure,
  fileKind,
  fileReference,
  isImage,
  newFileId,
  pastedFiles,
  pastedName,
  previewUrl,
  refusal,
  takeFiles,
  toBase64,
  uniqueName,
  withoutReference,
} from "./taskFiles";
import { heldLinksOnly } from "./taskDraft";

describe("takeFiles (#1658)", () => {
  const at = new Date(2026, 10, 21, 17, 58, 5);
  const png = (name = "image.png", size = 70) => ({ name, type: "image/png", size });

  it("takes a pasted screenshot under a dated name", () => {
    const { taken, refused } = takeFiles([png()], [], at);
    expect(taken.map((f) => [f.name, f.kind])).toEqual([
      ["screenshot-2026-11-21-175805.png", "png"],
    ]);
    expect(refused).toEqual([]);
  });

  it("takes several pasted images at once, each under its own name", () => {
    const { taken } = takeFiles(
      [png(), png(), { name: "image.jpeg", type: "image/jpeg", size: 9 }, png("login.png")],
      [],
      at,
    );
    expect(taken.map((f) => f.name)).toEqual([
      "screenshot-2026-11-21-175805.png",
      "screenshot-2026-11-21-175805-2.png",
      "screenshot-2026-11-21-175805.jpg",
      "login.png",
    ]);
  });

  it("numbers a name the dialog already holds", () => {
    const held = [
      { name: "screenshot-2026-11-21-175805.png", size: 70 },
      { name: "a.png", size: 1 },
    ];
    const { taken } = takeFiles([png(), png("a.png")], held, at);
    expect(taken.map((f) => f.name)).toEqual(["screenshot-2026-11-21-175805-2.png", "a-2.png"]);
  });

  it("takes nothing from a text-only paste", () => {
    expect(takeFiles([], [], at)).toEqual({ taken: [], refused: [] });
  });

  it("refuses a too large, an empty and an unsupported file and keeps the rest", () => {
    const { taken, refused } = takeFiles(
      [
        png("big.png", MAX_FILE_BYTES + 1),
        png("empty.png", 0),
        { name: "x.svg", type: "image/svg+xml", size: 10 },
        png("ok.png"),
      ],
      [],
      at,
    );
    expect(taken.map((f) => f.name)).toEqual(["ok.png"]);
    expect(refused).toEqual([
      { name: "big.png", reason: "too_large" },
      { name: "empty.png", reason: "empty" },
      { name: "x.svg", reason: "unsupported_type" },
    ]);
  });

  it("counts the files taken in the same paste against the limits", () => {
    const many = Array.from({ length: MAX_FILES + 1 }, (_, i) => png(`p${String(i)}.png`));
    const { taken, refused } = takeFiles(many, [], at);
    expect(taken).toHaveLength(MAX_FILES);
    expect(refused).toEqual([{ name: `p${String(MAX_FILES)}.png`, reason: "too_many" }]);
    // Each one within the single-file limit, together above the total.
    const each = MAX_FILE_BYTES;
    const count = Math.floor(MAX_TOTAL_BYTES / each) + 1;
    const big = Array.from({ length: count }, (_, i) => png(`b${String(i)}.png`, each));
    const total = takeFiles(big, [], at);
    expect(total.taken).toHaveLength(count - 1);
    expect(total.refused).toEqual([
      { name: `b${String(count - 1)}.png`, reason: "total_too_large" },
    ]);
  });
});

describe("uniqueName", () => {
  it("adds a number before the extension until the name is free", () => {
    expect(uniqueName("a.png", new Set())).toBe("a.png");
    expect(uniqueName("a.png", new Set(["a.png", "a-2.png"]))).toBe("a-3.png");
    expect(uniqueName("notes", new Set(["notes"]))).toBe("notes-2");
    expect(uniqueName(".env", new Set([".env"]))).toBe(".env-2");
  });
});

describe("attachmentSupport", () => {
  it("knows which forge takes files and when", () => {
    expect(attachmentSupport("gitea")).toBe("on_issue");
    expect(attachmentSupport("gitlab")).toBe("before_issue");
    expect(attachmentSupport("github")).toBe("none");
    expect(attachmentSupport(undefined)).toBe("none");
  });
});

describe("fileKind", () => {
  it("takes images by type and other files by name", () => {
    expect(fileKind("", "image/png")).toBe("png");
    expect(fileKind("shot.JPG", "")).toBe("jpeg");
    expect(fileKind("crash.log", "text/plain")).toBe("text");
    expect(fileKind("spec.pdf", "application/pdf")).toBe("pdf");
  });

  it("takes office documents by name, never as images (#2196)", () => {
    expect(fileKind("brief.docx", "")).toBe("docx");
    expect(fileKind("plan.XLSX", "application/octet-stream")).toBe("xlsx");
    expect(fileKind("deck.pptx", "")).toBe("pptx");
    expect(fileKind("spec.odt", "")).toBe("odt");
    expect(fileKind("sheet.ods", "")).toBe("ods");
    expect(fileKind("slides.odp", "")).toBe("odp");
    expect(isImage("docx")).toBe(false);
    expect(isImage("pdf")).toBe(false);
    expect(isImage("png")).toBe(true);
    expect(fileReference({ id: "f1", name: "brief.docx", kind: "docx" })).toBe(
      "[brief.docx](attachment:f1)",
    );
  });

  it("offers in the picker what it takes", () => {
    const offered = ACCEPT.split(",");
    for (const entry of [".docx", ".odt", "application/pdf", "image/png", ".md"]) {
      expect(offered).toContain(entry);
    }
    expect(offered).not.toContain(".svg");
    expect(offered).not.toContain(".zip");
  });

  it("refuses vector images, archives and programs", () => {
    expect(fileKind("logo.svg", "image/svg+xml")).toBeNull();
    expect(fileKind("all.zip", "application/zip")).toBeNull();
    expect(fileKind("tool.exe", "")).toBeNull();
    expect(fileKind("README", "")).toBeNull();
  });
});

describe("refusal", () => {
  const held = (n: number, size = 1) => Array.from({ length: n }, () => ({ size }));

  it("refuses a large image, an empty file and an unknown type", () => {
    expect(refusal("png", MAX_FILE_BYTES + 1, [])).toBe("too_large");
    expect(refusal("png", MAX_FILE_BYTES, [])).toBeNull();
    expect(refusal("png", 0, [])).toBe("empty");
    expect(refusal(null, 10, [])).toBe("unsupported_type");
  });

  it("refuses past the count and the total", () => {
    expect(refusal("png", 1, held(MAX_FILES))).toBe("too_many");
    expect(refusal("png", MAX_FILE_BYTES, held(2, MAX_FILE_BYTES))).toBe("total_too_large");
    expect(
      refusal("png", MAX_TOTAL_BYTES - 2 * MAX_FILE_BYTES, held(2, MAX_FILE_BYTES)),
    ).toBeNull();
  });
});

describe("paste", () => {
  it("tells a screenshot from text", () => {
    expect(pastedFiles([{ kind: "string" }, { kind: "file" }])).toBe(true);
    expect(pastedFiles([{ kind: "string" }])).toBe(false);
    expect(pastedFiles([])).toBe(false);
  });

  it("names a pasted screenshot by time and keeps a real name", () => {
    const at = new Date(2026, 10, 20, 9, 5, 7);
    expect(pastedName("image.png", "png", at)).toBe("screenshot-2026-11-20-090507.png");
    expect(pastedName("", "jpeg", at)).toBe("screenshot-2026-11-20-090507.jpg");
    expect(pastedName("login.png", "png", at)).toBe("login.png");
  });
});

describe("references", () => {
  it("links an image inline and any other file as a link", () => {
    expect(fileReference({ id: "f1", name: "shot.png", kind: "png" })).toBe(
      "![shot.png](attachment:f1)",
    );
    expect(fileReference({ id: "f2", name: "a]b.log", kind: "text" })).toBe(
      "[ab.log](attachment:f2)",
    );
  });

  it("drops a removed file's line but keeps the words around a link", () => {
    const body = "Look:\n![s](attachment:f1)\nSee [log](attachment:f2) here";
    expect(withoutReference(body, "f1")).toBe("Look:\nSee [log](attachment:f2) here");
    expect(withoutReference(body, "f2")).toBe("Look:\n![s](attachment:f1)\nSee  here");
  });

  it("drops links to files a restored draft no longer holds", () => {
    expect(heldLinksOnly("a\n![s](attachment:f1)\n[l](attachment:f2)", [{ id: "f2" }])).toBe(
      "a\n[l](attachment:f2)",
    );
  });

  it("makes ids the core accepts", () => {
    const a = newFileId();
    expect(a).toMatch(/^[a-z0-9]{1,32}$/);
    expect(newFileId()).not.toBe(a);
  });
});

describe("bytes", () => {
  it("encodes in chunks without changing the bytes", () => {
    const big = new Uint8Array(0x8000 * 2 + 3).map((_, i) => i % 256);
    const back = Uint8Array.from(atob(toBase64(big)), (c) => c.charCodeAt(0));
    expect(back).toEqual(big);
  });

  it("previews images only", () => {
    expect(previewUrl("png", "AAAA")).toBe("data:image/png;base64,AAAA");
    expect(previewUrl("pdf", "AAAA")).toBeNull();
  });
});

describe("createFailure", () => {
  it("explains a half-done upload and keeps the issue for the retry", () => {
    expect(
      createFailure({
        kind: "attachment",
        reason: "failed",
        file: "a.png",
        issue: 12,
        message: "x",
      }),
    ).toEqual({ text: "newTask.uploadFailed", file: "a.png", issue: 12 });
  });

  it("maps offline, refused types and forges without files", () => {
    expect(createFailure({ kind: "attachment", reason: "unreachable", message: "" }).text).toBe(
      "newTask.uploadUnreachable",
    );
    expect(createFailure({ kind: "forge_unreachable", message: "" }).text).toBe(
      "detail.errorUnreachable",
    );
    expect(
      createFailure({ kind: "attachment", reason: "unsupported_type", message: "" }).text,
    ).toBe("newTask.fileUnsupported");
    expect(
      createFailure({ kind: "attachment", reason: "forge_unsupported", message: "" }).text,
    ).toBe("newTask.filesUnsupportedForge");
  });

  it("never passes the raw core text on", () => {
    const failure = createFailure({ kind: "other", message: "http://host/secret" });
    expect(failure).toEqual({ text: "detail.errorFailed", file: null, issue: null });
    expect(createFailure("boom").text).toBe("detail.errorFailed");
  });
});
