import { describe, expect, it } from "vitest";
import type { SetupStatus } from "../../core/api";
import { controlsFor, serviceState } from "./serviceState";

function status(over: Partial<SetupStatus>): SetupStatus {
  return {
    cli: null,
    service: "installed",
    classifier: {
      version: "1",
      secret_backend: "",
      errors: [],
      approvals_needed: [],
      polled: true,
    },
    active_repos: [],
    ready_label: "",
    dispatcher_supported: true,
    services_supported: true,
    dispatcher_service: "installed",
    dispatcher_running: true,
    installed_cli: null,
    app_version: "1",
    installed_cli_version: "1",
    version_state: "match",
    token_access: [],
    ...over,
  };
}

describe("serviceState", () => {
  it("maps the checks to running, stopped, failing, outdated and not installed", () => {
    expect(serviceState(status({}), "classifier")).toBe("running");
    expect(serviceState(status({}), "dispatcher")).toBe("running");
    expect(serviceState(status({ classifier: null }), "classifier")).toBe("stopped");
    expect(serviceState(status({ dispatcher_running: false }), "dispatcher")).toBe("stopped");
    const failing = status({
      classifier: {
        version: "1",
        secret_backend: "",
        errors: ["a: x"],
        approvals_needed: [],
        polled: true,
      },
    });
    expect(serviceState(failing, "classifier")).toBe("failing");
    const approval = status({
      classifier: {
        version: "1",
        secret_backend: "",
        errors: [],
        approvals_needed: ["a"],
        polled: true,
      },
    });
    expect(serviceState(approval, "classifier")).toBe("failing");
    expect(serviceState(status({ version_state: "mismatch" }), "dispatcher")).toBe("outdated");
    expect(serviceState(status({ dispatcher_service: "missing" }), "dispatcher")).toBe(
      "not_installed",
    );
    // Not installed wins over a version mismatch.
    expect(
      serviceState(status({ service: "missing", version_state: "mismatch" }), "classifier"),
    ).toBe("not_installed");
  });

  it("offers a real restart whenever the service is loaded", () => {
    expect(controlsFor("stopped")).toEqual(["start"]);
    expect(controlsFor("running")).toContain("restart");
    expect(controlsFor("failing")).toContain("restart");
    expect(controlsFor("outdated")).toContain("restart");
    expect(controlsFor("not_installed")).toEqual([]);
  });
});
