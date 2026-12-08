// One-time hint for existing installs (#764): the orchestrator still writes as the user, so a
// separate worker account is recommended. Nothing changes until the user chooses; "Not now" and any
// choice end the hint for good (`orchestrator_hint_done` in orchestration.json).
//
// Never above the work (#919): one quiet entry in the footer, and one calm line in Settings ›
// Accounts › orchestrator account, where the choice is made. Neither shifts a view's content.

import { useEffect, useRef, useState } from "react";
import { dismissWorkerHint, workerAccounts, type WorkerHost } from "../../core/workerApi";
import { t } from "../../i18n";
import { Icon } from "../../ui/Icon";

/** Set once the hint ended in this session; every place showing it listens. */
let ended = false;
/** The footer entry was used: the settings line scrolls into view once. */
let jump = false;
const listeners = new Set<() => void>();

/** Ends the hint everywhere at once, e.g. after "Not now" or once a worker account is chosen. */
export function endWorkerHint(): void {
  if (ended) return;
  ended = true;
  for (const listener of listeners) listener();
}

/** The host the orchestrator still writes on as the user, while the hint is due; else `null`. */
function useHintHost(): WorkerHost | null {
  const [host, setHost] = useState<WorkerHost | null>(null);
  const [gone, setGone] = useState(ended);
  useEffect(() => {
    let live = true;
    const listener = () => {
      setGone(true);
    };
    listeners.add(listener);
    if (!ended) {
      workerAccounts().then(
        (overview) => {
          if (!live) return;
          if (!overview.hint) return;
          setHost(overview.hosts.find((h) => h.personal) ?? null);
        },
        () => undefined,
      );
    }
    return () => {
      live = false;
      listeners.delete(listener);
    };
  }, []);
  return gone ? null : host;
}

/** Quiet footer entry: a click opens the orchestrator account in the settings. */
export function WorkerHintEntry({ onOpen }: { readonly onOpen: (account: string) => void }) {
  const host = useHintHost();
  if (host === null) return null;
  const person = host.people[0]?.id ?? host.acting.id;
  return (
    <button
      type="button"
      className="shell__worker-hint"
      title={t("workerAccount.hintText")}
      onClick={() => {
        jump = true;
        onOpen(person);
      }}
      data-testid="shell-worker-hint"
    >
      <Icon name="owner" />
      <span className="shell__worker-hint-label">{t("workerAccount.hintTitle")}</span>
    </button>
  );
}

/** The calm line above the orchestrator accounts in the settings, with "Not now". */
export function WorkerHintLine() {
  const host = useHintHost();
  const line = useRef<HTMLParagraphElement>(null);
  useEffect(() => {
    if (host === null || !jump) return;
    jump = false;
    line.current?.scrollIntoView({ block: "center" });
  }, [host]);
  if (host === null) return null;
  return (
    <p className="worker-section__hint-line" ref={line} data-testid="settings-worker-hint">
      <span>{t("workerAccount.hintText")}</span>
      <button
        type="button"
        className="worker-link worker-section__hint-dismiss"
        onClick={() => {
          endWorkerHint();
          void dismissWorkerHint().catch(() => undefined);
        }}
        data-testid="settings-worker-hint-dismiss"
      >
        {t("workerAccount.hintDismiss")}
      </button>
    </p>
  );
}
