import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Finding, RepoModel } from "../../core/types";
import {
  dismissalKey,
  keptTitle,
  loadDismissed,
  repairFailure,
  repairOptions,
  saveDismissed,
  visibleFindings,
} from "./findings";

function finding(fingerprint: string): Finding {
  return {
    kind: "multiple_open_milestones",
    fingerprint,
    subjects: [
      { id: 1, title: "v1", due: null },
      { id: 2, title: "v2", due: null },
    ],
    options: [
      // As `RepairOption` in findings.rs serialises: the whole subject, not its id.
      { id: "keep:1", action: "keep_open", subject: { id: 1, title: "v1" }, recommended: true },
      { id: "keep:2", action: "keep_open", subject: { id: 2, title: "v2" }, recommended: false },
      { id: "leave", action: "leave", recommended: false },
    ],
  };
}

function repo(findings: readonly Finding[]): RepoModel {
  return { account_id: "a", full_name: "o/r", state: "active", issues: [], findings };
}

describe("repository findings", () => {
  beforeEach(() => {
    const store = new Map<string, string>();
    vi.stubGlobal("window", {
      localStorage: {
        getItem: (key: string) => store.get(key) ?? null,
        setItem: (key: string, value: string) => store.set(key, value),
      },
    });
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("hides a dismissed finding until its state changes", () => {
    const before = repo([finding("fp1")]);
    const dismissed = new Set([dismissalKey(before, finding("fp1"))]);
    expect(visibleFindings(before, dismissed)).toHaveLength(0);
    expect(visibleFindings(repo([finding("fp2")]), dismissed)).toHaveLength(1);
  });

  it("keeps a dismissal per repository", () => {
    const dismissed = new Set([dismissalKey(repo([]), finding("fp1"))]);
    const other = { ...repo([finding("fp1")]), full_name: "o/other" };
    expect(visibleFindings(other, dismissed)).toHaveLength(1);
  });

  it("survives a reload and tolerates broken storage", () => {
    saveDismissed(new Set(["x"]));
    expect([...loadDismissed()]).toEqual(["x"]);
    window.localStorage.setItem("gitoodo.dismissedFindings", "{not json");
    expect(loadDismissed().size).toBe(0);
  });

  it("names the milestone each option keeps open", () => {
    const f = finding("x");
    expect(f.options.map((o) => keptTitle(f, o))).toEqual(["v1", "v2", ""]);
    const untitled = {
      id: "keep:2",
      action: "keep_open",
      subject: { id: 2, title: "" },
      recommended: false,
    } as const;
    expect(keptTitle(f, untitled)).toBe("v2");
  });

  it("offers only the options that change something", () => {
    expect(repairOptions(finding("fp")).map((o) => o.id)).toEqual(["keep:1", "keep:2"]);
  });

  it("tells a changed repository from a forge error", () => {
    expect(repairFailure({ kind: "orchestrator", reason: "stale", message: "x" }).reason).toBe(
      "stale",
    );
    expect(repairFailure({ kind: "forbidden", message: " no scope " })).toEqual({
      reason: "forge",
      detail: "no scope",
    });
    expect(repairFailure("boom")).toEqual({ reason: "forge", detail: null });
  });
});
