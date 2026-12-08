// Onboarding step "Worker-Konto" (#764): in orchestrator mode, before the services are set up, the
// user decides per forge host who the orchestrator acts as. Where the own account may, Gitoodo
// creates the worker account itself and the header says so; otherwise the guide leads. Skipping
// keeps the own account (no behaviour change).

import { useCallback, useState } from "react";
import type { WorkerHost } from "../../core/workerApi";
import { t } from "../../i18n";
import { stepStatus, type HostSetup } from "../workerAccount/createModel";
import {
  ConnectBot,
  renewOwnToken,
  WorkerHostList,
  useWorkerOverview,
} from "../workerAccount/WorkerAccounts";
import { Frame, type StepProps } from "./OnboardingView";

export function WorkerAccountStep(props: StepProps) {
  const { load, reload, replace } = useWorkerOverview();
  const [connecting, setConnecting] = useState<WorkerHost | null>(null);
  const [setups, setSetups] = useState<Readonly<Record<string, HostSetup>>>({});
  const onSetup = useCallback((host: string, setup: HostSetup) => {
    setSetups((all) => (all[host] === setup ? all : { ...all, [host]: setup }));
  }, []);
  if (connecting !== null) {
    return (
      <ConnectBot
        host={connecting}
        backLabel={t("onboarding.back")}
        onClose={() => {
          setConnecting(null);
        }}
        onChanged={replace}
      />
    );
  }
  const hosts = load.state === "ready" ? load.overview.hosts : [];
  const status = stepStatus(hosts.map((h) => setups[h.host] ?? "checking"));
  return (
    <Frame
      {...props}
      title={t("workerAccount.stepTitle")}
      text={t("workerAccount.stepText")}
      status={status === null ? undefined : t(status)}
      action={{ label: t("onboarding.next"), onClick: props.onNext }}
    >
      <WorkerHostList
        load={load}
        onRetry={reload}
        onChanged={replace}
        onConnect={setConnecting}
        onRenew={renewOwnToken}
        onSetup={onSetup}
        testId="onboarding-worker"
      />
    </Frame>
  );
}
