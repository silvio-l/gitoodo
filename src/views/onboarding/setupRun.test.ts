import { describe, expect, it } from "vitest";
import { repoLoadProblem } from "../settings/model";
import {
  loadTargets,
  retryTargets,
  serviceAction,
  serviceFailure,
  serviceRow,
  setupPercent,
  setupTargets,
  tally,
  targetKey,
} from "./setupRun";

describe("setupTargets", () => {
  it("takes every repo left switched on, across accounts", () => {
    const targets = setupTargets(
      [
        { account: "a", repos: ["o/one", "o/two"] },
        { account: "b", repos: ["p/three"] },
      ],
      [{ account_id: "a", full_name: "o/two" }],
    );
    expect(targets.map(targetKey)).toEqual(["a/o/one", "b/p/three"]);
  });

  it("is empty when everything is switched off", () => {
    expect(
      setupTargets([{ account: "a", repos: ["o/one"] }], [{ account_id: "a", full_name: "o/one" }]),
    ).toEqual([]);
  });
});

describe("loadTargets: a failed repo read keeps its cause (#714)", () => {
  it("names the failing account and its error instead of a generic sentence", () => {
    const keychain = {
      kind: "keychain",
      reason: "access_needed",
      message: "keychain error: keychain access needs approval",
    };
    const result = loadTargets(
      [
        { account: "a", repos: ["o/one"] },
        { account: "b", error: keychain },
      ],
      [],
    );
    expect(result).toEqual({ kind: "failed", failures: [{ account: "b", error: keychain }] });
    if (result.kind !== "failed") throw new Error("expected a failure");
    // The step hands that error to RepoLoadError, which turns it into the keychain hint.
    expect(repoLoadProblem(result.failures[0]?.error)).toEqual({
      kind: "keychain",
      cause: "keychain_access",
    });
    expect(repoLoadProblem({ kind: "token_rejected", message: "401" })).toMatchObject({
      kind: "cause",
    });
  });

  it("returns the switched-on targets when every account loaded", () => {
    const result = loadTargets(
      [
        { account: "a", repos: ["o/one", "o/two"] },
        { account: "b", repos: [] },
      ],
      [{ account_id: "a", full_name: "o/one" }],
    );
    expect(result.kind === "targets" ? result.targets.map(targetKey) : null).toEqual(["a/o/two"]);
  });
});

describe("serviceAction (#714)", () => {
  it("never reports an unsupported service as already present", () => {
    expect(serviceAction({ services_supported: false, service: "unsupported" })).toBe(
      "unsupported",
    );
    expect(serviceAction({ services_supported: false, service: "installed" })).toBe("unsupported");
    expect(serviceAction({ services_supported: true, service: "unsupported" })).toBe("unsupported");
    expect(serviceAction({ services_supported: true, service: "installed" })).toBe("present");
    expect(serviceAction({ services_supported: true, service: "missing" })).toBe("install");
  });

  it("installs again a classifier that is registered but does not answer", () => {
    const status = { services_supported: true, service: "installed" } as const;
    expect(serviceAction({ ...status, classifier: null })).toBe("install");
    expect(serviceAction({ ...status, classifier: {} })).toBe("present");
    // Switched off on purpose (#737): not answering is no fault then.
    expect(serviceAction({ ...status, classifier: null, service_off: true })).toBe("present");
  });
});

describe("service rows show the service that really failed", () => {
  const EIO =
    "launchctl bootstrap gui/501 /Users/x/Library/LaunchAgents/de.gitoodo.app.daemon.plist: Bootstrap failed: 5: Input/output error";
  // The onboarding on the studio Mac: the classifier did not load, the dispatcher ran.
  const AFTER = {
    services_supported: true,
    service: "installed",
    classifier: null,
    dispatcher_service: "installed",
    dispatcher_running: true,
  } as const;

  it("names the service a failed call reports, else the one it was for", () => {
    expect(
      serviceFailure({ kind: "orchestrator", message: `classifier: ${EIO}` }, "dispatcher"),
    ).toEqual({ service: "classifier", detail: EIO });
    expect(serviceFailure({ message: "dispatcher did not start" }, "dispatcher")).toEqual({
      service: "dispatcher",
      detail: "dispatcher did not start",
    });
    expect(serviceFailure("boom", "classifier")).toEqual({ service: "classifier", detail: "boom" });
  });

  it("puts the classifier's load failure on the classifier row, not the dispatcher's", () => {
    // Installing the dispatcher reloaded the classifier, which failed: the call was the
    // dispatcher's, the failure is the classifier's.
    const failure = serviceFailure({ message: `classifier: ${EIO}` }, "dispatcher");
    const classifier = serviceRow("classifier", AFTER, failure, { state: "done" });
    const dispatcher = serviceRow("dispatcher", AFTER, failure, { state: "failed" });
    expect(classifier).toEqual({ state: "failed", cause: "not_loaded", detail: EIO });
    expect(dispatcher).toEqual({ state: "done" });
  });

  it("reads the rows again from the real state, so a retry that worked clears them", () => {
    const up = {
      ...AFTER,
      classifier: {
        version: "0.1.0",
        secret_backend: "keychain",
        errors: [],
        approvals_needed: [],
        polled: true,
      },
    };
    expect(serviceRow("classifier", up, undefined, { state: "failed" })).toEqual({ state: "done" });
    expect(serviceRow("classifier", up, undefined, { state: "skipped" })).toEqual({
      state: "skipped",
    });
  });

  it("explains a service that is down without a failed call", () => {
    expect(serviceRow("classifier", AFTER, undefined, { state: "skipped" })).toEqual({
      state: "failed",
      cause: "not_answering",
    });
    expect(
      serviceRow("dispatcher", { ...AFTER, dispatcher_running: false }, undefined, {
        state: "done",
      }),
    ).toEqual({ state: "failed", cause: "not_running" });
    expect(
      serviceRow("classifier", { ...AFTER, service: "missing" }, undefined, { state: "done" }),
    ).toEqual({ state: "failed", cause: "not_installed" });
    const late = { service: "classifier", detail: "classifier did not answer in time" } as const;
    expect(serviceRow("classifier", AFTER, late, { state: "failed" })).toMatchObject({
      cause: "not_answering",
    });
  });

  it("keeps what the run found when the build has no services or the checks failed", () => {
    expect(serviceRow("classifier", AFTER, undefined, { state: "unsupported" })).toEqual({
      state: "unsupported",
    });
    expect(
      serviceRow("dispatcher", { ...AFTER, dispatcher_service: "unsupported" }, undefined, {
        state: "failed",
      }),
    ).toEqual({ state: "failed" });
    expect(serviceRow("classifier", null, undefined, { state: "done" })).toEqual({
      state: "done",
    });
    const failure = { service: "classifier", detail: EIO } as const;
    expect(serviceRow("classifier", null, failure, { state: "failed" })).toEqual({
      state: "failed",
      cause: "not_loaded",
      detail: EIO,
    });
  });
});

describe("tally and retry", () => {
  const targets = [
    { account: "a", repo: "o/one" },
    { account: "a", repo: "o/two" },
  ];

  it("counts done and skipped as done, failed apart", () => {
    expect(
      tally({ "a/o/one": { state: "done" }, "a/o/two": { state: "failed", part: "clone" } }),
    ).toEqual({ done: 1, failed: 1 });
  });

  it("retries only the failed repos", () => {
    expect(
      retryTargets(targets, { "a/o/one": { state: "done" }, "a/o/two": { state: "failed" } }),
    ).toEqual([targets[1]]);
  });

  it("runs all when nothing failed", () => {
    expect(retryTargets(targets, {})).toEqual(targets);
  });
});

describe("setupPercent", () => {
  it("counts handled repos, failed ones included, and rounds", () => {
    expect(setupPercent({}, 34)).toBe(0);
    const rows = {
      a: { state: "done" },
      b: { state: "skipped" },
      c: { state: "failed" },
      d: { state: "working" },
      e: { state: "waiting" },
    } as const;
    expect(setupPercent(rows, 6)).toBe(50);
    expect(setupPercent({ a: { state: "done" } }, 3)).toBe(33);
  });

  it("is full when there is nothing to set up", () => {
    expect(setupPercent({}, 0)).toBe(100);
  });
});
