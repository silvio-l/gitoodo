import { describe, expect, it } from "vitest";
import { LANGS, tFor, tIn, type MessageKey } from "../../i18n";
import { handlers } from "../../platform/browser";
import {
  MAX_WORKTREE_FILES,
  checkWorktreeFiles,
  shortPath,
  worktreeFileEntries,
} from "./worktreeFiles";

const problemOf = (text: string) => {
  const checked = checkWorktreeFiles(text);
  return "problem" in checked ? checked.problem : null;
};

describe("files for every worker, typed (#1583)", () => {
  it("splits on line breaks and commas only, so a blank never makes two paths", () => {
    expect(worktreeFileEntries(" .env, fixtures/ ,\n,data/meta.tsv ")).toEqual([
      ".env",
      "fixtures/",
      "data/meta.tsv",
    ]);
    expect(worktreeFileEntries("Test Daten")).toEqual(["Test Daten"]);
    expect(problemOf("Test Daten")).toEqual({ kind: "space", path: "Test Daten" });
  });

  it("stores paths like the core: without ./ and a trailing /, each once", () => {
    expect(checkWorktreeFiles("./.env, fixtures/, .env, fixtures")).toEqual({
      paths: [".env", "fixtures"],
    });
    expect(checkWorktreeFiles("")).toEqual({ paths: [] });
    expect(checkWorktreeFiles(" , ")).toEqual({ paths: [] });
  });

  it("names the first entry outside the repository and why", () => {
    for (const bad of ["/etc/hosts", "~/.ssh/id", "$HOME/x", "../x", "a/../../b", "C:/x"]) {
      expect(problemOf(`.env, ${bad}`)).toEqual({ kind: "outside", path: bad });
    }
    expect(problemOf("https://example.org/x")).toMatchObject({ kind: "outside" });
    expect(problemOf("a/.git/config")).toEqual({ kind: "git", path: "a/.git/config" });
    expect(problemOf("data/*.csv")).toEqual({ kind: "char", path: "data/*.csv", char: "*" });
    expect(problemOf("-rf")).toEqual({ kind: "char", path: "-rf", char: "-" });
  });

  it("refuses a path longer than the core takes and more entries than it keeps", () => {
    const long = `${"a/".repeat(150)}b`;
    expect(problemOf(long)).toEqual({ kind: "long", path: long });
    expect(problemOf("a".repeat(300))).toBeNull();
    expect(problemOf("ä".repeat(151))).toMatchObject({ kind: "long" });
    const many = Array.from({ length: MAX_WORKTREE_FILES + 1 }, (_, i) => `f${String(i)}`);
    expect(problemOf(many.join(", "))).toEqual({ kind: "many", count: MAX_WORKTREE_FILES + 1 });
    expect(checkWorktreeFiles(many.slice(1).join(", "))).toEqual({ paths: many.slice(1) });
  });

  it("agrees with the browser demo, which checks like the core", () => {
    const set = handlers["set_repo_worktree_files"];
    if (set === undefined) throw new Error("no demo handler");
    const repo = { account: "acc", repo: "o/typed-files" };
    for (const text of ["/etc/hosts", "data/*.csv", "a/.git/x", "Test Daten", "../x"]) {
      expect(problemOf(text)).not.toBeNull();
      expect(() => set({ ...repo, paths: [text] })).toThrow();
    }
    const checked = checkWorktreeFiles("./.env, fixtures/");
    if (!("paths" in checked)) throw new Error("refused");
    expect(set({ ...repo, paths: checked.paths })).toMatchObject({
      worktree_files: [".env", "fixtures"],
    });
  });

  it("shortens a long path in a message by its start and end", () => {
    expect(shortPath(".env")).toBe(".env");
    const long = `start/${"x".repeat(200)}/end.txt`;
    const short = shortPath(long);
    expect(short.length).toBeLessThanOrEqual(60);
    expect(short.startsWith("start/")).toBe(true);
    expect(short.endsWith("/end.txt")).toBe(true);
  });

  it("has every message in every language, naming the path", () => {
    for (const language of LANGS) {
      for (const key of [
        "worktreeFilesSpace",
        "worktreeFilesOutside",
        "worktreeFilesGit",
        "worktreeFilesChar",
        "worktreeFilesLong",
      ]) {
        const text = tFor(language, `repoDetail.${key}` as MessageKey, {
          path: "P",
          char: "C",
          max: 300,
        });
        expect(text, `${language} ${key}`).toContain("P");
      }
      expect(tFor(language, "repoDetail.worktreeFilesChar", { path: "P", char: "*" })).toContain(
        "*",
      );
      expect(tFor(language, "repoDetail.worktreeFilesMany", { count: 40, max: 32 })).toContain(
        "32",
      );
      expect(tFor(language, "repoDetail.worktreeFilesMissing", { paths: ".env" })).toContain(
        ".env",
      );
    }
    // The hint says how several entries are separated.
    expect(tIn("de", "repoDetail.worktreeFilesHint")).toContain("Zeile");
    expect(tIn("en", "repoDetail.worktreeFilesHint")).toContain("line");
  });
});
