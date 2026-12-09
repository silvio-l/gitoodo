import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, describe, expect, it } from "vitest";
import { setLanguage, t, tp } from "../../i18n";
import type { HostWaitSummary } from "../dashboard/control";
import { workerCount } from "../onboarding/WorkersSetup";
import { HostWaitHelp, hostWaitHeadline } from "./HostWaitHelp";
import { hostWaitStatusText } from "./hostWaitText";

const none: HostWaitSummary = {
  unknown: [],
  platforms: [],
  offline: 0,
  offlineMachines: [],
  offlineCauses: {},
  diskLow: 0,
  diskMachines: [],
  buildBudget: 0,
  buildMachines: [],
  osMismatch: 0,
  agentMissing: 0,
  loginExpired: 0,
  unexplained: 0,
  escalated: 0,
  escalatedCalm: 0,
};

const noop = () => undefined;

function render(summary: HostWaitSummary): string {
  return renderToStaticMarkup(
    createElement(HostWaitHelp, { summary, testId: "t", onOpenHosts: noop, onOpenStorage: noop }),
  );
}

describe("HostWaitHelp (#750)", () => {
  beforeEach(() => {
    setLanguage("de");
  });

  it("asks whether this machine is the one unknown name", () => {
    const html = render({ ...none, unknown: [{ host: "studio2", count: 98 }] });
    expect(html).toContain(
      "98 Issues sind für den Rechner „studio2“ markiert (Label host:studio2).",
    );
    expect(html).toContain("Diesen Rechner gibt es hier nicht.");
    expect(html).toContain(t("health.hostWaitAsk", { host: "studio2" }));
    expect(html).toContain('data-testid="t-alias-studio2"');
    expect(html).toContain(`aria-label="${t("health.hostWaitName", { host: "studio2" })}"`);
    expect(html).toContain("Labels anzeigen");
    expect(html).not.toContain("nennen");
    expect(html).not.toContain("Host");
  });

  it("groups several labels with their counts, one question each", () => {
    const html = render({
      ...none,
      unknown: [
        { host: "lab", count: 50 },
        { host: "studio", count: 39 },
        { host: "nas", count: 10 },
      ],
    });
    expect(html).toContain("99 Issues sind für Rechner markiert, die es hier nicht gibt:");
    expect(html).toContain("„lab“ (host:lab): 50");
    expect(html).toContain(t("health.hostWaitAsk", { host: "nas" }));
    expect(html).toContain('data-testid="t-group-studio"');
    expect(html).toContain('data-testid="t-alias-nas"');
  });

  it("names issues for a missing system in one calm line, never as a name for this machine", () => {
    const html = render({
      ...none,
      platforms: [
        { platform: "linux", count: 42 },
        { platform: "windows", count: 12 },
      ],
    });
    expect(html).toContain("42 Issues brauchen einen Linux-Rechner, 12 Issues brauchen einen");
    expect(html).toContain(t("health.hostWaitPlatformLine", { list: "" }).trim());
    expect(html).toContain('data-testid="t-add-machine"');
    expect(html).toContain("Rechner hinzufügen");
    expect(html).not.toContain("t-alias-");
    expect(html).not.toContain("Labels anzeigen");
    expect(html).not.toContain("Dieser Rechner heißt");
  });

  it("words every missing system in every language", () => {
    for (const lang of ["de", "en", "es", "hi", "zh-Hans", "ar"] as const) {
      setLanguage(lang);
      const line = hostWaitHeadline({
        ...none,
        platforms: [
          { platform: "macos", count: 1 },
          { platform: "freebsd", count: 2 },
        ],
      });
      expect(line, lang).not.toContain("health.");
      expect(line, lang).toContain("Mac");
      expect(line, lang).toContain("freebsd");
    }
    setLanguage("en");
    expect(hostWaitHeadline({ ...none, platforms: [{ platform: "windows", count: 12 }] })).toBe(
      "12 issues need a Windows machine. They start once one is connected.",
    );
  });

  it("shows sleeping and waking waits without a repair action", () => {
    const summary = {
      ...none,
      sleepWaits: [
        { host: "lab", state: "sleeping" },
        { host: "mini", state: "waking" },
      ],
    } as const;
    expect(hostWaitStatusText(summary)).toBe("lab schläft. mini wacht auf…");
    const html = render(summary);
    expect(html).toContain("lab schläft.");
    expect(html).toContain("mini wacht auf…");
    expect(html).not.toContain('data-testid="t-hosts"');
  });

  it("says what to do for a machine that does not answer", () => {
    const html = render({ ...none, offline: 2 });
    expect(html).toContain("2 Issues warten auf einen Worker-Rechner, der nicht antwortet.");
    expect(html).toContain("Worker-Rechner öffnen");
    expect(html).not.toContain("t-alias-");
  });

  // #2569: one offline machine with a known cause is named with that cause's step, as everywhere.
  it("names the cause when exactly one machine is offline", () => {
    for (const lang of ["de", "en", "es", "hi", "zh-Hans", "ar"] as const) {
      setLanguage(lang);
      const base = { ...none, offline: 2, offlineMachines: ["ubu"] };
      const generic = hostWaitHeadline(base);
      const asleep = hostWaitHeadline({ ...base, offlineCauses: { ubu: "no_answer" } });
      const name = hostWaitHeadline({ ...base, offlineCauses: { ubu: "name_unresolved" } });
      for (const line of [asleep, name]) {
        expect(line, lang).toContain("ubu");
        expect(line, lang).toContain("2");
        expect(line, lang).not.toContain("control.");
        expect(line, lang).not.toContain("{");
      }
      expect(asleep, lang).not.toBe(generic);
      expect(asleep, lang).not.toBe(name);
      // Two machines offline: no single cause fits.
      const two = {
        ...base,
        offlineMachines: ["ubu", "mac"],
        offlineCauses: { ubu: "no_answer" },
      } as const;
      expect(hostWaitHeadline(two), lang).not.toBe(asleep);
    }
    setLanguage("de");
  });

  // #1643: a machine that answers but is nearly full is no offline machine, and is named.
  it("names a full or silent machine and its reason in every language", () => {
    for (const lang of ["de", "en", "es", "hi", "zh-Hans", "ar"] as const) {
      setLanguage(lang);
      const disk = hostWaitHeadline({ ...none, diskLow: 1, diskMachines: ["hpbox"] });
      const offline = hostWaitHeadline({ ...none, offline: 2, offlineMachines: ["ubu"] });
      const some = hostWaitHeadline({ ...none, diskLow: 3 });
      for (const line of [disk, offline, some]) {
        expect(line, lang).not.toContain("health.");
        expect(line, lang).not.toContain("{");
      }
      expect(disk, lang).toContain("hpbox");
      expect(offline, lang).toContain("ubu");
      expect(disk, lang).not.toBe(tp("health.hostWaitCount", 1));
    }
    setLanguage("de");
    expect(hostWaitHeadline({ ...none, diskLow: 1, diskMachines: ["hpbox"] })).toContain(
      "Worker-Rechner „hpbox“: Er antwortet",
    );
    const html = render({ ...none, diskLow: 1, diskMachines: ["hpbox"] });
    expect(html).toContain("hpbox");
    expect(html).toContain("Worker-Rechner öffnen");
  });

  // #1804: a full build budget is no full disk; its way out is the Storage page.
  it("names what stays free for you, never a full disk, and leads to Storage", () => {
    for (const lang of ["de", "en", "es", "hi", "zh-Hans", "ar"] as const) {
      setLanguage(lang);
      const named = hostWaitHeadline({ ...none, buildBudget: 10, buildMachines: ["macstudio"] });
      const some = hostWaitHeadline({ ...none, buildBudget: 2 });
      for (const line of [named, some]) {
        expect(line, lang).not.toContain("health.");
        expect(line, lang).not.toContain("{");
        expect(line, lang).not.toBe(hostWaitHeadline({ ...none, diskLow: 10 }));
      }
      expect(named, lang).toContain("macstudio");
    }
    setLanguage("de");
    const line = hostWaitHeadline({ ...none, buildBudget: 10, buildMachines: ["macstudio"] });
    expect(line).toContain("für dich frei hältst");
    expect(line).not.toContain("fast voll");
    const html = render({ ...none, buildBudget: 10, buildMachines: ["macstudio"] });
    expect(html).toContain("Speicherplatz öffnen");
    expect(html).not.toContain("Worker-Rechner öffnen");
    // Together with another wait the machines stay the way out.
    expect(render({ ...none, buildBudget: 1, offline: 1 })).toContain("Worker-Rechner öffnen");
  });

  it("gives the status line every reason in the headline's words", () => {
    setLanguage("en");
    const summary = {
      ...none,
      offline: 1,
      offlineMachines: ["ubu"],
      diskLow: 1,
      diskMachines: ["hpbox"],
    };
    const line = hostWaitStatusText(summary);
    expect(line.startsWith(hostWaitHeadline(summary))).toBe(true);
    expect(line).toContain("“ubu”, which does not answer");
    expect(line).toContain("“hpbox”: it answers, but its disk is nearly full");
    expect(line).not.toContain("does not exist here or is offline");
    expect(hostWaitStatusText({ ...none, unexplained: 2 })).toBe(
      hostWaitHeadline({ ...none, unexplained: 2 }),
    );
  });

  it("has a one-line headline in English too", () => {
    setLanguage("en");
    expect(hostWaitHeadline({ ...none, unknown: [{ host: "mac", count: 1 }] })).toBe(
      "1 issue is marked for the machine “mac” (label host:mac). No machine here has that name.",
    );
    expect(hostWaitHeadline({ ...none, agentMissing: 3 })).toContain("coding agent");
  });
});

describe("workerCount", () => {
  it("takes whole numbers from 1", () => {
    expect(workerCount(" 8 ")).toBe(8);
    expect(workerCount("0")).toBeNull();
    expect(workerCount("2.5")).toBeNull();
    expect(workerCount("")).toBeNull();
  });
});
