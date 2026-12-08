import { describe, expect, it } from "vitest";
import type { SnapshotEvent } from "../../core/types";
import {
  applySuggestion,
  COMMANDS,
  commandMessage,
  commandSection,
  expandReferences,
  filesNeeded,
  findReferences,
  findRepo,
  lookupRepo,
  matchesItem,
  parseCommand,
  parseTrigger,
  repoLabel,
  reposFromSnapshots,
  suggestionsFor,
  type SuggestContext,
} from "./triggers";

const snapshots = [
  {
    account: "a",
    questions: [],
    error: null,
    synced: true,
    repos: ["acme/app", "acme/tools", "other/app"],
    dashboard: [
      {
        full_name: "acme/app",
        pulls: [
          { number: 12, title: "Fix login", html_url: "", checks: "success", mergeable: true },
        ],
        issues: [
          {
            number: 7,
            title: "Dark mode toggle",
            html_url: "",
            status: { status: "in_progress", source: "derived" },
            stale: false,
            last_movement: "",
          },
          {
            number: 120,
            title: "Release notes",
            html_url: "",
            status: { status: "open", source: "derived" },
            stale: false,
            last_movement: "",
          },
        ],
      },
    ],
  },
] as unknown as SnapshotEvent[];

const repos = reposFromSnapshots(snapshots);
const ctx = (over: Partial<SuggestContext> = {}): SuggestContext => ({
  repos,
  focus: "acme/app",
  hosts: ["mini"],
  milestones: ["v1.2"],
  agentCommands: [],
  files: { "acme/app": { root: "/w/app", files: ["src/main.ts", "README.md"] } },
  ...over,
});

describe("parseTrigger", () => {
  it("finds each trigger kind and its range", () => {
    expect(parseTrigger("/st", 3)).toEqual({ kind: "command", start: 0, end: 3, query: "st" });
    expect(parseTrigger("hi\n  /re", 8)).toMatchObject({ kind: "command", start: 5, query: "re" });
    expect(parseTrigger("/release v1", 11)).toEqual({
      kind: "argument",
      start: 9,
      end: 11,
      command: "release",
      query: "v1",
    });
    expect(parseTrigger("see #12 now", 7)).toEqual({
      kind: "issue",
      start: 4,
      end: 7,
      repo: null,
      query: "12",
    });
    expect(parseTrigger("tools#4", 7)).toMatchObject({ kind: "issue", repo: "tools", query: "4" });
    expect(parseTrigger("@app/sr", 7)).toMatchObject({
      kind: "mention",
      start: 0,
      query: "app/sr",
    });
  });

  it("ignores slashes inside text, unknown command arguments and plain words", () => {
    expect(parseTrigger("a/b", 3)).toBeNull();
    expect(parseTrigger("x /st", 5)).toBeNull();
    expect(parseTrigger("/model x", 8)).toBeNull();
    expect(parseTrigger("hello", 5)).toBeNull();
  });
});

describe("repositories and filtering", () => {
  it("collects repos once and qualifies ambiguous short names", () => {
    expect(repos.map((r) => r.fullName)).toEqual(["acme/app", "acme/tools", "other/app"]);
    expect(repos.map((r) => repoLabel(r, repos))).toEqual(["acme/app", "tools", "other/app"]);
    expect(findRepo("tools", repos)?.fullName).toBe("acme/tools");
    expect(findRepo("app", repos)).toBeNull();
    expect(findRepo("OTHER/app", repos)?.fullName).toBe("other/app");
  });

  it("tells unknown from ambiguous names and names up to three candidates (#1377)", () => {
    const many = [
      ...repos,
      ...["kiezwerk/pegelstand", "kiezwerk/website", "x/a", "y/a", "z/a", "w/a"].map(
        (fullName) => ({ account: "b", fullName, items: [] }),
      ),
    ];
    expect(lookupRepo("tools", many)).toMatchObject({ kind: "found" });
    expect(lookupRepo("pegelstnd", many)).toEqual({
      kind: "unknown",
      candidates: ["kiezwerk/pegelstand"],
    });
    expect(lookupRepo("app", many)).toEqual({
      kind: "ambiguous",
      candidates: ["acme/app", "other/app"],
    });
    expect(lookupRepo("a", many)).toEqual({
      kind: "ambiguous",
      candidates: ["w/a", "x/a", "y/a", "z/a"],
    });
    expect(lookupRepo("tols", many)).toEqual({ kind: "unknown", candidates: ["acme/tools"] });
    expect(lookupRepo("zzzzzzzz", many)).toEqual({ kind: "unknown", candidates: [] });
  });

  it("matches items by number prefix or all title words", () => {
    const item = { number: 120, title: "Release notes", kind: "issue", state: "open" } as const;
    expect(matchesItem("12", item)).toBe(true);
    expect(matchesItem("2", item)).toBe(false);
    expect(matchesItem("notes rel", item)).toBe(true);
    expect(matchesItem("notes x", item)).toBe(false);
  });
});

describe("suggestionsFor", () => {
  const ids = (text: string, c = ctx()): string[] => {
    const trigger = parseTrigger(text, text.length);
    return trigger === null ? [] : suggestionsFor(trigger, c).map((s) => s.id);
  };

  it("filters commands and shows the agent group only when it has commands", () => {
    expect(ids("/re")).toEqual(["command-release", "command-resume"]);
    expect(ids("/x", ctx({ agentCommands: [{ name: "xray", description: "" }] }))).toEqual([
      "agent-xray",
    ]);
  });

  it("suggests arguments per command", () => {
    expect(ids("/status mi")).toEqual(["arg-host-mini"]);
    expect(ids("/release ")).toEqual(["arg-milestone-v1.2"]);
    expect(ids("/context al")).toEqual(["arg-all"]);
    expect(ids("/pause tool")).toEqual(["arg-repo-tools"]);
  });

  it("lists items of the focused repo first, then other repos", () => {
    expect(ids("#12")).toEqual(["item-acme/app-120", "item-acme/app-12"]);
    expect(ids("#tools")).toEqual(["repo-acme/tools"]);
    expect(ids("#", ctx({ focus: null }))).toContain("repo-acme/app");
    expect(ids("acme/app#7", ctx({ focus: null }))).toEqual(["item-acme/app-7"]);
  });

  it("lists repos and focused files for mentions, files of a picked repo", () => {
    expect(ids("@too")).toEqual(["repo-acme/tools"]);
    expect(ids("@main")).toEqual(["file-acme/app-src/main.ts"]);
    expect(ids("@acme/app/READ")).toEqual(["file-acme/app-README.md"]);
  });

  it("asks for a file list only once per repo", () => {
    const t = parseTrigger("@tools/", 7);
    expect(filesNeeded(t, ctx())).toBe("acme/tools");
    expect(filesNeeded(parseTrigger("@x", 2), ctx())).toBeNull();
    expect(filesNeeded(parseTrigger("#1", 2), ctx({ files: {} }))).toBeNull();
  });

  it("inserts the picked suggestion over the trigger", () => {
    const text = "see #12 now";
    const trigger = parseTrigger(text, 7);
    if (trigger === null) throw new Error("no trigger");
    const unfocused = ctx({ focus: null });
    const [first] = suggestionsFor(trigger, unfocused);
    if (first === undefined) throw new Error("no suggestion");
    expect(applySuggestion(text, trigger, first)).toEqual({
      text: "see acme/app#120  now",
      caret: 17,
    });
  });
});

describe("references", () => {
  const refCtx = { repos, focus: "acme/app", files: ctx().files };

  it("finds known references and leaves unknown ones", () => {
    const refs = findReferences("#7, tools#3 @tools @acme/app/src/main.ts @nobody x#y", refCtx);
    expect(refs.map((r) => [r.kind, r.raw])).toEqual([
      ["item", "#7"],
      ["item", "tools#3"],
      ["repo", "@tools"],
      ["file", "@acme/app/src/main.ts"],
    ]);
  });

  it("expands references into unambiguous text", () => {
    expect(expandReferences("fix #7 in @acme/app/src/main.ts, see tools#3.", refCtx)).toBe(
      "fix acme/app#7 in acme/app:src/main.ts (/w/app/src/main.ts), see acme/tools#3.",
    );
    expect(expandReferences("#7", { ...refCtx, focus: null })).toBe("#7");
  });
});

describe("commands", () => {
  const c = { repos, focus: null, files: {}, hosts: ["mini"] };

  it("parses known commands only", () => {
    expect(parseCommand(" /pause tools ")).toMatchObject({ spec: { name: "pause" }, arg: "tools" });
    expect(parseCommand("/nope")).toBeNull();
    expect(parseCommand("text /status")).toBeNull();
  });

  it("names the full repo or the host in the sent instruction", () => {
    expect(commandMessage("pause", "tools", c)).toContain("for acme/tools");
    expect(commandMessage("status", "mini", c)).toContain('remote computer "mini"');
    expect(commandMessage("status", "", c)).toContain("across all repositories");
    expect(commandMessage("release", "v1.2", c)).toContain('milestone "v1.2"');
  });
});

describe("command catalog", () => {
  it("lists /doctor as a local command without an argument in the overview group", () => {
    const doctor = COMMANDS.find((c) => c.name === "doctor");
    expect(doctor).toMatchObject({ arg: null, local: true, section: "overview" });
    expect(parseCommand("/doctor")).toMatchObject({ spec: { name: "doctor" }, arg: "" });
    expect(commandSection("doctor")).toBe("overview");
  });

  it("every command has a section, grouped in catalog order", () => {
    const order = ["overview", "control", "chat"];
    const sections = COMMANDS.map((c) => order.indexOf(c.section));
    expect(sections.every((i) => i >= 0)).toBe(true);
    expect(sections).toEqual([...sections].sort((a, b) => a - b));
    expect(COMMANDS.map((c) => c.name)).toEqual(
      expect.arrayContaining(["status", "doctor", "help", "pause", "resume"]),
    );
    expect(commandSection("nope")).toBeNull();
  });

  it("suggests /doctor for /do", () => {
    const trigger = parseTrigger("/do", 3);
    expect(trigger === null ? [] : suggestionsFor(trigger, ctx()).map((s) => s.id)).toEqual([
      "command-doctor",
    ]);
  });
});
