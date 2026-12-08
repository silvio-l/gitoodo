// Keyboard path of the "Add remote machine" assistant (#1340): the fields come before the
// suggestions, and the suggestion list is one Tab stop however many machines `~/.ssh` knows.

import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import type { Suggestion } from "../../core/hostsApi";
import { setLanguage } from "../../i18n";
import { MachineSuggestions, movedOption, type Discovery } from "./MachineSuggestions";
import { RemoteAssistant } from "./RemoteAssistant";

function machine(n: number): Suggestion {
  return {
    name: `box${String(n)}`,
    label: `box${String(n)}`,
    host: `box${String(n)}.lan`,
    address: `box${String(n)}.lan`,
    port: 22,
    user: null,
    identity_file: null,
    sources: ["known_hosts"],
    connected_before: true,
  };
}

function suggestions(count: number, disabled = false): string {
  const discovery: Discovery = {
    list: Array.from({ length: count }, (_, i) => machine(i)),
    problem: null,
    phase: "idle",
    progress: { done: 0, total: 0 },
    found: 0,
    search: () => undefined,
    cancel: () => undefined,
  };
  return renderToStaticMarkup(
    createElement(MachineSuggestions, {
      id: "a",
      discovery,
      hosts: [],
      disabled,
      onPick: () => undefined,
    }),
  );
}

beforeEach(() => {
  setLanguage("de");
});

describe("suggestion list (#1340)", () => {
  it("is one listbox with a single Tab stop for 65 machines", () => {
    const html = suggestions(65);
    const list = html.slice(html.indexOf('role="listbox"'));
    expect(html.match(/role="listbox"/g)).toHaveLength(1);
    expect(html.match(/role="option"/g)).toHaveLength(65);
    expect(list).not.toContain("<button");
    expect(list.match(/tabindex="0"/g)).toHaveLength(1);
    expect(list.match(/tabindex="-1"/g)).toHaveLength(64);
    expect(html).toMatch(/role="listbox" aria-labelledby="a-suggest-title"/);
  });

  it("marks the options unavailable while the machine is looked up", () => {
    const html = suggestions(3, true);
    expect(html).toMatch(/role="listbox"[^>]*aria-disabled="true"/);
    expect(html.match(/role="option"[^>]*aria-disabled="true"/g)).toHaveLength(3);
  });

  it("moves with the arrow keys and stops at the ends", () => {
    expect(movedOption("ArrowDown", 0, 65)).toBe(1);
    expect(movedOption("ArrowDown", 64, 65)).toBe(64);
    expect(movedOption("ArrowUp", 0, 65)).toBe(0);
    expect(movedOption("ArrowUp", 10, 65)).toBe(9);
    expect(movedOption("Home", 30, 65)).toBe(0);
    expect(movedOption("End", 3, 65)).toBe(64);
    expect(movedOption("Tab", 3, 65)).toBeNull();
    expect(movedOption("ArrowDown", 0, 0)).toBeNull();
  });
});

describe("assistant tab order (#1340)", () => {
  it("puts the address and name fields before the suggestions", () => {
    const html = renderToStaticMarkup(
      createElement(RemoteAssistant, {
        hosts: [],
        onAdded: () => undefined,
        titled: false,
        coresPerWorker: 4,
      }),
    );
    const at = (marker: string) => {
      const index = html.indexOf(marker);
      expect(index, marker).toBeGreaterThan(-1);
      return index;
    };
    const host = at('data-testid="settings-hosts-add-host-input"');
    const name = at('data-testid="settings-hosts-add-name-input"');
    const user = at('data-testid="settings-hosts-add-user-input"');
    const suggest = at('data-testid="settings-hosts-add-suggest"');
    const search = at('data-testid="settings-hosts-add-search"');
    const next = at('data-testid="settings-hosts-add-scan"');
    expect(host).toBeLessThan(name);
    expect(name).toBeLessThan(user);
    expect(user).toBeLessThan(suggest);
    expect(suggest).toBeLessThan(search);
    expect(search).toBeLessThan(next);
  });
});
