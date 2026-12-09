import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import {
  hostProbe,
  hostsWake,
  type HostEntry,
  type HostState,
  type LocalHost,
} from "../../core/hostsApi";
import { tauriPlatform } from "../../platform/tauri";
import type { DispatcherStatus, DispatcherStatusReply } from "../../core/types";
import { HostRow } from "./HostsPage";
import {
  afterFailedWakeCall,
  chipOf,
  errorTitle,
  failureOf,
  installOffered,
  machineFacts,
  UPDATE_REASONS,
  upkeepOf,
  upkeepProblem,
  localAliasList,
  localTitleKey,
  stateMessage,
  stateReason,
  stateVersion,
  withoutHost,
  withoutRemoved,
  autoWorkers,
  maxWorkerChoices,
  memoryKnown,
  desktopUseChoices,
  desktopUseOf,
  desktopUseValue,
  loginRow,
  offerOf,
  signedOutAgents,
} from "./hosts";

const online: HostState = {
  state: "online",
  version: "1.2.3",
  os: "linux",
  cores: 8,
  free_memory_mb: 4096,
  workers: 1,
};

describe("hosts", () => {
  it("maps each probe to its chip and each state to the add error of the same name", () => {
    const cases: [HostState, string, string | null][] = [
      [online, "online", null],
      [
        { state: "version_mismatch", version: "1.0.0", message: "m" },
        "mismatch",
        "version_mismatch",
      ],
      [{ state: "unreachable", message: "m" }, "offline", "unreachable"],
      // Asleep is offline; reached without a running service is an error (#2538).
      [{ state: "unreachable", message: "m", cause: "no_answer" }, "offline", "unreachable"],
      [{ state: "unreachable", message: "m", cause: "satellite_failed" }, "error", "unreachable"],
      [{ state: "protocol", message: "m" }, "error", "protocol"],
    ];
    for (const [state, chip, reason] of cases) {
      expect(chipOf({ phase: "done", state })).toBe(chip);
      expect(stateReason(state)).toBe(reason);
    }
    // Updated already, the service waits for its workers: no action, no problem box.
    const waiting: HostState = {
      state: "version_mismatch",
      version: "1.0.0",
      message: "m",
      updating: true,
    };
    expect(chipOf({ phase: "done", state: waiting })).toBe("updating");
    expect(chipOf({ phase: "checking" })).toBe("checking");
    expect(chipOf({ phase: "failed", reason: null, message: "x" })).toBe("error");
  });

  it("puts the fleet sleep state ahead of stale checks", () => {
    const probe = { phase: "failed", reason: "unreachable", message: "timeout" } as const;
    expect(chipOf(probe, undefined, "sleeping")).toBe("sleeping");
    expect(chipOf(probe, undefined, "waking")).toBe("waking");
    expect(chipOf(probe)).toBe("error");
  });

  it("uses the passive command for a check and wakes only the selected machine", async () => {
    const invoke = vi.spyOn(tauriPlatform, "invoke").mockResolvedValue({ state: "sleeping" });
    try {
      await expect(hostProbe("lab")).resolves.toEqual({ state: "sleeping" });
      invoke.mockResolvedValue(online);
      await expect(hostsWake("lab")).resolves.toEqual(online);
      expect(invoke.mock.calls).toEqual([
        ["host_probe", { name: "lab" }],
        ["hosts_wake", { name: "lab" }],
      ]);
    } finally {
      invoke.mockRestore();
    }
  });

  it("hides passive reachability errors while sleeping, yet shows manual action failures", () => {
    const noop = () => undefined;
    const host: HostEntry = {
      name: "lab",
      ssh: "me@lab",
      max_workers: null,
      agents_off: [],
      checked: null,
      desktop: { at: 1, error: "desktop rollout stale" },
      desktop_use: { mode: "always" },
      role: "test",
    };
    const local: LocalHost = {
      name: "studio",
      aliases: [],
      os: "macos",
      max_workers: null,
      auto_workers: 4,
      desktop_use: { mode: "off" },
    };
    const unreachable: HostState = {
      state: "unreachable",
      message: "ssh: connect to host lab port 22: Operation timed out",
      cause: "no_answer",
    };
    const renderRow = (overrides: Partial<Parameters<typeof HostRow>[0]>) =>
      renderToStaticMarkup(
        createElement(HostRow, {
          host,
          appVersion: "1.2.3",
          probe: { phase: "done", state: unreachable },
          upkeep: { kind: "manual" },
          sleep: "sleeping",
          onWake: noop,
          work: null,
          problem: null,
          fault: null,
          signedOut: [],
          dispatcher: null,
          onLoginTransfer: noop,
          onCarry: noop,
          onCarryRetry: noop,
          accounts: [],
          onCiRunnerChanged: noop,
          confirming: false,
          edit: {
            open: false,
            hosts: [host],
            local,
            onOpen: noop,
            onClose: noop,
            onSave: () => Promise.resolve(null),
          },
          aliases: [],
          relabelling: null,
          relabelProblem: null,
          onRelabel: noop,
          coresPerWorker: 2,
          onMaxWorkers: noop,
          onRole: noop,
          onOpenWorkerAgents: noop,
          onDesktopUse: noop,
          onInstall: noop,
          onRecheck: noop,
          onDesktopApproved: noop,
          onAskRemove: noop,
          onCancelRemove: noop,
          onRemove: noop,
          ...overrides,
        }),
      );

    // Quiet while sleeping: passive probe/desktop problems stay hidden, Wake now is offered.
    const sleepingHtml = renderRow({});
    expect(sleepingHtml).not.toContain('data-testid="settings-hosts-host-lab-problem"');
    expect(sleepingHtml).toContain('data-testid="settings-hosts-host-lab-wake"');

    // Manual action failure on a sleeping row (saving settings or removing) must still show.
    const actionFailedHtml = renderRow({
      problem: { reason: null, message: "orchestration.json: permission denied" },
    });
    expect(actionFailedHtml).toContain('data-testid="settings-hosts-host-lab-problem"');
    expect(actionFailedHtml).toContain("orchestration.json: permission denied");
  });

  it("keeps Wake now available after a failed wake attempt until the host answers", () => {
    const noop = () => undefined;
    const host: HostEntry = {
      name: "lab",
      ssh: "me@lab",
      max_workers: null,
      agents_off: [],
      checked: null,
      desktop: null,
      desktop_use: { mode: "always" },
      role: "test",
    };
    const local: LocalHost = {
      name: "studio",
      aliases: [],
      os: "macos",
      max_workers: null,
      auto_workers: 4,
      desktop_use: { mode: "off" },
    };
    const unreachable: HostState = {
      state: "unreachable",
      message: "ssh: connect to host lab port 22: Operation timed out",
      cause: "no_answer",
    };
    const renderRow = (overrides: Partial<Parameters<typeof HostRow>[0]>) =>
      renderToStaticMarkup(
        createElement(HostRow, {
          host,
          appVersion: "1.2.3",
          probe: { phase: "done", state: unreachable },
          upkeep: { kind: "manual" },
          sleep: undefined,
          onWake: noop,
          work: null,
          problem: null,
          fault: null,
          signedOut: [],
          dispatcher: null,
          onLoginTransfer: noop,
          onCarry: noop,
          onCarryRetry: noop,
          accounts: [],
          onCiRunnerChanged: noop,
          confirming: false,
          edit: {
            open: false,
            hosts: [host],
            local,
            onOpen: noop,
            onClose: noop,
            onSave: () => Promise.resolve(null),
          },
          aliases: [],
          relabelling: null,
          relabelProblem: null,
          onRelabel: noop,
          coresPerWorker: 2,
          onMaxWorkers: noop,
          onRole: noop,
          onOpenWorkerAgents: noop,
          onDesktopUse: noop,
          onInstall: noop,
          onRecheck: noop,
          onDesktopApproved: noop,
          onAskRemove: noop,
          onCancelRemove: noop,
          onRemove: noop,
          ...overrides,
        }),
      );

    // After a failed wake attempt (dispatcher or standalone), the row is offline AND still offers Wake now.
    const dispatcherRetryHtml = renderRow({
      fleetSleep: { sleeping: false, waking: false, wake_failed: true },
    });
    expect(dispatcherRetryHtml).toContain('data-testid="settings-hosts-host-lab-problem"');
    expect(dispatcherRetryHtml).toContain('data-testid="settings-hosts-host-lab-wake"');

    const standaloneRetryHtml = renderRow({
      wakeFailed: true,
    });
    expect(standaloneRetryHtml).toContain('data-testid="settings-hosts-host-lab-wake"');

    // An ordinary unreachable machine that never slept or failed login does not offer Wake now.
    const loginRefusedHtml = renderRow({
      fleetSleep: { sleeping: false, waking: false, wake_failed: true },
      probe: {
        phase: "done",
        state: { state: "unreachable", message: "Permission denied", cause: "login_refused" },
      },
    });
    expect(loginRefusedHtml).not.toContain('data-testid="settings-hosts-host-lab-wake"');

    // A sleeping machine without a usable Wake-on-LAN plan shows Asleep calmly without Wake now.
    const unwakeableSleepingHtml = renderRow({
      sleep: "sleeping",
      probe: { phase: "sleeping", wakeable: false },
    });
    expect(unwakeableSleepingHtml).toContain('data-state="sleeping"');
    expect(unwakeableSleepingHtml).not.toContain('data-testid="settings-hosts-host-lab-wake"');
  });

  it("drops a stale wake_failed row problem once the host answers online", () => {
    const noop = () => undefined;
    const host: HostEntry = {
      name: "lab",
      ssh: "me@lab",
      max_workers: null,
      agents_off: [],
      checked: null,
      desktop: null,
      desktop_use: { mode: "always" },
      role: "test",
    };
    const local: LocalHost = {
      name: "studio",
      aliases: [],
      os: "macos",
      max_workers: null,
      auto_workers: 4,
      desktop_use: { mode: "off" },
    };
    const html = renderToStaticMarkup(
      createElement(HostRow, {
        host,
        appVersion: "1.2.3",
        probe: { phase: "done", state: online },
        upkeep: { kind: "manual" },
        sleep: undefined,
        onWake: noop,
        work: null,
        problem: { reason: "wake_failed", message: "timed out" },
        fault: null,
        signedOut: [],
        dispatcher: null,
        onLoginTransfer: noop,
        onCarry: noop,
        onCarryRetry: noop,
        accounts: [],
        onCiRunnerChanged: noop,
        confirming: false,
        edit: {
          open: false,
          hosts: [host],
          local,
          onOpen: noop,
          onClose: noop,
          onSave: () => Promise.resolve(null),
        },
        aliases: [],
        relabelling: null,
        relabelProblem: null,
        onRelabel: noop,
        coresPerWorker: 2,
        onMaxWorkers: noop,
        onRole: noop,
        onOpenWorkerAgents: noop,
        onDesktopUse: noop,
        onInstall: noop,
        onRecheck: noop,
        onDesktopApproved: noop,
        onAskRemove: noop,
        onCancelRemove: noop,
        onRemove: noop,
      }),
    );
    expect(html).toContain('data-state="online"');
    expect(html).not.toContain('data-testid="settings-hosts-host-lab-problem"');
    expect(
      afterFailedWakeCall({ message: "wake timed out" }, { phase: "done", state: online }),
    ).toEqual({
      probe: { phase: "done", state: online },
      wakeFailed: false,
      problem: null,
    });
  });

  it("says whether a machine is current; the version is only a detail", () => {
    const outdated: HostState = { state: "version_mismatch", version: "0.1.0", message: "m" };
    // The chip and the Update button say it; no technical problem box beside them.
    expect(stateMessage(outdated)).toBeNull();
    expect(stateMessage({ state: "protocol", message: "x" })).toBe("x");
    expect(stateVersion(online)).toBe("1.2.3");
    expect(stateVersion(outdated)).toBe("0.1.0");
    expect(stateVersion({ state: "unreachable", message: "m" })).toBeNull();
  });

  it("names every reason of the host commands and falls back for others", () => {
    const reasons = [
      "unsupported",
      "invalid_name",
      "invalid_target",
      "duplicate",
      "unknown_host",
      "cli_missing",
      "cli_version",
      "unreachable",
      "command_failed",
      "version_mismatch",
      "protocol",
      "tool_missing",
      "platform_mismatch",
      "binary_missing",
      "upload_failed",
      "checksum_mismatch",
      "activate_failed",
      "local_name",
    ];
    const titles = reasons.map(errorTitle);
    expect(titles).not.toContain("hosts.errOther");
    expect(new Set(titles).size).toBe(reasons.length);
    expect(errorTitle("toString")).toBe("hosts.errOther");
    expect(errorTitle(null)).toBe("hosts.errOther");

    expect(
      failureOf({ kind: "host", reason: "duplicate", message: "host box already exists" }),
    ).toEqual({
      reason: "duplicate",
      message: "host box already exists",
    });
    expect(failureOf({ kind: "store", message: "disk full" })).toEqual({
      reason: null,
      message: "disk full",
    });
    expect(failureOf("boom")).toEqual({ reason: null, message: "boom" });
  });

  it("leaves an outdated machine to the dispatcher and offers Update only when it gave up (#1181)", () => {
    const outdated: HostState = { state: "version_mismatch", version: "0.1.0", message: "m" };
    const probe = { phase: "done", state: outdated } as const;
    const running = (machine_updates?: DispatcherStatus["machine_updates"]) =>
      ({
        state: "running",
        status: { ...({} as DispatcherStatus), ...(machine_updates ? { machine_updates } : {}) },
      }) as DispatcherStatusReply;

    // The dispatcher runs and has nothing stuck: it updates by itself, no button.
    const auto = upkeepOf(true, running(), "nas");
    expect(auto).toEqual({ kind: "auto" });
    expect(chipOf(probe, auto)).toBe("updating");
    expect(installOffered(outdated, auto)).toBe(false);
    expect(upkeepProblem(auto)).toBeNull();
    const retrying = upkeepOf(true, running([{ host: "nas", phase: "retrying" }]), "nas");
    expect(chipOf(probe, retrying)).toBe("updating");
    // Built on the machine (#1435): still automatic, the row says it builds.
    const building = upkeepOf(
      true,
      running([{ host: "nas", phase: "updating", building: true }]),
      "nas",
    );
    expect(building).toEqual({ kind: "auto", building: true });
    expect(chipOf(probe, building)).toBe("updating");
    expect(upkeepProblem(building)).toBeNull();
    // It goes on (#1466): the row names its step, still calm, never a problem.
    const stepping = upkeepOf(
      true,
      running([{ host: "nas", phase: "updating", building: true, build_step: 212 }]),
      "nas",
    );
    expect(stepping).toEqual({ kind: "auto", building: true, step: 212 });
    expect(chipOf(probe, stepping)).toBe("updating");
    expect(upkeepProblem(stepping)).toBeNull();

    // It gave up: "Update" retries, the box says what failed.
    const failed = upkeepOf(
      true,
      running([{ host: "nas", phase: "failed", reason: "upload_failed", message: "scp: denied" }]),
      "nas",
    );
    expect(chipOf(probe, failed)).toBe("mismatch");
    expect(installOffered(outdated, failed)).toBe(true);
    expect(upkeepProblem(failed)).toEqual({ reason: "upload_failed", message: "scp: denied" });
    const noBuild = upkeepOf(true, running([{ host: "nas", phase: "no_build" }]), "nas");
    expect(upkeepProblem(noBuild)?.reason).toBe("no_build");
    // Another machine's failure is not this one's.
    expect(upkeepOf(true, running([{ host: "mini", phase: "failed" }]), "nas")).toEqual(auto);

    // No dispatcher runs, or the app asks directly: the user updates.
    const manual = upkeepOf(true, { state: "offline", status: null }, "nas");
    expect(chipOf(probe, manual)).toBe("mismatch");
    expect(installOffered(outdated, manual)).toBe(true);
    expect(upkeepOf(false, null, "nas")).toEqual(manual);

    // Not read yet: neither button nor "updating" flashes up.
    const unknown = upkeepOf(null, null, "nas");
    expect(chipOf(probe, unknown)).toBe("checking");
    expect(installOffered(outdated, unknown)).toBe(false);

    // Up to date stays "Current"; every reason it fails with has its own title.
    expect(chipOf({ phase: "done", state: online }, auto)).toBe("online");
    const titles = UPDATE_REASONS.map(errorTitle);
    expect(titles).not.toContain("hosts.errOther");
    expect(new Set(titles).size).toBe(UPDATE_REASONS.length);
  });

  it("names this machine by its system and lists local among its names (#750)", () => {
    expect(localTitleKey()).toBe("hosts.local");
    expect(localAliasList([])).toBe("local");
    expect(localAliasList(["studio"])).toBe("studio, local");
  });

  it("drops a label from the warning once its host is known, ignoring case (#750)", () => {
    const labels = [
      { label: "host:Studio", host: "Studio", count: 2, repos: ["o/a"] },
      { label: "host:win", host: "win", count: 1, repos: ["o/b"] },
    ];
    expect(withoutHost(labels, "studio").map((l) => l.host)).toEqual(["win"]);
    expect(withoutHost(labels, " WIN ").map((l) => l.host)).toEqual(["Studio"]);
    expect(withoutHost(labels, "mac")).toHaveLength(2);
  });
});

describe("withoutRemoved", () => {
  it("hides a removed label while the read model still lists it, and forgets it afterwards", () => {
    const removed = new Set(["host:mac"]);
    const stale = [{ label: "host:mac" }, { label: "host:win" }];
    expect(withoutRemoved(stale, removed)).toEqual([{ label: "host:win" }]);
    expect(removed.has("host:mac")).toBe(true);
    expect(withoutRemoved([{ label: "host:win" }], removed)).toEqual([{ label: "host:win" }]);
    expect(removed.size).toBe(0);
    expect(withoutRemoved([{ label: "host:mac" }], removed)).toEqual([{ label: "host:mac" }]);
  });
});

describe("workers at once (#967)", () => {
  it("derives the automatic value from the cores like the dispatcher", () => {
    expect(autoWorkers(8, 2)).toBe(4);
    expect(autoWorkers(1, 2)).toBe(1);
    expect(autoWorkers(9, 0)).toBe(9);
    expect(autoWorkers(null, 2)).toBeNull();
  });

  it("offers only numbers below the automatic value, and the stored one", () => {
    expect(maxWorkerChoices(4, null)).toEqual([1, 2, 3]);
    expect(maxWorkerChoices(1, null)).toEqual([]);
    expect(maxWorkerChoices(2, 5)).toEqual([1, 2, 3, 4, 5]);
    expect(maxWorkerChoices(null, null)).toHaveLength(16);
  });
});

describe("memoryKnown", () => {
  it("leaves out the free memory a machine could not read", () => {
    expect(memoryKnown(12288)).toBe(true);
    expect(memoryKnown(0)).toBe(true);
    // u64::MAX arrives as the nearest double.
    expect(memoryKnown(2 ** 64)).toBe(false);
  });
});

describe("desktop use choices (#995)", () => {
  it("offers off, the idle minutes and always, and keeps an odd stored value", () => {
    const idle = (idle_seconds: number) => ({ mode: "when_idle" as const, idle_seconds });
    expect(desktopUseChoices(idle(120)).map(desktopUseValue)).toEqual([
      "off",
      "60",
      "120",
      "300",
      "600",
      "1800",
      "always",
    ]);
    expect(desktopUseChoices(idle(90)).map(desktopUseValue)).toContain("90");
    for (const use of desktopUseChoices({ mode: "always" })) {
      expect(desktopUseOf(desktopUseValue(use))).toEqual(use);
    }
  });
});

describe("machine facts", () => {
  it("shows an outdated machine's system and workers while it waits for its update", () => {
    const facts = { os: "macos", cores: 10, free_memory_mb: 2048, workers: 1 };
    const online: HostState = { state: "online", version: "1", ...facts };
    expect(machineFacts(online)).toEqual(online);
    const waiting: HostState = {
      state: "version_mismatch",
      version: "1",
      message: "m",
      updating: true,
      facts,
    };
    expect(machineFacts(waiting)?.workers).toBe(1);
    expect(machineFacts({ state: "version_mismatch", version: "0", message: "m" })).toBeNull();
    expect(machineFacts({ state: "unreachable", message: "m" })).toBeNull();
  });
});

describe("signedOutAgents", () => {
  it("names the agents the dispatcher found signed out on that machine only", () => {
    const status = {
      signed_out: { hpbox: ["codex", "claude_code"], local: ["gemini"] },
    } as unknown as DispatcherStatus;
    expect(signedOutAgents(status, "hpbox")).toEqual(["codex", "claude"]);
    expect(signedOutAgents(status, "macbook-setup")).toEqual([]);
    expect(signedOutAgents(null, "hpbox")).toEqual([]);
  });
});

describe("loginRow", () => {
  const status = {
    signed_out: { hpbox: ["codex", "claude_code", "gemini"], mini: ["codex"] },
    transferred: { studio: ["claude_code"] },
    login_offer: [{ agent: "claude_code", unavailable: "no_login" }, { agent: "codex" }],
  } as unknown as DispatcherStatus;

  it("offers this computer's sign-in where an agent is signed out", () => {
    expect(loginRow(status, "hpbox", "codex", [])).toEqual({ kind: "send" });
    expect(loginRow(status, "hpbox", "claude", [])).toEqual({
      kind: "unavailable",
      why: "no_login",
    });
    // Not read yet: nothing to say. Gemini CLI's is handed on like the others (#1408).
    expect(loginRow(status, "hpbox", "gemini", [])).toBeNull();
    const gemini = {
      ...status,
      login_offer: [{ agent: "gemini" }],
    } as unknown as DispatcherStatus;
    expect(loginRow(gemini, "hpbox", "gemini", [])).toEqual({ kind: "send" });
    expect(loginRow(gemini, "hpbox", "gemini", ["gemini"])).toEqual({ kind: "off" });
    expect(loginRow(status, "hpbox", "codex", ["codex"])).toEqual({ kind: "off" });
  });

  it("names a sign-in in use and stays quiet where the own one works", () => {
    expect(loginRow(status, "studio", "claude", [])).toEqual({ kind: "used" });
    expect(loginRow(status, "studio", "codex", [])).toBeNull();
    expect(loginRow(null, "hpbox", "codex", [])).toBeNull();
  });

  it("says why this computer has nothing to hand on", () => {
    const keyring = {
      ...status,
      login_offer: [{ agent: "codex", unavailable: "api_key" }],
    } as unknown as DispatcherStatus;
    expect(loginRow(keyring, "mini", "codex", [])).toEqual({ kind: "unavailable", why: "api_key" });
    expect(offerOf(keyring, "codex")).toBe("api_key");
    expect(offerOf(status, "codex")).toBe("ready");
    expect(offerOf(null, "codex")).toBeNull();
  });

  it("names another account than this computer's by its short tag only (#1274)", () => {
    const other = {
      ...status,
      login_offer: [{ agent: "claude_code" }, { agent: "codex" }],
      other_account: {
        mac: [
          { agent: "claude_code", tag: "b7c1" },
          { agent: "gemini", tag: "9e0a" },
        ],
      },
    } as unknown as DispatcherStatus;
    expect(loginRow(other, "mac", "claude", [])).toEqual({ kind: "other", tag: "b7c1" });
    expect(loginRow(other, "mac", "gemini", [])).toEqual({ kind: "other", tag: "9e0a" });
    expect(loginRow(other, "mac", "codex", [])).toBeNull();
    expect(loginRow(other, "mac", "claude", ["claude"])).toEqual({ kind: "off", tag: "b7c1" });
    // The dispatcher handed this computer's sign-in on by itself: in use, no other account
    // left to name, nothing to click (the report still naming the old account changes nothing).
    const followed = {
      ...other,
      transferred: { mac: ["claude_code"] },
    } as unknown as DispatcherStatus;
    expect(loginRow(followed, "mac", "claude", [])).toEqual({ kind: "used" });
    // Claude Code's sign-in here ended and was not renewed: the machine keeps its own.
    const ended = {
      ...other,
      login_offer: [{ agent: "claude_code", unavailable: "expires_soon" }],
    } as unknown as DispatcherStatus;
    expect(loginRow(ended, "mac", "claude", [])).toEqual({
      kind: "unavailable",
      why: "expires_soon",
      tag: "b7c1",
    });
    expect(offerOf(ended, "claude_code")).toBe("expires_soon");
  });
});
