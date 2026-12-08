import { describe, expect, it } from "vitest";
import { LANGS, tIn } from "../../i18n";
import type { QuestionEntry } from "../../core/types";
import { buildAnswer } from "../../question/answer";
import type { BlockKind, QuestionBlock } from "../../question/types";
import { toCoreAnswers } from "../detail/model";
import * as intake from "./intake";
import {
  EMPTY_SESSION,
  GROUP_UNDO_MS,
  UNDO_MS,
  approvalAnswer,
  createOutbox,
  decide,
  decideGroup,
  focused,
  groupIntake,
  followUpParent,
  intakeItems,
  isDeletedAuthor,
  pendingGroup,
  isIntakeApproval,
  keyAction,
  markFailed,
  markSent,
  move,
  takeDue,
  undecided,
  undo,
  undoKey,
  type IntakeItem,
  type IntakeSession,
} from "./intake";
import type { QuestionItem } from "./model";

function block(id: string, kind: BlockKind = "approval"): QuestionBlock {
  return {
    version: 2,
    origin: "strict",
    id,
    kind,
    mention: "maintainer",
    addressee: "maintainer",
    context: [],
    deadline: undefined,
    questions: [{ number: 1, kind: "yesno", text: "Should Gitoodo work on it?", recommended: [] }],
  };
}

function question(
  repo: string,
  number: number,
  since: number,
  blocks: QuestionBlock[],
  author?: string,
): QuestionItem {
  const entry: QuestionEntry = {
    repo,
    number,
    title: `t${String(number)}`,
    ...(author === undefined ? {} : { author }),
    url: `https://forge.example/${repo}/issues/${String(number)}`,
    last_commenter: "bot",
    waiting_since: new Date(since).toISOString(),
    blocks,
    kind: "issue",
    body: "",
    comments: [],
  };
  return { account: "acc", entry, since };
}

const open = () => true;

function three(): IntakeItem[] {
  return intakeItems(
    [
      question("o/a", 1, 300, [block("intake-approval-1")], "x"),
      question("o/a", 2, 100, [block("intake-approval-1")], "y"),
      question("o/b", 3, 200, [block("intake-approval-2")], "z"),
    ],
    open,
  );
}

describe("answers for many in a bundle", () => {
  it("offers one pair in the bar for a single group", () => {
    for (const grouping of ["repo", "author"] as const) {
      expect(intake.bundleAnswers(1, grouping)).toEqual({
        yes: "questions.intakeGroupYes",
        no: "questions.intakeGroupNo",
        perGroup: false,
      });
    }
  });

  it("keeps each group's pair with several and words the bar's apart", () => {
    const repos = intake.bundleAnswers(2, "repo");
    expect(repos.perGroup).toBe(true);
    expect(repos.yes).toBe("questions.intakeAllReposYes");
    expect(repos.no).toBe("questions.intakeAllReposNo");
    expect(intake.bundleAnswers(3, "author").yes).toBe("questions.intakeAllAuthorsYes");
    for (const language of LANGS) {
      for (const key of [repos.yes, repos.no] as const) {
        expect(tIn(language, key)).not.toBe(tIn(language, "questions.intakeGroupYes"));
        expect(tIn(language, key)).not.toBe(tIn(language, "questions.intakeGroupNo"));
      }
      expect(tIn(language, "questions.followUpStopAsking")).not.toBe(
        "questions.followUpStopAsking",
      );
    }
  });
});

describe("follow-ups proposed by workers (#950)", () => {
  it("reads the parent from the dispatcher's marker, else null", () => {
    expect(followUpParent("Text\n<!-- gitoodo:follow-up parent=1498 -->")).toBe("#1498");
    // #2683: a follow-up from another repository names it.
    expect(
      followUpParent("Text\n<!-- gitoodo:follow-up parent=42 repo=o/app worker=w depth=1 -->"),
    ).toBe("o/app#42");
    // A part of a split issue (#1012) belongs to its parent the same way.
    expect(followUpParent("Text\n<!-- gitoodo:part parent=1012 index=0 worker=w -->")).toBe(
      "#1012",
    );
    expect(followUpParent("Mentions gitoodo:follow-up in prose")).toBeNull();
    expect(followUpParent("")).toBeNull();
  });

  it("marks an approval item as follow-up only with the marker", () => {
    const followUp = question("o/a", 9, 10, [block("intake-approval-1")], "bot");
    const items = intakeItems(
      [
        {
          ...followUp,
          entry: { ...followUp.entry, body: "x\n<!-- gitoodo:follow-up parent=7 -->" },
        },
        question("o/a", 10, 20, [block("intake-approval-1")], "stranger"),
      ],
      open,
    );
    expect(items.map((i) => [i.number, i.parent])).toEqual([
      [9, "#7"],
      [10, null],
    ]);
  });
});

describe("intakeItems", () => {
  it("keeps only open intake approvals, longest waiting first", () => {
    const items = intakeItems(
      [
        question("o/a", 1, 300, [block("intake-approval-1")], "stranger"),
        question("o/a", 2, 100, [block("intake-approval-1")]),
        question("o/b", 3, 100, [block("intake-approval-1")], "other"),
        // Not intake approvals: a worker question, the milestone question, a clarification.
        question("o/a", 4, 50, [block("q1", "worker")]),
        question("o/a", 5, 50, [block("intake-milestone-1")]),
        question("o/a", 6, 50, [block("intake-clarify-1", "clarification")]),
        // An older approval followed by a newer worker question: only the newest block counts.
        question("o/a", 7, 50, [block("intake-approval-1"), block("q2", "worker")]),
        question("o/a", 8, 50, [block("intake-approval-1")], "answered"),
      ],
      (item) => item.entry.number !== 8,
    );
    expect(items.map((i) => [i.repo, i.number])).toEqual([
      ["o/a", 2],
      ["o/b", 3],
      ["o/a", 1],
    ]);
    expect(items[2]).toMatchObject({
      author: "stranger",
      title: "t1",
      blockId: "intake-approval-1",
      kind: "issue",
      account: "acc",
    });
    expect(items[0]?.author).toBe("");
  });

  it("recognises only the classifier's yes/no approval", () => {
    expect(isIntakeApproval(block("intake-approval-3"))).toBe(true);
    expect(isIntakeApproval(block("intake-approval-3", "worker"))).toBe(false);
    expect(isIntakeApproval(undefined)).toBe(false);
    const choice: QuestionBlock = {
      ...block("intake-approval-1"),
      questions: [
        {
          number: 1,
          kind: "single",
          text: "Which?",
          recommended: [],
          options: [
            { key: "a", label: "A", consequence: undefined },
            { key: "b", label: "B", consequence: undefined },
          ],
        },
      ],
    };
    expect(isIntakeApproval(choice)).toBe(false);
  });
});

describe("keyboard flow", () => {
  it("starts on the first item with nothing answered", () => {
    const items = three();
    expect(focused(items, EMPTY_SESSION)?.number).toBe(2);
    expect(EMPTY_SESSION.waiting).toEqual([]);
  });

  it("moves to the next unanswered item after each answer and wraps round", () => {
    const items = three();
    const [first, second, third] = items.map((i) => i.key);
    let s: IntakeSession = EMPTY_SESSION;
    s = move(items, s, 1);
    expect(focused(items, s)?.key).toBe(second);
    s = decide(items, s, second ?? "", false, 0);
    expect(focused(items, s)?.key).toBe(third);
    s = decide(items, s, third ?? "", true, 1);
    // Wraps round to the skipped first item.
    expect(focused(items, s)?.key).toBe(first);
    s = decide(items, s, first ?? "", true, 2);
    expect(focused(items, s)).toBeNull();
    expect(s.waiting.map((d) => [d.key, d.yes])).toEqual([
      [second, false],
      [third, true],
      [first, true],
    ]);
  });

  it("arrow keys skip without answering, in both directions", () => {
    const items = three();
    let s = move(items, EMPTY_SESSION, -1);
    expect(focused(items, s)?.number).toBe(1);
    s = move(items, s, 1);
    expect(focused(items, s)?.number).toBe(2);
    expect(s.waiting).toEqual([]);
  });

  it("maps keys to actions; Enter and Space never answer", () => {
    const press = (
      key: string,
      mods: Partial<Record<"metaKey" | "ctrlKey" | "altKey", boolean>> = {},
    ) => keyAction({ key, metaKey: false, ctrlKey: false, altKey: false, ...mods });
    expect(press("y")).toBe("yes");
    expect(press("J")).toBe("yes");
    expect(press("n")).toBe("no");
    expect(press("u")).toBe("undo");
    expect(press("Backspace")).toBe("undo");
    expect(press("z", { metaKey: true })).toBe("undo");
    expect(press("z", { ctrlKey: true })).toBe("undo");
    expect(press("ArrowDown")).toBe("next");
    expect(press("ArrowUp")).toBe("previous");
    expect(press("Enter")).toBeNull();
    expect(press(" ")).toBeNull();
    expect(press("a")).toBeNull();
    expect(press("y", { metaKey: true })).toBeNull();
    expect(press("n", { ctrlKey: true })).toBeNull();
  });
});

describe("undo", () => {
  it("takes back the newest answer inside the window and focuses it again", () => {
    const items = three();
    const [first, second] = items.map((i) => i.key);
    let s = decide(items, EMPTY_SESSION, first ?? "", true, 1_000);
    s = decide(items, s, second ?? "", false, 2_000);
    s = undo(s, 2_000 + UNDO_MS - 1);
    expect(s.waiting.map((d) => d.key)).toEqual([first]);
    expect(focused(items, s)?.key).toBe(second);
    // The first answer's window passed: undo leaves it.
    expect(undo(s, 1_000 + UNDO_MS)).toBe(s);
  });

  it("undoes one row by its own button and never an answer being sent", () => {
    const items = three();
    const [first, second] = items.map((i) => i.key);
    let s = decide(items, EMPTY_SESSION, first ?? "", true, 0);
    s = decide(items, s, second ?? "", true, 10);
    s = undoKey(s, first ?? "", 100);
    expect(s.waiting.map((d) => d.key)).toEqual([second]);
    const { session } = takeDue(s, 10 + UNDO_MS);
    expect(session.sending.map((d) => d.key)).toEqual([second]);
    expect(undoKey(session, second ?? "", 10 + UNDO_MS)).toBe(session);
    expect(undo(session, 10 + UNDO_MS)).toBe(session);
  });

  it("sends only after the undo window, or all at once when the view closes", () => {
    const items = three();
    const [first, second] = items.map((i) => i.key);
    let s = decide(items, EMPTY_SESSION, first ?? "", true, 0);
    s = decide(items, s, second ?? "", false, 3_000);
    expect(takeDue(s, UNDO_MS - 1).due).toEqual([]);
    const due = takeDue(s, UNDO_MS);
    expect(due.due.map((d) => d.key)).toEqual([first]);
    expect(due.session.waiting.map((d) => d.key)).toEqual([second]);
    const flushed = takeDue(due.session, UNDO_MS, true);
    expect(flushed.due.map((d) => [d.key, d.yes])).toEqual([[second, false]]);
    let done = markSent(flushed.session, second ?? "");
    done = markSent(done, first ?? "");
    expect(done.sending).toEqual([]);
    expect(undecided(items, done).map((i) => i.number)).toEqual([1]);
  });

  it("a failed post needs a new explicit answer", () => {
    const items = three();
    const [first] = items.map((i) => i.key);
    let s = decide(items, EMPTY_SESSION, first ?? "", true, 0);
    s = takeDue(s, UNDO_MS).session;
    s = markFailed(s, first ?? "");
    expect(s.failed).toEqual([first]);
    expect(undecided(items, s).map((i) => i.key)).toContain(first);
    // Nothing is re-sent on its own: the item waits for the user again.
    expect(takeDue(s, 10 * UNDO_MS, true).due).toEqual([]);
    s = decide(items, s, first ?? "", false, 20_000);
    expect(s.failed).toEqual([]);
  });
});

describe("safety", () => {
  it("answers exactly one item per call and never an answered or unknown one", () => {
    const items = three();
    const [first] = items.map((i) => i.key);
    const s = decide(items, EMPTY_SESSION, first ?? "", true, 0);
    expect(s.waiting).toHaveLength(1);
    expect(decide(items, s, first ?? "", false, 1)).toBe(s);
    expect(decide(items, s, "acc\u0000o/zz#9", true, 1)).toBe(s);
    expect(undecided(items, s)).toHaveLength(2);
  });

  it("has no default answer and starts empty", () => {
    const exported = Object.keys(intake);
    expect(exported.filter((name) => /default|preselect/i.test(name))).toEqual([]);
    expect(EMPTY_SESSION).toEqual({ waiting: [], sending: [], sent: [], failed: [], cursor: null });
  });

  it("posts the explicit answer through the normal answer format", () => {
    const answer = approvalAnswer({ key: "k", yes: false, at: 0 });
    expect(answer).toEqual([{ kind: "yesno", number: 1, yes: false }]);
    const built = buildAnswer(block("intake-approval-2"), [
      { number: 1, value: { kind: "yesno", value: "yes" } },
    ]);
    expect(built).toEqual({
      ok: true,
      body: '<!-- gitoodo:answer v2 id="intake-approval-2" -->\n1 yes',
    });
    expect(toCoreAnswers([{ number: 1, value: { kind: "yesno", value: "yes" } }])).toEqual(
      approvalAnswer({ key: "k", yes: true, at: 0 }),
    );
  });
});

describe("createOutbox", () => {
  const sendAll = async (
    post: (item: IntakeItem) => Promise<{ created_at: string }>,
    remember: readonly IntakeItem[],
    yes = true,
  ) => {
    const outbox = createOutbox(post);
    const items = three();
    remember.forEach(outbox.remember);
    const key = items[0]?.key ?? "";
    outbox.change((s) => decide(items, s, key, yes, 0));
    const { session, due } = takeDue(outbox.get(), 0, true);
    outbox.change(() => session);
    const sent: string[] = [];
    await Promise.all(
      due.map((d) =>
        outbox.send(d, (item, at) => {
          sent.push(`${item.repo}#${String(item.number)} ${at}`);
        }),
      ),
    );
    return { outbox, key, sent };
  };

  it("counts an answer another client gave first as done, not failed (#1873)", async () => {
    const { outbox, key, sent } = await sendAll(
      () => Promise.reject(Object.assign(new Error("already"), { kind: "already_answered" })),
      three(),
    );
    expect(outbox.get().sent).toEqual([key]);
    expect(outbox.get().failed).toEqual([]);
    expect(sent).toEqual([]);
  });

  it("counts an answer as sent only after the post succeeded", async () => {
    const posted: string[] = [];
    const { outbox, key, sent } = await sendAll((item) => {
      posted.push(item.blockId);
      return Promise.resolve({ created_at: "2026-11-16T10:00:00Z" });
    }, three());
    expect(posted).toEqual(["intake-approval-1"]);
    expect(outbox.get().sent).toEqual([key]);
    expect(outbox.get().failed).toEqual([]);
    expect(sent).toEqual(["o/a#2 2026-11-16T10:00:00Z"]);
  });

  it("keeps a failed post as failed, so the row asks again", async () => {
    const { outbox, key, sent } = await sendAll(
      () => Promise.reject(new Error("forbidden")),
      three(),
    );
    expect(outbox.get().sent).toEqual([]);
    expect(outbox.get().sending).toEqual([]);
    expect(outbox.get().failed).toEqual([key]);
    expect(sent).toEqual([]);
    // The failure outlives the view: a new subscriber (the view opened again) sees it.
    let seen: readonly string[] = [];
    const stop = outbox.subscribe((s) => {
      seen = s.failed;
    });
    outbox.change((s) => ({ ...s, cursor: key }));
    stop();
    expect(seen).toEqual([key]);
  });

  it("never drops an answer silently when its item is unknown", async () => {
    let calls = 0;
    const { outbox, key } = await sendAll(() => {
      calls += 1;
      return Promise.resolve({ created_at: "x" });
    }, []);
    expect(calls).toBe(0);
    expect(outbox.get().sent).toEqual([]);
    expect(outbox.get().failed).toEqual([key]);
  });

  it("keys a re-asked approval in the same issue apart from the answered one", () => {
    const [first] = intakeItems([question("o/a", 1, 0, [block("intake-approval-1")])], open);
    const [again] = intakeItems([question("o/a", 1, 0, [block("intake-approval-2")])], open);
    expect(first?.key).not.toBe(again?.key);
  });
});

function many(): IntakeItem[] {
  return intakeItems(
    [
      question("o/a", 1, 100, [block("intake-approval-1")], "forgejo-actions"),
      question("o/a", 2, 200, [block("intake-approval-1")], "Ghost"),
      question("o/b", 3, 300, [block("intake-approval-1")], "forgejo-actions"),
      question("o/b", 4, 400, [block("intake-approval-1")], "FORGEJO-ACTIONS"),
      question("o/c", 5, 500, [block("intake-approval-1")], "lee"),
    ],
    open,
  );
}

const keysOf = (items: readonly IntakeItem[]) => items.map((i) => i.key);

describe("grouping", () => {
  it("groups by repo, largest group first, keeping the waiting order inside", () => {
    const groups = groupIntake(many(), "repo");
    expect(groups.map((g) => [g.name, g.items.map((i) => i.number)])).toEqual([
      ["o/a", [1, 2]],
      ["o/b", [3, 4]],
      ["o/c", [5]],
    ]);
  });

  it("groups by author in any case, and the same repo name of two accounts apart", () => {
    const groups = groupIntake(many(), "author");
    expect(groups.map((g) => [g.name, g.items.length])).toEqual([
      ["forgejo-actions", 3],
      ["Ghost", 1],
      ["lee", 1],
    ]);
    const other = { ...many()[0], account: "acc2", key: "other" } as IntakeItem;
    expect(groupIntake([...many(), other], "repo").map((g) => g.items.length)).toEqual([
      2, 2, 1, 1,
    ]);
  });

  it("names deleted accounts on every forge", () => {
    expect(["Ghost", "ghost"].every(isDeletedAuthor)).toBe(true);
    expect(["ghostwriter", "forgejo-actions", ""].some(isDeletedAuthor)).toBe(false);
  });
});

describe("group answers", () => {
  it("answer every open item of the group once, and none already answered", () => {
    const items = many();
    const [first, second] = keysOf(items);
    const one = decide(items, EMPTY_SESSION, first ?? "", false, 0);
    const s = decideGroup(items, one, keysOf(items), true, 10, "g1");
    expect(s.waiting.map((d) => [d.yes, d.group ?? null])).toEqual([
      [false, null],
      [true, "g1"],
      [true, "g1"],
      [true, "g1"],
      [true, "g1"],
    ]);
    expect(undecided(items, s)).toEqual([]);
    expect(s.waiting.find((d) => d.key === second)?.at).toBe(10);
    // Nothing left: unchanged; unknown keys never answer anything.
    expect(decideGroup(items, s, keysOf(items), false, 11, "g2")).toBe(s);
    expect(decideGroup(items, EMPTY_SESSION, ["acc\u0000o/zz#9"], true, 0, "g3")).toBe(
      EMPTY_SESSION,
    );
  });

  it("carry the group's note to every answer of the group, and none without one", () => {
    const items = many();
    const s = decideGroup(items, EMPTY_SESSION, keysOf(items), false, 10, "g1", "Out of scope.");
    expect(s.waiting.map((d) => d.note)).toEqual(Array(items.length).fill("Out of scope."));
    const plain = decideGroup(items, EMPTY_SESSION, keysOf(items), true, 10, "g2");
    expect(plain.waiting.every((d) => !("note" in d))).toBe(true);
  });

  it("one undo takes back the whole group, and a row only itself", () => {
    const items = many();
    const keys = keysOf(items);
    const single = decide(items, EMPTY_SESSION, keys[4] ?? "", true, 0);
    const s = decideGroup(items, single, keys.slice(0, 4), true, 100, "g1");
    expect(pendingGroup(s)).toEqual({ group: "g1", yes: true, count: 4, at: 100 });
    const back = undo(s, 100 + GROUP_UNDO_MS - 1);
    expect(back.waiting.map((d) => d.key)).toEqual([keys[4]]);
    expect(back.cursor).toBe(keys[0]);
    expect(pendingGroup(back)).toBeNull();
    // Too late: the group stays.
    expect(undo(s, 100 + GROUP_UNDO_MS)).toBe(s);
    // A row of the group takes back only itself.
    const row = undoKey(s, keys[1] ?? "", 200);
    expect(row.waiting).toHaveLength(4);
    expect(pendingGroup(row)?.count).toBe(3);
  });

  it("waits longer before sending a group answer than a single one", () => {
    const items = many();
    const keys = keysOf(items);
    const single = decide(items, EMPTY_SESSION, keys[0] ?? "", true, 0);
    const s = decideGroup(items, single, keys.slice(1), false, 0, "g1");
    expect(takeDue(s, UNDO_MS).due.map((d) => d.key)).toEqual([keys[0]]);
    expect(takeDue(s, GROUP_UNDO_MS).due).toHaveLength(5);
  });

  it("posts a large group a few at a time and still sends every answer", async () => {
    const items = many();
    let running = 0;
    let peak = 0;
    const outbox = createOutbox(async () => {
      running += 1;
      peak = Math.max(peak, running);
      await new Promise((resolve) => setTimeout(resolve, 1));
      running -= 1;
      return { created_at: "x" };
    }, 2);
    items.forEach(outbox.remember);
    outbox.change((s) => decideGroup(items, s, keysOf(items), true, 0, "g1"));
    const { session, due } = takeDue(outbox.get(), 0, true);
    outbox.change(() => session);
    await Promise.all(due.map((d) => outbox.send(d, () => undefined)));
    expect(peak).toBe(2);
    expect([...outbox.get().sent].sort()).toEqual([...keysOf(items)].sort());
  });
});
