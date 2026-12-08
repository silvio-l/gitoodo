// Editing a worker machine's name and SSH target (#2551): what a save changes, the order of the
// calls, cancelling, failures, the form and its texts in every language.

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AliasLabel, HostEntry, HostState, LocalHost } from "../../core/hostsApi";
import { LANGS } from "../../i18n/define";
import { setLanguage, t } from "../../i18n";
import { AliasLabelNote, HostEditForm } from "./HostEdit";
import {
  editFieldsOf,
  editPlan,
  portOf,
  renameKey,
  runEdit,
  takenFor,
  targetProblem,
  type EditCalls,
} from "./hostEditModel";
import { errorTitle } from "./hosts";

const HOST: HostEntry = {
  name: "alt",
  ssh: "me@alt.local",
  port: 2222,
  aliases: ["older"],
  max_workers: 3,
  agents_off: ["codex"],
  checked: null,
  desktop: null,
  desktop_use: { mode: "off" },
};
const OTHER: HostEntry = { ...HOST, name: "pc", ssh: "me@pc", port: null, aliases: ["box"] };
const LOCAL: LocalHost = {
  name: "studio",
  aliases: ["mac-old"],
  os: "macos",
  max_workers: null,
  auto_workers: 4,
  desktop_use: { mode: "off" },
};
const ONLINE: HostState = {
  state: "online",
  version: "1.0.0",
  os: "macos",
  cores: 8,
  free_memory_mb: 1024,
  workers: 1,
};

function calls(fail: { target?: Error; rename?: Error } = {}) {
  const log: string[] = [];
  const api: EditCalls = {
    target: vi.fn((name: string, ssh: string, port: number | null) => {
      log.push(`target ${name} ${ssh} ${String(port)}`);
      return fail.target === undefined ? Promise.resolve(ONLINE) : Promise.reject(fail.target);
    }),
    rename: vi.fn((name: string, next: string) => {
      log.push(`rename ${name} ${next}`);
      return fail.rename === undefined ? Promise.resolve(next) : Promise.reject(fail.rename);
    }),
  };
  return { api, log };
}

afterEach(() => {
  setLanguage("en");
});

describe("Settings › Hosts: what an edit changes (#2551)", () => {
  it("renames without touching the target", () => {
    expect(editPlan(HOST, { ...editFieldsOf(HOST), name: " Air " })).toEqual({
      name: "air",
      target: null,
    });
  });

  it("changes the target without renaming", () => {
    expect(editPlan(HOST, { name: "alt", ssh: " me@air.local ", port: "" })).toEqual({
      name: null,
      target: { ssh: "me@air.local", port: null },
    });
    expect(editPlan(HOST, { name: "alt", ssh: "me@alt.local", port: "22" })).toEqual({
      name: null,
      target: { ssh: "me@alt.local", port: 22 },
    });
  });

  it("changes nothing when the fields are as stored (the form just closes)", () => {
    expect(editPlan(HOST, editFieldsOf(HOST))).toEqual({ name: null, target: null });
  });

  it("refuses an invalid target or port before anything is sent", () => {
    expect(targetProblem("")).toBe("empty");
    expect(targetProblem("me@bo x")).toBe("spaces");
    expect(targetProblem("-oProxyCommand=x")).toBe("dash");
    expect(targetProblem("me:pw@box")).toBe("password");
    expect(targetProblem("x".repeat(256))).toBe("too_long");
    expect(targetProblem("me@box")).toBeNull();
    expect(portOf("")).toBeNull();
    expect(portOf("0")).toBeUndefined();
    expect(portOf("70000")).toBeUndefined();
    expect(portOf("22a")).toBeUndefined();
    expect(editPlan(HOST, { ...editFieldsOf(HOST), port: "0" })).toBeNull();
    expect(editPlan(HOST, { ...editFieldsOf(HOST), ssh: " " })).toBeNull();
  });

  it("may not take another machine's name or former name, nor this machine's names", () => {
    const taken = takenFor(HOST, [HOST, OTHER], LOCAL);
    expect(taken.satellites).toEqual(["pc", "box"]);
    expect(taken.thisMachine).toEqual(["studio", "mac-old", "local"]);
    // Its own former name is fine: renaming back.
    expect(taken.satellites).not.toContain("older");
  });

  it("moves the page's state of a machine to its new name", () => {
    expect(renameKey({ alt: 1, pc: 2 }, "alt", "air")).toEqual({ air: 1, pc: 2 });
    const same = { pc: 2 };
    expect(renameKey(same, "alt", "air")).toBe(same);
  });
});

describe("Settings › Hosts: saving an edit (#2551)", () => {
  it("renames", async () => {
    const { api, log } = calls();
    const out = await runEdit("alt", { name: "air", target: null }, api);
    expect(out).toEqual({ ok: true, name: "air", renamed: true, state: null });
    expect(log).toEqual(["rename alt air"]);
  });

  it("changes the target and keeps the name", async () => {
    const { api, log } = calls();
    const out = await runEdit("alt", { name: null, target: { ssh: "me@air", port: null } }, api);
    expect(out).toEqual({ ok: true, name: "alt", renamed: false, state: ONLINE });
    expect(log).toEqual(["target alt me@air null"]);
  });

  it("saves the target first, then the name", async () => {
    const { api, log } = calls();
    await runEdit("alt", { name: "air", target: { ssh: "me@air", port: 22 } }, api);
    expect(log).toEqual(["target alt me@air 22", "rename alt air"]);
  });

  it("does not rename when the new target fails its check", async () => {
    const error = Object.assign(new Error("no route"), { kind: "host", reason: "unreachable" });
    const { api, log } = calls({ target: error });
    const out = await runEdit("alt", { name: "air", target: { ssh: "me@x", port: null } }, api);
    expect(out).toEqual({ ok: false, step: "target", error, state: null });
    expect(log).toEqual(["target alt me@x null"]);
  });

  it("reports a refused name and keeps a target saved before", async () => {
    const error = Object.assign(new Error("taken"), { kind: "host", reason: "duplicate" });
    const { api } = calls({ rename: error });
    const out = await runEdit("alt", { name: "pc", target: { ssh: "me@x", port: null } }, api);
    expect(out).toEqual({ ok: false, step: "rename", error, state: ONLINE });
  });

  it("names the new refusals in words", () => {
    expect(errorTitle("platform_name")).toBe("hosts.errPlatformName");
    expect(errorTitle("invalid_port")).toBe("hosts.errInvalidPort");
    expect(errorTitle("duplicate")).toBe("hosts.errDuplicate");
  });
});

function form(): string {
  return renderToStaticMarkup(
    createElement(HostEditForm, {
      host: HOST,
      hosts: [HOST, OTHER],
      local: LOCAL,
      testId: "settings-hosts-alt",
      onSave: () => Promise.resolve(null),
      onClose: () => undefined,
    }),
  );
}

describe("Settings › Hosts: the edit form (#2551)", () => {
  it("has a labelled field for the name, the target and the port, prefilled", () => {
    const html = form();
    expect(html).toContain('aria-label="Edit name and SSH target: “alt”"');
    for (const field of ["name", "ssh", "port"]) {
      const id = `settings-hosts-alt-edit-${field}-input`;
      expect(html, field).toContain(`<label class="wizard-label" for="${id}"`);
    }
    expect(html).toMatch(/data-testid="settings-hosts-alt-edit-ssh-input"/);
    expect(html).toContain('value="me@alt.local"');
    expect(html).toContain('value="2222"');
    expect(html).toContain("The SSH target stays.");
    expect(html).toContain("The name stays.");
  });

  it("can be cancelled and saved", () => {
    const html = form();
    expect(html).toContain('data-testid="settings-hosts-alt-edit-cancel"');
    expect(html).toContain('data-testid="settings-hosts-alt-edit-save"');
    expect(html).toContain('type="submit"');
  });
});

const ALIAS: AliasLabel = {
  label: "host:alt",
  alias: "alt",
  host: "air",
  count: 3,
  repos: ["o/app"],
};

function note(props: Partial<Parameters<typeof AliasLabelNote>[0]> = {}): string {
  return renderToStaticMarkup(
    createElement(AliasLabelNote, {
      alias: ALIAS,
      testId: "settings-hosts-air-alias-alt",
      busy: false,
      problem: null,
      onRelabel: () => undefined,
      ...props,
    }),
  );
}

describe("Settings › Hosts: issues with a former name (#2551)", () => {
  it("says they keep running here and offers to change their labels", () => {
    const html = note();
    expect(html).toContain("Open issues with “host:alt”: 3. They keep running on “air”.");
    expect(html).toContain("Change to “host:air”");
    expect(html).toContain('role="status"');
  });

  it("shows the change running and what failed", () => {
    expect(note({ busy: true })).toContain("Changing the labels");
    const failed = note({ problem: { reason: null, message: "o/app#1: forbidden" } });
    expect(failed).toContain('data-testid="settings-hosts-air-alias-alt-problem"');
  });
});

describe("Settings › Hosts: edit texts in every language (#2551)", () => {
  const KEYS = [
    "hosts.edit",
    "hosts.editName",
    "hosts.editTarget",
    "hosts.editTargetHint",
    "hosts.editNameHint",
    "hosts.editPortInvalid",
    "hosts.aliasRelabelling",
    "hosts.errPlatformName",
    "hosts.errInvalidPort",
  ] as const;

  it.each(LANGS)("%s has every text, with its variables filled", (lang) => {
    setLanguage(lang);
    for (const key of KEYS) {
      const text = t(key);
      expect(text, key).not.toBe(key);
      expect(text, key).not.toBe("");
    }
    const renamed = t("hosts.editRenamed", { from: "alt", name: "air" });
    expect(renamed).toContain("alt");
    expect(renamed).toContain("air");
    const inUse = t("hosts.aliasInUse", { count: 3, label: "host:alt", name: "air" });
    for (const part of ["3", "host:alt", "air"]) expect(inUse).toContain(part);
    expect(t("hosts.aliasRelabel", { label: "host:air" })).toContain("host:air");
    expect(t("hosts.editLabel", { name: "alt" })).toContain("alt");
    expect(t("hosts.editChecking", { target: "me@air" })).toContain("me@air");
    expect(t("hosts.editTargetSaved", { name: "air" })).toContain("air");
    expect(t("hosts.aliasRelabelled", { count: 2, label: "host:air" })).toContain("host:air");
    if (lang !== "en") {
      setLanguage("en");
      const english = t("hosts.editNameHint");
      setLanguage(lang);
      expect(t("hosts.editNameHint")).not.toBe(english);
    }
  });
});
