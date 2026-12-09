// @vitest-environment node
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { IssueModel, ReleaseFocus, RepoModel } from "../../core/types";
import { setLanguage } from "../../i18n";
import { releaseHandlers } from "../../platform/demo/release";
import { chooseUrgent, FocusHeldCard } from "../overview/FocusHeldCard";
import { focusHeld } from "./releaseFocus";

const calls = vi.hoisted(() => [] as [string, unknown][]);
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args: unknown) => {
    calls.push([command, args]);
    return Promise.resolve([]);
  },
}));

const held: ReleaseFocus = {
  choice: { kind: "next" },
  active: true,
  release_id: 7,
  title: "0.1.0",
  held: true,
  urgent: [2, 3],
};

function repo(focus: ReleaseFocus, issues: Partial<IssueModel>[] = []): RepoModel {
  return {
    account_id: "acc",
    full_name: "acme/atlas",
    issues: [2, 3, 4].map((number) => ({
      number,
      title: `Issue ${String(number)}`,
      html_url: "",
      readiness: "ready",
      ...issues.find((i) => i.number === number),
    })),
    release: { enabled: true, focus, items: [] },
  } as unknown as RepoModel;
}

describe("urgent issues a held release leaves waiting (#2993)", () => {
  beforeEach(() => {
    setLanguage("en");
    calls.length = 0;
  });

  it("asks about exactly these with both choices", () => {
    const [view] = focusHeld([repo(held)]);
    if (view === undefined) throw new Error("no card");
    const html = renderToStaticMarkup(createElement(FocusHeldCard, { view }));
    expect(html).toContain("2 urgent issues wait without a release");
    expect(html).toContain("Add to 0.1.0");
    expect(html).toContain("Start without a release");
    expect(html).toContain("#2");
    expect(html).not.toContain("#4");
  });

  it("asks nothing without such issues, or while triage still has them", () => {
    expect(focusHeld([repo({ ...held, urgent: [] })])[0]?.urgent).toBeNull();
    const triaged = [
      { number: 2, triage_waiting: 0 },
      { number: 3, triage_waiting: 1 },
    ];
    expect(focusHeld([repo(held, triaged)])[0]?.urgent).toBeNull();
  });

  it("puts them into the release, or lets them start without one", async () => {
    const urgent = focusHeld([repo(held)])[0]?.urgent;
    if (urgent === null || urgent === undefined) throw new Error("no urgent issues");
    await chooseUrgent(urgent, "include");
    await chooseUrgent(urgent, "start");
    const target = { account: "acc", repo: "acme/atlas", numbers: [2, 3] };
    expect(calls).toEqual([
      ["release_assign", { ...target, to: { kind: "release", id: 7 } }],
      ["release_focus_admit", target],
    ]);
  });

  it("works in the browser demo", () => {
    const find = () => {
      const model = releaseHandlers["orchestrator_read_model"]?.({}) as {
        repos: readonly RepoModel[];
      };
      return model.repos.find((r) => r.full_name === "tools-team/prism-infra");
    };
    const before = find();
    if (before === undefined) throw new Error("no repo");
    const urgent = focusHeld([before])[0]?.urgent;
    if (urgent === null || urgent === undefined) throw new Error("no urgent issues");
    releaseHandlers["release_focus_admit"]?.({
      account: urgent.account,
      repo: urgent.repo,
      numbers: urgent.numbers,
    });
    const after = find();
    if (after === undefined) throw new Error("no repo");
    expect(focusHeld([after])[0]?.urgent).toBeNull();
    expect(focusHeld([after])[0]?.sentence).toMatch(/^Only the issues you let start/);
  });
});
