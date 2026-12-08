import { describe, expect, it } from "vitest";
import type { TerminalEvent } from "../../core/types";
import { demoAttach, demoDetach, demoResize } from "./terminals";

function text(event: TerminalEvent | undefined): string {
  if (event?.kind !== "output") return "";
  return new TextDecoder().decode(Uint8Array.from(atob(event.data), (c) => c.charCodeAt(0)));
}

describe("demo terminal of an own session (#991)", () => {
  it("draws the welcome screen, then redraws for every new size the view sends", () => {
    const events: TerminalEvent[] = [];
    const id = demoAttach("own:w-1", false, (event) => {
      events.push(event as TerminalEvent);
    });
    expect(events.map((e) => e.kind)).toEqual(["output", "size"]);
    expect(text(events[0])).toContain("Welcome!");

    // Maximized: the view is larger, the agent gets the size and fills it.
    events.length = 0;
    demoResize(id, 180, 50);
    expect(events[0]).toEqual({ kind: "size", cols: 180, rows: 50 });
    const screen = text(events[1]);
    expect(screen).toContain("─".repeat(178));
    expect(screen.split("\r\n")).toHaveLength(50);

    // Detached, nothing answers any more.
    demoDetach(id);
    events.length = 0;
    demoResize(id, 80, 24);
    expect(events).toEqual([]);
  });
});
