import { describe, expect, it } from "vitest";
import type { DispatcherStatus } from "../../core/types";
import { inLanguage, LANGS, t, tFor, tp } from "../../i18n";
import type { ComponentHealth, Health } from "./model";
import { phoneStatus, phoneStatusKey, type PhoneStatusInput } from "./phoneStatus";

function part(
  id: ComponentHealth["id"],
  state: ComponentHealth["state"],
  over: Partial<ComponentHealth> = {},
): ComponentHealth {
  return { id, state, lastActivity: null, version: null, lastError: null, ...over };
}

function health(parts: ComponentHealth[]): Health {
  return {
    components: parts,
    failing: parts.filter((p) => p.state === "error" || p.state === "needs_you").map((p) => p.id),
    paused: false,
  };
}

const dispatcher = { workers: 2, max_workers: 4, queued: 3 } as DispatcherStatus;
const day = {
  classifier: { polls: 10, errors: 1, starts: 0, refused: 0 },
  dispatcher: { polls: 0, errors: 2, starts: 5, refused: 0 },
} as unknown as PhoneStatusInput["day"];

function input(parts: ComponentHealth[], over: Partial<PhoneStatusInput> = {}): PhoneStatusInput {
  return {
    health: health(parts),
    services: null,
    orchestrator: true,
    dispatcher,
    day,
    readAt: 1_800_000_000_000,
    accounts: [],
    ...over,
  };
}

const signedOut = part("app_sync", "needs_you", {
  lastError: {
    problem: "agent_login",
    subject: null,
    at: null,
    action: { kind: "claude_login" },
  },
});

describe("phoneStatus", () => {
  it("words every line, its problem and what to do at the computer in every language", () => {
    const shown = t("health.title");
    const page = phoneStatus(
      input([signedOut, part("dispatcher", "running"), part("workers", "idle")]),
    );
    expect(page.summary).toBe("needs");
    expect(page.count).toBe(1);
    expect(page.rows.map((r) => [r.id, r.state])).toEqual([
      ["app_sync", "needs_you"],
      ["dispatcher", "running"],
      ["workers", "idle"],
    ]);
    expect(Object.keys(page.texts).sort()).toEqual([...LANGS].sort());
    const de = page.texts.de;
    expect(de.rows["app_sync"]?.name).toBe(tFor("de", "health.componentAppSync"));
    expect(de.rows["app_sync"]?.state).toBe(tFor("de", "health.stateNeedsYou"));
    expect(de.rows["app_sync"]?.reason).toBe(tFor("de", "health.problemAgentLogin"));
    expect(de.rows["app_sync"]?.todo).toBe(
      tFor("de", "health.phoneTodo", { action: tFor("de", "services.loginAction") }),
    );
    expect(page.texts.en.rows["app_sync"]?.reason).toBe(tFor("en", "health.problemAgentLogin"));
    // The window keeps its own language.
    expect(t("health.title")).toBe(shown);
    // A line that is fine says nothing more.
    expect(de.rows["dispatcher"]).toEqual({
      name: tFor("de", "health.componentDispatcher"),
      state: tFor("de", "health.stateRunning"),
    });
  });

  it("names the key figures the desktop knows and leaves out the others", () => {
    const page = phoneStatus(input([part("app_sync", "running")]));
    expect(page.summary).toBe("ok");
    expect(page.figures).toEqual([
      { id: "workers", value: 2 },
      { id: "starts", value: 5 },
      { id: "errors", value: 3 },
    ]);
    expect(page.texts.en.figures["workers"]).toEqual({
      label: tFor("en", "health.figureWorkers"),
      value: `2 ${tFor("en", "health.figureWorkersOf", { max: 4 })}`,
      hint: inLanguage("en", () => tp("health.figureQueue", 3)),
    });
    // Direct mode has no workers; without records there is no day.
    const direct = phoneStatus(input([part("app_sync", "running")], { orchestrator: false }));
    expect(direct.figures.map((f) => f.id)).toEqual(["errors"]);
    const fresh = phoneStatus(input([part("app_sync", "running")], { day: null }));
    expect(fresh.figures.map((f) => f.id)).toEqual(["workers"]);
  });

  it("says a note but not a step's last activity, whose age changes with every read", () => {
    const page = phoneStatus(
      input([
        part("app_sync", "running"),
        part("workers", "idle", { note: { kind: "paused" } }),
        part("triage", "running", {
          note: {
            kind: "step_activity",
            issue: "a/o/r#4",
            at: Date.now() - 120_000,
            waiting: 0,
            current: null,
            held: false,
            system: null,
          },
        }),
      ]),
    );
    expect(page.texts.de.rows["workers"]?.reason).toBe(tFor("de", "health.notePaused"));
    expect(page.texts.de.rows["workers"]?.todo).toBeUndefined();
    expect(page.texts.de.rows["triage"]?.reason).toBeUndefined();
  });

  it("changes its key with the page, not with the time of the read", () => {
    const parts = [part("app_sync", "running")];
    const first = phoneStatus(input(parts));
    const later = phoneStatus(input(parts, { readAt: 1_800_000_060_000 }));
    expect(phoneStatusKey(later)).toBe(phoneStatusKey(first));
    expect(phoneStatusKey(phoneStatus(input([signedOut])))).not.toBe(phoneStatusKey(first));
  });
});
