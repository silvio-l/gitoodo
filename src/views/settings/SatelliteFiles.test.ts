import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { FilesHostStatus, FilesList, FilesSuggestion } from "../../core/hostsApi";
import { SatelliteFilesView } from "./SatelliteFiles";
import {
  MAX_FILES_ENTRIES,
  addTyped,
  attention,
  machineSummary,
  normalizePath,
  openSuggestions,
  removePath,
  withoutDismissed,
} from "./satelliteFilesModel";

const limits = { entries: 64, file: 1_048_576, files: 500, total: 16_777_216 };

const list: FilesList = {
  entries: [
    {
      path: "~/.config/tool",
      kind: "folder",
      files: 2,
      size: 2048,
      link: false,
      links: 1,
      skipped: [{ rel: ".config/tool/big.bin", reason: "too_large" }],
    },
    { path: "~/notes.md", kind: "file", files: 1, size: 10, link: true, links: 0 },
    { path: "~/gone.txt", kind: "missing", files: 0, size: 0, link: false, links: 0 },
  ],
  limits,
};

const NOW = 1_800_000_000_000;

function render(
  patch: Partial<{
    list: FilesList | null;
    statuses: Record<string, FilesHostStatus>;
    suggestions: readonly FilesSuggestion[];
    error: string | null;
    dismissFailed: { host: string; text: string } | null;
  }> = {},
): string {
  const shown = patch.list === undefined ? list : patch.list;
  return renderToStaticMarkup(
    createElement(SatelliteFilesView, {
      list: shown === null ? { phase: "loading" } : { phase: "ready", value: shown },
      statuses: patch.statuses,
      suggest:
        patch.suggestions === undefined
          ? { phase: "closed" }
          : { phase: "ready", list: patch.suggestions },
      typed: "",
      error: patch.error ?? null,
      notice: null,
      busy: false,
      now: NOW,
      onTyped: () => undefined,
      onSave: () => undefined,
      onProblem: () => undefined,
      onSuggest: () => undefined,
      dismissFailed: patch.dismissFailed ?? null,
    }),
  );
}

describe("the list of files for worker machines", () => {
  it("starts empty and says so", () => {
    const html = render({ list: { entries: [], limits } });
    expect(html).toContain('data-testid="settings-hosts-files-none"');
    expect(html).toContain("No files chosen.");
    expect(html).not.toContain("settings-hosts-files-item");
  });

  it("shows each path with its kind, size, links and what stays here", () => {
    const html = render();
    expect(html).toContain("~/.config/tool");
    expect(html).toContain("Folder · 2 files ·");
    expect(html).toContain("1 link inside: the content of its target goes along");
    expect(html).toContain("1 file stays here");
    expect(html).toContain("Too large");
    expect(html).toContain("Link: the content of its target goes along");
    expect(html).toContain("Not on this computer");
    expect(html).toContain('aria-label="Remove: ~/notes.md"');
    expect(html).toContain("Up to 500 files");
  });

  it("offers suggestions only for paths the list does not cover, each with its own Add", () => {
    const html = render({
      suggestions: [
        { path: "~/.config/tool/api.env", folder: false, from: ["~/.claude/CLAUDE.md"] },
        { path: "~/.config/deploy.toml", folder: false, from: ["~/.agents/skills/x/SKILL.md"] },
      ],
    });
    expect(html).not.toContain("~/.config/tool/api.env");
    expect(html).toContain("~/.config/deploy.toml");
    expect(html).toContain("Named in ~/.agents/skills/x/SKILL.md");
    expect(html).toContain('aria-label="Add: ~/.config/deploy.toml"');
  });

  it("names the machine's last check, its counts and the files that need a look", () => {
    const html = render({
      statuses: {
        ubu: {
          on: true,
          at: NOW / 1000 - 120,
          files: [
            { rel: ".config/tool/a.env", state: "synced" },
            { rel: ".config/tool/b.env", state: "conflict", reason: "own_file" },
            { rel: "notes.md", state: "failed", reason: "transfer" },
          ],
          kept: ["old.env"],
        },
        hpbox: { on: false },
      },
    });
    expect(html).toContain("Checked 2 min ago");
    expect(html).toContain("Synced: 1");
    expect(html).toContain("Conflict: 1");
    expect(html).toContain("Failed: 1");
    expect(html).toContain(
      "Conflict · The machine has a file of its own there; Gitoodo doesn&#x27;t overwrite it",
    );
    expect(html).toContain("left in place: ~/old.env");
    expect(html).toContain('data-testid="settings-hosts-files-machine-ubu-kept-dismiss"');
    expect(html).toContain('aria-label="Dismiss the note for ubu"');
    expect(html).not.toContain("settings-hosts-files-machine-hpbox-kept");
    expect(html).toContain("Doesn&#x27;t take your setup along; gets no files.");
    expect(html.indexOf("settings-hosts-files-machine-hpbox")).toBeLessThan(
      html.indexOf("settings-hosts-files-machine-ubu"),
    );
  });

  it("shows the limits in the binary units the code sets them in", () => {
    const html = render();
    expect(html).toContain("each up to 1\u00a0MiB, 16\u00a0MiB in all");
    expect(html).not.toContain("17");
    expect(html).toContain("Folder · 2 files · 2\u00a0KiB");
  });

  it("names a failed dismissal at its machine", () => {
    const html = render({
      statuses: { ubu: { on: true, at: NOW / 1000, kept: ["old.env"] } },
      dismissFailed: { host: "ubu", text: "The note couldn't be dismissed: no dispatcher runs" },
    });
    expect(html).toContain('data-testid="settings-hosts-files-machine-ubu-dismiss-failed"');
  });

  it("shows a typed path's problem as an alert", () => {
    const html = render({ error: "SSH files never leave this computer." });
    expect(html).toContain('role="alert"');
    expect(html).toContain('aria-invalid="true"');
  });
});

describe("the files model", () => {
  it("keeps paths below the home folder in one form", () => {
    expect(normalizePath(" ~/.config/tool/ ")).toBe("~/.config/tool");
    expect(normalizePath("$HOME/notes\\a.md")).toBe("~/notes/a.md");
    expect(normalizePath("/etc/hosts")).toEqual({ kind: "home" });
    expect(normalizePath("~/")).toEqual({ kind: "unusable" });
    expect(normalizePath("~/a/../b")).toEqual({ kind: "unusable" });
    expect(normalizePath("~/.SSH/config")).toEqual({ kind: "ssh" });
  });

  it("adds a path once and within the limit, and removes it again", () => {
    const one = addTyped([], "~/a");
    expect(one).toEqual({ list: ["~/a"] });
    expect(addTyped(["~/a"], "~/a/")).toEqual({ problem: { kind: "twice" } });
    const full = Array.from({ length: MAX_FILES_ENTRIES }, (_, i) => `~/f${String(i)}`);
    expect(addTyped(full, "~/more")).toEqual({ problem: { kind: "many" } });
    expect(removePath(["~/a", "~/b"], "~/a")).toEqual(["~/b"]);
  });

  it("leaves out suggestions inside a chosen folder", () => {
    const found = openSuggestions(
      ["~/.config"],
      [
        { path: "~/.config/x", folder: false, from: [] },
        { path: "~/.configx", folder: false, from: [] },
      ],
    );
    expect(found.map((s) => s.path)).toEqual(["~/.configx"]);
  });

  it("sums a machine up and lists conflicts first", () => {
    expect(machineSummary({ on: false })).toEqual({ kind: "off" });
    expect(machineSummary({ on: true })).toEqual({ kind: "waiting" });
    expect(machineSummary({ on: true, at: 5, error: "x" })).toEqual({ kind: "error", at: 5 });
    const status: FilesHostStatus = {
      on: true,
      at: 5,
      files: [
        { rel: "b", state: "pending" },
        { rel: "a", state: "synced" },
        { rel: "c", state: "conflict", reason: "changed_there" },
      ],
    };
    expect(machineSummary(status)).toEqual({
      kind: "checked",
      at: 5,
      counts: { synced: 1, pending: 1, failed: 0, conflict: 1 },
    });
    expect(attention(status).map((f) => f.rel)).toEqual(["c", "b"]);
  });

  it("leaves out the dismissed copies until the status drops them", () => {
    const statuses: Record<string, FilesHostStatus> = {
      ubu: { on: true, kept: ["a.env", "b.env"] },
      mini: { on: true, kept: ["a.env"] },
    };
    const shown = withoutDismissed(statuses, { ubu: ["a.env"] });
    expect(shown?.["ubu"]?.kept).toEqual(["b.env"]);
    expect(shown?.["mini"]?.kept).toEqual(["a.env"]);
    expect(withoutDismissed(undefined, { ubu: ["a.env"] })).toBeUndefined();
  });
});
