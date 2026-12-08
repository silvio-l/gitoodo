import { beforeEach, describe, expect, it, vi } from "vitest";

const core = vi.hoisted(() => ({
  invoke: vi.fn(),
  channels: [] as { onmessage: ((m: unknown) => void) | undefined }[],
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: core.invoke,
  Channel: class {
    onmessage: ((m: unknown) => void) | undefined;
    constructor() {
      core.channels.push(this);
    }
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn((_event: string, cb: (e: { payload: unknown }) => void) => {
    cb({ payload: "payload" });
    return Promise.resolve(() => undefined);
  }),
}));

import { browserPlatform, demoTaskTitle, handlers } from "./browser";
import { tauriPlatform } from "./tauri";
import { snapshots, REPOS } from "./demo/data";

const sources = import.meta.glob<string>("../core/*.ts", {
  query: "?raw",
  import: "default",
  eager: true,
});

/** Every command name the frontend passes to `call`/`invoke`/`invokeStream` in `src/core`. */
function frontendCommands(): string[] {
  const names = new Set<string>();
  for (const [file, text] of Object.entries(sources)) {
    if (file.endsWith(".test.ts")) continue;
    for (const m of text.matchAll(
      /\b(?:call|invoke|invokeStream)(?:<[^(]*>)?\(\s*"([a-z_0-9]+)"/g,
    )) {
      names.add(m[1] ?? "");
    }
    for (const m of text.matchAll(/command = "([a-z_0-9]+)"/g)) names.add(m[1] ?? "");
  }
  return [...names].sort();
}

describe("tauri adapter", () => {
  beforeEach(() => {
    core.invoke.mockReset();
    core.channels.length = 0;
  });

  it("forwards command name and args 1:1", async () => {
    core.invoke.mockResolvedValue(7);
    await expect(tauriPlatform.invoke("get_counts")).resolves.toBe(7);
    await tauriPlatform.invoke("mark_seen", { account: "a", keys: ["k"] });
    expect(core.invoke).toHaveBeenNthCalledWith(1, "get_counts");
    expect(core.invoke).toHaveBeenNthCalledWith(2, "mark_seen", { account: "a", keys: ["k"] });
  });

  it("passes a channel under the named argument and relays its messages", async () => {
    core.invoke.mockResolvedValue("done");
    const seen: unknown[] = [];
    await tauriPlatform.invokeStream("discovery_search", { q: 1 }, "onProgress", (m) =>
      seen.push(m),
    );
    const [, args] = core.invoke.mock.calls[0] as [string, Record<string, unknown>];
    expect(args["q"]).toBe(1);
    expect(args["onProgress"]).toBe(core.channels[0]);
    core.channels[0]?.onmessage?.("step");
    expect(seen).toEqual(["step"]);
  });

  it("maps an event to its payload", async () => {
    const seen: unknown[] = [];
    await tauriPlatform.listen("snapshot", (p) => seen.push(p));
    expect(seen).toEqual(["payload"]);
  });
});

describe("browser adapter", () => {
  it("answers every command the frontend calls", () => {
    const commands = frontendCommands();
    expect(commands.length).toBeGreaterThan(100);
    expect(commands.filter((c) => !(c in handlers))).toEqual([]);
  });

  it("rejects an unknown command", async () => {
    await expect(browserPlatform.invoke("no_such_command")).rejects.toMatchObject({
      kind: "unsupported",
    });
  });

  it("serves realistic demo data in the shapes the views read", async () => {
    expect(REPOS.length).toBeGreaterThanOrEqual(50);
    const accounts = await browserPlatform.invoke<{ id: string; kind: string }[]>("list_accounts");
    expect(new Set(accounts.map((a) => a.kind))).toEqual(new Set(["gitea", "github", "gitlab"]));
    const snaps = snapshots();
    const entries = snaps.flatMap((s) => s.questions);
    expect(entries.length).toBeGreaterThanOrEqual(5);
    expect(
      entries.some((e) => e.blocks.some((b) => b.questions.some((q) => q.recommended.length > 0))),
    ).toBe(true);
    const rows = snaps.flatMap((s) => s.dashboard);
    expect(rows.some((r) => r.pulls.some((p) => p.checks === "failure"))).toBe(true);
    expect(rows.some((r) => (r.issues ?? []).some((i) => i.status.status === "blocked"))).toBe(
      true,
    );
    const settings = await browserPlatform.invoke<{ accounts: unknown[]; language: string }>(
      "get_settings",
    );
    expect(settings.accounts).toHaveLength(accounts.length);
  });

  it("removes an answered question and notifies listeners", async () => {
    const before = await browserPlatform.invoke<{ questions: number }>("get_counts");
    const seen: unknown[] = [];
    await browserPlatform.listen("snapshot", (p) => seen.push(p));
    const [first] = (
      await browserPlatform.invoke<{ questions: { repo: string; number: number }[] }[]>(
        "get_snapshots",
      )
    ).flatMap((s) => s.questions);
    await browserPlatform.invoke("answer_question", {
      repo: first?.repo,
      number: first?.number,
      freeText: "ok",
    });
    const after = await browserPlatform.invoke<{ questions: number }>("get_counts");
    expect(after.questions).toBe(before.questions - 1);
    expect(seen).toHaveLength(1);
  });

  it("creates a task from its description and names its title (#923)", async () => {
    const created = await browserPlatform.invoke<{ number: number; title: string }>("create_task", {
      account: "a",
      repo: "o/r",
      description: "## Faster export. It takes a minute.\nMore",
    });
    expect(created).toMatchObject({ number: 120, title: "Faster export" });
    // Its sheet reads the new issue, open, not the demo's closed #101.
    const thread = await browserPlatform.invoke<{ issue: { title: string; open: boolean } }>(
      "issue_thread",
      { account: "a", repo: "o/r", number: created.number, kind: "issue" },
    );
    expect(thread.issue).toMatchObject({ title: "Faster export", open: true });
    const own = await browserPlatform.invoke<{ number: number; title: string }>("create_task", {
      account: "a",
      repo: "o/r",
      description: "Broken:\n![s](attachment:f1)",
      title: "Login button",
      files: [{ id: "f1", name: "s.png", data: "AAAA" }],
    });
    expect(own.title).toBe("Login button");
    const withFile = await browserPlatform.invoke<{ issue: { body: string } }>("issue_thread", {
      account: "a",
      repo: "o/r",
      number: own.number,
      kind: "issue",
    });
    expect(withFile.issue.body).toContain("](https://forgejo.demo.test/attachments/f1)");
    expect(demoTaskTitle("修复登录按钮。点击无反应")).toBe("修复登录按钮");
    expect(demoTaskTitle("  \n ")).toBe("New task");
    const long = demoTaskTitle(
      `Let every user choose ${"how often the board refreshes ".repeat(4)}`,
    );
    expect(Array.from(long).length).toBeLessThanOrEqual(72);
    expect(long.endsWith("…")).toBe(true);
    expect(long).not.toMatch(/\s…$/);
  });
});

describe("browser demo: a click on a notification (#939)", () => {
  it("leaves the target for the window to take once, and tells it", async () => {
    const { demoNotificationClick } = await import("./browser");
    let told = 0;
    const stop = await browserPlatform.listen("notification-open", () => {
      told += 1;
    });
    expect(demoNotificationClick("question")).toBe(true);
    expect(told).toBe(1);
    const target = await browserPlatform.invoke<{ kind: string; number: unknown }>(
      "take_notification_target",
    );
    expect(target.kind).toBe("question");
    expect(typeof target.number).toBe("number");
    expect(await browserPlatform.invoke("take_notification_target")).toBeNull();
    expect(demoNotificationClick("hosts")).toBe(true);
    expect(await browserPlatform.invoke("take_notification_target")).toEqual({ kind: "hosts" });
    expect(demoNotificationClick("nonsense")).toBe(false);
    expect(told).toBe(2);
    stop();
  });
});
