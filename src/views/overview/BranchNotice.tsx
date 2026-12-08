// A repository whose target or release branch setting does not fit the forge (#2711): the notice
// at the repository's page, from the dispatcher's last round, with the way to the setting. The
// core sends message keys with values; the words are the app's, in every language.

import { useEffect, useState } from "react";
import { repoBranches, type RepoBranches } from "../../core/api";
import type { BranchNotice as Notice } from "../../core/types";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { NeedsYouMark } from "../../ui/NeedsYouMark";
import { useDispatcherStatus } from "../shell/useDispatcherStatus";
import "../status/Attention.css";

/** One notice in the shown language. */
function branchNoticeText(notice: Notice): string {
  switch (notice.key) {
    case "targetMissing":
    case "releaseMissing":
    case "releaseMissingUsed":
    case "branchNoTarget":
    case "branchNoTargetSet":
    case "branchForge":
      return t(`repoSettings.${notice.key}`, notice.values);
    default:
      return t("settings.loadFailed");
  }
}

export function repoBranchNotices(view: RepoBranches): Notice[] | null {
  if (view.branch_check_failed) return null;
  const {
    detected,
    integration,
    target_missing: missingTarget,
    release_missing: missingRelease,
  } = view;
  const target = (missingTarget === null ? integration : null) ?? detected;
  const notices: Notice[] = [];
  if (target === null) {
    notices.push(
      missingTarget === null
        ? { key: "branchNoTarget", values: {} }
        : { key: "branchNoTargetSet", values: { configured: missingTarget } },
    );
  } else if (missingTarget !== null) {
    notices.push({
      key: "targetMissing",
      values: { branch: missingTarget, used: target },
    });
  }
  if (missingRelease !== null) {
    notices.push(
      target === null
        ? { key: "releaseMissing", values: { branch: missingRelease } }
        : { key: "releaseMissingUsed", values: { branch: missingRelease, used: target } },
    );
  }
  return notices;
}

/** Read the settings when opening a repository, including one without a running worker. */
function useBranchNotices(account: string, repo: string): readonly Notice[] {
  const reply = useDispatcherStatus().reply;
  const reported = reply?.status?.branch_notices?.find(
    (r) => r.accountId === account && r.fullName === repo,
  )?.notices;
  const revision = JSON.stringify([account, repo, reported ?? []]);
  const [read, setRead] = useState<{ revision: string; notices: Notice[] } | null>(null);
  useEffect(() => {
    let current = true;
    void repoBranches(account, repo).then(
      (view) => {
        if (!current) return;
        const notices = repoBranchNotices(view);
        if (notices !== null) setRead({ revision, notices });
      },
      () => {
        // The last dispatcher notice stays visible when the live read fails.
      },
    );
    return () => {
      current = false;
    };
  }, [account, repo, revision]);
  return read?.revision === revision ? read.notices : (reported ?? []);
}

/** The notice at the top of the repository's page; nothing while its branches are fine. */
export function BranchNotice({
  account,
  repo,
  onOpenSettings,
}: {
  readonly account: string;
  readonly repo: string;
  readonly onOpenSettings: () => void;
}) {
  const notices = useBranchNotices(account, repo);
  if (notices.length === 0) return null;
  return (
    <section className="attention" aria-label={t("repoSettings.title")} data-testid="repo-branches">
      <ul className="attention__list">
        {notices.map((notice) => (
          <li
            key={`${notice.key}:${JSON.stringify(notice.values ?? {})}`}
            className="attention__item"
          >
            <span className="attention__mark" aria-hidden="true">
              <NeedsYouMark />
            </span>
            <div className="attention__text">
              <strong className="attention__title">
                {t(
                  notice.key === "releaseMissing" || notice.key === "releaseMissingUsed"
                    ? "repoSettings.releaseLabel"
                    : "repoSettings.targetLabel",
                )}
              </strong>
              <span className="attention__subject" data-testid="repo-branches-text">
                {branchNoticeText(notice)}
              </span>
            </div>
            <div className="attention__actions">
              <Button variant="secondary" onClick={onOpenSettings} data-testid="repo-branches-open">
                {t("repoSettings.title")}
              </Button>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
