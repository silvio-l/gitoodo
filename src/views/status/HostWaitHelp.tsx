import { useEffect, useState } from "react";
import { hostsList, localHostAliasAdd, type LocalHost } from "../../core/hostsApi";
import { t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { onlyBuildBudget, type HostWaitSummary } from "../dashboard/control";
import { hostWaitReasonLines, platformLine, sleepWaitLines } from "./hostWaitText";
import { BuildWaitHelp, useBuildWaitFacts } from "./BuildWaitHelp";
import type { StorageSection } from "../../state/router";
import { HOST_LABEL_PREFIX } from "../../core/hostName";
import { labelHostProblem } from "../settings/HostNameField";
import { errorTitle, failureOf } from "../settings/hosts";
import "./HostWaitHelp.css";

export { hostWaitHeadline } from "./hostWaitText";

/** This machine's name and system, read once per mount; `null` until known. */
function useLocalHost(): [LocalHost | null, (next: LocalHost) => void] {
  const [local, setLocal] = useState<LocalHost | null>(null);
  useEffect(() => {
    let live = true;
    hostsList().then(
      (reply) => {
        if (live) setLocal(reply.local);
      },
      () => {
        // Without the name the help still names the labels and the way to the settings.
      },
    );
    return () => {
      live = false;
    };
  }, []);
  return [local, setLocal];
}

/**
 * Why ready issues wait for a worker machine and the fix right here (#750): unknown `host:`
 * labels grouped with their counts, this machine's name, and per label the question whether it
 * is this machine; "yes" makes the label a name of this machine, so its issues start in the next
 * round. Platform labels (`host:win`) never get that question: issues needing a system no
 * machine runs get one calm line and the way to add a machine. Other waits only the user can end
 * (offline, a full disk, contradicting labels, missing agent) say what to do and lead to the settings.
 */
export function HostWaitHelp({
  summary,
  testId,
  onOpenHosts,
  onOpenStorage,
  onChanged,
}: {
  readonly summary: HostWaitSummary;
  readonly testId: string;
  readonly onOpenHosts: () => void;
  /** Settings → Storage at a part (#1809); the build wait's ways out. */
  readonly onOpenStorage: (section: StorageSection) => void;
  /** After an alias was set, so the caller reads the dispatcher's counters again. */
  readonly onChanged?: () => void;
}) {
  const [local, setLocal] = useLocalHost();
  const [busy, setBusy] = useState<string | null>(null);
  const [aliased, setAliased] = useState<readonly string[]>([]);
  const [note, setNote] = useState<string>("");
  const unknown = summary.unknown.filter((group) => !aliased.includes(group.host));
  const [single] = unknown;
  // A build that does not fit gets its figures and its own ways out (#1809), once they are read.
  const build = useBuildWaitFacts(summary.buildBudget > 0);
  const others = hostWaitReasonLines(build === null ? summary : { ...summary, buildBudget: 0 });

  const alias = (host: string) => {
    setBusy(host);
    setNote("");
    localHostAliasAdd(host).then(
      (next) => {
        setBusy(null);
        setLocal(next);
        setAliased((prev) => [...prev, host]);
        setNote(t("health.hostWaitAliased", { host }));
        onChanged?.();
      },
      (err: unknown) => {
        setBusy(null);
        const reason = t(errorTitle(failureOf(err).reason));
        setNote(t("health.hostWaitAliasFailed", { host, reason }));
      },
    );
  };

  const nameButton = (host: string) => {
    // A label no machine can be named after gets the reason instead of a button that would fail.
    const noName = labelHostProblem(`${HOST_LABEL_PREFIX}${host}`, host);
    if (noName !== null) {
      return (
        <span className="host-wait-help__text" data-testid={`${testId}-no-name-${host}`}>
          {noName}
        </span>
      );
    }
    return (
      <Button
        variant="secondary"
        busy={busy !== null}
        aria-busy={busy === host}
        aria-label={t("health.hostWaitName", { host })}
        onClick={() => {
          alias(host);
        }}
        data-testid={`${testId}-alias-${host}`}
      >
        {t("health.hostWaitYes")}
      </Button>
    );
  };
  const platforms = summary.platforms;
  const userActions = unknown.length > 0 || others.length > 0;

  return (
    <div className="host-wait-help" data-testid={testId}>
      {unknown.length === 1 && single !== undefined && (
        <p className="host-wait-help__text" data-testid={`${testId}-unknown`}>
          {tp("health.hostWaitUnknownOne", single.count, { host: single.host })}
        </p>
      )}
      {unknown.length > 1 && (
        <>
          <p className="host-wait-help__text" data-testid={`${testId}-unknown`}>
            {tp(
              "health.hostWaitUnknownMany",
              unknown.reduce((sum, group) => sum + group.count, 0),
            )}
          </p>
        </>
      )}
      {/* This machine's name first, so the question below has its context. */}
      {unknown.length > 0 && local !== null && (
        <p className="host-wait-help__text" data-testid={`${testId}-local`}>
          {t("health.hostWaitLocal", { name: local.name })}
        </p>
      )}
      {unknown.length > 1 && (
        <>
          <ul className="host-wait-help__groups">
            {unknown.map((group) => (
              <li
                key={group.host}
                className="host-wait-help__group"
                data-testid={`${testId}-group-${group.host}`}
              >
                <span>
                  {t("health.hostWaitUnknownItem", { host: group.host, count: group.count })}
                </span>
                <span className="host-wait-help__ask">
                  {t("health.hostWaitAsk", { host: group.host })}
                </span>
                {nameButton(group.host)}
              </li>
            ))}
          </ul>
        </>
      )}
      {others.map((text) => (
        <p key={text} className="host-wait-help__text">
          {text}
        </p>
      ))}
      {sleepWaitLines(summary.sleepWaits).map((text) => (
        <p key={text} className="host-wait-help__text">
          {text}
        </p>
      ))}
      {/* Once every label became a name of this machine, only the confirmation is left. */}
      {userActions && (
        <div className="host-wait-help__actions">
          {unknown.length === 1 && single !== undefined && (
            <>
              <span className="host-wait-help__ask" data-testid={`${testId}-ask`}>
                {t("health.hostWaitAsk", { host: single.host })}
              </span>
              {nameButton(single.host)}
            </>
          )}
          <Button variant="secondary" onClick={onOpenHosts} data-testid={`${testId}-hosts`}>
            {unknown.length > 0
              ? t("health.hostWaitShowLabels")
              : onlyBuildBudget(summary)
                ? t("storage.diskOpen")
                : t("health.actionHosts")}
          </Button>
        </div>
      )}
      {build !== null && (
        <BuildWaitHelp
          summary={summary}
          facts={build}
          testId={testId}
          onOpenStorage={onOpenStorage}
        />
      )}
      {platforms.length > 0 && (
        <div className="host-wait-help__calm" data-testid={`${testId}-platforms`}>
          <p className="host-wait-help__text">{platformLine(platforms)}</p>
          <Button variant="secondary" onClick={onOpenHosts} data-testid={`${testId}-add-machine`}>
            {t("health.hostWaitAddMachine")}
          </Button>
        </div>
      )}
      <p className="host-wait-help__note" role="status" data-testid={`${testId}-note`}>
        {note}
      </p>
    </div>
  );
}
