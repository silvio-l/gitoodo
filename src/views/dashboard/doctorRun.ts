// Reads every source of the chat's `/doctor` once and turns them into the checklist. Only the
// existing commands are asked; the forge check runs in the core, so no token reaches this side.

import { agentList } from "../../core/agent";
import { stepAgent } from "../../core/aiModels";
import { doctorForges, getSettings, skillCatalog } from "../../core/api";
import { workerSkillTarget } from "../settings/setup";
import { health, type HealthInput } from "../status/model";
import { readSources } from "../status/useHealth";
import { doctorReport, type DoctorReport } from "./doctor";

export interface DoctorSync {
  readonly sync: HealthInput["sync"];
  readonly accounts: readonly { readonly id: string; readonly label: string }[];
}

function value<T>(result: PromiseSettledResult<T>): T | null {
  return result.status === "fulfilled" ? result.value : null;
}

/** Runs every check once; never rejects, a failed source shows as "not checked". */
export async function readDoctor({ sync, accounts }: DoctorSync): Promise<DoctorReport> {
  const settings = await getSettings().catch(() => null);
  const workerAgent = stepAgent(settings?.ai, "orchestrator");
  const [sources, agents, skill, forges] = await Promise.allSettled([
    readSources(),
    agentList(),
    skillCatalog(workerSkillTarget(workerAgent)),
    doctorForges(),
  ]);
  const read = value(sources);
  const now = Date.now();
  return doctorReport({
    setup: read?.setup ?? null,
    health: health({
      setup: read?.setup ?? null,
      setupAt: read?.setupAt ?? null,
      activity: read?.activity ?? { classifier: [], dispatcher: [] },
      workers: read?.workers ?? null,
      dispatcher: read?.dispatcher ?? null,
      paused: read?.paused ?? null,
      hygiene: read?.hygiene ?? null,
      sync,
    }),
    agents: value(agents),
    workerAgent,
    skill: value(skill),
    forges: value(forges),
    accounts,
    at: now,
  });
}
