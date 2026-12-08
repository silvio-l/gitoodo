// Completing releases and release sessions in the browser demo (release management rules 9 to
// 11): the plan of the steps, a run that goes through them a step a second, the release settings
// and a release session that shows like any own session. One run of the second repository hangs
// at a store upload from the start, so "Erneut versuchen" and "Überspringen" can be tried; one of
// the third hangs at a tag made outside Gitoodo, and the second repository's next release meets
// such a tag too, so the choices of a taken tag and "Release verwerfen" can be tried. No process,
// no network.

import type {
  CompleteRequest,
  ReleaseRun,
  ReleaseStep,
  StepRun,
  TagResolution,
  TagTaken,
} from "../../core/releaseRun";
import { tagName as tagOf, type SetupTemplate } from "../../core/releaseSetup";
import type { AgentKind, ReleaseReport, SessionWorkspace } from "../../core/types";
import { demoReleaseSessionStart } from "./ownSessions";
import { releaseHandlers } from "./release";
import { demoTagPrefix } from "./releaseSetup";
import core from "./releaseTemplates.json";

type Args = Readonly<Record<string, unknown>>;

const str = (args: Args, key: string): string => {
  const value = args[key];
  return typeof value === "string" ? value : "";
};
const keyOf = (args: Args) => `${str(args, "account")}/${str(args, "repo")}`;

// The core's default steps (those of the plain setup) and default session task.
const DEFAULT_STEPS: readonly ReleaseStep[] =
  (core.templates.setups as readonly SetupTemplate[]).find((s) => s.id === "tag_and_release")
    ?.steps ?? [];
const DEFAULT_TASK = core.default_task;

const stepsOf = new Map<string, readonly ReleaseStep[]>();
const taskOf = new Map<string, string>();
const runs: ReleaseRun[] = [];
let seeded = false;
let runCount = 0;

/** The commit a release of the demo tags: the head of the default branch. */
const HEAD = "4f2c9a1e0b7d35c8a6f19e2d4b0c7a5e8f3d1b26";
/** An older commit some tags of the demo were made on outside Gitoodo. */
const OLD = "d683b736824c40b7d5c84f70737308d91f16ac6a";

/** Tags per repo (`account/owner/name`) that exist on the forge already. */
const tagsOf = new Map<string, Map<string, Omit<TagTaken, "tag" | "wanted">>>();

function takenOf(key: string, tag: string): TagTaken | null {
  const found = tagsOf.get(key)?.get(tag);
  return found === undefined || found.commit === HEAD ? null : { ...found, tag, wanted: HEAD };
}

/** The next version after `version` whose tag and milestone title are free (raises the last number). */
function nextFree(key: string, version: string, prefix = demoTagPrefix(key)): string | null {
  const plain = version.split("+")[0] ?? version;
  const match = /^(.*?)(\d+)$/.exec(plain);
  if (match === null) return null;
  const [, start = "", digits = "0"] = match;
  const taken = new Set([
    ...(tagsOf.get(key)?.keys() ?? []),
    ...(repoOf(key)?.release.releases ?? []).map((r) => r.title),
    ...runs.filter((r) => `${r.event.account}/${r.event.repo}` === key).map((r) => r.event.tag),
  ]);
  for (let n = Number(digits) + 1; n < Number(digits) + 1000; n += 1) {
    const candidate = `${start}${String(n)}`;
    if (
      !taken.has(tagOf(prefix, candidate)) &&
      !taken.has(candidate) &&
      !taken.has(candidate.replace(/^v/, ""))
    )
      return candidate;
  }
  return null;
}

/** Closed issues and merged pulls count as done in a release. */
function finishedState(state: string): boolean {
  return state === "closed" || state === "merged";
}

function irreversible(step: ReleaseStep): boolean {
  return step.kind === "create_tag" || step.kind === "create_release"
    ? true
    : step.kind === "command" && step.irreversible;
}

function summary(
  step: ReleaseStep,
  version: string,
  tag: "use_existing" | "replace" | null = null,
  tagName = version,
): string {
  switch (step.kind) {
    case "close_milestone":
      return `Closes the milestone ${version}.`;
    case "notes":
      return step.changelog === undefined
        ? "Release notes from the issues and pull requests."
        : `Release notes, also in ${step.changelog} through a pull request.`;
    case "create_tag":
      return tag === "use_existing"
        ? `Use the existing tag ${tagName} as it is.`
        : tag === "replace"
          ? `Move the tag ${tagName} to the head of the default branch.`
          : `Tag ${tagName} on the default branch.`;
    case "create_release":
      return step.draft
        ? `Release ${tagName} on the forge, as a draft.`
        : `Release ${tagName} on the forge.`;
    case "command":
      return `${step.command} in the working copy.`;
  }
}

function report(): ReleaseReport {
  return releaseHandlers["release_status"]?.({}) as ReleaseReport;
}

function repoOf(key: string) {
  return report().repos.find((r) => `${r.account_id}/${r.full_name}` === key);
}

function stepRun(step: ReleaseStep, version: string, state: StepRun["state"]): StepRun {
  return {
    step,
    irreversible: irreversible(step),
    summary: summary(step, version),
    state,
    result: state === "done" ? "Done." : "",
    attempts: state === "pending" ? 0 : 1,
  };
}

/** The demo's start: one run of the second repo that hangs at its store upload. */
function seed(): void {
  if (seeded) return;
  seeded = true;
  const repo = report().repos[1];
  if (repo === undefined) return;
  const at = new Date(Date.now() - 6 * 60_000).toISOString();
  const upload: ReleaseStep = {
    kind: "command",
    name: "Upload to the store",
    command: "./scripts/upload.sh",
    timeout_secs: 600,
    irreversible: true,
  };
  stepsOf.set(`${repo.account_id}/${repo.full_name}`, [...DEFAULT_STEPS, upload]);
  runs.push({
    id: "run-demo-1",
    event: {
      account: repo.account_id,
      repo: repo.full_name,
      milestone: { id: 9, title: "v1.3.0" },
      version: "v1.3.0",
      tag: "v1.3.0",
      at,
    },
    steps: [
      ...DEFAULT_STEPS.map((s) => stepRun(s, "v1.3.0", "done")),
      {
        ...stepRun(upload, "v1.3.0", "failed"),
        result: "The command ended with exit code 1.",
        output: "Uploading build 1.3.0 …\nerror: the store asked for a new sign-in",
      },
    ],
    status: "failed",
    updated_at: at,
  });

  // A release whose milestone was closed before its tag turned out to exist (made by the
  // repository's own pipeline four days earlier on an older commit).
  const made = new Date(Date.now() - 4 * 86_400_000).toISOString();
  const second = `${repo.account_id}/${repo.full_name}`;
  tagsOf.set(
    second,
    new Map([["v1.4.0", { commit: OLD, date: made, behind: 350, release: null }]]),
  );
  const other =
    report()
      .repos.slice(2)
      .find((r) => (r.release.releases?.length ?? 0) > 0) ?? report().repos[0];
  if (other === undefined) return;
  const third = `${other.account_id}/${other.full_name}`;
  tagsOf.set(third, new Map([["v1.3.0", { commit: OLD, date: made, behind: 128, release: null }]]));
  const taken = takenOf(third, "v1.3.0");
  const stuck = new Date(Date.now() - 25 * 60_000).toISOString();
  runs.push({
    id: "run-demo-2",
    event: {
      account: other.account_id,
      repo: other.full_name,
      milestone: { id: 8, title: "v1.3.0" },
      version: "v1.3.0",
      tag: "v1.3.0",
      at: stuck,
    },
    steps: DEFAULT_STEPS.map((step) => {
      if (step.kind === "close_milestone" || step.kind === "notes") {
        return stepRun(step, "v1.3.0", "done");
      }
      if (step.kind !== "create_tag" || taken === null) return stepRun(step, "v1.3.0", "pending");
      return {
        ...stepRun(step, "v1.3.0", "failed"),
        result:
          "the tag v1.3.0 exists already on another commit (d683b73, not 4f2c9a1); publish under the next free version, release the existing tag, or move the tag",
        conflict: { taken, next: nextFree(third, "v1.3.0") },
      };
    }),
    status: "failed",
    updated_at: stuck,
  });
}

function steps(args: Args) {
  seed();
  const own = stepsOf.get(keyOf(args));
  return { steps: own ?? DEFAULT_STEPS, defaults: own === undefined };
}

function setSteps(args: Args) {
  const raw = args["steps"];
  const list = Array.isArray(raw) ? (raw as ReleaseStep[]) : null;
  const problems = (list ?? []).flatMap((step, i) =>
    step.kind === "command" && step.command.trim() === ""
      ? [{ step: i, field: "command", code: "empty", message: "the command is empty" }]
      : step.kind === "command" && step.name.trim() === ""
        ? [{ step: i, field: "name", code: "empty", message: "the step needs a name" }]
        : [],
  );
  if (problems.length > 0) return { outcome: "invalid", problems };
  if (list === null) stepsOf.delete(keyOf(args));
  else stepsOf.set(keyOf(args), list);
  return { outcome: "saved", steps: list ?? DEFAULT_STEPS };
}

function requestOf(args: Args): CompleteRequest {
  return args["request"] as CompleteRequest;
}

function preview(args: Args) {
  seed();
  const key = keyOf(args);
  const request = requestOf(args);
  const repo = repoOf(key);
  const releases = repo?.release.releases ?? [];
  const release = releases.find((r) => r.id === request.milestone);
  if (release === undefined)
    return { outcome: "refused", refusal: { reason: "milestone_not_found" } };
  if (!/^v?\d+(\.\d+)*$/.test(request.version)) {
    return {
      outcome: "refused",
      refusal: { reason: "bad_version", message: "not a version of the repository's scheme" },
    };
  }
  const open = release.items.filter((i) => !finishedState(i.state));
  if (open.length > 0 && request.move_open === undefined) {
    return {
      outcome: "refused",
      refusal: {
        reason: "open_issues",
        open: open.map((i) => ({ number: i.number, title: i.title })),
        targets: releases
          .filter((r) => r.id !== release.id)
          .map((r) => ({ id: r.id, title: r.title })),
      },
    };
  }
  const list = stepsOf.get(key) ?? DEFAULT_STEPS;
  const tagName = tagOf(demoTagPrefix(key), request.version);
  const taken = list.some((s) => s.kind === "create_tag" || s.kind === "create_release")
    ? takenOf(key, tagName)
    : null;
  if (taken !== null && (taken.release !== null || request.tag === undefined)) {
    return {
      outcome: "refused",
      refusal: { reason: "tag_taken", taken, next: nextFree(key, request.version) },
    };
  }
  const choice = taken === null ? null : (request.tag ?? null);
  const done = release.items.filter((i) => finishedState(i.state));
  const notes = [
    `## ${request.version}`,
    "",
    "### Features",
    ...done.map((i) => `- ${i.title} (#${String(i.number)})`),
  ].join("\n");
  return {
    outcome: "plan",
    plan: {
      account: str(args, "account"),
      repo: str(args, "repo"),
      milestone: { id: release.id, title: release.title },
      version: request.version,
      tag: tagName,
      base: "main",
      commit: choice === "use_existing" && taken !== null ? taken.commit : HEAD,
      steps: list.map((step) => ({
        step,
        irreversible: irreversible(step),
        summary: summary(step, request.version, choice, tagName),
      })),
      items: done.map((i) => ({
        kind: "issue",
        number: i.number,
        title: i.title,
        html_url: i.html_url,
        group: "features",
      })),
      moving:
        request.move_open === undefined
          ? []
          : open.map((i) => ({ number: i.number, title: i.title })),
      move_to: request.move_open ?? null,
      notes,
      needs_confirmation: list.some(irreversible),
      fingerprint: "demo",
      tag_choice: choice,
      tag_taken: taken,
      replaces: choice === "replace" && taken !== null ? taken.commit : null,
    },
    token: list.some(irreversible) ? "demo-token" : null,
  };
}

/** Goes on with run `id` a step a second; a command that names "fail" fails. */
function drive(id: string): void {
  const timer = setInterval(() => {
    const index = runs.findIndex((r) => r.id === id);
    const run = runs[index];
    if (run === undefined) {
      clearInterval(timer);
      return;
    }
    const at = run.steps.findIndex((s) => s.state === "pending" || s.state === "running");
    if (at < 0) {
      runs[index] = { ...run, status: "done", updated_at: new Date().toISOString() };
      clearInterval(timer);
      return;
    }
    const step = run.steps[at];
    if (step === undefined) return;
    const failing = step.step.kind === "command" && step.step.command.includes("fail");
    const next: StepRun =
      step.state === "pending"
        ? { ...step, state: "running", attempts: step.attempts + 1 }
        : failing
          ? { ...step, state: "failed", result: "The command ended with exit code 1." }
          : {
              ...step,
              state: "done",
              result: "Done.",
              ...(step.step.kind === "create_release"
                ? { link: "https://forge.example/releases" }
                : {}),
            };
    const stepsNow = run.steps.map((s, i) => (i === at ? next : s));
    runs[index] = {
      ...run,
      steps: stepsNow,
      status: next.state === "failed" ? "failed" : "running",
      updated_at: new Date().toISOString(),
    };
    if (next.state === "failed") clearInterval(timer);
  }, 700);
}

function complete(args: Args) {
  const answer = preview(args);
  if (answer.outcome !== "plan") return answer;
  const { plan } = answer as {
    plan: {
      tag: string;
      steps: { step: ReleaseStep; summary: string }[];
      milestone: { id: number; title: string };
    };
  };
  const request = requestOf(args);
  const open = (repoOf(keyOf(args))?.release.releases ?? [])
    .find((r) => r.id === request.milestone)
    ?.items.filter((i) => !finishedState(i.state))
    .map((i) => i.number);
  releaseHandlers["release_cut"]?.({ ...args, closeMilestone: true, next: "" });
  if (open !== undefined && open.length > 0 && request.move_open !== undefined) {
    const to =
      request.move_open.to === "milestone"
        ? { kind: "release", id: request.move_open.id }
        : { kind: "next" };
    releaseHandlers["release_assign"]?.({ ...args, numbers: open, to });
  }
  if (request.tag !== undefined) tagsOf.get(keyOf(args))?.delete(plan.tag);
  runCount += 1;
  const at = new Date().toISOString();
  const run: ReleaseRun = {
    id: `run-${String(runCount)}`,
    event: {
      account: str(args, "account"),
      repo: str(args, "repo"),
      milestone: plan.milestone,
      version: request.version,
      tag: plan.tag,
      at,
      // `pause` comes from the demo's wrapper: "Danach: Autopilot anhalten" on an active autopilot.
      ...(args["pause"] === true ? { paused_autopilot: true } : {}),
    },
    steps: plan.steps.map(({ step, summary }) => ({
      ...stepRun(step, request.version, "pending"),
      summary,
    })),
    status: "running",
    updated_at: at,
  };
  runs.unshift(run);
  drive(run.id);
  return { outcome: "started", run };
}

function list(args: Args) {
  seed();
  const account = str(args, "account");
  const repo = str(args, "repo");
  return runs.filter(
    (r) =>
      (account === "" || r.event.account === account) && (repo === "" || r.event.repo === repo),
  );
}

function resume(args: Args, skip: boolean) {
  const id = str(args, "id");
  const index = runs.findIndex((r) => r.id === id);
  const run = runs[index];
  const at = typeof args["step"] === "number" ? args["step"] : -1;
  if (run === undefined) return { outcome: "refused", refusal: { reason: "run_not_found" } };
  const resumed: ReleaseRun = {
    ...run,
    steps: run.steps.map((s, i) => {
      if (i !== at) return s;
      if (skip) return { ...s, state: "skipped", result: "Skipped." };
      // A retried store upload goes through in the demo.
      return {
        ...s,
        state: "pending",
        result: "",
        ...(s.step.kind === "command"
          ? { step: { ...s.step, command: s.step.command.replace("fail", "ok") } }
          : {}),
      };
    }),
    status: "running",
    updated_at: new Date().toISOString(),
  };
  runs[index] = resumed;
  drive(id);
  return { outcome: "started", run: resumed };
}

/** Goes on at a step that met a taken tag with the person's choice. */
function resolve(args: Args) {
  const id = str(args, "id");
  const index = runs.findIndex((r) => r.id === id);
  const run = runs[index];
  const at = typeof args["step"] === "number" ? args["step"] : -1;
  if (run === undefined) return { outcome: "refused", refusal: { reason: "run_not_found" } };
  const key = `${run.event.account}/${run.event.repo}`;
  const choice = args["choice"] as TagResolution;
  const taken = takenOf(key, run.event.tag);
  let event = run.event;
  const prefix = event.tag.slice(0, event.tag.length - event.version.length);
  if (choice.choice === "next_version") {
    const tagName = tagOf(prefix, choice.version);
    if (takenOf(key, tagName) !== null) {
      return {
        outcome: "refused",
        refusal: { reason: "bad_version", message: `the tag ${choice.version} exists already` },
      };
    }
    event = {
      ...event,
      version: choice.version,
      tag: tagName,
      milestone: { ...event.milestone, title: choice.version },
    };
  } else if (taken?.release != null) {
    return {
      outcome: "refused",
      refusal: { reason: "tag_taken", taken, next: nextFree(key, run.event.version, prefix) },
    };
  } else {
    tagsOf.get(key)?.delete(run.event.tag);
  }
  const tag = choice.choice === "next_version" ? null : choice.choice;
  const resumed: ReleaseRun = {
    ...run,
    event,
    steps: run.steps.map((s, i) => {
      if (i === at) {
        return {
          ...s,
          state: "pending",
          result: "",
          conflict: null,
          summary: summary(s.step, event.version, tag, event.tag),
        };
      }
      return s.state === "pending"
        ? { ...s, summary: summary(s.step, event.version, tag, event.tag) }
        : s;
    }),
    status: "running",
    updated_at: new Date().toISOString(),
  };
  runs[index] = resumed;
  drive(id);
  return { outcome: "started", run: resumed };
}

function check(args: Args) {
  const run = runs.find((r) => r.id === str(args, "id"));
  return run === undefined
    ? { outcome: "refused", refusal: { reason: "run_not_found" } }
    : { outcome: "changed", run };
}

/** "Release verwerfen": the run leaves the list; the demo forge keeps what it did. */
function discard(args: Args) {
  const index = runs.findIndex((r) => r.id === str(args, "id"));
  const run = runs[index];
  if (run === undefined) return { outcome: "refused", refusal: { reason: "run_not_found" } };
  if (run.status === "running" || run.status === "done") {
    return {
      outcome: "refused",
      refusal: { reason: "not_retryable", message: "only a stuck run can be discarded" },
    };
  }
  runs.splice(index, 1);
  return { outcome: "changed", run };
}

function task(args: Args) {
  const own = taskOf.get(keyOf(args));
  return { task: own ?? DEFAULT_TASK, default: own === undefined, default_task: DEFAULT_TASK };
}

function setTask(args: Args) {
  const text = str(args, "task").trim();
  if (text === "" || text === DEFAULT_TASK) taskOf.delete(keyOf(args));
  else taskOf.set(keyOf(args), text);
  return task(args);
}

function session(args: Args) {
  const key = keyOf(args);
  const milestone = typeof args["milestone"] === "number" ? args["milestone"] : 0;
  const title =
    repoOf(key)?.release.releases?.find((r) => r.id === milestone)?.title ??
    `#${String(milestone)}`;
  const agent = args["agent"];
  return demoReleaseSessionStart(
    str(args, "account"),
    str(args, "repo"),
    str(args, "workspace") === "worktree" ? "worktree" : ("local_copy" satisfies SessionWorkspace),
    str(args, "mode") === "terminal"
      ? null
      : ((typeof agent === "string" ? agent : "claude_code") as AgentKind),
    { milestone, title },
  );
}

export const releaseRunHandlers: Readonly<Record<string, (args: Args) => unknown>> = {
  release_steps: steps,
  release_steps_validate: () => [],
  set_release_steps: setSteps,
  release_complete_preview: preview,
  release_complete: complete,
  release_runs: list,
  release_run_confirmation: () => "demo-token",
  release_run_retry: (args) => resume(args, false),
  release_run_skip: (args) => resume(args, true),
  release_run_resolve: resolve,
  release_run_check: check,
  release_run_discard: discard,
  release_session_task: task,
  set_release_session_task: setTask,
  release_session_start: session,
};
