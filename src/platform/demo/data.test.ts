import { describe, expect, it } from "vitest";
import { readModel, snapshots } from "./data";

describe("demo data", () => {
  it("names the same issues in the sidebar's read model and on the repo page", () => {
    const page = new Map<string, string>();
    for (const snap of snapshots()) {
      for (const row of snap.dashboard) {
        for (const issue of row.issues ?? []) {
          page.set(`${snap.account}/${row.full_name}#${String(issue.number)}`, issue.title);
        }
      }
    }
    const model = readModel().repos.flatMap((repo) =>
      repo.issues.map((issue) => ({
        key: `${repo.account_id}/${repo.full_name}#${String(issue.number)}`,
        title: issue.title,
      })),
    );
    expect(model.length).toBeGreaterThan(0);
    for (const { key, title } of model) expect([key, page.get(key)]).toEqual([key, title]);
  });
});
