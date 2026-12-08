import { describe, expect, it } from "vitest";
import {
  demoOwnSessionList,
  demoOwnSessionReconnect,
  demoOwnSessionStart,
  demoSessionOptions,
} from "./ownSessions";

describe("demo own sessions", () => {
  it("offers Antigravity among ready session agents and marks unready ones", () => {
    const options = demoSessionOptions();
    const byKind = new Map(options.agents.map((a) => [a.kind, a]));
    expect(byKind.get("claude_code")?.ready).toBe(true);
    expect(byKind.get("codex")?.ready).toBe(true);
    expect(byKind.get("antigravity")?.ready).toBe(true);
    expect(byKind.get("gemini")?.ready).toBe(false);
    expect(byKind.get("opencode")?.ready).toBe(false);
    expect(byKind.get("pi")?.ready).toBe(false);
  });

  it("a reconnected session takes the old one's place with its folder, branch and start", () => {
    const old = demoOwnSessionStart("acc", "o/reconnect", "worktree", "claude_code", 7);
    const session = demoOwnSessionReconnect(old.id);
    expect(session.id).not.toBe(old.id);
    expect(session.key).toBe(`own:${session.id}`);
    expect(session.network_lost).toBe(false);
    expect(session.detached).toBe(false);
    expect({
      ...session,
      id: old.id,
      key: old.key,
      network_lost: undefined,
      detached: undefined,
    }).toEqual({
      ...old,
      network_lost: undefined,
      detached: undefined,
    });
    expect(demoOwnSessionList("acc", "o/reconnect").map((s) => s.id)).toEqual([session.id]);
    expect(() => demoOwnSessionReconnect(old.id)).toThrow();
  });
});
