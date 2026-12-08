import { describe, expect, it } from "vitest";
import type { Candidates } from "../core/api";
import type { SnapshotEvent } from "../core/types";
import { groupOf, labelScopes, noticeOf, optionsOf } from "./candidates";

const list = (over: Partial<Candidates>): Candidates => ({
  items: [],
  limited: [],
  missing_scope: null,
  ...over,
});

const person = (value: string, source: "collaborators" | "recent" | "search") => ({
  value,
  name: null,
  avatar_url: null,
  color: null,
  source,
});

describe("candidates to picker options (#728)", () => {
  it("groups people by source and forge lists by catalog", () => {
    expect(groupOf("people", "recent")).toBe("recent");
    expect(groupOf("labels", "forge")).toBe("labels");
    expect(groupOf("branches", "forge")).toBe("branches");
    expect(groupOf("teams", "forge")).toBe("members");
  });

  it("merges several repos and drops a person seen twice", () => {
    const options = optionsOf("people", [
      list({ items: [person("maik", "collaborators"), person("eva", "recent")] }),
      list({ items: [person("Maik", "search")] }),
    ]);
    expect(options.map((o) => [o.value, o.group])).toEqual([
      ["maik", "collaborators"],
      ["eva", "recent"],
    ]);
  });

  it("names the missing scope of a limited list, quietly otherwise", () => {
    expect(noticeOf([list({})])).toBeNull();
    expect(noticeOf([list({ limited: ["collaborators"], missing_scope: "read:org" })])).toContain(
      "read:org",
    );
    expect(noticeOf([list({ limited: ["members"] })])).not.toBeNull();
  });
});

describe("labelScopes (#728)", () => {
  const snap = (account: string, repos: string[] | null): SnapshotEvent => ({
    account,
    questions: [],
    dashboard: [],
    error: null,
    repos,
    synced: true,
  });

  it("takes a few enabled repos per account, bounded overall", () => {
    const many = Array.from({ length: 6 }, (_, i) => `o/r${String(i)}`);
    const scopes = labelScopes([snap("a", many), snap("b", many), snap("c", many)], null);
    expect(scopes).toHaveLength(8);
    expect(scopes.filter((s) => s.account === "a")).toHaveLength(4);
  });

  it("keeps only the wanted accounts and skips unsynced ones", () => {
    expect(
      labelScopes([snap("a", ["o/x"]), snap("b", ["o/y"]), snap("c", null)], ["b", "c"]),
    ).toEqual([{ account: "b", repo: "o/y" }]);
  });
});
