import { beforeEach, describe, expect, it } from "vitest";
import type { ReplyReminder } from "../../core/replyApi";
import { setLanguage } from "../../i18n";
import { replyStage } from "../overview/replyModel";
import { reminderItem, reminderKey, reminderTitle, shownReminders } from "./replyReminderModel";

const DUE: ReplyReminder = {
  account: "nas",
  repo: "team/widget",
  number: 101,
  title: "Fixed crash on start",
  reporter: "Jana Weber",
  mail: true,
  state: "due",
  since: 1_700_000_000,
};

describe("the reminder to reply (#2066)", () => {
  beforeEach(() => {
    setLanguage("en");
  });

  it("names the reporter, or the reporter in general", () => {
    expect(reminderTitle(DUE)).toBe("Reply to Jana Weber pending");
    expect(reminderTitle({ reporter: null })).toBe("Reply to the reporter pending");
    expect(reminderTitle({ reporter: "  " })).toBe("Reply to the reporter pending");
    setLanguage("de");
    expect(reminderTitle(DUE)).toBe("Antwort an Jana Weber steht aus");
  });

  it("opens the reply sheet on the closed issue, so the stage is done", () => {
    const item = reminderItem(DUE);
    expect(item).toMatchObject({ account: "nas", repo: "team/widget", number: 101, kind: "issue" });
    expect(replyStage(item, false, 0, null)).toBe("done");
  });

  it("shows only due reminders the person has not settled here", () => {
    const open: ReplyReminder = { ...DUE, number: 7, state: "open" };
    const other: ReplyReminder = { ...DUE, number: 103, mail: false };
    expect(shownReminders([DUE, open, other], new Set()).map((r) => r.number)).toEqual([101, 103]);
    expect(shownReminders([DUE, other], new Set([reminderKey(DUE)])).map((r) => r.number)).toEqual([
      103,
    ]);
  });
});
