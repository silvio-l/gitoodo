import { beforeEach, expect, it, vi } from "vitest";
import { dispatcherWorkers, instructWorker } from "../../core/api";
import type { DispatcherWorker } from "../../core/types";
import { loadRecipients, localRecipients, sendInstructions } from "./repoInstructions";

vi.mock("../../core/api", () => ({
  dispatcherWorkers: vi.fn(),
  instructWorker: vi.fn(),
}));
const worker = (issue: string, host = "local"): DispatcherWorker => ({
  issue,
  host,
  worker: "w",
  restarts: 0,
  started_at: 100,
});
beforeEach(() => vi.resetAllMocks());

it("limits recipients to the exact account and repository on this host", () => {
  const target = worker("acc/team/repo#1");
  expect(
    localRecipients(
      [
        target,
        worker("other/team/repo#2"),
        worker("acc/team/repo-extra#3"),
        worker("acc/team/repo#4", "remote"),
        worker("automation:triage"),
      ],
      "acc",
      "team/repo",
    ),
  ).toEqual([target]);
});

it("does not send to sessions that ended or were replaced", async () => {
  const ended = worker("acc/team/repo#1");
  const replaced = worker("acc/team/repo#2");
  vi.mocked(dispatcherWorkers).mockResolvedValue({
    state: "running",
    workers: [{ ...replaced, started_at: 200 }],
  });
  expect(await sendInstructions([ended, replaced], "hello")).toEqual([
    { key: ended.issue, delivered: false, halfTyped: false },
    { key: replaced.issue, delivered: false, halfTyped: false },
  ]);
  expect(instructWorker).not.toHaveBeenCalled();
});

it("reports partial delivery and guarded input without retrying", async () => {
  const recipients = [1, 2, 3].map((n) => worker(`acc/team/repo#${n}`));
  vi.mocked(dispatcherWorkers).mockResolvedValue({ state: "running", workers: recipients });
  vi.mocked(instructWorker)
    .mockResolvedValueOnce({} as Awaited<ReturnType<typeof instructWorker>>)
    .mockRejectedValueOnce({ reason: "half_typed" })
    .mockRejectedValueOnce(new Error("uncertain"));
  expect(await sendInstructions(recipients, "hello")).toEqual([
    { key: "acc/team/repo#1", delivered: true, halfTyped: false },
    { key: "acc/team/repo#2", delivered: false, halfTyped: true },
    { key: "acc/team/repo#3", delivered: false, halfTyped: false },
  ]);
  expect(instructWorker).toHaveBeenCalledTimes(3);
});

it("makes no writes when the dispatcher cannot be checked", async () => {
  vi.mocked(dispatcherWorkers).mockRejectedValue(new Error("offline"));
  await expect(sendInstructions([worker("acc/team/repo#1")], "hello")).rejects.toThrow("offline");
  expect(instructWorker).not.toHaveBeenCalled();
});

it("tells a dispatcher that is not running apart from a failed delivery", async () => {
  vi.mocked(dispatcherWorkers).mockResolvedValue({ state: "offline", workers: [] });
  await expect(loadRecipients("acc", "team/repo")).resolves.toEqual({
    workers: [],
    offline: true,
  });
  vi.mocked(dispatcherWorkers).mockRejectedValue(new Error("no answer"));
  await expect(loadRecipients("acc", "team/repo")).resolves.toEqual({
    workers: [],
    offline: true,
  });
  const own = worker("acc/team/repo#1");
  vi.mocked(dispatcherWorkers).mockResolvedValue({
    state: "running",
    workers: [own, worker("other/team/repo#2")],
  });
  await expect(loadRecipients("acc", "team/repo")).resolves.toEqual({
    workers: [own],
    offline: false,
  });
  expect(instructWorker).not.toHaveBeenCalled();
});
