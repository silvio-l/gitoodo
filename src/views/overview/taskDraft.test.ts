import { describe, expect, it } from "vitest";
import type { PlannedRelease } from "../../core/types";
import { releaseChoices } from "../dashboard/releaseEdit";
import {
  EMPTY_DRAFT,
  clearDraft,
  loadDraft,
  saveDraft,
  taskRequest,
  type DraftStorage,
} from "./taskDraft";
import type { TaskFile } from "./taskFiles";
import { EMPTY_BUG } from "./bugReport";

function store(): DraftStorage & { readonly data: Map<string, string> } {
  const data = new Map<string, string>();
  return {
    data,
    getItem: (k) => data.get(k) ?? null,
    setItem: (k, v) => {
      data.set(k, v);
    },
    removeItem: (k) => {
      data.delete(k);
    },
  };
}

const file: TaskFile = {
  id: "f1",
  name: "s.png",
  size: 3,
  kind: "png",
  data: "AAAA",
  preview: "data:image/png;base64,AAAA",
};

describe("task draft", () => {
  it("keeps text, files and a pending issue while the app runs", () => {
    const s = store();
    const draft = { ...EMPTY_DRAFT, body: "Fix ![s](attachment:f1)", files: [file], resume: 9 };
    saveDraft("a", "o/r1", draft, s);
    expect(loadDraft("a", "o/r1", s)).toEqual(draft);
    clearDraft("a", "o/r1", s);
  });

  it("writes no file bytes to storage, and a restart drops their links", () => {
    const s = store();
    saveDraft("a", "o/r2", { ...EMPTY_DRAFT, body: "Fix\n![s](attachment:f1)", files: [file] }, s);
    const raw = s.data.get("gitoodo.taskDraft.a/o/r2") ?? "";
    expect(raw).not.toContain("AAAA");
    // Another start: memory is empty, the storage is not.
    const restart = store();
    restart.setItem("gitoodo.taskDraft.a/o/r2", raw);
    expect(loadDraft("a", "o/r2-missing", restart)).toBeNull();
    clearDraft("a", "o/r2", s);
    restart.setItem("gitoodo.taskDraft.a/o/r2", raw);
    expect(loadDraft("a", "o/r2", restart)?.body).toBe("Fix");
  });

  it("forgets an empty draft and one that was created", () => {
    const s = store();
    saveDraft("a", "o/r3", { ...EMPTY_DRAFT, body: "x" }, s);
    saveDraft("a", "o/r3", EMPTY_DRAFT, s);
    expect(loadDraft("a", "o/r3", s)).toBeNull();
    expect(s.data.size).toBe(0);
  });

  it("keeps the chosen type and priority over a restart and drops unknown ones (#1635)", () => {
    const s = store();
    saveDraft("a", "o/r5", { ...EMPTY_DRAFT, body: "x", kind: "bug", priority: 0 }, s);
    const raw = s.data.get("gitoodo.taskDraft.a/o/r5") ?? "";
    clearDraft("a", "o/r5", s);
    const restart = store();
    restart.setItem("gitoodo.taskDraft.a/o/r5", raw);
    expect(loadDraft("a", "o/r5", restart)).toMatchObject({ kind: "bug", priority: 0 });
    restart.setItem(
      "gitoodo.taskDraft.a/o/r5",
      JSON.stringify({ body: "x", kind: "epic", priority: 7 }),
    );
    expect(loadDraft("a", "o/r5", restart)).toMatchObject({ kind: null, priority: null });
  });

  it("survives broken storage", () => {
    const broken: DraftStorage = {
      getItem: () => "{not json",
      setItem: () => {
        throw new Error("full");
      },
      removeItem: () => undefined,
    };
    expect(loadDraft("a", "o/r4", broken)).toBeNull();
    saveDraft("a", "o/r4", { ...EMPTY_DRAFT, body: "x" }, broken);
    expect(loadDraft("a", "o/r4", broken)?.body).toBe("x");
    clearDraft("a", "o/r4", broken);
  });
});

describe("task request (#1825)", () => {
  const planned = (id: number, title: string, next = false): PlannedRelease => ({
    id,
    title,
    items: [],
    ...(next ? { next } : {}),
  });
  const options = releaseChoices([planned(1, "v1.5.5", true), planned(2, "v1.6.0")]);

  it("sends every chosen field: files, type, priority and release, never a title (#2045)", () => {
    const draft = {
      ...EMPTY_DRAFT,
      body: "x",
      files: [file],
      kind: "bug" as const,
      priority: 0,
      release: "release:2",
    };
    expect(taskRequest(draft, options)).toEqual({
      extras: {
        files: [{ id: "f1", name: "s.png", data: "AAAA" }],
        kind: "bug",
        priority: 0,
      },
      release: { kind: "release", id: 2 },
    });
  });

  it("puts a new task into the next release unless none is picked", () => {
    expect(taskRequest({ ...EMPTY_DRAFT, body: "x" }, options).release).toEqual({
      kind: "release",
      id: 1,
    });
    const unversioned = releaseChoices([planned(2, "v1.6.0")]);
    expect(taskRequest({ ...EMPTY_DRAFT, body: "x" }, unversioned).release).toEqual({
      kind: "next",
    });
    expect(taskRequest({ ...EMPTY_DRAFT, body: "x", release: "none" }, options).release).toBeNull();
    // Without release planning the field is not there and nothing is assigned.
    expect(taskRequest({ ...EMPTY_DRAFT, body: "x" }, []).release).toBeNull();
  });

  it("leaves out what was not chosen, so the core and the dispatcher decide", () => {
    const request = taskRequest({ ...EMPTY_DRAFT, body: "x", resume: 7 }, []);
    expect(request.extras).toEqual({ files: [], resume: 7 });
  });
  it("drops the title and the former bug fields of an older draft (#2045)", () => {
    const s = store();
    s.setItem(
      "gitoodo.taskDraft.a/o/r7",
      JSON.stringify({
        body: "x",
        title: "Old title",
        mode: "bug",
        bug: { expected: "y", steps: ["open"], version: "1", platform: "macOS" },
      }),
    );
    const draft = loadDraft("a", "o/r7", s);
    expect(draft).not.toHaveProperty("title");
    expect(draft?.bug).toEqual(EMPTY_BUG);
    expect(taskRequest(draft ?? EMPTY_DRAFT, []).extras).not.toHaveProperty("title");
  });

  it("keeps the bug form and its fields over a restart (#1852)", () => {
    const s = store();
    const bug = { ...EMPTY_BUG, frequency: "always" as const, severity: "crash" as const };
    saveDraft("a", "o/r6", { ...EMPTY_DRAFT, mode: "bug", bug }, s);
    const raw = s.data.get("gitoodo.taskDraft.a/o/r6") ?? "";
    clearDraft("a", "o/r6", s);
    const restart = store();
    restart.setItem("gitoodo.taskDraft.a/o/r6", raw);
    expect(loadDraft("a", "o/r6", restart)).toMatchObject({ mode: "bug", bug });
    // An older draft without them opens as a task.
    restart.setItem("gitoodo.taskDraft.a/o/r6", JSON.stringify({ body: "x" }));
    expect(loadDraft("a", "o/r6", restart)).toMatchObject({ mode: "task", bug: EMPTY_BUG });
  });

  it("sends a bug report as a bug with its fields; the task form sends none (#1852)", () => {
    const bug = { ...EMPTY_BUG, logs: "boom\n" };
    const draft = { ...EMPTY_DRAFT, body: "It crashes", kind: "feature" as const, bug };
    expect(taskRequest({ ...draft, mode: "bug", priority: 0 }, []).extras).toEqual({
      files: [],
      kind: "bug",
      priority: 0,
      bug: {
        happened: "It crashes",
        frequency: null,
        severity: null,
        external: null,
        logs: "boom",
        original: "",
      },
    });
    // Switched back to the task form, the bug fields wait in the draft but are not sent.
    expect(taskRequest(draft, []).extras).toEqual({ files: [], kind: "feature" });
  });
});
