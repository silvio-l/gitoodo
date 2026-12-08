import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { ControlState } from "../core/types";
import { setLanguage } from "../i18n";
import { Header } from "../ui/Header";
import { chordsOf, matchShortcut } from "../ui/shortcuts";
import { HaltBanner } from "../views/shell/HaltBanner";
import { BulkActivateDialog } from "../views/shell/BulkActivateDialog";
import { BULK_CONFIRM_ABOVE, isHalted, maxWorkersOf, needsBulkConfirm, showsHalted } from "./halt";

const base: ControlState = { paused: false, held: [], vetoed: [] };

function header(halted: boolean): string {
  return renderToStaticMarkup(
    createElement(Header, {
      home: { label: "Home", onOpen: () => undefined },
      syncing: false,
      busy: false,
      syncLabel: "Sync",
      syncingLabel: "Syncing",
      settingsLabel: "Settings",
      detached: false,
      windowLabel: "Detach",
      onSync: () => undefined,
      onSettings: () => undefined,
      onToggleWindow: () => undefined,
      statusLabel: "Status",
      statusHint: null,
      onStatus: () => undefined,
      stop: {
        halted,
        label: halted ? "Fortsetzen" : "Alles anhalten",
        hint: "hint",
        disabled: false,
        onToggle: () => undefined,
      },
    }),
  );
}

describe("emergency stop model", () => {
  it("reads unknown as running and older cores as two workers", () => {
    expect(isHalted(null)).toBe(false);
    expect(isHalted(base)).toBe(false);
    expect(isHalted({ ...base, paused: true })).toBe(true);
    expect(maxWorkersOf(base)).toBe(2);
    expect(maxWorkersOf({ ...base, max_workers: 0 })).toBe(2);
    expect(maxWorkersOf({ ...base, max_workers: 5 })).toBe(5);
  });

  it("shows working repos as stopped only while halted", () => {
    expect(showsHalted("active", true)).toBe(true);
    expect(showsHalted("paused", true)).toBe(true);
    expect(showsHalted("observed", true)).toBe(false);
    expect(showsHalted("off", true)).toBe(false);
    expect(showsHalted("active", false)).toBe(false);
    expect(showsHalted(null, true)).toBe(false);
  });

  it("asks before more than a few repos are switched on at once", () => {
    expect(BULK_CONFIRM_ABOVE).toBe(3);
    expect(needsBulkConfirm(1)).toBe(false);
    expect(needsBulkConfirm(3)).toBe(false);
    expect(needsBulkConfirm(4)).toBe(true);
    expect(needsBulkConfirm(34)).toBe(true);
  });
});

describe("emergency stop toggle", () => {
  it("names its action in text and icon, not colour only", () => {
    const running = header(false);
    expect(running).toContain('data-testid="shell-halt"');
    expect(running).toContain("Alles anhalten");
    expect(running).toContain('data-halted="false"');
    expect(running).toContain('aria-keyshortcuts="Meta+Shift+H Control+Shift+H"');
    const halted = header(true);
    expect(halted).toContain("Fortsetzen");
    expect(halted).toContain("header__stop--halted");
    expect(halted).not.toBe(running.replace("Alles anhalten", "Fortsetzen"));
  });

  it("is reached with Cmd/Ctrl+Shift+H, also while typing", () => {
    expect(chordsOf("halt.toggle", true)).toHaveLength(1);
    const press = { key: "H", code: "KeyH", shiftKey: true, altKey: false, ctrlKey: false };
    expect(matchShortcut({ ...press, metaKey: true }, "shell", { mac: true, typing: true })).toBe(
      "halt.toggle",
    );
    expect(
      matchShortcut({ ...press, metaKey: false, ctrlKey: true }, "shell", {
        mac: false,
        typing: false,
      }),
    ).toBe("halt.toggle");
  });

  it("leaves the header without a stop outside orchestrator mode", () => {
    const html = renderToStaticMarkup(
      createElement(Header, {
        home: { label: "Home", onOpen: () => undefined },
        syncing: false,
        busy: false,
        syncLabel: "Sync",
        syncingLabel: "Syncing",
        settingsLabel: "Settings",
        detached: false,
        windowLabel: "Detach",
        onSync: () => undefined,
        onSettings: () => undefined,
        onToggleWindow: () => undefined,
        statusLabel: "Status",
        statusHint: null,
        onStatus: () => undefined,
      }),
    );
    expect(html).not.toContain("shell-halt");
  });
});

describe("halt banner", () => {
  it("says Gitoodo is stopped and offers to resume", () => {
    setLanguage("en");
    const html = renderToStaticMarkup(createElement(HaltBanner));
    expect(html).toContain('data-testid="shell-halt-banner"');
    expect(html).toContain("Gitoodo is stopped");
    expect(html).toContain('data-testid="shell-halt-banner-resume"');
    expect(html).toContain("Resume");
    // Resuming restores the repos; it never claims to switch everything on.
    expect(html).toContain("each repo as it was");
  });
});

describe("bulk activation confirmation", () => {
  it("names the count and the parallel worker limit", () => {
    setLanguage("en");
    const html = renderToStaticMarkup(
      createElement(BulkActivateDialog, {
        count: 34,
        maxWorkers: 2,
        onConfirm: () => undefined,
        onCancel: () => undefined,
      }),
    );
    expect(html).toContain("Switch on 34 repos?");
    expect(html).toContain("At most 2 workers");
    expect(html).toContain('data-testid="bulk-activate-confirm"');
    expect(html).toContain('data-testid="bulk-activate-cancel"');
  });
});
