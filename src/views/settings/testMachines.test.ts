import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import { isTestMachine } from "../../core/hostsApi";
import { LOCALES, setLanguage, t, type Lang } from "../../i18n";
import { repoBlockade } from "../../state/repoBlockade";
import { RoleField } from "./HostParts";
import { RemoteAssistant } from "./RemoteAssistant";

const noop = () => undefined;

describe("test machines: a worker machine role that never runs AI", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("treats only the role `test` as a test machine; older entries are worker machines", () => {
    expect(isTestMachine({ role: "test" })).toBe(true);
    expect(isTestMachine({ role: "worker" })).toBe(false);
    expect(isTestMachine({})).toBe(false);
  });

  it("asks first what a new machine is for, worker machine preselected", () => {
    const html = renderToStaticMarkup(
      createElement(RemoteAssistant, { hosts: [], onAdded: noop, coresPerWorker: 4 }),
    );
    const role = html.indexOf('data-testid="settings-hosts-add-role"');
    expect(role).toBeGreaterThan(-1);
    // The choice comes before the address of the machine.
    expect(role).toBeLessThan(html.indexOf('data-testid="settings-hosts-add-host"'));
    expect(html).toContain("Worker machine (AI agents work here)");
    expect(html).toContain("Test machine (tests only, never AI)");
    expect(html).toMatch(
      /data-testid="settings-hosts-add-role-worker-input"[^>]*checked|checked=""[^>]*data-testid="settings-hosts-add-role-worker-input"/,
    );
    // Its own radio group, apart from the sign-in method of a later step.
    expect(html).toContain('name="settings-hosts-add-role"');
  });

  it("offers both roles on a machine with the explanation as hint", () => {
    const html = renderToStaticMarkup(
      createElement(RoleField, {
        testId: "row-role",
        name: "lab1",
        value: "test",
        disabled: false,
        onChange: noop,
      }),
    );
    expect(html).toContain('value="worker"');
    expect(html).toContain('value="test"');
    expect(html).toContain("no AI agent ever starts on lab1");
  });

  it("words the role in every language", () => {
    const keys = [
      "hosts.roleChoiceTitle",
      "hosts.roleWorkerChoice",
      "hosts.roleWorkerChoiceHint",
      "hosts.roleTestChoice",
      "hosts.roleTestChoiceHint",
      "hosts.roleTestNote",
      "hosts.roleWorker",
      "hosts.roleTest",
      "hosts.testListTitle",
      "hosts.testListHint",
      "control.waitTestMachine",
      "blockade.testMachine",
    ] as const;
    const words = (lang: Lang) => {
      setLanguage(lang);
      return keys.map((key) => t(key, { name: "lab1", target: "lab1", count: 1 }));
    };
    const english = words("en");
    for (const lang of Object.keys(LOCALES) as Lang[]) {
      const texts = words(lang);
      texts.forEach((text, i) => {
        expect(text, `${lang} ${keys[i] ?? ""}`).not.toBe(keys[i]);
        // A translation of its own, not the English fallback.
        if (lang !== "en") expect(text, `${lang} ${keys[i] ?? ""}`).not.toBe(english[i]);
      });
      // Worker machine and test machine read differently everywhere.
      expect(t("hosts.roleWorker"), lang).not.toBe(t("hosts.roleTest"));
    }
  });

  it("blocks a repository whose issues all name a test machine, with the labels as fix", () => {
    const issues = [1, 2].map((number) => ({
      number,
      readiness: "ready" as const,
      labels: ["host:lab1"],
      host_wait: { since: 0, reason: "test_machine" as const, host: "lab1" },
    }));
    const blockade = repoBlockade(issues);
    expect(blockade).toMatchObject({ reason: "test_machine", count: 2, total: 2 });
    expect(blockade?.fix.kind).toBe("labels");
  });
});
