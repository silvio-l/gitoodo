import { expect, test } from "vitest";
import type { Session } from "./client";
import { keepReply, keptReply } from "./page";

test("keeps a page's last reply for its pairing only", () => {
  const first = {} as Session;
  const second = {} as Session;
  const at = new Date(2026, 10, 25, 12, 0);
  expect(keptReply(first, '{"op":"releases"}')).toBeNull();
  keepReply(first, '{"op":"releases"}', { repos: [] }, at);
  expect(keptReply(first, '{"op":"releases"}')).toEqual({ value: { repos: [] }, at });
  expect(keptReply(first, '{"op":"repos"}')).toBeNull();
  expect(keptReply(second, '{"op":"releases"}')).toBeNull();
});
