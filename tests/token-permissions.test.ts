import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { permissionSets } from "../src/views/settings/permissionGuide.ts";
import { REQUIRED_SCOPES } from "../src/views/settings/wizard.ts";

// Drift guard (#179): the permissions the wizard shows and docs/token-permissions.md list must be
// the ones the core checks per forge.
const read = (file: string): string => readFileSync(new URL(`../${file}`, import.meta.url), "utf8");
const section = (text: string, start: string, end: string): string =>
  text.slice(text.indexOf(start), text.indexOf(end, text.indexOf(start)));

const guided = (kind: "github" | "gitlab" | "gitea"): string[] =>
  [...new Set(permissionSets(kind).flatMap((s) => s.rows.flatMap((r) => r.scopes)))].sort();

describe("documented permissions match the checked ones", () => {
  it("GitHub: the classic scopes of the adapter", () => {
    const entries = section(read("crates/core/src/forge/github.rs"), "const REQUIRED", "];");
    const checked = [...entries.matchAll(/\("([^"]+)",\s*&\[/g)].map((m) => m[1] ?? "");
    expect(guided("github")).toEqual(checked.sort());
  });

  it("Forgejo/Gitea: the probed scopes plus write:issue", () => {
    const probes = [
      ...section(read("crates/core/src/forge/gitea.rs"), "const PROBES", "];").matchAll(
        /\("([a-z]+:[a-z]+)"/g,
      ),
    ].map((m) => m[1] ?? "");
    expect(guided("gitea")).toEqual([...probes, "write:issue"].sort());
  });

  it("GitLab: api, with read_api accepted for reading only", () => {
    const src = section(
      read("crates/core/src/forge/gitlab.rs"),
      "fn missing_from",
      "#[async_trait]",
    );
    expect(src).toContain('"read_api"');
    expect(guided("gitlab")).toEqual(["api"]);
  });

  it("the wizard rows are the scopes the token page link preselects", () => {
    for (const kind of ["github", "gitlab", "gitea"] as const) {
      for (const scope of REQUIRED_SCOPES[kind]) expect(guided(kind)).toContain(scope);
    }
  });

  it("docs name every permission term and the README links them", () => {
    const docs = read("docs/token-permissions.md");
    for (const kind of ["github", "gitlab", "gitea"] as const) {
      for (const set of permissionSets(kind)) {
        for (const row of set.rows) {
          const term = row.term.split(": ")[0] ?? row.term;
          expect(docs, `${set.id}: ${row.term}`).toContain(term);
        }
      }
    }
    expect(read("README.md")).toContain("docs/token-permissions.md");
  });
});
