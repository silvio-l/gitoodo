// Working copies in the browser demo (#755): sizes from the forge, checkouts found in the named
// folders, a home-scan suggestion and background clones that rise over a few seconds.

import { REPOS } from "./data";

type Args = Readonly<Record<string, unknown>>;

interface Ref {
  readonly account: string;
  readonly repo: string;
}

interface Job extends Ref {
  readonly size_kb: number | null;
  state: "queued" | "running" | "done" | "failed" | "cancelled";
  percent: number;
  error: string | null;
}

/** Where the demo user keeps own checkouts. */
const OWN = "~/Developer";

const refs = (args: Args): readonly Ref[] => (args["repos"] as readonly Ref[] | undefined) ?? [];
const index = (r: Ref) => REPOS.findIndex((s) => s.account === r.account && s.fullName === r.repo);
/** Every third repo has a checkout in the user's own folder. */
const ownCheckout = (r: Ref) => index(r) % 3 === 0;
const name = (repo: string) => repo.split("/").at(-1) ?? repo;

let applied = false;
const jobs: Job[] = [];
let ticking = 0;

function tick(): void {
  const running = jobs.filter((j) => j.state === "running");
  for (const job of running) {
    const step = job.size_kb === null ? 9 : Math.max(2, Math.round(60_000 / job.size_kb));
    job.percent = Math.min(100, job.percent + step);
    if (job.percent >= 100) job.state = "done";
  }
  const slots = 2 - jobs.filter((j) => j.state === "running").length;
  for (const job of jobs.filter((j) => j.state === "queued").slice(0, Math.max(0, slots))) {
    job.state = "running";
  }
  if (!jobs.some((j) => j.state === "queued" || j.state === "running")) {
    window.clearInterval(ticking);
    ticking = 0;
  }
}

function status() {
  const open = jobs.filter((j) => j.state !== "cancelled");
  const weight = (j: Job) => j.size_kb ?? 1000;
  const all = open.reduce((sum, j) => sum + weight(j) * 100, 0);
  const done = open.reduce(
    (sum, j) => sum + weight(j) * (j.state === "done" || j.state === "failed" ? 100 : j.percent),
    0,
  );
  return {
    jobs: jobs.map((j) => ({ ...j })),
    percent: all === 0 ? 100 : Math.floor((done * 100) / all),
    active: jobs.some((j) => j.state === "queued" || j.state === "running"),
  };
}

export const copiesHandlers = {
  copies_repo_sizes: (args: Args) =>
    Object.fromEntries(
      REPOS.filter((r) => r.account === args["account"]).map((r, i) => [
        r.fullName,
        i % 7 === 6 ? null : ((i * 389) % 900) * 1024 + 48_000,
      ]),
    ),
  copies_scan: (args: Args) => {
    const folders = (args["folders"] as readonly string[] | undefined) ?? [];
    const own = folders.includes(OWN);
    return {
      folders,
      found: own
        ? refs(args)
            .filter(ownCheckout)
            .map((r) => ({ ...r, path: `${OWN}/${name(r.repo)}` }))
        : [],
    };
  },
  copies_suggest: (args: Args) =>
    new Promise((resolve) => {
      const count = refs(args).filter(ownCheckout).length;
      window.setTimeout(() => {
        const guarded = args["guarded"] === true;
        resolve({
          suggestions: count === 0 ? [] : [{ folder: OWN, repos: count }],
          // The demo stands for a Mac: the guarded folders are left out until asked for.
          guarded: guarded ? [] : ["~/Desktop", "~/Documents", "~/Downloads"],
          denied: [],
        });
      }, 600);
    }),
  copies_space: (args: Args) => ({
    path: typeof args["cloneRoot"] === "string" ? args["cloneRoot"] : "~/gitoodo/repos",
    free_bytes: 182_400_000_000,
    used_bytes: applied ? 1_350_000_000 : 0,
    large: false,
  }),
  copies_apply: () => {
    applied = true;
  },
  copies_move: () => ({ moved: [], left: [] }),
  /** After the copies step a repo without an own checkout is missing until cloned. */
  setup_local_copy: (args: Args) => {
    const ref = { account: String(args["account"]), repo: String(args["repo"]) };
    const missing = applied && !ownCheckout(ref) && !jobs.some((j) => j.repo === ref.repo);
    return {
      account_id: ref.account,
      full_name: ref.repo,
      clone_path: ownCheckout(ref) ? `${OWN}/${name(ref.repo)}` : `~/gitoodo/repos/${ref.repo}`,
      clone: { state: missing ? "missing" : "ready" },
      copy_source: ownCheckout(ref) ? "found" : "clone_root",
      local_path: null,
    };
  },
  clones_start: (args: Args) => {
    const asked =
      (args["repos"] as readonly (Ref & { size_kb: number | null })[] | undefined) ?? [];
    for (const r of asked) {
      if (jobs.some((j) => j.account === r.account && j.repo === r.repo)) continue;
      jobs.push({ ...r, state: "queued", percent: 0, error: null });
    }
    if (ticking === 0) ticking = window.setInterval(tick, 400);
    tick();
    return status();
  },
  clones_status: () => status(),
  clones_cancel: (args: Args) => {
    const repo = args["repo"] as string | null | undefined;
    for (const j of jobs) {
      if ((j.state === "queued" || j.state === "running") && (repo == null || j.repo === repo)) {
        j.state = "cancelled";
      }
    }
    return status();
  },
};
