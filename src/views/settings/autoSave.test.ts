import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { setLanguage, tIn } from "../../i18n";
import { SaveQueue, listLines, sameList, textChanged, type SaveState } from "./autoSave";
import { SaveStatus } from "./SaveStatus";

/** A save the test settles by hand. */
function deferred() {
  let resolve: () => void = () => undefined;
  let reject: (err: unknown) => void = () => undefined;
  const promise = new Promise<void>((ok, fail) => {
    resolve = ok;
    reject = fail;
  });
  return { promise, resolve, reject };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe("save queue (#935)", () => {
  it("runs one save at a time, in order", async () => {
    const states: SaveState[] = [];
    const queue = new SaveQueue((s) => states.push(s));
    const order: string[] = [];
    const first = deferred();
    queue.run("a", () => {
      order.push("a");
      return first.promise;
    });
    queue.run("b", () => {
      order.push("b");
      return Promise.resolve();
    });
    await settle();
    // "b" waits for "a".
    expect(order).toEqual(["a"]);
    expect(queue.busy).toBe(true);
    first.resolve();
    await settle();
    expect(order).toEqual(["a", "b"]);
    expect(queue.busy).toBe(false);
    expect(states).toEqual(["saving", "saved"]);
  });

  it("runs only the newest waiting value of a field, never an older one after it", async () => {
    const queue = new SaveQueue(() => undefined);
    const written: number[] = [];
    const first = deferred();
    queue.run("days", () => {
      written.push(1);
      return first.promise;
    });
    for (const value of [2, 3, 4])
      queue.run("days", () => {
        written.push(value);
        return Promise.resolve();
      });
    first.resolve();
    await settle();
    expect(written).toEqual([1, 4]);
  });

  it("keeps a failed save for Try again and reports the failure", async () => {
    const states: SaveState[] = [];
    const queue = new SaveQueue((s) => states.push(s));
    let attempts = 0;
    const task = () => {
      attempts += 1;
      return attempts === 1 ? Promise.reject(new Error("offline")) : Promise.resolve();
    };
    queue.run("human", task);
    await settle();
    expect(queue.current).toBe("failed");
    queue.retry();
    await settle();
    expect(attempts).toBe(2);
    expect(queue.current).toBe("saved");
    expect(states).toEqual(["saving", "failed", "saving", "saved"]);
  });

  it("drops a failure once a newer value of the same field saved", async () => {
    const queue = new SaveQueue(() => undefined);
    queue.run("x", () => Promise.reject(new Error("refused")));
    await settle();
    expect(queue.current).toBe("failed");
    queue.run("x", () => Promise.resolve());
    await settle();
    expect(queue.current).toBe("saved");
    // Nothing is left to retry: the newer value is stored.
    let again = false;
    queue.retry();
    await settle();
    queue.run("y", () => {
      again = true;
      return Promise.resolve();
    });
    await settle();
    expect(again).toBe(true);
    expect(queue.current).toBe("saved");
  });

  it("stays failed while another field still failed", async () => {
    const queue = new SaveQueue(() => undefined);
    queue.run("a", () => Promise.reject(new Error("no")));
    queue.run("b", () => Promise.resolve());
    await settle();
    expect(queue.current).toBe("failed");
  });
});

describe("waiting for the saves before leaving (#1321)", () => {
  it("settles at once while nothing runs", async () => {
    const queue = new SaveQueue(() => undefined);
    await expect(queue.settled()).resolves.toBe("idle");
  });

  it("settles after the running and waiting saves, with how they ended", async () => {
    const queue = new SaveQueue(() => undefined);
    const first = deferred();
    queue.run("a", () => first.promise);
    queue.run("b", () => Promise.reject(new Error("disk full")));
    let ended: SaveState | null = null;
    void queue.settled().then((state) => {
      ended = state;
    });
    await settle();
    expect(ended).toBeNull();
    first.resolve();
    await settle();
    expect(ended).toBe("failed");
    // Still failed for a later ask, until "Try again" succeeds.
    await expect(queue.settled()).resolves.toBe("failed");
  });
});

describe("text field rules (#935)", () => {
  it("saves a text only when it differs once trimmed", () => {
    expect(textChanged("  eva ", "eva")).toBe(false);
    expect(textChanged("", "")).toBe(false);
    expect(textChanged("maik", "eva")).toBe(true);
    expect(textChanged("", "eva")).toBe(true);
  });

  it("reads a list field as trimmed lines without blanks and repeats", () => {
    expect(listLines(" ci/test \n\n lint\r\nci/test\n  ")).toEqual(["ci/test", "lint"]);
    expect(listLines("")).toEqual([]);
    expect(sameList(["a", "b"], ["a", "b"])).toBe(true);
    expect(sameList(["a", "b"], ["b", "a"])).toBe(false);
    expect(sameList([], ["a"])).toBe(false);
  });
});

describe("save status line (#935)", () => {
  it("shows a quiet Saved as a polite status, and nothing while idle", () => {
    setLanguage("en");
    const saved = renderToStaticMarkup(
      createElement(SaveStatus, { state: "saved", onRetry: () => undefined, testId: "p" }),
    );
    expect(saved).toContain('role="status"');
    expect(saved).toContain('aria-live="polite"');
    expect(saved).toContain(tIn("en", "repoSettings.saved"));
    const idle = renderToStaticMarkup(
      createElement(SaveStatus, { state: "idle", onRetry: () => undefined, testId: "p" }),
    );
    expect(idle).not.toContain(tIn("en", "repoSettings.saved"));
    // The line keeps its place, so the page does not jump when "Saved" appears.
    expect(idle).toContain('data-testid="p-saved"');
  });

  it("shows a failure as an error bar with Try again at the panel", () => {
    setLanguage("en");
    const html = renderToStaticMarkup(
      createElement(SaveStatus, {
        state: "failed",
        onRetry: () => undefined,
        testId: "p",
        message: "The merge style could not be saved.",
      }),
    );
    expect(html).toContain('data-testid="p-error"');
    expect(html).toContain("The merge style could not be saved.");
    expect(html).toContain(tIn("en", "settings.retry"));
  });
});
