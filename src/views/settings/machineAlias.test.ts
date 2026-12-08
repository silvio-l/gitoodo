import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import type { Suggestion } from "../../core/hostsApi";
import { setLanguage, t } from "../../i18n";
import { configAlias, keyTestView } from "./machineForm";
import { isAddedMachine, MachineSuggestions, targetOf, type Discovery } from "./MachineSuggestions";

/** `Host pc840` of the reported case, as discovery lists it (merged with known_hosts). */
const PC840: Suggestion = {
  name: "pc840",
  label: "pc840",
  host: "pc840",
  address: "pc-840g8.local",
  port: 22,
  user: "alex",
  identity_file: "~/.ssh/id_ed25519_pc840",
  sources: ["ssh_config", "known_hosts"],
  connected_before: true,
};

const PLAIN: Suggestion = {
  ...PC840,
  name: "box",
  label: "box.lan",
  host: "box.lan",
  address: "box.lan",
  user: null,
  identity_file: null,
  sources: ["known_hosts"],
};

beforeEach(() => {
  setLanguage("de");
});

describe("ssh config aliases (#750)", () => {
  it("prefers the alias for its address with the same user and port", () => {
    expect(configAlias([PC840], "pc-840g8.local", 22, "alex")).toEqual({
      alias: "pc840",
      target: "alex@pc-840g8.local",
    });
    expect(configAlias([PC840], " PC840 ", 22, "")?.alias).toBe("pc840");
  });

  it("leaves other users, ports and plain known_hosts entries alone", () => {
    expect(configAlias([PC840], "pc-840g8.local", 22, "root")).toBeNull();
    expect(configAlias([PC840], "pc-840g8.local", 2222, "alex")).toBeNull();
    expect(configAlias([PLAIN], "box.lan", 22, "")).toBeNull();
    expect(configAlias(null, "pc840", 22, "")).toBeNull();
  });

  it("shows where an alias points and counts a saved alias or address as added", () => {
    expect(targetOf(PC840)).toBe("alex@pc-840g8.local");
    expect(isAddedMachine(PC840, new Set(["pc840"]))).toBe(true);
    expect(isAddedMachine(PC840, new Set(["pc-840g8.local"]))).toBe(true);
    expect(isAddedMachine(PC840, new Set(["other"]))).toBe(false);
  });

  it("labels the chips precisely, with what each one means as a title", () => {
    const discovery: Discovery = {
      list: [PC840],
      problem: null,
      phase: "idle",
      progress: { done: 0, total: 0 },
      found: 0,
      search: () => undefined,
      cancel: () => undefined,
    };
    const html = renderToStaticMarkup(
      createElement(MachineSuggestions, {
        id: "a",
        discovery,
        hosts: [
          {
            name: "pc840",
            ssh: "pc840",
            max_workers: null,
            agents_off: [],
            checked: null,
            desktop: null,
            desktop_use: { mode: "when_idle", idle_seconds: 120 },
          },
        ],
        disabled: false,
        onPick: () => undefined,
      }),
    );
    expect(html).toContain("Host-Schlüssel bekannt");
    expect(html).toContain("Schon Worker-Rechner");
    expect(html).toContain(`title="${t("hosts.connectedBeforeHint")}"`);
    expect(html).not.toContain("Schon verbunden");
    expect(html.match(/data-testid="a-suggest-pc840-22"/g)).toHaveLength(1);
  });
});

describe("key test (#750)", () => {
  it("preselects the key when it works and the password when it is refused", () => {
    expect(keyTestView("works").method).toBe("key");
    expect(keyTestView("denied").method).toBe("password");
    for (const r of ["unreachable", "timeout", "host_key_changed"] as const) {
      expect(keyTestView(r)).toMatchObject({ method: null, problem: true });
    }
  });

  it("names every result in every language", () => {
    for (const lang of ["de", "en", "es", "ar", "hi", "zh-Hans"] as const) {
      setLanguage(lang);
      expect(t(keyTestView("works").text)).not.toBe("hosts.keyWorks");
      expect(t(keyTestView("timeout").text, { seconds: 5 })).toContain("5");
    }
  });
});
