import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { ActiveRepo, CloneJob, CloneState } from "../../core/api";
import {
  cloneProgress,
  copyKey,
  copyRows,
  pendingCopies,
  selectAll,
  selectNone,
  selectable,
  toClone,
  toggleSkip,
  type CopyRow,
} from "./copyPlan";
import { LocalCopiesView } from "./LocalCopies";

const copy = (repo: string, clone: CloneState, source: ActiveRepo["copy_source"] = "clone_root") =>
  ({
    account_id: "a1",
    full_name: repo,
    clone_path: `~/gitoodo/repos/${repo}`,
    copy_source: source,
    local_path: null,
    clone,
  }) satisfies ActiveRepo;

const job = (repo: string, state: CloneJob["state"], extra: Partial<CloneJob> = {}): CloneJob => ({
  account: "a1",
  repo,
  state,
  percent: 0,
  error: null,
  ...extra,
});

const repos = ["o/target", "o/found", "o/new1", "o/new2", "o/other"].map((repo) => ({
  account: "a1",
  repo,
}));
const copies = [
  copy("o/target", { state: "missing" }),
  copy("o/found", { state: "ready" }, "found"),
  copy("o/new1", { state: "missing" }),
  copy("o/new2", { state: "missing" }),
  copy("o/other", { state: "foreign", remote: "https://x/o/else" }),
];
const target = copyKey({ account: "a1", repo: "o/target" });
const key = (repo: string) => copyKey({ account: "a1", repo });
const kinds = (rows: readonly CopyRow[]) => rows.map((r) => `${r.repo}=${r.state.kind}`).join(" ");

describe("local copies of the repos adopted in one run (#590)", () => {
  it("lists every repo with its own state, the target first and once", () => {
    const rows = copyRows([...repos, ...repos.slice(0, 1)], copies, new Set(), [], target);
    expect(kinds(rows)).toBe(
      "o/target=planned o/found=ready o/new1=planned o/new2=planned o/other=blocked",
    );
    expect(rows[0]?.required).toBe(true);
    expect(rows.filter(selectable).map((r) => r.repo)).toEqual(["o/new1", "o/new2"]);
    // A repo the last check does not list yet is only being checked.
    expect(kinds(copyRows([{ account: "a1", repo: "o/late" }], copies, new Set(), [], null))).toBe(
      "o/late=checking",
    );
  });

  it("clones nothing before the confirm and only the ticked repos after it", () => {
    let skipped: ReadonlySet<string> = toggleSkip(new Set(), key("o/new2"));
    let rows = copyRows(repos, copies, skipped, [], target);
    expect(kinds(rows)).toContain("o/new2=skipped");
    expect(toClone(rows).map((r) => r.repo)).toEqual(["o/target", "o/new1"]);
    // Unticking alone does not settle the step; the confirm does.
    expect(pendingCopies(rows, false)).toBe(3);
    expect(pendingCopies(rows, true)).toBe(2);

    skipped = selectNone(skipped, rows);
    rows = copyRows(repos, copies, skipped, [], target);
    // The target is needed by the first worker and is never skipped.
    expect(toClone(rows).map((r) => r.repo)).toEqual(["o/target"]);
    skipped = selectAll(skipped, rows);
    rows = copyRows(repos, copies, skipped, [], target);
    expect(toClone(rows).map((r) => r.repo)).toEqual(["o/target", "o/new1", "o/new2"]);
  });

  it("shows clone progress, a failure with its reason, and a retry that queues again", () => {
    const started = new Set([key("o/target"), key("o/new1"), key("o/new2")]);
    const first = [
      job("o/target", "running", { percent: 40 }),
      job("o/new1", "queued"),
      job("o/new2", "failed", { error: "network unreachable" }),
    ];
    let rows = copyRows(repos, copies, new Set(), first, target);
    expect(kinds(rows)).toBe(
      "o/target=running o/found=ready o/new1=queued o/new2=failed o/other=blocked",
    );
    expect(rows[3]?.state).toEqual({ kind: "failed", error: "network unreachable" });
    expect(cloneProgress(rows, started)).toEqual({
      total: 3,
      done: 0,
      failed: 1,
      percent: 47,
      active: true,
    });
    // A failed clone keeps the step open and is not part of the next "Clone" click.
    expect(pendingCopies(rows, true)).toBe(3);
    expect(toClone(rows).map((r) => r.repo)).toEqual([]);

    // Retry appends a new job for the repo; the newest one counts.
    rows = copyRows(repos, copies, new Set(), [...first, job("o/new2", "queued")], target);
    expect(rows[3]?.state.kind).toBe("queued");

    // After the clones, the next check sees the copies.
    const after = copies.map((c) =>
      c.clone.state === "missing" ? { ...c, clone: { state: "ready" as const } } : c,
    );
    const finished = ["o/target", "o/new1", "o/new2"].map((r) => job(r, "done", { percent: 100 }));
    rows = copyRows(repos, after, new Set(), [...first, ...finished], target);
    expect(pendingCopies(rows, true)).toBe(0);
    expect(cloneProgress(rows, started)).toMatchObject({ done: 3, failed: 0, percent: 100 });
    expect(cloneProgress(rows, new Set())).toBeNull();
  });

  it("renders each repo, the skip boxes, the failure with retry and the confirm", () => {
    const rows = copyRows(
      repos,
      copies,
      new Set([key("o/new2")]),
      [job("o/new1", "failed", { error: "timed out" })],
      target,
    );
    const html = renderToStaticMarkup(
      createElement(LocalCopiesView, {
        rows,
        progress: null,
        confirmed: false,
        busy: false,
        startFailed: false,
        problems: new Map(),
        listId: "l",
        testId: "setup-local",
        root: null,
        onToggle: () => undefined,
        onAll: () => undefined,
        onNone: () => undefined,
        onConfirm: () => undefined,
        onRetry: () => undefined,
        onChoose: () => undefined,
        onReset: () => undefined,
      }),
    );
    for (const repo of ["o/target", "o/found", "o/new1", "o/new2", "o/other"]) {
      expect(html).toContain(`data-testid="setup-local-row-${repo}"`);
    }
    // Only repos without a copy (not the target) can be skipped; select all/none goes with them.
    expect(html).not.toContain('data-testid="setup-local-pick-o/target"');
    expect(html).toContain('data-testid="setup-local-pick-o/new1"');
    const box = (repo: string) =>
      new RegExp(`<input[^>]*data-testid="setup-local-pick-${repo}"[^>]*>`).exec(html)?.[0] ?? "";
    expect(box("o/new1")).toContain('checked=""');
    expect(box("o/new2")).not.toContain("checked");
    expect(html).toContain('data-testid="setup-local-all"');
    expect(html).toContain('data-testid="setup-local-none"');
    expect(html).toContain('data-testid="setup-local-error-o/new1"');
    expect(html).toContain("timed out");
    expect(html).toContain('data-testid="setup-local-error-o/new1-action"');
    // The confirm names only what it clones: the target (the failed one has its own retry).
    expect(html).toMatch(/data-testid="setup-local-run"[^>]*>[^<]*1/);
    expect(html).not.toContain('role="progressbar"');
  });
});
