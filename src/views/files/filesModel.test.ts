import { describe, expect, it } from "vitest";
import {
  afterSave,
  childPath,
  crumbs,
  entryOpens,
  isDirty,
  lineCount,
  nameOf,
  nameProblem,
  parentOf,
  type OpenFile,
} from "./filesModel";

describe("file browser paths", () => {
  it("joins and splits paths below the top of the working copy", () => {
    expect(childPath("", "src")).toBe("src");
    expect(childPath("src", "main.ts")).toBe("src/main.ts");
    expect(parentOf("src/ui/a.ts")).toBe("src/ui");
    expect(parentOf("README.md")).toBe("");
    expect(nameOf("src/ui/a.ts")).toBe("a.ts");
    expect(nameOf("README.md")).toBe("README.md");
  });

  it("lists the folders down to the shown one", () => {
    expect(crumbs("")).toEqual([]);
    expect(crumbs("src/ui")).toEqual([
      { name: "src", path: "src" },
      { name: "ui", path: "src/ui" },
    ]);
  });
});

describe("new file names", () => {
  const entries = [{ name: "README.md", kind: "file" as const, size: 3 }];

  it("takes a plain new name", () => {
    expect(nameProblem("notes.md", entries)).toBeNull();
    expect(nameProblem("  notes.md ", entries)).toBeNull();
  });

  it("refuses empty, nested, reserved and taken names", () => {
    expect(nameProblem("  ", entries)).toBe("empty");
    expect(nameProblem("a/b.md", entries)).toBe("slash");
    expect(nameProblem("a\\b.md", entries)).toBe("slash");
    expect(nameProblem("..", entries)).toBe("reserved");
    expect(nameProblem(".GIT", entries)).toBe("reserved");
    expect(nameProblem("README.md", entries)).toBe("taken");
  });
});

describe("open file", () => {
  const file: OpenFile = { path: "a.md", saved: "a", draft: "a", revision: "r1" };

  it("is dirty only while the draft differs from the disk", () => {
    expect(isDirty(null)).toBe(false);
    expect(isDirty(file)).toBe(false);
    const edited = { ...file, draft: "ab" };
    expect(isDirty(edited)).toBe(true);
    expect(isDirty(afterSave(edited, "ab", "r2"))).toBe(false);
    expect(afterSave(edited, "ab", "r2").revision).toBe("r2");
  });

  it("counts lines", () => {
    expect(lineCount("")).toBe(1);
    expect(lineCount("a\nb\n")).toBe(3);
  });
});

describe("opening entries", () => {
  it("opens a link like what it leads to and keeps a broken one closed", () => {
    expect(entryOpens({ name: "src", kind: "dir" })).toBe("dir");
    expect(entryOpens({ name: "a.txt", kind: "file" })).toBe("file");
    expect(entryOpens({ name: ".env", kind: "link", to: "file", target: "/m/.env" })).toBe("file");
    expect(entryOpens({ name: "lib", kind: "link", to: "dir", target: "/m/lib" })).toBe("dir");
    expect(entryOpens({ name: "x", kind: "link", to: "missing", target: "/gone" })).toBeNull();
    expect(entryOpens({ name: "y", kind: "link" })).toBeNull();
  });
});
