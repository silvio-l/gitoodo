// Release planning per repo (spec 10), switched right beside the repo's activation and saved at
// once: one switch, one line on what it does, the milestone that names the next release,
// which release the autopilot works on (#1442), and whether it may go on with the issues in no
// release while that release has nothing to start.

import { useEffect, useState } from "react";
import { releaseStatus, repoOptions, setRepoOptions } from "../../core/api";
import type { RepoRelease } from "../../core/types";
import { t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { FocusSelect } from "../dashboard/FocusSelect";
import { FocusOverflow } from "./FocusOverflow";
import { MilestoneLine } from "../dashboard/MilestoneLine";
import { Switch } from "./GeneralPages";
import "./ReleaseSwitch.css";

type Read =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly on: boolean };

export function ReleaseSwitch({
  account,
  repo,
  testId,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
}) {
  const [read, setRead] = useState<Read>({ state: "loading" });
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [note, setNote] = useState("");
  // The repo's releases and focus from the last poll; absent until planning was polled once.
  const [release, setRelease] = useState<RepoRelease["release"] | null>(null);
  const [reads, setReads] = useState(0);

  useEffect(() => {
    let live = true;
    repoOptions(account, repo).then(
      (options) => {
        if (live) setRead({ state: "ready", on: options.releases });
      },
      () => {
        if (live) setRead({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo]);

  const on = read.state === "ready" && read.on;
  useEffect(() => {
    if (!on) return undefined;
    let live = true;
    releaseStatus(repo).then(
      (report) => {
        const own = report.repos.find((r) => r.account_id === account && r.full_name === repo);
        if (live) setRelease(own?.release ?? null);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [account, repo, on, reads]);

  if (read.state === "failed") {
    return <ErrorBar message={t("repoDetail.optionsFailed")} testId={`${testId}-load-error`} />;
  }

  const change = (on: boolean) => {
    setBusy(true);
    setFailed(false);
    setNote("");
    // The other options keep their stored values; only the switch changes.
    repoOptions(account, repo)
      .then((current) => setRepoOptions(account, repo, current.human, on, current.label_spec_link))
      .then(
        (result) => {
          setBusy(false);
          if (result.outcome !== "saved") {
            setFailed(true);
            return;
          }
          setRead({ state: "ready", on: result.options.releases });
          setNote(t("repoDetail.optionsSaved"));
        },
        () => {
          setBusy(false);
          setFailed(true);
        },
      );
  };

  return (
    <div className="release-switch" aria-busy={busy || read.state === "loading"}>
      <Switch
        testId={testId}
        label={t("repoDetail.releasesLabel")}
        hint={t("repoDetail.releasesHint")}
        checked={on}
        disabled={busy || read.state === "loading"}
        onChange={change}
      />
      {on && <MilestoneLine account={account} repo={repo} testId={`${testId}-milestone`} />}
      {on && (
        <FocusSelect
          account={account}
          repo={repo}
          releases={release?.releases ?? []}
          focus={release?.focus}
          layout="field"
          testId={`${testId}-focus`}
          onSaved={(_, label) => {
            setNote(t("releaseFocus.saved", { repo, what: label }));
            setReads((n) => n + 1);
          }}
        />
      )}
      {on && release !== null && (
        <FocusOverflow
          account={account}
          repo={repo}
          focus={release.focus}
          testId={`${testId}-overflow`}
          onSaved={(allowed) => {
            setNote(t(allowed ? "releaseFocus.overflowOn" : "releaseFocus.overflowOff", { repo }));
            setReads((n) => n + 1);
          }}
          onFailed={() => {
            setNote(t("releaseFocus.failed"));
          }}
        />
      )}
      {failed && <ErrorBar message={t("repoDetail.optionsFailed")} testId={`${testId}-error`} />}
      <span className="settings-switch__hint" role="status" data-testid={`${testId}-note`}>
        {note}
      </span>
    </div>
  );
}
