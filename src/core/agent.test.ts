import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  agentErrorReason,
  onAgentChatEvent,
  agentChatSend,
  agentChatStart,
  agentChatStop,
  agentParseDraft,
  agentList,
  agentStatus,
  type AgentChatArgs,
} from "./agent";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const listen = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/event", () => ({ listen }));

describe("agent commands", () => {
  beforeEach(() => {
    invoke.mockReset();
    invoke.mockResolvedValue(undefined);
  });

  it("uses the command names and argument shapes of the Rust side", async () => {
    const args: AgentChatArgs = {
      repo: "acme/shop",
      issue_number: 17,
      issue_title: "Pick storage",
      question: { number: 1, kind: "text", text: "Why?", recommended: [] },
    };
    await agentStatus();
    await agentList();
    await agentChatStart(args);
    await agentChatSend("hello");
    await agentChatStop();
    await agentParseDraft("text");
    expect(invoke.mock.calls).toEqual([
      ["agent_status"],
      ["agent_list"],
      ["agent_chat_start", { args }],
      ["agent_chat_send", { text: "hello" }],
      ["agent_chat_stop"],
      ["agent_parse_draft", { text: "text" }],
    ]);
  });

  it("rethrows a refused start so the caller can react to the reason", async () => {
    const refusal = { kind: "agent", reason: "consent_missing", message: "consent" };
    invoke.mockRejectedValue(refusal);
    await expect(agentStatus()).rejects.toBe(refusal);
    expect(agentErrorReason(refusal)).toBe("consent_missing");
    expect(agentErrorReason({ kind: "chat", reason: "x" })).toBeNull();
    expect(agentErrorReason("boom")).toBeNull();
  });

  it("delivers the payload of agent-chat-event and unsubscribes", async () => {
    const unlisten = vi.fn();
    let handler: ((e: { payload: unknown }) => void) | undefined;
    listen.mockImplementation((name: string, h: (e: { payload: unknown }) => void) => {
      expect(name).toBe("agent-chat-event");
      handler = h;
      return Promise.resolve(unlisten);
    });
    const seen: unknown[] = [];
    const stop = onAgentChatEvent((e) => seen.push(e));
    await Promise.resolve();
    handler?.({ payload: { type: "text", text: "hi" } });
    stop();
    expect(seen).toEqual([{ type: "text", text: "hi" }]);
    expect(unlisten).toHaveBeenCalled();
  });
});
