import { expect, it } from "vitest";
import { oldestId, textFolds, visible, withPage } from "./historyModel";

const comment = (id: number) => ({
  id,
  body: "hello",
  author: "alice",
  created_at: "2026-11-25T10:00:00Z",
  html_url: "",
});

it("keeps older pages when the latest comments refresh and counts hidden comments once", () => {
  const first = withPage(null, { body: "issue", comments: [comment(3)], older: 2 });
  const older = withPage(first, { comments: [comment(1), comment(2)], older: 0 });
  const refreshed = withPage(older, {
    body: "edited",
    comments: [comment(3), comment(4)],
    older: 2,
  });
  expect(oldestId(refreshed)).toBe(1);
  expect(refreshed.body).toBe("edited");
  expect(visible(refreshed, 2)).toEqual({ comments: [comment(3), comment(4)], hidden: 2 });
  expect(textFolds("short")).toBe(false);
  expect(textFolds("line\n".repeat(14))).toBe(true);
});
