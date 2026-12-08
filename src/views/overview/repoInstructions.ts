import { dispatcherWorkers, instructWorker } from "../../core/api";
import type { DispatcherWorker } from "../../core/types";
import { parseWorkerKey } from "../dashboard/workerGrid";

/** Exact repository and account, on this dispatcher host only. */
export function localRecipients(
  workers: readonly DispatcherWorker[],
  account: string,
  repo: string,
) {
  return workers.filter((worker) => {
    const key = parseWorkerKey(worker.issue);
    return worker.host === "local" && key?.account === account && key.repo === repo;
  });
}

/**
 * The local sessions of `account`/`repo` that can take an instruction now. `offline` when the
 * dispatcher is not running or does not answer: nothing was sent, so this is no delivery failure.
 */
export async function loadRecipients(
  account: string,
  repo: string,
): Promise<{ readonly workers: readonly DispatcherWorker[]; readonly offline: boolean }> {
  try {
    const reply = await dispatcherWorkers();
    if (reply.state !== "running") return { workers: [], offline: true };
    return { workers: localRecipients(reply.workers, account, repo), offline: false };
  } catch {
    return { workers: [], offline: true };
  }
}

export interface InstructionReceipt {
  readonly key: string;
  readonly delivered: boolean;
  readonly halfTyped: boolean;
}

/** Recheck the selected sessions before delivery. Never retry an uncertain write. */
export async function sendInstructions(
  recipients: readonly DispatcherWorker[],
  text: string,
): Promise<readonly InstructionReceipt[]> {
  const current = await dispatcherWorkers();
  return Promise.all(
    recipients.map(async (target) => {
      const exists =
        current.state === "running" &&
        current.workers.some(
          (worker) =>
            worker.issue === target.issue &&
            worker.host === "local" &&
            worker.worker === target.worker &&
            worker.started_at === target.started_at,
        );
      if (!exists) return { key: target.issue, delivered: false, halfTyped: false };
      try {
        await instructWorker(target.issue, text);
        return { key: target.issue, delivered: true, halfTyped: false };
      } catch (error: unknown) {
        const halfTyped =
          typeof error === "object" &&
          error !== null &&
          "reason" in error &&
          error.reason === "half_typed";
        return { key: target.issue, delivered: false, halfTyped };
      }
    }),
  );
}
