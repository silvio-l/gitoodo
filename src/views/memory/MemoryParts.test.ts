import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type {
  MemoryEntry,
  MemoryVersion,
  OptimizeChange,
  OptimizeCut,
  OptimizeRun,
} from "../../core/memoryApi";
import { inLanguage } from "../../i18n";
import { HistoryList } from "./MemoryDialogs";
import {
  DiffView,
  EntryRow,
  RunCard,
  type ChangeAsk,
  type EntryActions,
  type RunActions,
} from "./MemoryParts";

const nothing = () => undefined;
const ENTRY_ACTIONS: EntryActions = {
  onEdit: nothing,
  onHistory: nothing,
  onStatus: nothing,
  onPin: nothing,
  onRemove: nothing,
  onAskDelete: nothing,
  onCancelDelete: nothing,
  onDelete: nothing,
  onToggle: nothing,
  onAskComment: nothing,
  onCancelComment: nothing,
  onReview: nothing,
};
const RUN_ACTIONS: RunActions = {
  onApprove: nothing,
  onReject: nothing,
  onUndo: nothing,
  onRejectCut: nothing,
  onApproveCut: nothing,
  onUndoCut: nothing,
  onAskDelete: nothing,
  onAskComment: nothing,
  onCancelAsk: nothing,
  onRemoveEntries: nothing,
  onReview: nothing,
};

function entry(more: Partial<MemoryEntry> = {}): MemoryEntry {
  return {
    id: 7,
    scope: { type: "repo", account: "gh", repo: "acme/app" },
    kind: "location",
    text: "Dev forge token: login keychain, service forge-dev",
    origin: "worker",
    status: "active",
    pinned: false,
    use_count: 3,
    last_used: null,
    created: "2026-11-01T00:00:00Z",
    updated: "2026-11-01T00:00:00Z",
    version: 1,
    tokens: 12,
    note: null,
    seen_in: 1,
    ...more,
  };
}

function row(
  e: MemoryEntry,
  confirming = false,
  archiveView = false,
  selected = false,
  commenting = false,
): string {
  return inLanguage("en", () =>
    renderToStaticMarkup(
      createElement(EntryRow, {
        entry: e,
        repos: [],
        busy: false,
        confirming,
        commenting,
        selected,
        archiveView,
        actions: ENTRY_ACTIONS,
      }),
    ),
  );
}

const has = (html: string, testId: string) => html.includes(`data-testid="${testId}"`);
const ID = "settings-memory-entry-7";

describe("memory entry row (#2075)", () => {
  it("shows kind, scope, tokens and the actions of an active entry", () => {
    const html = row(entry());
    expect(html).toContain("Location");
    expect(html).toContain("acme/app");
    expect(html).toContain("≈ 12 tokens");
    expect(html).toContain("used 3 times");
    for (const action of ["select", "edit", "pin", "history", "remove"]) {
      expect(has(html, `${ID}-${action}`), action).toBe(true);
    }
    // One person-facing Remove (#2236): no separate archive, discard or delete.
    for (const gone of ["archive", "discard", "delete"]) {
      expect(has(html, `${ID}-${gone}`), gone).toBe(false);
    }
    expect(html).toContain('aria-label="Remove entry #7"');
    expect(has(html, `${ID}-approve`)).toBe(false);
    expect(has(html, `${ID}-status`)).toBe(false);
    expect(html).not.toContain("aria-pressed");
  });

  it("offers confirm and remove for a proposal and marks it as waiting", () => {
    const html = row(entry({ status: "proposed", seen_in: 2 }));
    expect(html).toContain("memory-entry--waiting");
    expect(has(html, `${ID}-approve`)).toBe(true);
    expect(has(html, `${ID}-remove`)).toBe(true);
    expect(has(html, `${ID}-pin`)).toBe(false);
    expect(html).toContain("proposed by workers in 2 issues");
    expect(html).toContain("chip--waiting");
  });

  it("says why a disputed entry is in doubt and offers to keep using it", () => {
    const html = row(entry({ status: "disputed", note: "acme/app#3: port moved" }));
    expect(html).toContain("Disputed: acme/app#3: port moved");
    expect(has(html, `${ID}-keep-using`)).toBe(true);
  });

  it("restores an archived entry; pinned ones carry their mark", () => {
    const archived = row(entry({ status: "archived" }));
    expect(has(archived, `${ID}-restore`)).toBe(true);
    expect(has(archived, `${ID}-remove`)).toBe(false);
    const pinned = row(entry({ pinned: true }));
    expect(has(pinned, `${ID}-pinned`)).toBe(true);
    expect(pinned).toContain("Unpin");
  });

  it("deletes for good only in the archive view, and asks first", () => {
    const archived = entry({ status: "archived" });
    expect(has(row(archived), `${ID}-delete`)).toBe(false);
    expect(has(row(archived, false, true), `${ID}-delete`)).toBe(true);
    expect(has(row(entry(), false, true), `${ID}-delete`)).toBe(false);
    const html = row(archived, true, true);
    expect(html).toContain("Delete 1 entry for good, history included? This cannot be undone.");
    expect(has(html, `${ID}-delete-confirm`)).toBe(true);
    expect(has(html, `${ID}-edit`)).toBe(false);
  });

  it("takes a note for the next optimisation on an entry in use", () => {
    expect(has(row(entry()), `${ID}-comment`)).toBe(true);
    expect(row(entry())).toContain('aria-label="Comment on entry #7"');
    expect(has(row(entry({ status: "proposed" })), `${ID}-comment`)).toBe(true);
    expect(has(row(entry({ status: "archived" })), `${ID}-comment`)).toBe(false);
    expect(has(row(entry({ status: "disputed", note: "x" })), `${ID}-comment`)).toBe(false);
    const open = row(entry(), false, false, false, true);
    expect(has(open, `${ID}-comment-form`)).toBe(true);
    expect(open).toContain("Your note for the next optimisation");
    expect(open).toContain("0 of 500 characters");
    // The save waits for a text; the other actions wait for the note.
    expect(open).toMatch(/<button[^>]*disabled=""[^>]*data-testid="[^"]*-comment-form-save"/u);
    expect(has(open, `${ID}-edit`)).toBe(false);
  });

  it("shows a waiting note with Withdraw, and edits it in place", () => {
    const noted = entry({ review: "The port changed to 3000." });
    const html = row(noted);
    expect(html).toContain("Your note: The port changed to 3000.");
    expect(has(html, `${ID}-review-withdraw`)).toBe(true);
    const open = row(noted, false, false, false, true);
    expect(has(open, `${ID}-review`)).toBe(false);
    expect(open).toContain(">The port changed to 3000.</textarea>");
    expect(open).toContain("25 of 500 characters");
  });

  it("ticks an entry for the selection", () => {
    const html = row(entry(), false, false, true);
    expect(html).toMatch(/type="checkbox"[^>]*aria-label="Select entry #7"[^>]*checked=""/u);
  });
});

describe("memory diff (#2075)", () => {
  it("marks removed and added lines for eyes and screen readers", () => {
    const html = inLanguage("en", () =>
      renderToStaticMarkup(createElement(DiffView, { diff: "- long\n+ short", testId: "d" })),
    );
    expect(html).toContain("<del>long</del>");
    expect(html).toContain("<ins>short</ins>");
    expect(html).toContain('<span class="visually-hidden">removed: </span>');
    expect(html).toContain('<span class="visually-hidden">new: </span>');
  });
});

const RUN: OptimizeRun = {
  id: 4,
  at: "2026-11-24T10:00:00Z",
  skipped: ["change 9: no such entry"],
  savings: { applied: 9, pending: 5, cuts: 3 },
  changes: [
    {
      index: 1,
      action: "shorten",
      entries: [{ id: 2, version: 1, text: "long", status: "active", pinned: true, human: true }],
      text: "short",
      reason: "wordy",
      tokens_before: 10,
      tokens_after: 5,
      protected: true,
      state: "pending",
      note: null,
      diff: "- long\n+ short",
    },
    {
      index: 2,
      action: "archive",
      entries: [{ id: 3, version: 1, text: "old", status: "active", pinned: false, human: false }],
      text: null,
      reason: "unused",
      tokens_before: 9,
      tokens_after: 0,
      protected: false,
      state: "applied",
      note: null,
      diff: "- old",
    },
    {
      index: 3,
      action: "conflict",
      entries: [
        { id: 5, version: 1, text: "port 3300", status: "active", pinned: false, human: false },
        { id: 6, version: 1, text: "port 3000", status: "active", pinned: false, human: false },
      ],
      text: null,
      reason: "two ports",
      tokens_before: 0,
      tokens_after: 0,
      protected: false,
      state: "reported",
      note: null,
      diff: "",
    },
  ],
  cuts: [
    {
      index: 1,
      rule: "ask",
      text: "Ask.",
      reason: "same",
      tokens_before: 6,
      tokens_after: 3,
      diff: "- Ask a person.\n+ Ask.",
      state: "proposed",
    },
  ],
};

describe("memory optimisation run (#2075)", () => {
  const html = inLanguage("en", () =>
    renderToStaticMarkup(
      createElement(RunCard, { run: RUN, busy: false, open: true, actions: RUN_ACTIONS }),
    ),
  );
  const run = "settings-memory-run-4";

  it("sums up what it saved and what waits", () => {
    expect(html).toContain("9 tokens saved · 2 wait for you");
    expect(html).toContain("Gitoodo did not take 1 invalid proposal.");
    expect(html).toContain("<details");
    expect(html).toContain(" open");
  });

  it("lets a person apply or discard a waiting change and undo an applied one", () => {
    expect(has(html, `${run}-change-1-approve`)).toBe(true);
    expect(has(html, `${run}-change-1-reject`)).toBe(true);
    expect(html).toContain("saves 5 tokens");
    expect(html).toContain("Protected");
    expect(has(html, `${run}-change-2-undo`)).toBe(true);
    expect(has(html, `${run}-change-2-approve`)).toBe(false);
  });

  it("only reports a contradiction, with both texts", () => {
    expect(html).toContain("Contradiction between #5, #6");
    expect(html).toContain("port 3300");
    expect(has(html, `${run}-change-3-approve`)).toBe(false);
  });

  it("offers to apply a rule cut on this device, or to discard it", () => {
    expect(html).toContain("Shorter worker rule “ask”");
    expect(has(html, `${run}-cut-1-approve`)).toBe(true);
    expect(has(html, `${run}-cut-1-reject`)).toBe(true);
    expect(html).toContain("every future worker brief on this device");
    expect(html).not.toContain("pull request");
  });

  it("answers a change by deleting its entry or by a note", () => {
    expect(has(html, `${run}-change-1-delete`)).toBe(true);
    expect(has(html, `${run}-change-1-comment`)).toBe(true);
    // Applied: undone, not deleted; a contradiction takes a note, its entries are not deleted.
    expect(has(html, `${run}-change-2-delete`)).toBe(false);
    expect(has(html, `${run}-change-3-comment`)).toBe(true);
    expect(has(html, `${run}-change-3-delete`)).toBe(false);
    expect(html).toContain(">Delete entry<");
  });

  it("discards everything waiting at once, rule cuts included, and lists it first", () => {
    // One waiting change and one proposed cut: two wait, so Discard all shows; Apply all needs
    // two waiting changes.
    expect(has(html, `${run}-reject-all`)).toBe(true);
    expect(has(html, `${run}-approve-all`)).toBe(false);
    const order = [`${run}-change-1"`, `${run}-cut-1"`, `${run}-change-2"`, `${run}-change-3"`].map(
      (id) => html.indexOf(id),
    );
    expect(order.every((i) => i >= 0)).toBe(true);
    expect([...order].sort((a, b) => a - b)).toEqual(order);
  });
});

describe("memory history (#2075)", () => {
  const version = (n: number, more: Partial<MemoryVersion>): MemoryVersion => ({
    version: n,
    at: "2026-11-24T10:00:00Z",
    change: "edited",
    origin: "human",
    scope: { type: "global" },
    kind: "fact",
    text: `text ${String(n)}`,
    status: "active",
    pinned: false,
    note: null,
    ...more,
  });

  it("lists the newest first and offers to restore every older version", () => {
    const html = inLanguage("en", () =>
      renderToStaticMarkup(
        createElement(HistoryList, {
          versions: [version(2, {}), version(1, { change: "created", origin: "worker" })],
          repos: [],
          busy: false,
          onRevert: nothing,
        }),
      ),
    );
    expect(html).toContain("Version 2: edited by you");
    expect(html).toContain("Version 1: created by a worker");
    expect(html).toContain("Current version");
    expect(has(html, "settings-memory-version-1-revert")).toBe(true);
    expect(has(html, "settings-memory-version-2-revert")).toBe(false);
  });
});

function first<T>(items: readonly T[]): T {
  const [item] = items;
  if (item === undefined) throw new Error("the fixture has none");
  return item;
}

describe("answering the optimisation (rule cuts, delete, note)", () => {
  const base = first(RUN.changes);
  const change = (more: Partial<OptimizeChange>): OptimizeChange => ({ ...base, ...more });
  const cut = (more: Partial<OptimizeCut>): OptimizeCut => ({
    ...first(RUN.cuts),
    ...more,
  });
  const card = (
    changes: readonly OptimizeChange[],
    cuts: readonly OptimizeCut[] = [],
    asking: ChangeAsk = null,
  ) =>
    inLanguage("en", () =>
      renderToStaticMarkup(
        createElement(RunCard, {
          run: { ...RUN, changes, cuts, skipped: [] },
          busy: false,
          open: true,
          asking,
          actions: RUN_ACTIONS,
        }),
      ),
    );
  const id = "settings-memory-run-4-change-1";
  const cutId = "settings-memory-run-4-cut-1";

  it("asks inline before deleting a change's entries, without a dialog", () => {
    const html = card([change({})], [], { change: 1, kind: "delete" });
    expect(html).toContain(
      "Delete 1 entry? They go to the archive with their history; “Undo” brings them back.",
    );
    expect(has(html, `${id}-delete-confirm`)).toBe(true);
    expect(has(html, `${id}-keep`)).toBe(true);
    expect(has(html, `${id}-approve`)).toBe(false);
    const merge = card([
      change({
        action: "merge",
        entries: [...base.entries, { ...first(base.entries), id: 9 }],
      }),
    ]);
    expect(merge).toContain(">Delete entries<");
  });

  it("opens the note under the change", () => {
    const html = card([change({})], [], { change: 1, kind: "comment" });
    expect(has(html, `${id}-comment-form`)).toBe(true);
    expect(html).toContain("rewrite, archive, or keep with a reason");
    expect(has(html, `${id}-approve`)).toBe(false);
  });

  it("shows a change set aside by a note, and the note an answer replies to", () => {
    const aside = card([change({ state: "revisit", review: "Strata is gone." })]);
    expect(aside).toContain("Set aside");
    expect(aside).toContain("Your note: Strata is gone.");
    expect(has(aside, `${id}-approve`)).toBe(false);
    expect(has(aside, `${id}-delete`)).toBe(true);
    expect(has(aside, `${id}-review-withdraw`)).toBe(false);
    const refine = card([change({ state: "revisit", review: "Strata is gone." })], [], {
      change: 1,
      kind: "comment",
    });
    expect(refine).toContain(">Strata is gone.</textarea>");

    // A rewrite answering a note on a worker's entry: it waits, but is not marked protected.
    const answer = card([
      change({
        action: "rewrite",
        review: "Strata is gone.",
        protected: true,
        entries: [{ ...first(base.entries), pinned: false, human: false }],
        tokens_before: 5,
        tokens_after: 9,
      }),
    ]);
    expect(answer).toContain("Rewrite #2");
    expect(answer).toContain("Your note: Strata is gone.");
    expect(answer).toContain("costs 4 more tokens");
    expect(answer).not.toContain("Protected");
    expect(has(answer, `${id}-approve`)).toBe(true);
  });

  it("shows a kept entry with its reason, still open to delete", () => {
    const html = card([
      change({ action: "keep", state: "reported", diff: "", reason: "used yesterday" }),
    ]);
    expect(html).toContain("Keep #2");
    expect(html).toContain("used yesterday");
    expect(html).not.toContain("saves");
    expect(has(html, `${id}-delete`)).toBe(true);
    expect(has(html, `${id}-approve`)).toBe(false);
  });

  it("undoes a deletion", () => {
    const html = card([change({ state: "removed", was: "pending" })]);
    expect(html).toContain("Deleted");
    expect(has(html, `${id}-undo`)).toBe(true);
    expect(has(html, `${id}-delete`)).toBe(false);
  });

  it("undoes an applied cut, reapplies an undone one and only explains a stale one", () => {
    const applied = card([], [cut({ state: "applied" })]);
    expect(applied).toContain("Applied");
    expect(has(applied, `${cutId}-undo`)).toBe(true);
    expect(has(applied, `${cutId}-approve`)).toBe(false);
    const undone = card([], [cut({ state: "undone", note: "replaced by cut 1 of run 5" })]);
    expect(has(undone, `${cutId}-approve`)).toBe(true);
    expect(undone).toContain("replaced by cut 1 of run 5");
    const stale = card(
      [],
      [cut({ state: "stale", note: "Gitoodo's own text of rule ask changed" })],
    );
    expect(stale).toContain("Outdated");
    expect(has(stale, `${cutId}-note`)).toBe(true);
    expect(has(stale, `${cutId}-approve`)).toBe(false);
    expect(has(stale, `${cutId}-undo`)).toBe(false);
  });
});
