import { beforeEach, expect, it, vi } from "vitest";
import { orchestratorChatSend, orchestratorChatStart } from "../../core/api";
import {
  chatDraft,
  clearChat,
  keepChatDraft,
  sendChat,
  startChat,
  unsentMessage,
  useChat,
} from "./chatStore";

vi.mock("../../core/api", () => ({
  orchestratorChatProposal: vi.fn(),
  orchestratorChatProposalApply: vi.fn(),
  orchestratorChatProposalDiscard: vi.fn(),
  orchestratorChatSend: vi.fn(),
  orchestratorChatStart: vi.fn(),
  orchestratorChatStop: vi.fn(),
  subscribe: vi.fn(),
}));
vi.mock("../../core/usage", () => ({ track: vi.fn() }));
vi.mock("../../state/repoWork", () => ({ announceRepoPoll: vi.fn() }));
// Read the store outside a render.
vi.mock(import("react"), async (importOriginal) => ({
  ...(await importOriginal()),
  useSyncExternalStore: <T>(_listen: unknown, read: () => T): T => read(),
}));

const refused = { kind: "orchestrator", reason: "chat_send_failed" };
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
/** Types `text` into the composer and sends it, as the composer does. */
function typeAndSend(text: string, message = text): void {
  keepChatDraft(text);
  sendChat(message, undefined, text.trim());
  keepChatDraft("");
}
/** The store outside a render (the hook reads it directly here). */
const readChat = useChat;
const users = () => readChat().entries.filter((e) => e.kind === "user");

beforeEach(async () => {
  vi.resetAllMocks();
  clearChat();
  keepChatDraft("");
  vi.mocked(orchestratorChatStart).mockResolvedValue(null);
  startChat();
  await flush();
});

it("puts the text back into the composer and offers to send it again (#1303)", async () => {
  vi.mocked(orchestratorChatSend).mockRejectedValue(refused);
  typeAndSend("Wie steht es mit #12?", "Wie steht es mit owner/repo#12?");
  expect(chatDraft()).toBe("");
  await flush();
  expect(chatDraft()).toBe("Wie steht es mit #12?");
  expect(users()).toEqual([
    expect.objectContaining({ text: "Wie steht es mit owner/repo#12?", unsent: true }),
  ]);
  expect(unsentMessage(readChat())).toEqual({
    key: users()[0]?.key,
    text: "Wie steht es mit owner/repo#12?",
  });
});

it("a command that broke on the way counts as not sent", async () => {
  vi.mocked(orchestratorChatSend).mockRejectedValue(new Error("ipc"));
  typeAndSend("Hallo");
  await flush();
  expect(readChat().failure).toBe("chat_send_failed");
  expect(chatDraft()).toBe("Hallo");
});

it("sending the restored text again uses the same entry", async () => {
  vi.mocked(orchestratorChatSend).mockRejectedValueOnce(refused).mockResolvedValue(undefined);
  typeAndSend("Hallo");
  await flush();
  typeAndSend(chatDraft());
  await flush();
  expect(users()).toEqual([expect.objectContaining({ text: "Hallo" })]);
  expect(users()[0]).not.toHaveProperty("unsent");
});

it("resending from the log takes the restored text out of the composer", async () => {
  vi.mocked(orchestratorChatSend).mockRejectedValueOnce(refused).mockResolvedValue(undefined);
  typeAndSend("Hallo");
  await flush();
  const unsent = unsentMessage(readChat());
  expect(unsent).not.toBeNull();
  if (unsent !== null) sendChat(unsent.text, unsent.key);
  expect(chatDraft()).toBe("");
  await flush();
  expect(users()).toHaveLength(1);
});

it("keeps what the user typed meanwhile", async () => {
  let reject: (err: unknown) => void = () => undefined;
  vi.mocked(orchestratorChatSend).mockReturnValue(
    new Promise((_resolve, fail) => {
      reject = fail;
    }),
  );
  typeAndSend("Erste");
  keepChatDraft("Zweite");
  reject(refused);
  await flush();
  expect(chatDraft()).toBe("Zweite");
  expect(users()[0]).toEqual(expect.objectContaining({ unsent: true }));
});

it("a sent message leaves the composer empty", async () => {
  vi.mocked(orchestratorChatSend).mockResolvedValue(undefined);
  typeAndSend("Hallo");
  await flush();
  expect(chatDraft()).toBe("");
  expect(unsentMessage(readChat())).toBeNull();
});
