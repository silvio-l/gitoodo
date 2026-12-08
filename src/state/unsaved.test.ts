import { afterEach, describe, expect, it, vi } from "vitest";
import { holdSaves, holdTyped, saveBeforeQuit } from "./unsaved";

describe("saveBeforeQuit (#1346)", () => {
  const offs: (() => void)[] = [];
  afterEach(() => {
    for (const off of offs.splice(0)) off();
    vi.useRealTimers();
  });

  it("saves typed text before it waits for the saves", async () => {
    const order: string[] = [];
    let queued = false;
    offs.push(
      holdSaves(() => {
        order.push(queued ? "wait-after-typed" : "wait-too-early");
        return Promise.resolve();
      }),
    );
    offs.push(
      holdTyped(() => {
        queued = true;
        order.push("typed");
      }),
    );
    await saveBeforeQuit();
    expect(order).toEqual(["typed", "wait-after-typed"]);
  });

  it("waits until the saves are done", async () => {
    let done = false;
    let finish: () => void = () => undefined;
    offs.push(
      holdSaves(
        () =>
          new Promise<void>((resolve) => {
            finish = () => {
              done = true;
              resolve();
            };
          }),
      ),
    );
    const quit = saveBeforeQuit();
    await Promise.resolve();
    finish();
    await quit;
    expect(done).toBe(true);
  });

  it("quits anyway when a save hangs or a field fails", async () => {
    vi.useFakeTimers();
    offs.push(holdSaves(() => new Promise(() => undefined)));
    offs.push(
      holdTyped(() => {
        throw new Error("broken field");
      }),
    );
    let quit = false;
    const waiting = saveBeforeQuit(1_000).then(() => {
      quit = true;
    });
    await vi.advanceTimersByTimeAsync(999);
    expect(quit).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    await waiting;
    expect(quit).toBe(true);
  });

  it("forgets fields and panels that are gone", async () => {
    const flush = vi.fn();
    const off = holdTyped(flush);
    off();
    await saveBeforeQuit();
    expect(flush).not.toHaveBeenCalled();
  });
});
