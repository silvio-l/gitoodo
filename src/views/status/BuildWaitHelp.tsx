// Issues that wait because their build does not fit on this computer (#1804, #1809), as one calm
// part of the wait help: the figures (what the build needs, what is left after the space the user
// keeps free, what is missing) and the two ways out right here – free what Gitoodo can free, or
// change what stays free.

import { useEffect, useState } from "react";
import { hygieneRequest, storageOverview } from "../../core/api";
import type { DiskCleanup, StorageOverview } from "../../core/types";
import { formatBytes, formatCount, t, tp } from "../../i18n";
import type { StorageSection } from "../../state/router";
import { Button } from "../../ui/Button";
import type { HostWaitSummary } from "../dashboard/control";
import { errorMessage } from "../quit/model";
import { useDispatcherStatus } from "../shell/useDispatcherStatus";
import { buildWaitFacts, buildWaitFigures, buildWaitFree, type BuildWaitFacts } from "./buildWait";

/** How often the figures are read again while the help shows. */
const REREAD_MS = 15_000;

/**
 * The figures of the build wait from the Storage page's read model, read while `on` and every
 * few seconds after, with the free space of the dispatcher's live reading (as the page's "Free"
 * total); `null` while unknown (then the help keeps the sentence without figures).
 */
export function useBuildWaitFacts(on: boolean): BuildWaitFacts | null {
  const [overview, setOverview] = useState<StorageOverview | null>(null);
  const live = useDispatcherStatus().reply?.status?.disk;
  useEffect(() => {
    if (!on) return undefined;
    let mounted = true;
    const load = () => {
      storageOverview().then(
        (next) => {
          if (mounted) setOverview(next);
        },
        () => {
          // Without the figures the help still says why the issues wait.
        },
      );
    };
    load();
    const timer = window.setInterval(load, REREAD_MS);
    return () => {
      mounted = false;
      window.clearInterval(timer);
    };
  }, [on]);
  return on ? buildWaitFacts(overview, live) : null;
}

/**
 * What the clean-up Gitoodo ran for the builds that wait freed (#1804), for the line under the
 * figures; `null` without such a pass (an older dispatcher, or the cap from the file holds them).
 */
export function buildWaitCleaned(
  cleanup: DiskCleanup | null | undefined,
): { readonly freed: number } | null {
  if (cleanup?.build_held !== true || cleanup.build_done !== true || cleanup.at <= 0) return null;
  return { freed: cleanup.freed_bytes };
}

type Freeing =
  | { readonly kind: "idle" | "busy" | "done" }
  | { readonly kind: "failed"; readonly message: string };

export function BuildWaitHelp({
  summary,
  facts,
  testId,
  onOpenStorage,
}: {
  readonly summary: HostWaitSummary;
  readonly facts: BuildWaitFacts;
  readonly testId: string;
  readonly onOpenStorage: (section: StorageSection) => void;
}) {
  const [freeing, setFreeing] = useState<Freeing>({ kind: "idle" });
  const cleaned = buildWaitCleaned(useDispatcherStatus().reply?.status?.disk?.cleanup);
  const free = buildWaitFree(facts);
  const figures = buildWaitFigures(facts);
  const host = summary.buildMachines.join(t("health.hostWaitPlatformJoin"));
  const removeOwn = () => {
    setFreeing({ kind: "busy" });
    hygieneRequest("build_output").then(
      () => {
        setFreeing({ kind: "done" });
      },
      (err: unknown) => {
        setFreeing({ kind: "failed", message: errorMessage(err) });
      },
    );
  };
  return (
    <div className="host-wait-help__build" data-testid={`${testId}-build`}>
      <p className="host-wait-help__text host-wait-help__head">
        {host === ""
          ? tp("health.hostWaitBuildSome", summary.buildBudget)
          : tp("health.hostWaitBuildHead", summary.buildBudget, { host })}
      </p>
      <p className="host-wait-help__text" data-testid={`${testId}-build-figures`}>
        {t(figures.key, figures.params)}
        {facts.more > 0 && ` ${t("health.hostWaitBuildMore", { count: formatCount(facts.more) })}`}
      </p>
      {cleaned !== null && (
        <p className="host-wait-help__text" data-testid={`${testId}-build-cleaned`}>
          {cleaned.freed > 0
            ? t("health.hostWaitBuildCleaned", { size: formatBytes(cleaned.freed) })
            : t("health.hostWaitBuildCleanedNothing")}
        </p>
      )}
      <p className="host-wait-help__note" role="status">
        {freeing.kind === "done"
          ? t("health.hostWaitBuildFreeing")
          : t("health.hostWaitBuildStarts")}
      </p>
      <div className="host-wait-help__actions">
        {free?.kind === "own" && freeing.kind !== "done" && (
          <Button
            variant="primary"
            busy={freeing.kind === "busy"}
            onClick={removeOwn}
            data-testid={`${testId}-build-free`}
          >
            {t("storage.diskRemoveBuild", { size: formatBytes(free.bytes) })}
          </Button>
        )}
        {free?.kind === "repos" && (
          <Button
            variant="secondary"
            onClick={() => {
              onOpenStorage("repo-build");
            }}
            data-testid={`${testId}-build-repos`}
          >
            {t("health.hostWaitBuildFreeRepos", { size: formatBytes(free.bytes) })}
          </Button>
        )}
        <Button
          variant="secondary"
          onClick={() => {
            onOpenStorage("reserve");
          }}
          data-testid={`${testId}-build-reserve`}
        >
          {t("health.hostWaitBuildReserve")}
        </Button>
      </div>
      {freeing.kind === "failed" && (
        <p className="host-wait-help__note" role="alert" data-testid={`${testId}-build-failed`}>
          {t("storage.buildFailed", { message: freeing.message })}
        </p>
      )}
    </div>
  );
}
