// Settings › Accounts › "Orchestrator-Konto" (#764): one row per forge host with the account the
// orchestrator acts as, a warning while that is the user's own, and change, check and renew.
// The one-time hint for existing installs sits here as one calm line with "Not now" (#919).

import { useState } from "react";
import type { AccountConfig } from "../../core/types";
import type { WorkerHost, WorkerOverview } from "../../core/workerApi";
import { t } from "../../i18n";
import { Bar } from "../../ui/Bar";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { SectionHeader } from "../../ui/SectionHeader";
import { openReplaceToken } from "../../state/replaceToken";
import { hostLabel } from "../settings/wizard";
import { WorkerCheckView, WorkerHostPanel } from "./WorkerAccountPanel";
import { ConnectBot, renewOwnToken, useWorkerOverview } from "./WorkerAccounts";
import { endWorkerHint, WorkerHintLine } from "./WorkerHint";

type Open = { readonly host: string; readonly what: "change" | "check" } | null;

/** The worker account as "Token ersetzen …" replaces its token. */
function accountOf(host: WorkerHost): AccountConfig {
  return {
    id: host.acting.id,
    kind: host.kind,
    label: host.acting.label,
    base_url: host.base_url,
    login: host.acting.login,
  };
}

export function WorkerAccountSection() {
  const { load, replace: show } = useWorkerOverview();
  // Any choice ends the one-time hint (#764), in the footer too.
  const replace = (overview: WorkerOverview) => {
    if (!overview.hint) endWorkerHint();
    show(overview);
  };
  const [open, setOpen] = useState<Open>(null);
  const [connecting, setConnecting] = useState<WorkerHost | null>(null);
  if (load.state !== "ready" || load.overview.hosts.length === 0) return null;
  if (connecting !== null) {
    return (
      <ConnectBot
        host={connecting}
        backLabel={t("settings.back")}
        onClose={() => {
          setConnecting(null);
        }}
        onChanged={replace}
      />
    );
  }
  const toggle = (host: string, what: "change" | "check") => {
    setOpen((now) => (now?.host === host && now.what === what ? null : { host, what }));
  };
  return (
    <section
      className="settings-section"
      aria-labelledby="settings-worker-title"
      data-testid="settings-worker"
    >
      <SectionHeader
        title={t("workerAccount.sectionTitle")}
        id="settings-worker-title"
        level={2}
        testId="settings-worker-title"
      />
      <p className="settings-section__hint worker-section__hint">
        {t("workerAccount.sectionHint")}
      </p>
      <WorkerHintLine />
      <Card as="ul" data-testid="settings-worker-list">
        {load.overview.hosts.map((host, i) => {
          const name = hostLabel(host.base_url);
          const id = `settings-worker-${String(i)}`;
          const shown = open?.host === host.host ? open.what : null;
          return (
            <li key={`${host.host}-${host.kind}`} className="account-row" data-testid={id}>
              <div className="account-row__main">
                {host.personal ? (
                  <span className="bar-column" aria-hidden="true">
                    <span className="account-row__alert">!</span>
                  </span>
                ) : (
                  <Bar tone="handled" step={3} />
                )}
                <div className="account-row__text">
                  <span className="account-row__label">{name}</span>
                  <span className="account-row__host" data-testid={`${id}-acting`}>
                    {t(
                      host.personal ? "workerAccount.actingPersonal" : "workerAccount.actingWorker",
                      {
                        login: host.acting.login,
                      },
                    )}
                  </span>
                </div>
              </div>
              {host.personal && (
                <p className="worker-section__warn" data-testid={`${id}-warn`}>
                  {t("workerAccount.personalWarn")}
                </p>
              )}
              <div className="account-row__action worker-section__actions">
                <Button
                  variant="secondary"
                  aria-expanded={shown === "change"}
                  aria-label={t("workerAccount.changeLabel", { host: name })}
                  onClick={() => {
                    toggle(host.host, "change");
                  }}
                  data-testid={`${id}-change`}
                >
                  {t(shown === "change" ? "workerAccount.close" : "workerAccount.change")}
                </Button>
                {!host.personal && (
                  <>
                    <Button
                      variant="secondary"
                      aria-expanded={shown === "check"}
                      aria-label={t("workerAccount.checkLabel", { host: name })}
                      onClick={() => {
                        toggle(host.host, "check");
                      }}
                      data-testid={`${id}-check`}
                    >
                      {t("workerAccount.check")}
                    </Button>
                    <Button
                      variant="secondary"
                      onClick={() => {
                        openReplaceToken({ account: accountOf(host), mode: "orchestrator" });
                      }}
                      data-testid={`${id}-renew`}
                    >
                      {t("settings.accountRenew")}
                    </Button>
                  </>
                )}
              </div>
              {shown === "change" && (
                <div className="worker-section__panel">
                  <WorkerHostPanel
                    host={host}
                    titled={false}
                    showActing={false}
                    onChanged={replace}
                    onConnect={setConnecting}
                    onRenew={renewOwnToken}
                    testId={`${id}-panel`}
                  />
                </div>
              )}
              {shown === "check" && !host.personal && (
                <div className="worker-section__panel">
                  <WorkerCheckView host={host} account={host.acting.id} testId={`${id}-result`} />
                </div>
              )}
            </li>
          );
        })}
      </Card>
    </section>
  );
}
