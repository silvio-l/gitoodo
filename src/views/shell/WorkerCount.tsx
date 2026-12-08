// The status bar's worker count (`workerPlaces.ts`): "Worker: 3 von 5 · 2 frei", the machines in
// its tooltip, a click opens the sessions of all repositories.

import { usageGates } from "../../core/agentUsage";
import type { DispatcherStatusReply } from "../../core/types";
import { t } from "../../i18n";
import { useControlState, isHalted } from "../../state/halt";
import { useRouter } from "../../state/router";
import { useNow } from "../../state/sync";
import { gateText } from "../overview/RepoSessions";
import { workerCount, workerCountTexts } from "./workerPlaces";

/** `reply`: the shell's dispatcher status, polled once for the header and the status bar. */
export function WorkerCount({
  reply,
  orchestrator,
}: {
  readonly reply: DispatcherStatusReply | null;
  readonly orchestrator: boolean;
}) {
  const { showBoard } = useRouter();
  const halted = isHalted(useControlState());
  const now = useNow();
  const count = workerCount(reply, orchestrator, halted);
  // Every agent waits for its usage while issues are ready: the same line the sessions show.
  const gates = usageGates(reply, now);
  const waits =
    gates === null
      ? []
      : [`${t("workers.gateTitle")} ${gates.map((gate) => gateText(gate, now)).join(" · ")}`];
  const texts = workerCountTexts(count, waits);
  if (texts === null) return null;
  return (
    <button
      type="button"
      className="shell__workers"
      data-kind={count.kind}
      title={texts.title}
      onClick={() => {
        showBoard("sessions");
      }}
      data-testid="shell-workers"
    >
      <span className="shell__workers-lead">{texts.lead}</span>
      {texts.rest !== null && (
        <span className="shell__workers-rest">
          {" · "}
          {texts.rest}
        </span>
      )}
    </button>
  );
}
