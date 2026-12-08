import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RepoState } from "../core/api";
import { setLanguage } from "../i18n";
import { grantWorkerAccess, prepareRepo, type Prepared } from "../core/workerApi";
import {
  activeStatus,
  activeStatusText,
  announceRepoNote,
  grantRepoAccess,
  missingWorkerAccess,
  preparedNote,
  storedRepoStates,
  switchRepoWork,
  withStoredRepos,
  withStoredStates,
  shownRepoState,
  steeredNote,
  workAction,
} from "./repoWork";

const stored: Record<string, Record<string, RepoState>> = {
  acc: { "o/a": "active", "o/b": "paused" },
};
vi.mock("../core/api", () => ({
  repoStates: vi.fn((account: string) =>
    account in stored ? Promise.resolve(stored[account]) : Promise.reject(new Error("locked")),
  ),
  adoptRepo: vi.fn(() => Promise.resolve()),
  setRepoState: vi.fn(() => Promise.resolve()),
  classifierPollNow: vi.fn(() => Promise.resolve()),
  syncNow: vi.fn(() => Promise.resolve()),
  subscribe: vi.fn(() => () => undefined),
}));
vi.mock("../core/workerApi", () => ({
  grantWorkerAccess: vi.fn(),
  prepareRepo: vi.fn(),
}));

afterEach(() => {
  setLanguage("system");
});

describe("workAction (#337)", () => {
  it("pauses an active repo and switches on a paused or read-only one", () => {
    expect(workAction("active")).toBe("pause");
    expect(workAction("paused")).toBe("activate");
    expect(workAction("observed")).toBe("activate");
  });
  it("offers nothing for a repo Gitoodo does not read", () => {
    expect(workAction("off")).toBeNull();
    expect(workAction(undefined)).toBeNull();
  });
});

describe("shownRepoState (#1048)", () => {
  it("shows no autopilot state in direct mode, so the repo offers no switch", () => {
    for (const state of ["active", "paused", "observed"] as const) {
      expect(shownRepoState(state, false)).toBeUndefined();
      expect(workAction(shownRepoState(state, false))).toBeNull();
    }
    expect(shownRepoState("off", false)).toBe("off");
  });
  it("keeps the stored state in orchestrator mode and while the mode is not read", () => {
    expect(shownRepoState("active", true)).toBe("active");
    expect(shownRepoState("paused", null)).toBe("paused");
    expect(workAction(shownRepoState("active", true))).toBe("pause");
  });
});

describe("stored states over the read model (#337)", () => {
  const model = [
    { account_id: "acc", full_name: "o/a", state: "observed" as const },
    { account_id: "acc", full_name: "o/b", state: "paused" as const },
    { account_id: "acc", full_name: "o/c", state: "active" as const },
  ];

  it("shows a repo switched on as active before the classifier polls again", async () => {
    const states = await storedRepoStates(["acc", "acc"]);
    const repos = withStoredStates(model, states);
    expect(repos.map((r) => r.state)).toEqual(["active", "paused", "active"]);
    // The switch makes the play button a pause button at once.
    expect(workAction(repos[0]?.state)).toBe("pause");
  });

  it("keeps the read model where nothing is stored or the states cannot be read", async () => {
    const states = await storedRepoStates(["other"]);
    expect(states.size).toBe(0);
    expect(withStoredStates(model, states)).toBe(model);
  });
});

describe("withStoredRepos (#1653)", () => {
  const model = [{ account_id: "acc", full_name: "o/a", state: "observed" as const, issues: [] }];

  it("adds a stored repo the read model does not list yet, under its account", () => {
    const stored = new Map<string, RepoState>([
      ["acc/o/a", "active"],
      ["acc/me/new", "paused"],
      ["acc-2/me/other", "active"],
      ["gone/x/y", "active"],
    ]);
    const repos = withStoredRepos(model, stored, ["acc", "acc-2"]);
    expect(repos.map((r) => [r.account_id, r.full_name, r.state])).toEqual([
      ["acc", "o/a", "observed"],
      ["acc", "me/new", "paused"],
      ["acc-2", "me/other", "active"],
    ]);
  });

  it("keeps the same array when nothing is missing", () => {
    expect(withStoredRepos(model, new Map([["acc/o/a", "active"]]), ["acc"])).toBe(model);
  });
});

describe("activeStatus (#337)", () => {
  it("says nothing for repos that are not active", () => {
    expect(activeStatus("paused", [], "boom")).toBeNull();
    expect(activeStatus("observed", [], null)).toBeNull();
    expect(activeStatus(undefined, [], null)).toBeNull();
  });

  it("waits while no issue is ready or in progress", () => {
    expect(activeStatus("active", [], null)).toEqual({ kind: "waiting" });
    expect(activeStatus("active", [{ readiness: "blocked" }], undefined)).toEqual({
      kind: "waiting",
    });
    expect(activeStatus("active", [{ readiness: "ready" }], null)).toBeNull();
    expect(activeStatus("active", [{ readiness: "in-progress" }], null)).toBeNull();
  });

  it("says calmly that a repo without startable work waits for the user's answers (#1511)", () => {
    const issues = [
      { readiness: "needs-human" },
      { readiness: "needs-human" },
      { readiness: "blocked" },
      { readiness: "needs-human" },
    ] as const;
    const status = activeStatus("active", issues, null);
    expect(status).toEqual({ kind: "answers", count: 3 });
    setLanguage("de");
    expect(activeStatusText(status ?? { kind: "waiting" })).toBe(
      "Aktiv · wartet auf 3 Antworten von dir",
    );
    expect(activeStatusText({ kind: "answers", count: 1 })).toBe(
      "Aktiv · wartet auf 1 Antwort von dir",
    );
    setLanguage("en");
    expect(activeStatusText({ kind: "answers", count: 2 })).toBe(
      "Active · waiting for 2 answers from you",
    );
    // Anything to start wins: the repo is not starving then.
    expect(activeStatus("active", [...issues, { readiness: "ready" }], null)).toBeNull();
  });

  it("puts a failed poll first, ignoring a blank one", () => {
    expect(activeStatus("active", [{ readiness: "ready" }], " HTTP 503 ")).toEqual({
      kind: "failed",
      message: "HTTP 503",
    });
    expect(activeStatus("active", [], "  ")).toEqual({ kind: "waiting" });
  });

  it("reads as a short sentence in German and English", () => {
    setLanguage("de");
    expect(activeStatusText({ kind: "waiting" })).toBe("Aktiv · wartet auf freie Issues");
    expect(activeStatusText({ kind: "failed", message: "HTTP 503" })).toBe(
      "Aktiv · Abruf fehlgeschlagen: HTTP 503",
    );
    setLanguage("en");
    expect(activeStatusText({ kind: "waiting" })).toBe("Active · waiting for ready issues");
  });

  it("names the cause and the way out instead of the forge's raw reason", () => {
    const worker = { kind: "worker_access", account_id: "bot", login: "the-worker" } as const;
    const status = activeStatus("active", [], "not found (404)", worker);
    expect(status).toEqual({ kind: "failed", message: "not found (404)", problem: worker });
    expect(missingWorkerAccess(status)).toEqual(worker);
    setLanguage("de");
    expect(activeStatusText(status ?? { kind: "waiting" })).toBe(
      "Aktiv · Worker-Konto the-worker hat keinen Zugriff",
    );
    expect(activeStatusText({ kind: "failed", message: "x", problem: { kind: "network" } })).toBe(
      "Aktiv · Forge nicht erreichbar, nächster Versuch folgt",
    );
    // An unknown cause keeps the reason.
    expect(activeStatusText({ kind: "failed", message: "x", problem: { kind: "other" } })).toBe(
      "Aktiv · Abruf fehlgeschlagen: x",
    );
    setLanguage("en");
    expect(
      activeStatusText({ kind: "failed", message: "x", problem: { kind: "repo_access" } }),
    ).toBe("Active · repository unreachable (renamed, moved or no access)");
    // Only the missing worker access has a one-click fix.
    expect(missingWorkerAccess(activeStatus("active", [], "x", { kind: "forge_server" }))).toBe(
      null,
    );
    expect(missingWorkerAccess({ kind: "waiting" })).toBe(null);
  });
});

describe("switching the autopilot on sets the repo up (#380)", () => {
  const bot = "the-worker";
  // The toast and the views hear the outcome through window events.
  beforeEach(() => {
    vi.stubGlobal(
      "window",
      Object.assign(new EventTarget(), {
        setTimeout: () => 0,
        clearTimeout: () => undefined,
      }),
    );
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });
  const prepared = (access: Prepared["access"], labels: Prepared["labels"]): Prepared => ({
    access,
    labels,
  });

  it("names what the user has to do before what was done", () => {
    setLanguage("en");
    expect(
      preparedNote(
        prepared({ kind: "no_admin", login: bot }, { kind: "created", count: 2 }),
        "o/new",
      ),
    ).toBe(
      "o/new: your account has no admin rights there and cannot give the-worker access. Ask someone with admin rights to add the-worker with write access",
    );
    expect(
      preparedNote(
        prepared({ kind: "granted", login: bot }, { kind: "no_right", missing: ["ready"] }),
        "o/new",
      ),
    ).toContain("may not create them");
    setLanguage("de");
    expect(
      preparedNote(
        prepared({ kind: "granted", login: bot }, { kind: "created", count: 9 }),
        "o/new",
      ),
    ).toBe("o/new: Worker-Konto the-worker hat jetzt Zugriff · 9 Labels angelegt");
  });

  it("says nothing when everything was there already", () => {
    expect(preparedNote(prepared({ kind: "own" }, { kind: "present" }), "o/a")).toBeNull();
    expect(
      preparedNote(prepared({ kind: "present", login: bot }, { kind: "present" }), "o/a"),
    ).toBeNull();
    // A label failure for another reason is only logged.
    expect(
      preparedNote(
        prepared({ kind: "present", login: bot }, { kind: "failed", created: 0, reason: "x" }),
        "o/a",
      ),
    ).toBeNull();
  });

  it("prepares a repo once it is switched on, never when it is paused", async () => {
    vi.mocked(prepareRepo).mockClear();
    vi.mocked(prepareRepo).mockResolvedValue(prepared({ kind: "own" }, { kind: "present" }));
    await switchRepoWork("acc", "o/b", "paused");
    expect(prepareRepo).toHaveBeenCalledWith("acc", "o/b");
    vi.mocked(prepareRepo).mockClear();
    await switchRepoWork("acc", "o/a", "active");
    expect(prepareRepo).not.toHaveBeenCalled();
  });

  it("the grant button names the missing admin right instead of a bare failure", async () => {
    setLanguage("en");
    vi.mocked(grantWorkerAccess).mockResolvedValue({
      repos: [{ repo: "o/new", status: "manual", detail: "no_admin" }],
    });
    const notes: string[] = [];
    const listen = (event: Event) => {
      const detail = (event as CustomEvent<{ text?: string }>).detail;
      if (detail.text !== undefined) notes.push(detail.text);
    };
    window.addEventListener("gitoodo:repo-work", listen);
    const ok = await grantRepoAccess(
      { kind: "worker_access", account_id: "bot", login: bot },
      "o/new",
    );
    window.removeEventListener("gitoodo:repo-work", listen);
    expect(ok).toBe(false);
    expect(notes).toEqual([
      "o/new: your account has no admin rights there and cannot give the-worker access. Ask someone with admin rights to add the-worker with write access",
    ]);
  });
});

describe("a note can offer a way back (#1355)", () => {
  beforeEach(() => {
    vi.stubGlobal("window", new EventTarget());
  });
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("hands the undo to the toast only when there is one", () => {
    const heard: unknown[] = [];
    window.addEventListener("gitoodo:repo-work", (e) => heard.push((e as CustomEvent).detail));
    const undo = () => undefined;
    announceRepoNote("Deleted group Messnetz", undo);
    announceRepoNote("plain");
    expect(heard).toEqual([{ text: "Deleted group Messnetz", undo }, { text: "plain" }]);
  });
});

describe("a phone's switch names the phone (#1895)", () => {
  it("says where the autopilot was paused or switched on", () => {
    setLanguage("de");
    const phone = { via: "phone", name: "iPhone · Safari" } as const;
    expect(steeredNote({ account: "a", repo: "o/r", action: "pause", by: phone })).toBe(
      "Autopilot für o/r auf iPhone · Safari pausiert: Es starten keine neuen Worker, laufende Arbeit endet normal.",
    );
    setLanguage("en");
    expect(steeredNote({ account: "a", repo: "o/r", action: "activate", by: phone })).toBe(
      "Autopilot switched on for o/r on iPhone · Safari: Gitoodo works on approved issues.",
    );
    expect(
      steeredNote({ account: "a", repo: "o/r", action: "activate", by: { via: "computer" } }),
    ).toBe("Autopilot on for o/r: Gitoodo works on approved issues.");
  });
});
