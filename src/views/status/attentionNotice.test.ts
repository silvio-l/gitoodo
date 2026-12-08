import { describe, expect, it } from "vitest";
import { newAttention } from "./attentionNotice";
import { attentionParts, type ComponentHealth, type Health } from "./model";

function part(
  id: ComponentHealth["id"],
  state: ComponentHealth["state"],
  problem: "token_rejected" | "network" | null,
  account: string | null = "acc",
): ComponentHealth {
  return {
    id,
    state,
    lastActivity: null,
    version: null,
    lastError:
      problem === null
        ? null
        : {
            problem,
            subject: account,
            at: null,
            action:
              account === null
                ? { kind: "claude_login" }
                : problem === "network"
                  ? { kind: "restart_service", service: "classifier" }
                  : { kind: "sign_in", account },
          },
  };
}

function health(components: ComponentHealth[]): Health {
  return { components, failing: [] };
}

describe("attention (#885)", () => {
  it("announces a problem that needs the user once, and again after it cleared", () => {
    const broken = health([part("app_sync", "needs_you", "token_rejected")]);
    const first = newAttention(broken, new Set());
    expect(first.fresh.map((p) => p.id)).toEqual(["app_sync"]);
    expect(newAttention(broken, first.open).fresh).toEqual([]);
    const cleared = newAttention(health([part("app_sync", "running", null)]), first.open);
    expect(cleared.fresh).toEqual([]);
    expect(newAttention(broken, cleared.open).fresh).toHaveLength(1);
  });

  it("does not announce errors Gitoodo recovers from", () => {
    expect(newAttention(health([part("classifier", "error", "network")]), new Set()).fresh).toEqual(
      [],
    );
  });

  it("shows a repo the problems of its account and those of no account", () => {
    const all = health([
      part("app_sync", "needs_you", "token_rejected", "acc"),
      part("keychain", "needs_you", "token_rejected", "other"),
      part("workers", "needs_you", "token_rejected", null),
      part("dispatcher", "running", null),
    ]);
    expect(attentionParts(all, "acc").map((p) => p.id)).toEqual(["app_sync", "workers"]);
    expect(attentionParts(all, null).map((p) => p.id)).toEqual(["app_sync", "keychain", "workers"]);
  });
});
