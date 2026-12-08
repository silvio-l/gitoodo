// An active repository where no ready issue can start (#2531): the notice at the repository's
// page, and the one-click fix (also on its card in "All repos"). The fix is the reason's own:
// remove the labels nothing can fulfil (what Gitoodo does by itself after an hour), sign in
// again, solve with an agent, or open the worker machines.

import { useState } from "react";
import { claudeLogin } from "../../core/api";
import { repoKey } from "../../core/repoGroups";
import type { HostWaitReasonKind } from "../../core/types";
import { t, type MessageKey } from "../../i18n";
import type { Blockade } from "../../state/repoBlockade";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { NeedsYouMark } from "../../ui/NeedsYouMark";
import { announceStarted } from "../agentSession/ownSessionModel";
import { useNeedRun, useSolveStart } from "../questions/needActions";
import type { NeedRef } from "../sidebar/repoActivity";
import "../status/Attention.css";

const REASON_TEXT: Readonly<Partial<Record<HostWaitReasonKind, MessageKey>>> = {
  no_platform: "blockade.noPlatform",
  unknown_host: "blockade.unknownHost",
  os_mismatch: "blockade.osMismatch",
  test_machine: "blockade.testMachine",
  login_expired: "blockade.loginExpired",
  tool_missing: "blockade.toolMissing",
  offline: "blockade.offline",
  agent_missing: "blockade.agentMissing",
};

/** The reason in words; the more general line when a reason has no text of its own. */
export function blockadeReasonText(blockade: Blockade): string {
  return t(REASON_TEXT[blockade.reason] ?? "blockade.noPlatform");
}

/** The sentence under the title: how many issues wait, and why. */
export function blockadeSummary(blockade: Blockade): string {
  return t("blockade.summary", {
    count: blockade.count,
    total: blockade.total,
    reason: blockadeReasonText(blockade),
  });
}

/** The one button of the blockade, and the quieter way to the worker machines beside it. */
export function BlockadeActions({
  account,
  repo,
  blockade,
  testId,
  className,
}: {
  readonly account: string;
  /** `owner/name`. */
  readonly repo: string;
  readonly blockade: Blockade;
  readonly testId: string;
  readonly className?: string;
}) {
  const router = useRouter();
  const need = useNeedRun();
  const solver = useSolveStart();
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const { fix } = blockade;
  const ref = (number: number): NeedRef => ({ account, repo, number, state: "stuck" });

  const run = () => {
    setFailed(false);
    switch (fix.kind) {
      case "labels":
        need.runAll(fix.numbers.map(ref), { kind: "any_machine" });
        return;
      case "solve":
        solver.start(ref(fix.number), (session) => {
          announceStarted(session);
          router.openRepo(repoKey(session.account, session.repo));
        });
        return;
      case "login":
        if (fix.local && fix.agent === "claude_code") {
          setBusy(true);
          claudeLogin().then(
            () => {
              setBusy(false);
            },
            () => {
              setBusy(false);
              setFailed(true);
            },
          );
        } else {
          router.openHosts();
        }
        return;
      case "hosts":
        router.openHosts();
    }
  };

  const label: MessageKey =
    fix.kind === "labels"
      ? "blockade.removeLabels"
      : fix.kind === "login"
        ? "blockade.renewLogin"
        : fix.kind === "solve"
          ? "needs.waySolve"
          : "blockade.openHosts";
  const working = busy || need.busy !== null || solver.solving !== null;
  const problem = failed || need.failed.size > 0 || solver.error !== null;
  return (
    <span className={className} data-testid={testId}>
      <Button
        variant="secondary"
        busy={working}
        aria-busy={working}
        {...(fix.kind === "labels" ? { title: t("blockade.removeLabelsHint") } : {})}
        onClick={run}
        data-testid={`${testId}-fix`}
      >
        {t(label)}
      </Button>
      {blockade.alsoHosts && fix.kind !== "hosts" && (
        <Button
          variant="secondary"
          onClick={() => {
            router.openHosts();
          }}
          data-testid={`${testId}-hosts`}
        >
          {t("blockade.openHosts")}
        </Button>
      )}
      <span role="status" data-testid={`${testId}-note`}>
        {problem ? (solver.error?.text ?? t("blockade.failed")) : need.announcement}
      </span>
    </span>
  );
}

/** The notice at the top of the repository's page. */
export function BlockadeNotice({
  account,
  repo,
  blockade,
}: {
  readonly account: string;
  readonly repo: string;
  readonly blockade: Blockade;
}) {
  return (
    <section className="attention" aria-label={t("blockade.title")} data-testid="repo-blockade">
      <ul className="attention__list">
        <li className="attention__item">
          <span className="attention__mark" aria-hidden="true">
            <NeedsYouMark />
          </span>
          <div className="attention__text">
            <strong className="attention__title">{t("blockade.title")}</strong>
            <span className="attention__subject" data-testid="repo-blockade-reason">
              {blockadeSummary(blockade)}
            </span>
          </div>
          <BlockadeActions
            account={account}
            repo={repo}
            blockade={blockade}
            testId="repo-blockade-actions"
            className="attention__actions"
          />
        </li>
      </ul>
    </section>
  );
}
