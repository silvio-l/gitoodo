import { describe, expect, it } from "vitest";
import type { ProcessState, ServiceProcess } from "../../core/api";
import { tIn } from "../../i18n";
import {
  QUIT_CHOICES,
  choiceLabel,
  errorMessage,
  isActive,
  keepText,
  quitRunState,
  registered,
  serviceNote,
  serviceText,
  servicesAction,
  stateText,
  stateTone,
  storedChoice,
} from "./model";

const ALL: readonly ProcessState[] = [
  "running",
  "restarting",
  "stopped",
  "off",
  "not_installed",
  "unknown",
];

function svc(service: ServiceProcess["service"], state: ProcessState): ServiceProcess {
  return { service, state, pid: state === "running" ? 42 : null };
}

describe("quit model", () => {
  it("counts running and restarting services as working on", () => {
    expect(ALL.filter(isActive)).toEqual(["running", "restarting"]);
  });

  it("names every state and service in German and English", () => {
    for (const state of ALL) {
      expect(tIn("de", stateText(state))).not.toBe("");
      expect(tIn("en", stateText(state))).not.toBe(tIn("de", stateText(state)));
      expect(stateTone(state)).toMatch(/selected|outline|stale|neutral/);
    }
    expect(tIn("en", serviceText("dispatcher"))).toBe("Dispatcher");
    expect(tIn("de", serviceText("classifier"))).toBe("Klassifizierer");
  });

  it("offers stop while anything works on, start when everything is stopped", () => {
    expect(servicesAction([svc("classifier", "running"), svc("dispatcher", "off")])).toBe("stop");
    expect(servicesAction([svc("classifier", "restarting")])).toBe("stop");
    expect(servicesAction([svc("classifier", "off"), svc("dispatcher", "stopped")])).toBe("start");
    expect(servicesAction([svc("classifier", "not_installed")])).toBeNull();
    expect(servicesAction([svc("classifier", "unknown")])).toBeNull();
    expect(servicesAction([])).toBeNull();
  });

  it("leaves services that are not set up out", () => {
    expect(
      registered([svc("classifier", "running"), svc("dispatcher", "not_installed")]).map(
        (s) => s.service,
      ),
    ).toEqual(["classifier"]);
  });

  it("reads the stored choice and asks for anything unknown", () => {
    expect(QUIT_CHOICES.map((c) => c.value)).toEqual(["ask", "keep_running", "stop_all"]);
    expect(storedChoice("stop_all")).toBe("stop_all");
    expect(storedChoice("keep_running")).toBe("keep_running");
    expect(storedChoice(undefined)).toBe("ask");
    expect(storedChoice("always")).toBe("ask");
  });

  it("reads the orchestrator's run state through runStateOf", () => {
    const running = [svc("classifier", "running"), svc("dispatcher", "running")];
    const request = (paused: boolean, services: readonly ServiceProcess[] = running) => ({
      services,
      paused,
      error: null,
    });
    expect(quitRunState(request(false))).toBe("running");
    expect(keepText(request(false))).toBe("quit.keepText");
    // Switched off, the services keep running but distribute nothing.
    expect(quitRunState(request(true))).toBe("paused");
    expect(keepText(request(true))).toBe("quit.keepTextPaused");
    // Only the classifier works on: the orchestrator itself is not reachable.
    expect(quitRunState(request(false, [svc("classifier", "running")]))).toBe("offline");
    expect(quitRunState(request(false, [svc("dispatcher", "restarting")]))).toBe("running");
  });

  it("notes a working dispatcher while the orchestrator is off", () => {
    expect(serviceNote(svc("dispatcher", "running"), true)).toBe("quit.dispatcherPaused");
    expect(serviceNote(svc("dispatcher", "running"), false)).toBeNull();
    expect(serviceNote(svc("dispatcher", "off"), true)).toBeNull();
    expect(serviceNote(svc("classifier", "running"), true)).toBeNull();
  });

  it("shows the command error's message", () => {
    expect(errorMessage({ kind: "orchestrator", message: "launchctl disable: denied" })).toBe(
      "launchctl disable: denied",
    );
    expect(errorMessage("plain")).toBe("plain");
    expect(errorMessage({ kind: "x" })).toBe("");
    expect(errorMessage(null)).toBe("");
  });
});

describe("choice names (#1049)", () => {
  const LANGS = ["de", "en", "zh-Hans", "hi", "es", "ar"] as const;

  it("names each dialog button like the matching setting option in every language", () => {
    for (const lang of LANGS) {
      for (const choice of ["keep_running", "stop_all"] as const) {
        const option = QUIT_CHOICES.find((c) => c.value === choice);
        expect(option).toBeDefined();
        expect(tIn(lang, choiceLabel(choice))).toBe(tIn(lang, option?.label ?? "quit.choiceAsk"));
      }
      expect(tIn(lang, "quit.choiceKeep")).not.toBe(tIn(lang, "quit.choiceStop"));
    }
  });

  it("uses the agreed German names", () => {
    expect(tIn("de", choiceLabel("keep_running"))).toBe("Dienste weiterlaufen lassen");
    expect(tIn("de", choiceLabel("stop_all"))).toBe("Dienste mitbeenden");
  });
});
