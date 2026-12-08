import { describe, expect, it } from "vitest";
import type { ServiceProcess } from "../../core/api";
import type { DispatcherStatus } from "../../core/types";
import type { DayTotals } from "./history";
import type { ComponentHealth, Health } from "./model";
import { loggedPart, rowFacts, statusRows, statusSummary, type StatusRow } from "./page";

function part(
  id: ComponentHealth["id"],
  state: ComponentHealth["state"],
  over: Partial<ComponentHealth> = {},
): ComponentHealth {
  return { id, state, lastActivity: null, version: null, lastError: null, ...over };
}

function health(parts: ComponentHealth[], paused: boolean | null = false): Health {
  return {
    components: parts,
    failing: parts.filter((p) => p.state === "error" || p.state === "needs_you").map((p) => p.id),
    paused,
  };
}

const allRunning = () =>
  health([
    part("app_sync", "running"),
    part("classifier", "running"),
    part("dispatcher", "running"),
    part("workers", "idle"),
    part("keychain", "running"),
  ]);

const svc = (
  service: ServiceProcess["service"],
  state: ServiceProcess["state"],
): ServiceProcess => ({
  service,
  state,
  pid: state === "running" ? 42 : null,
});

const running = [svc("classifier", "running"), svc("dispatcher", "running")];

const ids = (rows: ReturnType<typeof statusRows>) => rows.map((r) => [r.id, r.state]);

describe("status page (#924)", () => {
  it("one line per part in a fixed order, and 'All running' when nothing is wrong", () => {
    const h = allRunning();
    const rows = statusRows(h, running, true);
    expect(ids(rows)).toEqual([
      ["app_sync", "running"],
      ["dispatcher", "running"],
      ["workers", "idle"],
      ["services", "running"],
      ["keychain", "running"],
    ]);
    // A line that is fine says nothing more.
    expect(rows.find((r) => r.id === "services")?.part).toBeNull();
    expect(rows.every((r) => !r.servicesStopped && !r.restarting)).toBe(true);
    expect(statusSummary(h, rows)).toEqual({ kind: "ok" });
  });

  it("a failing classifier speaks on the services line, counted like the header", () => {
    const error = {
      problem: "network" as const,
      subject: null,
      at: null,
      action: { kind: "restart_service" as const, service: "classifier" as const },
    };
    const h = health([
      part("app_sync", "running"),
      part("classifier", "error", { lastError: error }),
      part("dispatcher", "running"),
      part("workers", "idle"),
      part("keychain", "running"),
    ]);
    const rows = statusRows(h, running, true);
    const services = rows.find((r) => r.id === "services");
    expect(services?.state).toBe("error");
    expect(services?.part?.lastError).toEqual(error);
    expect(statusSummary(h, rows)).toEqual({ kind: "needs", count: 1 });
  });

  it("stopped services say so and how they come back, and the sentence names what is not running", () => {
    const h = allRunning();
    const rows = statusRows(h, [svc("classifier", "off"), svc("dispatcher", "running")], true);
    const services = rows.find((r) => r.id === "services");
    expect(services).toMatchObject({ state: "stopped", servicesStopped: true });
    expect(statusSummary(h, rows)).toEqual({ kind: "stopped", rows: ["services"] });
  });

  it("a service being restarted is shown as such, without a word", () => {
    const rows = statusRows(
      allRunning(),
      [svc("classifier", "restarting"), svc("dispatcher", "running")],
      true,
    );
    expect(rows.find((r) => r.id === "services")).toMatchObject({
      state: "running",
      restarting: true,
      servicesStopped: false,
    });
  });

  it("no services on this device: no services line and no token line", () => {
    const h = health([
      part("app_sync", "running"),
      part("classifier", "stopped"),
      part("dispatcher", "stopped"),
      part("workers", "stopped"),
      part("keychain", "stopped"),
    ]);
    expect(ids(statusRows(h, [], true))).toEqual([
      ["app_sync", "running"],
      ["dispatcher", "stopped"],
      ["workers", "stopped"],
    ]);
    expect(statusRows(h, [svc("classifier", "not_installed")], true).map((r) => r.id)).toEqual([
      "app_sync",
      "dispatcher",
      "workers",
    ]);
  });

  it("direct mode shows only what it uses, unless an orchestrator part fails", () => {
    const quiet = health([
      part("app_sync", "running"),
      part("classifier", "stopped"),
      part("dispatcher", "stopped"),
      part("workers", "stopped"),
      part("keychain", "stopped"),
    ]);
    const rows = statusRows(quiet, [], false);
    expect(ids(rows)).toEqual([["app_sync", "running"]]);
    expect(statusSummary(quiet, rows)).toEqual({ kind: "ok" });
    const broken = health([
      part("app_sync", "running"),
      part("classifier", "stopped"),
      part("dispatcher", "error"),
      part("workers", "stopped"),
    ]);
    expect(statusRows(broken, [], false).map((r) => r.id)).toEqual(["app_sync", "dispatcher"]);
  });

  it("the emergency stop comes first, as in the header", () => {
    const h = health(
      [part("app_sync", "running"), part("workers", "stopped"), part("dispatcher", "error")],
      true,
    );
    expect(statusSummary(h, statusRows(h, running, true))).toEqual({ kind: "halted" });
  });
});

describe("line facts", () => {
  const totals = (over: Partial<DayTotals> = {}): DayTotals => ({
    polls: 0,
    starts: 0,
    delivered: 0,
    refused: 0,
    errors: 0,
    restarts: 0,
    ...over,
  });
  const row = (id: StatusRow["id"]): StatusRow => ({
    id,
    state: "running",
    restarting: false,
    part: null,
    servicesStopped: false,
  });
  const dispatcher = { workers: 2, max_workers: 4 } as DispatcherStatus;

  it("says the slots in use and the day's starts on the workers' line", () => {
    const facts = rowFacts(row("workers"), {
      health: allRunning(),
      dispatcher,
      day: { classifier: totals(), dispatcher: totals({ starts: 12 }) },
    });
    expect(facts).toEqual([
      { kind: "slots", used: 2, max: 4 },
      { kind: "starts", count: 12 },
    ]);
  });

  it("counts the classifier's polls on the services' line, errors only when there were any", () => {
    const sources = (errors: number) => ({
      health: allRunning(),
      dispatcher: null,
      day: { classifier: totals({ polls: 90, errors }), dispatcher: totals() },
    });
    expect(rowFacts(row("services"), sources(0))).toEqual([{ kind: "polls", count: 90 }]);
    expect(rowFacts(row("services"), sources(2))).toEqual([
      { kind: "polls", count: 90 },
      { kind: "errors", count: 2 },
    ]);
  });

  it("says when a part was last active, unless its note already says what it did", () => {
    const h = health([
      part("app_sync", "running", { lastActivity: 1_000 }),
      part("triage", "running", {
        lastActivity: 2_000,
        note: {
          kind: "step_activity",
          issue: null,
          at: 2_000,
          waiting: 0,
          current: null,
          held: false,
          system: null,
        },
      }),
    ]);
    const sources = { health: h, dispatcher: null, day: null };
    expect(rowFacts(row("app_sync"), sources)).toEqual([{ kind: "last", at: 1_000 }]);
    expect(rowFacts(row("triage"), sources)).toEqual([]);
    // Without records the services' line falls back to the classifier's last activity.
    expect(rowFacts(row("services"), sources)).toEqual([]);
  });

  it("keeps the services' history under the classifier", () => {
    expect(loggedPart("services")).toBe("classifier");
    expect(loggedPart("triage")).toBe("triage");
  });
});
