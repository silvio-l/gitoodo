import { describe, expect, it } from "vitest";
import type { ReadModel, RepoModel } from "../core/types";
import { classifierPass, passKnows } from "./classifierPass";
import type { LoadProgress } from "./loading";
import { passLine, syncLine } from "./loadLine";

const repo = (name: string, polled: string | null = null): RepoModel => ({
  account_id: "acc",
  full_name: name,
  state: "active",
  issues: [],
  polled_at: polled,
});

const AT = "2026-11-20T08:00:00Z";
const running: ReadModel = {
  polled_at: null,
  repos: [repo("o/a", AT), repo("o/b"), repo("o/c"), repo("o/d")],
};
const through: ReadModel = { polled_at: AT, repos: running.repos };
const done: LoadProgress = {
  complete: true,
  total: 4,
  loaded: 4,
  unknownAccounts: 0,
  fromEarlier: false,
};

describe("classifier pass (#1421, #1422)", () => {
  it("counts the repositories read in this run until the pass is through", () => {
    const pass = classifierPass(running);
    expect(pass).toMatchObject({ complete: false, done: 1, total: 4, polledAt: null });
    expect(passKnows(pass, { account: "acc", repo: "o/a" })).toBe(true);
    expect(passKnows(pass, { account: "acc", repo: "o/b" })).toBe(false);
    expect(passKnows(pass, null)).toBe(false);
    const end = classifierPass(through);
    expect(end).toMatchObject({ complete: true, done: 4, polledAt: Date.parse(AT) });
    expect(passKnows(end, null)).toBe(true);
  });

  it("a model kept from an earlier run is not known: the queue is not empty, it is read", () => {
    const kept = classifierPass({ polled_at: null, repos: [repo("o/a"), repo("o/b")] });
    expect(passLine(kept)).toEqual({ done: 0, total: 2, percent: 0 });
  });

  it("waits for a classifier that did not answer yet, never for one that is not there", () => {
    expect(passKnows(undefined, null)).toBe(false);
    expect(passLine(undefined)).toEqual({ done: 0, total: null, percent: null });
    expect(passKnows(null, null)).toBe(true);
    expect(passLine(null)).toBeNull();
  });

  it("the status bar says synced only once the window and the classifier are through", () => {
    const loading: LoadProgress = { ...done, complete: false, loaded: 1 };
    expect(syncLine(loading, classifierPass(through))).toEqual({
      done: 1,
      total: 4,
      percent: 25,
    });
    expect(syncLine(done, classifierPass(running))).toEqual({ done: 1, total: 4, percent: 25 });
    expect(syncLine(done, classifierPass(through))).toBeNull();
    expect(syncLine(done, null)).toBeNull();
  });
});

describe("classifier pass count against its plan (#1421)", () => {
  // A first start without a kept model: the model holds only what is read so far.
  const growing: ReadModel = { polled_at: null, repos: [repo("o/a", AT), repo("o/b", AT)] };

  it("counts against the planned total, not the repositories seen so far", () => {
    const pass = classifierPass(growing, { running: true, unlisted: 0, planned: 23, read: 2 });
    expect(pass).toMatchObject({ done: 2, total: 23, finishing: false });
    expect(passLine(pass)).toEqual({ done: 2, total: 23, percent: 8 });
  });

  it("knows no total while an account is not listed, and none from a growing model alone", () => {
    expect(
      classifierPass(growing, { running: true, unlisted: 1, planned: 3, read: 2 }),
    ).toMatchObject({ done: 0, total: 0 });
    expect(classifierPass(growing, null)).toMatchObject({ done: 0, total: 0, finishing: false });
    expect(passLine(classifierPass(growing, null))).toEqual({
      done: 0,
      total: null,
      percent: null,
    });
  });

  it("past the last repository it finishes, without a full count", () => {
    const pass = classifierPass(growing, {
      running: true,
      unlisted: 0,
      planned: 2,
      read: 2,
      finishing: true,
    });
    expect(pass.finishing).toBe(true);
    expect(passLine(pass)).toEqual({ done: 0, total: null, percent: null });
  });
});
