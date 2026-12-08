// Worker account (#764): every forge host in use with its choice, and the token wizard that
// connects a new worker account on one of them. The wizard stores the token in the system store only
// (`add_account`); afterwards the new account becomes the host's orchestrator account.

import { useCallback, useEffect, useState } from "react";
import {
  setWorkerAccount,
  workerAccounts,
  type WorkerHost,
  type WorkerOverview,
} from "../../core/workerApi";
import { t } from "../../i18n";
import { onTokenReplaced, openReplaceToken } from "../../state/replaceToken";
import { useSync } from "../../state/sync";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { TokenWizard } from "../settings/TokenWizard";
import { hostLabel } from "../settings/wizard";
import type { HostSetup } from "./createModel";
import { WorkerHostPanel } from "./WorkerAccountPanel";

export type OverviewLoad =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly overview: WorkerOverview };

/** The worker accounts per host, reloaded with `reload` and replaced by a command's reply. */
export function useWorkerOverview() {
  const [load, setLoad] = useState<OverviewLoad>({ state: "loading" });
  const fetch = useCallback(() => {
    workerAccounts().then(
      (overview) => {
        setLoad({ state: "ready", overview });
      },
      () => {
        setLoad({ state: "failed" });
      },
    );
  }, []);
  useEffect(fetch, [fetch]);
  const reload = useCallback(() => {
    setLoad({ state: "loading" });
    fetch();
  }, [fetch]);
  // A replaced token can change what each host's plan allows: the panels load it again.
  useEffect(() => onTokenReplaced(reload), [reload]);
  const replace = useCallback((overview: WorkerOverview) => {
    setLoad({ state: "ready", overview });
  }, []);
  return { load, reload, replace };
}

/** The token wizard for a new worker account on `host`; the stored account becomes its worker. */
export function ConnectBot({
  host,
  backLabel,
  onClose,
  onChanged,
}: {
  readonly host: WorkerHost;
  readonly backLabel: string;
  readonly onClose: () => void;
  readonly onChanged: (overview: WorkerOverview) => void;
}) {
  const { refreshAccounts } = useSync();
  return (
    <TokenWizard
      rightsMode="orchestrator"
      preset={{
        kind: host.kind,
        baseUrl: host.base_url,
        label: t("workerAccount.botLabel", { host: hostLabel(host.base_url) }),
      }}
      backLabel={backLabel}
      onClose={onClose}
      onAdded={(account) => {
        // A pure worker account leaves the account list once chosen; the list follows.
        void setWorkerAccount(host.host, account.id)
          .then(onChanged)
          .catch(() => undefined)
          .finally(refreshAccounts);
      }}
    />
  );
}

/**
 * "Token ersetzen …" for the own account `account` whose token lacks the admin scope; once
 * the new token is stored, `useWorkerOverview` reads the plan anew.
 */
export function renewOwnToken(account: string): void {
  openReplaceToken({ account, mode: "orchestrator", adminScope: true });
}

/** Every host with its choice; shows the load state and nothing else when there is no host. */
export function WorkerHostList({
  load,
  onRetry,
  onChanged,
  onConnect,
  onRenew,
  onSetup,
  testId,
}: {
  readonly load: OverviewLoad;
  readonly onRetry: () => void;
  readonly onChanged: (overview: WorkerOverview) => void;
  readonly onConnect: (host: WorkerHost) => void;
  /** Opens "Token ersetzen …" for the own account with this id. */
  readonly onRenew?: (account: string) => void;
  readonly onSetup?: (host: string, setup: HostSetup) => void;
  readonly testId: string;
}) {
  if (load.state === "loading") {
    return (
      <p className="wizard-hint" role="status" data-testid={`${testId}-loading`}>
        {t("workerAccount.loading")}
      </p>
    );
  }
  if (load.state === "failed") {
    return (
      <div className="worker-hosts">
        <ErrorBar message={t("workerAccount.loadFailed")} testId={`${testId}-error`} />
        <div className="wizard-actions wizard-actions--start">
          <Button variant="secondary" onClick={onRetry} data-testid={`${testId}-retry`}>
            {t("workerAccount.retry")}
          </Button>
        </div>
      </div>
    );
  }
  const { hosts } = load.overview;
  if (hosts.length === 0) {
    return (
      <p className="wizard-hint" data-testid={`${testId}-none`}>
        {t("workerAccount.noHosts")}
      </p>
    );
  }
  return (
    <div className="worker-hosts" data-testid={testId}>
      {hosts.map((host, i) => (
        <WorkerHostPanel
          key={`${host.host}-${host.kind}`}
          host={host}
          titled={hosts.length > 1}
          onChanged={onChanged}
          onConnect={onConnect}
          onRenew={onRenew}
          onSetup={onSetup}
          testId={`${testId}-${String(i)}`}
        />
      ))}
    </div>
  );
}
