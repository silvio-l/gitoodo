import { describe, expect, it } from "vitest";
import { t } from "../../i18n";
import { QUEUE_ROWS, queueEntryDescription, shownQueue } from "./RepoSessions";

describe("shownQueue (#977)", () => {
  it("shows the next four and all of them once unfolded", () => {
    const queue = [1, 2, 3, 4, 5, 6, 7];
    expect(QUEUE_ROWS).toBe(4);
    expect(shownQueue(queue, false)).toEqual([1, 2, 3, 4]);
    expect(shownQueue(queue, true)).toEqual(queue);
    expect(shownQueue([1, 2], false)).toEqual([1, 2]);
  });
});

describe("queueEntryDescription (#1076)", () => {
  it("announces the browser only for an entry that leaves the app", () => {
    expect(queueEntryDescription(true, null)).toBe(t("workers.queueOpensBrowser"));
    expect(queueEntryDescription(true, "Fehler: x")).toBe(
      `${t("workers.queueOpensBrowser")}. Fehler: x`,
    );
    expect(queueEntryDescription(false, "Fehler: x")).toBe("Fehler: x");
    expect(queueEntryDescription(false, null)).toBeUndefined();
  });
});
