// The context files of one repository (#2241), under its switch in the repository settings: their
// token count, the notes waiting for the next run, and the last run with its pull request. A
// repository never measured is measured once on the forge when the panel opens; "Measure now"
// measures again, "Curate now" asks for a run (through the usage gate, never while its pull request
// is open). Proposed changes of local context files wait below it to be accepted or discarded
// (#2546); accepting names the backup of the old version. Duplicate local context files wait there
// to be merged into one source and references to it (#2547).

import { useEffect, useState } from "react";
import {
  acceptContextMerge,
  acceptContextProposal,
  discardContextMerge,
  discardContextProposal,
  openUrl,
  repoContext,
  requestRepoContext,
  type ContextMerge,
  type ContextProposal,
  type ProposalDecided,
  type RepoContext,
} from "../../core/api";
import { formatList, t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { ContextMerges } from "./ContextMerges";
import { ContextProposals } from "./ContextProposals";
import "./RepoContext.css";

type State =
  | { readonly state: "loading" }
  | { readonly state: "ready"; readonly view: RepoContext; readonly busy: boolean }
  | { readonly state: "failed"; readonly error: string };

function runLine(view: RepoContext): string | null {
  const run = view.last_run;
  if (run === null) return null;
  const vars = { before: run.tokens_before, after: run.tokens_after };
  switch (run.state) {
    case "open":
      return t("repoContext.runOpen", { ...vars, pull: run.pull ?? "" });
    case "merged":
      return t("repoContext.runMerged", vars);
    case "closed":
      return t("repoContext.runClosed");
    case "empty":
      return (run.conflicts ?? 0) > 0
        ? tp("repoContext.runConflicts", run.conflicts ?? 0)
        : t("repoContext.runEmpty");
    case "failed":
      return t("repoContext.runFailed");
    case "proposed":
      // While its proposals wait, they say it themselves.
      return view.proposals.length > 0 ? null : t("repoContext.runProposed");
  }
}

/** What the panel says after a proposal of `file` was accepted or discarded. */
export interface ProposalNotice {
  readonly role: "status" | "alert";
  readonly text: string;
}

/**
 * The notice after deciding a proposal of `file`: accepting names the backup, an outdated proposal
 * says why nothing was written; a discarded or vanished one needs no words, it is just gone.
 */
export function proposalNotice(file: string, decided: ProposalDecided): ProposalNotice | null {
  switch (decided.outcome) {
    case "accepted":
      return {
        role: "status",
        text: t("repoContext.proposalAccepted", { file, backup: decided.backup }),
      };
    case "stale":
      return { role: "alert", text: t("repoContext.proposalStale", { file }) };
    case "discarded":
    case "missing":
      return null;
  }
}

/**
 * The notice after deciding the merge of `merge` with `source` as the source (#2547): merging
 * names the backups' folder, an outdated proposal says that nothing was written.
 */
export function mergeNotice(
  merge: ContextMerge,
  source: string,
  decided: ProposalDecided,
): ProposalNotice | null {
  switch (decided.outcome) {
    case "accepted":
      return {
        role: "status",
        text: t("repoContext.mergeAccepted", { source, backup: decided.backup }),
      };
    case "stale":
      return {
        role: "alert",
        text: t("repoContext.mergeStale", {
          files: formatList(merge.files.map((file) => file.name)),
        }),
      };
    case "discarded":
    case "missing":
      return null;
  }
}

function sizeLine(view: RepoContext): string {
  if (view.size === null) return t("repoContext.notMeasured");
  if (view.size.files.length === 0) return t("repoContext.noFiles");
  return t("repoContext.size", {
    tokens: view.size.tokens,
    files: formatList(view.size.files.map((file) => file.path)),
  });
}

export function RepoContextPanel({
  account,
  repo,
  enabled,
  testId,
}: {
  readonly account: string;
  readonly repo: string;
  readonly enabled: boolean;
  readonly testId: string;
}) {
  const [loaded, setLoaded] = useState<State>({ state: "loading" });
  const [round, setRound] = useState({ refresh: false, n: 0 });
  const [deciding, setDeciding] = useState<string | null>(null);
  const [notice, setNotice] = useState<ProposalNotice | null>(null);
  const decide = (proposal: ContextProposal, accept: boolean) => {
    setDeciding(proposal.id);
    setNotice(null);
    (accept ? acceptContextProposal : discardContextProposal)(account, repo, proposal.id).then(
      (decided) => {
        setDeciding(null);
        setNotice(proposalNotice(proposal.file, decided));
        setRound((now) => ({ refresh: false, n: now.n + 1 }));
      },
      (e: unknown) => {
        setDeciding(null);
        setNotice({ role: "alert", text: t("repoContext.proposalFailed", { error: String(e) }) });
      },
    );
  };
  const decideMerge = (merge: ContextMerge, source: string | null) => {
    setDeciding(merge.id);
    setNotice(null);
    (source === null
      ? discardContextMerge(account, repo, merge.id)
      : acceptContextMerge(account, repo, merge.id, source)
    ).then(
      (decided) => {
        setDeciding(null);
        setNotice(mergeNotice(merge, source ?? merge.source, decided));
        setRound((now) => ({ refresh: false, n: now.n + 1 }));
      },
      (e: unknown) => {
        setDeciding(null);
        setNotice({ role: "alert", text: t("repoContext.proposalFailed", { error: String(e) }) });
      },
    );
  };
  useEffect(() => {
    let live = true;
    const load = async () => {
      const first = await repoContext(account, repo, round.refresh);
      // Never measured: measure once, so the panel shows a token count.
      return first.size === null && !round.refresh ? repoContext(account, repo, true) : first;
    };
    load().then(
      (view) => {
        if (live) setLoaded({ state: "ready", view, busy: false });
      },
      (e: unknown) => {
        if (live) setLoaded({ state: "failed", error: String(e) });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, round]);
  if (loaded.state === "loading") {
    return (
      <p className="repo-context settings-switch__hint" data-testid={testId} aria-busy="true">
        {t("repoContext.measuring")}
      </p>
    );
  }
  if (loaded.state === "failed") {
    return (
      <p className="repo-context settings-switch__hint" data-testid={testId} role="alert">
        {t("repoContext.measureFailed", { error: loaded.error })}
      </p>
    );
  }
  const { view, busy } = loaded;
  const run = runLine(view);
  const url = view.last_run?.url;
  const open = view.last_run?.state === "open";
  return (
    <div className="repo-context" data-testid={testId} aria-busy={busy}>
      <p className="repo-context__size" data-testid={`${testId}-size`}>
        {sizeLine(view)}
      </p>
      <ul className="repo-context__facts settings-switch__hint">
        {view.waiting_notes > 0 && (
          <li data-testid={`${testId}-notes`}>{tp("repoContext.notes", view.waiting_notes)}</li>
        )}
        {run !== null && (
          <li data-testid={`${testId}-run`} data-state={view.last_run?.state}>
            {run}
            {url !== undefined && url !== "" && (
              <>
                {" "}
                <button
                  type="button"
                  className="repo-context__link"
                  onClick={() => {
                    void openUrl(url);
                  }}
                  data-testid={`${testId}-open`}
                >
                  {view.last_run?.state === "empty"
                    ? t("repoContext.openIssue")
                    : t("repoContext.openPull")}
                </button>
              </>
            )}
          </li>
        )}
        {view.error !== undefined && (
          <li role="alert" data-testid={`${testId}-error`}>
            {t("repoContext.measureFailed", { error: view.error })}
          </li>
        )}
        {view.requested && (
          <li role="status" data-testid={`${testId}-requested`}>
            {t("repoContext.requested")}
          </li>
        )}
      </ul>
      <ContextMerges
        merges={view.merges}
        busy={deciding}
        testId={`${testId}-merges`}
        onAccept={(merge, source) => {
          decideMerge(merge, source);
        }}
        onDiscard={(merge) => {
          decideMerge(merge, null);
        }}
      />
      <ContextProposals
        proposals={view.proposals}
        busy={deciding}
        testId={`${testId}-proposals`}
        onAccept={(proposal) => {
          decide(proposal, true);
        }}
        onDiscard={(proposal) => {
          decide(proposal, false);
        }}
      />
      {notice !== null && (
        <p
          className="repo-context__notice settings-switch__hint"
          role={notice.role}
          data-testid={`${testId}-notice`}
        >
          {notice.text}
        </p>
      )}
      <div className="repo-context__actions">
        <Button
          variant="secondary"
          busy={busy}
          onClick={() => {
            setLoaded({ state: "ready", view, busy: true });
            setRound((now) => ({ refresh: true, n: now.n + 1 }));
          }}
          data-testid={`${testId}-measure`}
        >
          {busy ? t("repoContext.measuring") : t("repoContext.measure")}
        </Button>
        {enabled && !open && !view.requested && (
          <Button
            variant="secondary"
            busy={busy}
            onClick={() => {
              setLoaded({ state: "ready", view, busy: true });
              requestRepoContext(account, repo).then(
                () => {
                  setRound((now) => ({ refresh: false, n: now.n + 1 }));
                },
                (e: unknown) => {
                  setLoaded({ state: "failed", error: String(e) });
                },
              );
            }}
            data-testid={`${testId}-request`}
          >
            {t("repoContext.request")}
          </Button>
        )}
      </div>
    </div>
  );
}
