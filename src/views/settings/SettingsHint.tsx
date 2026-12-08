import { useEffect, useState } from "react";
import { localNetworkHint, openSystemSettings, type SettingsPane } from "../../core/api";
import { t } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { LOCAL_NETWORK_WAIT_MS, localNetworkNote } from "./permissions";
import { Button } from "../../ui/Button";

/** Opens a system settings page; `failed` is set when the system could not show it. */
export function useOpenSettings(pane: SettingsPane) {
  const [failed, setFailed] = useState(false);
  const open = () => {
    setFailed(false);
    openSystemSettings(pane).catch(() => {
      setFailed(true);
    });
  };
  return { open, failed };
}

/**
 * Calm note with one action that leads to the system settings, for a permission the user changes
 * there (notifications). `testId` is the prefix: `<prefix>`, `<prefix>-open`.
 */
export function SettingsHint({
  testId,
  title,
  text,
  pane,
}: {
  readonly testId: string;
  readonly title: string;
  readonly text: string;
  readonly pane: SettingsPane;
}) {
  const { open, failed } = useOpenSettings(pane);
  return (
    <div className="settings-hint" data-testid={testId}>
      <p className="settings-hint__title">{title}</p>
      <p className="settings-hint__text">{text}</p>
      <div className="wizard-actions wizard-actions--start">
        <Button variant="secondary" onClick={open} data-testid={`${testId}-open`}>
          {t("permissions.openSettings")}
        </Button>
      </div>
      {failed && <ErrorBar message={t("permissions.openFailed")} testId={`${testId}-error`} />}
    </div>
  );
}

/** True once `busy` has lasted `LOCAL_NETWORK_WAIT_MS`; false again as soon as it ends. */
function useWaitedLong(busy: boolean): boolean {
  const [waited, setWaited] = useState(false);
  useEffect(() => {
    if (!busy) return;
    const timer = setTimeout(() => {
      setWaited(true);
    }, LOCAL_NETWORK_WAIT_MS);
    // The end of a check resets it, so the next check waits its seconds again.
    return () => {
      clearTimeout(timer);
      setWaited(false);
    };
  }, [busy]);
  return busy && waited;
}

/**
 * The local-network note of a forge check (#1207): `waiting` while a check of a local forge on
 * macOS runs for a few seconds (the system prompt may sit behind the window), `blocked` after it
 * failed as unreachable. The backend decides whether the address is local; it is asked only while
 * a check runs or after it failed as unreachable.
 */
export function useLocalNetworkNote(
  baseUrl: string,
  busy: boolean,
  errorKind: string | null,
): "waiting" | "blocked" | null {
  const waitedLong = useWaitedLong(busy);
  const ask = busy || errorKind === "forge_unreachable";
  // The answer belongs to the address it was asked for; a stale one never applies.
  const [answer, setAnswer] = useState<{ readonly url: string; readonly yes: boolean } | null>(
    null,
  );
  const known = answer?.url === baseUrl;
  useEffect(() => {
    if (!ask || known) return;
    let live = true;
    localNetworkHint(baseUrl).then(
      (yes) => {
        if (live) setAnswer({ url: baseUrl, yes });
      },
      () => {
        if (live) setAnswer(null);
      },
    );
    return () => {
      live = false;
    };
  }, [ask, known, baseUrl]);
  const applies = known && answer.yes;
  return localNetworkNote({ busy, waitedLong, errorKind, applies });
}

/**
 * The note for `useLocalNetworkNote`: while waiting, where the macOS prompt is; after a failure,
 * how to allow the access later. Both lead to the system settings page. Nothing without a note.
 */
export function LocalNetworkHint({
  note,
  testId,
}: {
  readonly note: "waiting" | "blocked" | null;
  readonly testId: string;
}) {
  if (note === null) return null;
  const waiting = note === "waiting";
  return (
    <SettingsHint
      testId={waiting ? `${testId}-waiting` : testId}
      title={t(waiting ? "permissions.localNetworkWaitTitle" : "permissions.localNetworkTitle")}
      text={t(waiting ? "permissions.localNetworkWaitText" : "permissions.localNetworkHint")}
      pane="local_network"
    />
  );
}
