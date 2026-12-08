import { readFileSync } from "node:fs";
import { beforeEach, describe, expect, it, vi } from "vitest";

// Contract of `log_frontend_error`: the reports the frontend builds must be exactly the payloads
// the Rust core accepts (same fixture as crates/core/src/logging/tests.rs).
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const { checkToken } = await import("../src/core/api.ts");
const { errorReport, invokeReport, rejectionReport } = await import("../src/core/log.ts");

interface Fixture {
  valid: Record<"error" | "rejection" | "rejection_value" | "invoke", Record<string, unknown>>;
}
const CONTRACT = JSON.parse(
  readFileSync(new URL("./frontend-report.contract.json", import.meta.url), "utf8"),
) as Fixture;
const { valid } = CONTRACT;

function withStack<E extends Error>(error: E, stack: unknown): E {
  error.stack = String(stack);
  return error;
}

describe("frontend report payloads", () => {
  it("uncaught error", () => {
    const error = withStack(new TypeError("card is undefined"), valid.error.stack);
    const report = errorReport({
      message: "Uncaught TypeError: card is undefined",
      filename: "tauri://localhost/assets/index.js?v=3#top",
      lineno: 12,
      colno: 5,
      error,
    });
    expect(report).toEqual(valid.error);
  });

  it("rejected promise with an Error", () => {
    const reason = withStack(new Error("load failed"), valid.rejection.stack);
    expect(rejectionReport(reason)).toEqual(valid.rejection);
  });

  it("rejected promise with a plain value", () => {
    expect(rejectionReport({ kind: "store", message: "disk full" })).toEqual(valid.rejection_value);
  });

  it("failed command", () => {
    const err = { kind: "token_invalid", message: "token rejected by the forge" };
    expect(invokeReport("check_token", err)).toEqual(valid.invoke);
  });
});

describe("failed command calls", () => {
  beforeEach(() => {
    invoke.mockReset();
  });

  it("are reported without their arguments and still reject", async () => {
    const secret = "ghp_never_in_the_log";
    const err = { kind: "token_invalid", message: "token rejected by the forge" };
    // Tauri rejects with the serialized `CmdError`, a plain object.
    invoke.mockRejectedValueOnce(err).mockResolvedValue(undefined);

    await expect(checkToken("github", "https://github.com", secret)).rejects.toBe(err);

    const reports = invoke.mock.calls.filter(([command]) => command === "log_frontend_error");
    expect(reports).toEqual([["log_frontend_error", { report: valid.invoke }]]);
    expect(JSON.stringify(reports)).not.toContain(secret);
  });

  it("do not report a failing report again", async () => {
    invoke.mockRejectedValue(new Error("no bridge"));

    await expect(checkToken("github", "https://github.com", "x")).rejects.toThrow("no bridge");
    await Promise.resolve();

    expect(invoke.mock.calls.map(([command]) => command as string)).toEqual([
      "check_token",
      "log_frontend_error",
    ]);
  });
});
