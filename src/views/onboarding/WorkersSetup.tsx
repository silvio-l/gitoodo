// Onboarding step "Workers on this Mac" (#750): wherever the dispatcher runs, workers run too, so
// this machine is always a worker machine. The step sets this machine's name for `host:` labels
// (how many workers run at once is set with the repos, see WorkSetup), and offers to take over unknown `host:` names of the picked
// repos as names of this machine. Everything else about worker machines stays in the settings.

import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  hostLabelsScan,
  hostsList,
  localHostAliasAdd,
  localHostRename,
  type LocalHost,
  type UnknownHostLabel,
} from "../../core/hostsApi";
import { t, tp, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { normalizeHostName } from "../../core/hostName";
import { HostNameField, hostNameOk, labelHostProblem } from "../settings/HostNameField";
import { errorTitle, failureOf, withoutHost } from "../settings/hosts";

const ID = "onboarding-workers";

/** A whole number from 1, as the dispatcher takes it; `null` otherwise. */
export function workerCount(text: string): number | null {
  const trimmed = text.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const value = Number(trimmed);
  return value >= 1 ? value : null;
}

export interface WorkersSetup {
  readonly title: string;
  readonly busy: boolean;
  readonly fields: ReactNode;
  /** Stores the name; resolves `true` when the step may go on. */
  readonly apply: () => Promise<boolean>;
}

/** State, fields and the apply action of the workers step; the caller renders the frame. */
export function useWorkersSetup(): WorkersSetup {
  const [local, setLocal] = useState<LocalHost | null>(null);
  const [labels, setLabels] = useState<readonly UnknownHostLabel[]>([]);
  const [name, setName] = useState("");
  /** The other worker machines; this machine may not take one of their names. */
  const [satellites, setSatellites] = useState<readonly string[]>([]);
  const [busy, setBusy] = useState(false);
  const [nameProblem, setNameProblem] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const [note, setNote] = useState("");

  useEffect(() => {
    let live = true;
    hostsList().then(
      (reply) => {
        if (!live) return;
        setLocal(reply.local);
        setName(reply.local.name);
        setSatellites(reply.hosts.map((h) => h.name));
      },
      () => undefined,
    );
    // Labels need the read model; right after the setup it may still be empty, then none show.
    hostLabelsScan().then(
      (found) => {
        if (live) setLabels(found);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, []);

  const alias = (host: string) => {
    setBusy(true);
    setNote("");
    localHostAliasAdd(host).then(
      (next) => {
        setBusy(false);
        setLocal(next);
        setLabels((prev) => withoutHost(prev, host));
        setNote(t("onboarding.workersAliased", { host }));
      },
      (err: unknown) => {
        setBusy(false);
        const reason = t(errorTitle(failureOf(err).reason));
        setNote(t("health.hostWaitAliasFailed", { host, reason }));
      },
    );
  };

  const nameRef = useRef<HTMLInputElement>(null);
  // A refused name moves focus to its field, so the error is read out and not just shown (#1117).
  const focusName = () => {
    setTimeout(() => nameRef.current?.focus(), 0);
  };

  const apply = async (): Promise<boolean> => {
    const trimmed = normalizeHostName(name);
    // The field already says what is wrong; an empty field keeps the current name.
    if (local !== null && trimmed !== "" && !hostNameOk(trimmed, { satellites })) {
      focusName();
      return false;
    }
    setBusy(true);
    setNameProblem(null);
    setFailed(false);
    try {
      if (local !== null && trimmed !== "" && trimmed !== local.name) {
        try {
          setLocal(await localHostRename(trimmed));
        } catch (err) {
          setNameProblem(t(errorTitle(failureOf(err).reason)));
          focusName();
          return false;
        }
      }
      return true;
    } catch {
      setFailed(true);
      return false;
    } finally {
      setBusy(false);
    }
  };

  const titleKey: MessageKey = "onboarding.workersTitle";
  const nameKey: MessageKey = "health.hostWaitName";
  const shownName = name.trim() === "" ? (local?.name ?? "") : normalizeHostName(name);

  const fields = (
    <div className="onboarding__workers" data-testid={ID}>
      {local !== null && (
        <HostNameField
          testId={`${ID}-name`}
          label={t("onboarding.workersName")}
          hint={t("onboarding.workersNameHint", { name: shownName })}
          value={name}
          taken={{ satellites }}
          refused={nameProblem}
          inputRef={nameRef}
          disabled={busy}
          onChange={(next) => {
            setName(next);
            setNameProblem(null);
          }}
        />
      )}
      {labels.length > 0 && (
        <section className="onboarding__workers-labels" data-testid={`${ID}-labels`}>
          <h3 className="onboarding__workers-title">{t("onboarding.workersLabelsTitle")}</h3>
          <p className="settings-page__hint">{t("onboarding.workersLabelsText")}</p>
          <ul className="onboarding__workers-list">
            {labels.map((label) => {
              const noName = labelHostProblem(label.label, label.host);
              return (
                <li
                  key={label.label}
                  className="onboarding__workers-label"
                  data-testid={`${ID}-label-${label.host}`}
                >
                  <span>
                    <code>{label.label}</code>{" "}
                    <span className="settings-switch__hint">
                      {tp("onboarding.workersLabelIssues", label.count)}
                    </span>
                    {noName !== null && (
                      <span
                        className="settings-switch__hint onboarding__workers-no-name"
                        data-testid={`${ID}-label-${label.host}-no-name`}
                      >
                        {noName}
                      </span>
                    )}
                  </span>
                  <Button
                    variant="secondary"
                    busy={busy}
                    disabled={noName !== null}
                    onClick={() => {
                      alias(label.host);
                    }}
                    data-testid={`${ID}-label-${label.host}-alias`}
                  >
                    {t(nameKey, { host: label.host })}
                  </Button>
                </li>
              );
            })}
          </ul>
        </section>
      )}
      <p className="settings-page__hint" role="status" data-testid={`${ID}-note`}>
        {note}
      </p>
      {failed && <ErrorBar message={t("onboarding.workersSaveFailed")} testId={`${ID}-error`} />}
    </div>
  );

  return { title: t(titleKey), busy, fields, apply };
}
