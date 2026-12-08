import { describe, expect, it } from "vitest";
import { chordsOf, matchShortcut, TAB_SHORTCUTS } from "../../ui/shortcuts";
import { reachableTab, visibleTabs } from "./tabs";

describe("shell tabs", () => {
  it("shows the chat tab only in orchestrator mode", () => {
    // The overview leads, then "All repositories" (#880).
    expect(visibleTabs(false)).toEqual(["home", "dashboard", "questions"]);
    expect(visibleTabs(true)).toEqual(["home", "dashboard", "questions", "chat"]);
  });

  it("gives every visible tab the digit of its position", () => {
    for (const tabs of [visibleTabs(false), visibleTabs(true)]) {
      tabs.forEach((tab, index) => {
        const event = {
          key: String(index + 1),
          code: "",
          metaKey: false,
          ctrlKey: false,
          altKey: false,
          shiftKey: false,
        };
        const id = matchShortcut(event, "shell", { mac: false, typing: false });
        expect(id === null ? null : TAB_SHORTCUTS[id as keyof typeof TAB_SHORTCUTS]).toBe(tab);
      });
    }
    const ids = Object.keys(TAB_SHORTCUTS) as (keyof typeof TAB_SHORTCUTS)[];
    expect(ids.map((id) => chordsOf(id, false)[0]?.key)).toEqual(["1", "2", "3", "4"]);
  });

  it("leaves a hidden chat tab for the start page once the mode is known", () => {
    expect(reachableTab("chat", false)).toBe("home");
    expect(reachableTab("chat", true)).toBe("chat");
    expect(reachableTab("questions", false)).toBe("questions");
    expect(reachableTab("chat", null)).toBeNull();
  });

  it("lists the start page as the first entry in both modes", () => {
    expect(reachableTab("home", false)).toBe("home");
    expect(reachableTab("home", true)).toBe("home");
    expect(visibleTabs(false)[0]).toBe("home");
    expect(visibleTabs(true)[0]).toBe("home");
  });
});
