// #1476: releases never appear by themselves, and an unwanted one can be removed. The app writes
// a release only from a dialog the person confirmed: no view, no read, no effect calls the
// creating commands. These tests fail as soon as another place does.
import { readFileSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { beforeAll, describe, expect, it } from "vitest";

import type { ReleaseRemovePreview, ReleaseRemoval } from "../../core/api";
import type { ReleaseReport } from "../../core/types";
import { setLanguage } from "../../i18n";
import { releaseHandlers } from "../../platform/demo/release";
import { removalNote } from "./ReleaseRemoveDialog";

const src = fileURLToPath(new URL("../..", import.meta.url));

function sources(): string[] {
  return readdirSync(src, { recursive: true, encoding: "utf8" })
    .filter((file) => /\.(ts|tsx)$/.test(file) && !/\.test\.tsx?$/.test(file))
    .map((file) => relative(src, join(src, file)).split("\\").join("/"));
}

/** Files whose code (comments left out) contains `needle`. */
function using(needle: string): string[] {
  return sources().filter((file) =>
    readFileSync(join(src, file), "utf8")
      .split("\n")
      .filter((line) => !/^\s*(\/\/|\*|\/\*)/.test(line))
      .some((line) => line.includes(needle)),
  );
}

describe("no release without a confirmed dialog", () => {
  it("finds the sources", () => {
    expect(sources()).toContain("views/dashboard/ReleaseDialogs.tsx");
  });

  it("calls the creating commands only from the API and the demo", () => {
    for (const command of ["release_create", "release_cut", "release_remove"]) {
      const files = using(command);
      expect(files, command).toContain("core/api.ts");
      expect(
        // `core/changes.ts` only names the commands that change the forge (the next sync).
        files.filter(
          (f) => f !== "core/api.ts" && f !== "core/changes.ts" && !f.startsWith("platform/demo/"),
        ),
        command,
      ).toEqual([]);
    }
  });

  it("creates and removes only from the dialogs, in their confirm handler", () => {
    expect(using("createRelease(")).toEqual(["core/api.ts", "views/dashboard/ReleaseDialogs.tsx"]);
    expect(using("cutRelease(")).toEqual(["core/api.ts", "views/dashboard/ReleaseDialogs.tsx"]);
    // The removal sheet only hands the confirmed request to the view, which runs it on the
    // release's row (#1512).
    expect(using("removeRelease(").sort()).toEqual([
      "core/api.ts",
      "views/dashboard/ReleaseView.tsx",
    ]);
    const view = readFileSync(join(src, "views/dashboard/ReleaseView.tsx"), "utf8");
    expect(view.match(/removeRelease\(/g)).toHaveLength(1);
    const runner = view.indexOf("const runRemoval = (");
    expect(runner).toBeGreaterThan(-1);
    expect(view.indexOf("removeRelease(")).toBeGreaterThan(runner);
    const runs = [...view.matchAll(/runRemoval\(/g)].map((m) => view.slice(m.index - 80, m.index));
    expect(runs).toEqual([expect.stringContaining("onConfirm={(request, preview) => {")]);
    for (const [file, call] of [
      ["views/dashboard/ReleaseDialogs.tsx", "createRelease("],
      ["views/dashboard/ReleaseDialogs.tsx", "cutRelease("],
      ["views/dashboard/ReleaseRemoveDialog.tsx", "onConfirm("],
    ] as const) {
      const text = readFileSync(join(src, file), "utf8");
      const at = [
        ...text.matchAll(
          new RegExp(call.replace("(", "\\(") + (call === "onConfirm(" ? "\\n" : "target"), "g"),
        ),
      ].map((m) => m.index);
      expect(at, `${file} ${call}`).toHaveLength(1);
      // The nearest function around the call is the dialog's `save`, run by its submit button.
      const before = text.slice(0, at[0]);
      const save = before.lastIndexOf("const save = () => {");
      expect(save, `${file} ${call}`).toBeGreaterThan(-1);
      expect(before.slice(save)).not.toMatch(/useEffect|=> \{\n\s*\}\)|^\}/m);
    }
  });

  it("leaves 'create the next release' off when a release is completed", () => {
    const text = readFileSync(join(src, "views/dashboard/ReleaseDialogs.tsx"), "utf8");
    expect(text).toContain("const [chosenNext, setChosenNext] = useState(false);");
    expect(text).toContain("const startNext = later === null && chosenNext;");
  });
});

describe("removing a release in the browser demo", { timeout: 20_000 }, () => {
  const call = (name: string, args: Record<string, unknown> = {}): unknown => {
    const handler = releaseHandlers[name];
    if (handler === undefined) throw new Error(name);
    return handler(args);
  };
  const first = () => {
    const repo = (call("release_status") as ReleaseReport).repos[0];
    if (repo === undefined) throw new Error("no repo");
    return repo;
  };
  const args = () => ({ account: first().account_id, repo: first().full_name });

  it("previews without writing", () => {
    const before = JSON.stringify(first().release);
    const later = first().release.releases?.find((r) => r.title === "v1.5.0");
    if (later === undefined) throw new Error("no later release");
    const preview = call("release_remove_preview", {
      ...args(),
      milestone: later.id,
    }) as ReleaseRemovePreview;
    expect(preview.title).toBe("v1.5.0");
    expect(preview.next).toBe(false);
    expect(preview.open.length).toBeGreaterThan(0);
    expect(preview.next_after).toBe("v1.4.0");
    expect(preview.refusal).toBeNull();
    expect(JSON.stringify(first().release)).toBe(before);
  });

  it("refuses an unknown release", () => {
    const removal = call("release_remove", {
      ...args(),
      request: { milestone: 999, mode: "delete", open_to: { kind: "next" } },
    }) as ReleaseRemoval;
    expect(removal).toEqual({ outcome: "refused", refusal: { reason: "not_found" } });
  });

  it("moves the open issues into the next release and drops the release", () => {
    const later = first().release.releases?.find((r) => r.title === "v1.5.0");
    if (later === undefined) throw new Error("no later release");
    const open = later.items.map((i) => i.number);
    const removal = call("release_remove", {
      ...args(),
      request: {
        milestone: later.id,
        mode: "delete",
        open_to: { kind: "next" },
        unlink_closed: false,
        delete_tag: false,
      },
    }) as ReleaseRemoval;
    expect(removal.outcome).toBe("done");
    const releases = first().release.releases ?? [];
    expect(releases.map((r) => r.title)).toEqual(["v1.4.0"]);
    const next = releases[0]?.items.map((i) => i.number) ?? [];
    for (const n of open) expect(next).toContain(n);
  });
});

describe("the note after removing", () => {
  beforeAll(() => {
    setLanguage("en");
  });
  const done = (extra: Partial<Extract<ReleaseRemoval, { outcome: "done" }>> = {}) => ({
    outcome: "done" as const,
    title: "v1.0.0",
    mode: "delete" as const,
    moved: [1],
    unlinked: [],
    tag_deleted: null,
    tag_failed: null,
    ...extra,
  });

  it("says what happened, and a tag the forge kept", () => {
    expect(removalNote(done({ moved: [] }))).toBe("v1.0.0 removed.");
    expect(removalNote(done({ mode: "close", moved_to: "v0.1.0" }))).toBe(
      "v1.0.0 closed · 1 issue moved to v0.1.0.",
    );
    expect(removalNote(done())).toBe("v1.0.0 removed · 1 issue taken out of the release.");
    expect(removalNote(done({ moved: [], tag_failed: "v1.0.0" }))).toBe(
      "v1.0.0 removed. The tag v1.0.0 could not be deleted; delete it on the forge.",
    );
  });
});
