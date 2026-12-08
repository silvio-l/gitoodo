import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { UnknownHostLabel } from "../../core/hostsApi";
import { setLanguage } from "../../i18n";
import { discardDrafts, keepDraft, unsavedDrafts } from "../../state/drafts";
import { LocalHostRow, UnknownLabels } from "./LocalHostParts";

const LABELS: readonly UnknownHostLabel[] = [
  { label: "host:studio", host: "studio", count: 3, repos: ["o/app", "o/site"] },
  { label: "host:win", host: "win", count: 1, repos: ["o/app"] },
];

const noop = () => undefined;

function warning(props: Partial<Parameters<typeof UnknownLabels>[0]> = {}): string {
  return renderToStaticMarkup(
    createElement(UnknownLabels, {
      labels: LABELS,
      canAddSatellite: true,
      confirming: null,
      busy: null,
      problem: null,
      onAdd: noop,
      onLocal: noop,
      onAskRemove: noop,
      onCancelRemove: noop,
      onRemove: noop,
      ...props,
    }),
  );
}

/** Text of the element with `data-testid="<testId>"` (no nested elements). */
function textOf(html: string, testId: string): string | undefined {
  return new RegExp(`data-testid="${testId}"[^>]*>([^<]*)<`).exec(html)?.[1];
}

describe("Settings › Hosts: unknown host labels (#750)", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("lists every unknown label with its count, repos and the three ways out", () => {
    const html = warning();
    expect(html).toContain('data-testid="settings-hosts-labels"');
    expect(textOf(html, "settings-hosts-labels-studio-label")).toBe("host:studio");
    expect(textOf(html, "settings-hosts-labels-studio-count")).toBe("Open issues: 3");
    expect(textOf(html, "settings-hosts-labels-win-count")).toBe("Open issues: 1");
    expect(html).toContain("in o/app, o/site");
    for (const host of ["studio", "win"]) {
      for (const action of ["add", "local", "remove"]) {
        expect(html, `${host}-${action}`).toContain(
          `data-testid="settings-hosts-labels-${host}-${action}"`,
        );
      }
    }
  });

  it("shows nothing without unknown labels", () => {
    expect(warning({ labels: [] })).toBe("");
  });

  it("offers no satellite where satellites cannot run (store build)", () => {
    const html = warning({ canAddSatellite: false });
    expect(html).not.toContain("settings-hosts-labels-studio-add");
    expect(html).toContain("settings-hosts-labels-studio-local");
    expect(html).toContain("settings-hosts-labels-studio-remove");
  });

  it("asks before removing and names the label and the number of issues", () => {
    const html = warning({ confirming: "host:studio" });
    expect(html).toContain('data-testid="settings-hosts-labels-studio-confirm"');
    expect(html).toContain("Remove “host:studio” from every open issue");
    expect(html).toContain("Issues affected: 3.");
    expect(html).not.toContain('data-testid="settings-hosts-labels-studio-remove"');
    // The other label keeps its actions, disabled only while something is in flight.
    expect(html).toContain('data-testid="settings-hosts-labels-win-remove"');
  });

  it("disables every action while one label is being changed", () => {
    const html = warning({ busy: "host:win" });
    const tag = /<button[^>]*data-testid="settings-hosts-labels-studio-local"[^>]*>/.exec(html);
    expect(tag?.[0]).toContain("disabled");
  });

  it("is localised", () => {
    setLanguage("de");
    expect(textOf(warning(), "settings-hosts-labels-studio-count")).toBe("Offene Issues: 3");
  });
});

describe("Settings › Hosts: this machine (#750)", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("shows the name by system with local among its names and a rename button", () => {
    const html = renderToStaticMarkup(
      createElement(LocalHostRow, {
        local: {
          name: "studio",
          aliases: ["mac"],
          os: "macos",
          max_workers: null,
          auto_workers: 4,
          desktop_use: { mode: "when_idle", idle_seconds: 120 },
        },
        busy: false,
        problem: null,
        coresPerWorker: 2,
        onRename: () => Promise.resolve(true),
        onRemoveAlias: noop,
        onMaxWorkers: noop,
      }),
    );
    expect(html).toContain("This machine: <strong>studio</strong>");
    expect(html).toContain("Other names: mac, local");
    expect(html).toContain('data-testid="settings-hosts-local-rename"');
    expect(html).toContain('data-testid="settings-hosts-local-alias-mac-remove"');
    expect(html).toContain("“host:studio” or “host:local”");
    // "Workers at once" (#967): automatic with its value, then the smaller numbers.
    expect(html).toContain('data-testid="settings-hosts-local-max-workers-select"');
    expect(html).toContain("Workers at once");
    expect(html).toContain('<option value="" selected="">Automatic (4)</option>');
    expect(html).toContain('<option value="3">3</option>');
    expect(html).not.toContain('<option value="4">');
    expect(html).toContain("one worker per 2 CPU cores");
  });

  it("shows a set maximum as chosen (#967)", () => {
    const html = renderToStaticMarkup(
      createElement(LocalHostRow, {
        local: {
          name: "studio",
          aliases: [],
          os: "macos",
          max_workers: 2,
          auto_workers: 4,
          desktop_use: { mode: "off" },
        },
        busy: false,
        problem: null,
        coresPerWorker: 2,
        onRename: () => Promise.resolve(true),
        onRemoveAlias: noop,
        onMaxWorkers: noop,
      }),
    );
    expect(html).toContain('<option value="2" selected="">2</option>');
  });

  it("offers desktop tests only where Agent Desktop can run (#995)", () => {
    const row = (desktopTests: boolean) =>
      renderToStaticMarkup(
        createElement(LocalHostRow, {
          local: {
            name: "studio",
            aliases: [],
            os: "macos",
            max_workers: null,
            auto_workers: 1,
            desktop_use: { mode: "when_idle", idle_seconds: 300 },
          },
          busy: false,
          problem: null,
          coresPerWorker: 2,
          onRename: () => Promise.resolve(true),
          onRemoveAlias: noop,
          onMaxWorkers: noop,
          desktopTests,
          onDesktopUse: noop,
        }),
      );
    const html = row(true);
    expect(html).toContain("Desktop tests");
    expect(html).toContain('<option value="off">Not allowed</option>');
    expect(html).toContain(
      '<option value="300" selected="">When nobody worked there for 5 min</option>',
    );
    expect(html).toContain('<option value="always">Any time</option>');
    expect(row(false)).not.toContain("desktop-use");
  });

  it("names a refused name with its title", () => {
    const html = renderToStaticMarkup(
      createElement(LocalHostRow, {
        local: {
          name: "box",
          aliases: [],
          os: "windows",
          max_workers: null,
          auto_workers: 1,
          desktop_use: { mode: "always" },
        },
        busy: false,
        problem: { reason: "duplicate", message: "host ubu already exists" },
        coresPerWorker: 2,
        onRename: () => Promise.resolve(false),
        onRemoveAlias: noop,
        onMaxWorkers: noop,
      }),
    );
    expect(html).toContain("This machine: <strong>box</strong>");
    expect(html).toContain("A machine with this name already exists");
    // One worker automatically: nothing to lower, no field (#967).
    expect(html).not.toContain("max-workers");
  });

  it("keeps its controls focusable while busy (#1336)", () => {
    const html = renderToStaticMarkup(
      createElement(LocalHostRow, {
        local: {
          name: "studio",
          aliases: ["mac"],
          os: "macos",
          max_workers: null,
          auto_workers: 4,
          desktop_use: { mode: "off" },
        },
        busy: true,
        problem: null,
        coresPerWorker: 2,
        desktopTests: true,
        onDesktopUse: noop,
        onRename: () => Promise.resolve(true),
        onRemoveAlias: noop,
        onMaxWorkers: noop,
      }),
    );
    // `disabled` would drop the focus to the page, where Escape closes the settings.
    for (const id of [
      "settings-hosts-local-rename",
      "settings-hosts-local-alias-mac-remove",
      "settings-hosts-local-max-workers-select",
      "settings-hosts-local-desktop-use-select",
    ]) {
      const tag = new RegExp(`<[^>]*data-testid="${id}"[^>]*>`).exec(html)?.[0] ?? "";
      expect(tag, id).toContain('aria-disabled="true"');
      expect(tag, id).not.toMatch(/\sdisabled=/);
    }
  });

  describe("the rename draft (#1386)", () => {
    afterEach(() => {
      discardDrafts();
    });

    const row = () =>
      renderToStaticMarkup(
        createElement(LocalHostRow, {
          local: {
            name: "studio",
            aliases: [],
            os: "macos",
            max_workers: null,
            auto_workers: 4,
            desktop_use: { mode: "when_idle", idle_seconds: 120 },
          },
          busy: false,
          problem: null,
          coresPerWorker: 2,
          onRename: () => Promise.resolve(true),
          onRemoveAlias: noop,
          onMaxWorkers: noop,
        }),
      );

    it("a typed name outlives the row: coming back finds the form open with it", () => {
      // What the open form keeps while the page is left (the row unmounts).
      keepDraft("settings-hosts-local-rename", "atelier", (name: string) =>
        name === "studio" ? null : "This machine’s name",
      );
      const html = row();
      expect(html).toContain('data-testid="settings-hosts-local-form"');
      expect(html).toContain('value="atelier"');
      expect(html).not.toContain('data-testid="settings-hosts-local-rename"');
      expect(unsavedDrafts()).toEqual(["This machine’s name"]);
    });

    it("without a draft the form stays closed", () => {
      const html = row();
      expect(html).not.toContain('data-testid="settings-hosts-local-form"');
      expect(unsavedDrafts()).toEqual([]);
    });
  });
});
