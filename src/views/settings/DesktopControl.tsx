// Agent Desktop on the skill page (#995): the open-source desktop control workers use for checks
// of desktop apps. One state line and one button for this computer, with a "Request permission"
// button for every permission the workers miss here (macOS asks for Gitoodo Service, the program
// they run under, #1449/#1450); every worker computer with what its last setup found and a
// "Request permissions" button. Whether workers may use a
// machine's desktop for tests is set per machine on the worker machines page (#995).
// Gitoodo installs and updates Agent Desktop by itself, here and on the worker computers.

import { useCallback, useEffect, useId, useRef, useState } from "react";
import {
  desktopAccessCheck,
  desktopInstall,
  desktopPermissionRequest,
  desktopStatus,
  type DesktopPermission,
  type DesktopStatus,
} from "../../core/api";
import {
  hostDesktopPermissions,
  hostsList,
  type DesktopRecord,
  type HostEntry,
} from "../../core/hostsApi";
import { t, type MessageKey } from "../../i18n";
import { Button } from "../../ui/Button";
import { errorText } from "../detail/errors";
import { SESSION_FAULTS } from "../status/model";

/** Whether a permission keeps Agent Desktop from working (automation is asked per app). */
function blocking(permission: DesktopPermission): boolean {
  return permission.name !== "automation" && permission.state !== "granted";
}

const PERMISSION_NAMES: Readonly<Record<string, MessageKey>> = {
  accessibility: "skills.permAccessibility",
  screen_recording: "skills.permScreen",
  automation: "skills.permAutomation",
  interactive_session: "skills.permSession",
  session_stuck: "skills.permStuck",
};

export function permissionName(name: string): string {
  const key = PERMISSION_NAMES[name];
  return key === undefined ? name : t(key);
}

function permissionState(permission: DesktopPermission): string {
  if (permission.state === "granted") return t("skills.permGranted");
  if (permission.name === "automation") return t("skills.permPerApp");
  return t("skills.permMissing");
}

/** Which version step comes next here; permissions have their own buttons. */
export function localAction(status: DesktopStatus): "install" | "update" | null {
  if (status.installed === null) return "install";
  if (status.latest !== null && status.latest !== status.installed) return "update";
  return null;
}

export function localLine(status: DesktopStatus): string {
  if (status.busy) return t("skills.desktopUpdating");
  if (status.installed === null) return t("skills.desktopMissing");
  if (status.latest !== null && status.latest !== status.installed)
    return t("skills.desktopOutdated", { version: status.installed, latest: status.latest });
  if (status.permissions.some(blocking))
    return t(status.denied ? "skills.desktopRefused" : "skills.desktopNeedsPermission", {
      version: status.installed,
    });
  return t("skills.desktopReady", { version: status.installed });
}

/**
 * Asks a worker computer to open Agent Desktop's permission guide, so the person there approves.
 * Shown with the setup result of that computer and in its list entry.
 */
export function RequestDesktopPermissions({
  name,
  testId,
  onApproved,
}: {
  readonly name: string;
  readonly testId: string;
  readonly onApproved?: (() => void) | undefined;
}) {
  const [phase, setPhase] = useState<"idle" | "asking" | "asked" | "session" | "approved">("idle");
  const [failure, setFailure] = useState<string | null>(null);
  const ask = () => {
    setPhase("asking");
    setFailure(null);
    hostDesktopPermissions(name, true).then(
      (permissions) => {
        const open = permissions.filter(blocking);
        if (open.length === 0) {
          setPhase("approved");
          onApproved?.();
        } else if (open.every((p) => SESSION_FAULTS.includes(p.name))) setPhase("session");
        else setPhase("asked");
      },
      (err: unknown) => {
        setPhase("idle");
        setFailure(errorText(err));
      },
    );
  };
  const note =
    phase === "asked"
      ? t("skills.requestAsked", { name })
      : phase === "session"
        ? t("skills.requestSession", { name })
        : phase === "approved"
          ? t("skills.requestApproved", { name })
          : null;
  return (
    <div className="desk-ctl__request" data-testid={testId}>
      {phase !== "approved" && (
        <Button
          variant="secondary"
          // Not `disabled` while asking: the button keeps focus during its own run (#337).
          aria-disabled={phase === "asking"}
          aria-label={t("skills.requestLabel", { name })}
          onClick={() => {
            if (phase !== "asking") ask();
          }}
          data-testid={`${testId}-button`}
        >
          {t(phase === "asking" ? "skills.requesting" : "skills.request")}
        </Button>
      )}
      {note !== null && (
        <p className="settings-status" role="status" data-testid={`${testId}-note`}>
          {note}
        </p>
      )}
      {failure !== null && (
        <p className="settings-status" role="alert" data-testid={`${testId}-failed`}>
          {t("skills.requestFailed", { message: failure })}
        </p>
      )}
    </div>
  );
}

/** One worker computer: Agent Desktop's version there and what its last setup left open. */
function WorkerDesktop({ host }: { readonly host: HostEntry }) {
  const [record, setRecord] = useState<DesktopRecord | null>(host.desktop);
  const id = `settings-desktop-host-${host.name.replace(/[^A-Za-z0-9-]/g, "_")}`;
  const line =
    record === null
      ? t("skills.hostPending")
      : record.error !== undefined
        ? record.needs_permission === true
          ? t("skills.hostPermission")
          : t("skills.hostFailed")
        : t("skills.hostReady", { version: record.version ?? "?" });
  return (
    <li className="desk-ctl__host" data-testid={id}>
      <div className="desk-ctl__host-head">
        <span className="list-row__label" dir="ltr">
          {host.name}
        </span>
        <span className="settings-status" data-testid={`${id}-state`}>
          {line}
        </span>
      </div>
      {record?.error !== undefined && record.needs_permission !== true && (
        <p className="desk-ctl__detail" data-testid={`${id}-error`}>
          {record.error}
        </p>
      )}
      {record?.needs_permission === true && (
        <RequestDesktopPermissions
          name={host.name}
          testId={`${id}-request`}
          onApproved={() => {
            setRecord({
              ...(record.version === undefined ? {} : { version: record.version }),
              at: record.at,
            });
          }}
        />
      )}
    </li>
  );
}

/** How long the page keeps looking after a request while the person switches it on. */
const WATCH_MS = 120_000;
const WATCH_EVERY_MS = 2_500;

/**
 * State line and the one next step for Agent Desktop on this computer; also the onboarding offer.
 * Every missing permission of the workers (Gitoodo Service, #1449) has its own "Request
 * permission" button (#1450); after a request the page looks again by itself until it is on.
 * `compact` lists only the missing permissions (the setup assistants).
 */
function LocalDesktop({
  compact = false,
  onStatus,
}: {
  readonly compact?: boolean;
  readonly onStatus?: (status: DesktopStatus) => void;
}) {
  const [status, setStatus] = useState<DesktopStatus | null>(null);
  const [working, setWorking] = useState(false);
  const [asking, setAsking] = useState<string | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const alive = useRef(true);
  const watchUntil = useRef(0);
  const ids = useId();

  const take = useCallback(
    (value: DesktopStatus) => {
      if (!alive.current) return;
      setStatus(value);
      onStatus?.(value);
      if (!value.permissions.some(blocking)) watchUntil.current = 0;
    },
    [onStatus],
  );

  const load = useCallback(() => {
    desktopStatus().then(take, (err: unknown) => {
      if (alive.current) setFailure(errorText(err));
    });
  }, [take]);

  useEffect(() => {
    alive.current = true;
    load();
    return () => {
      alive.current = false;
    };
  }, [load]);

  // After a request: look again every few seconds and when the window is back in front, until
  // everything is granted or two minutes have passed.
  useEffect(() => {
    const again = () => {
      if (Date.now() > watchUntil.current) return;
      desktopAccessCheck().then(take, () => undefined);
    };
    const timer = globalThis.setInterval(again, WATCH_EVERY_MS);
    globalThis.addEventListener("focus", again);
    return () => {
      globalThis.clearInterval(timer);
      globalThis.removeEventListener("focus", again);
    };
  }, [take]);

  const request = useCallback(
    (permission: string) => {
      if (asking !== null) return;
      setFailure(null);
      setAsking(permission);
      watchUntil.current = Date.now() + WATCH_MS;
      desktopPermissionRequest(permission)
        .then(take, (err: unknown) => {
          if (alive.current) setFailure(errorText(err));
        })
        .finally(() => {
          if (alive.current) setAsking(null);
        });
    },
    [asking, take],
  );

  if (status === null) {
    return (
      <p className="settings-status" role="status" data-testid="settings-desktop-loading">
        {failure === null ? t("skills.desktopChecking") : t("skills.desktopCheckFailed")}
      </p>
    );
  }
  if (!status.supported) {
    return (
      <p className="settings-status" data-testid="settings-desktop-store">
        {t("skills.desktopStore")}
      </p>
    );
  }
  const action = localAction(status);
  const run = () => {
    if (working || action === null) return;
    setFailure(null);
    setWorking(true);
    desktopInstall()
      .then(take, (err: unknown) => {
        if (alive.current) setFailure(errorText(err));
      })
      .finally(() => {
        if (alive.current) setWorking(false);
      });
  };
  const missing = status.installed === null ? [] : status.permissions.filter(blocking);
  const shownPermissions = compact ? missing : status.permissions;
  const stale = missing.some((p) => status.stale.includes(p.name));
  return (
    <div className="desk-ctl__part" data-testid="settings-desktop-local">
      <div className="desk-ctl__line">
        <p
          className="desk-ctl__summary"
          role="status"
          aria-live="polite"
          data-testid="settings-desktop-summary"
        >
          {working ? t("skills.desktopUpdating") : localLine(status)}
        </p>
        {action !== null && (
          <Button
            variant={action === "update" ? "secondary" : "primary"}
            aria-disabled={working || status.busy}
            onClick={run}
            data-testid="settings-desktop-action"
          >
            {t(action === "install" ? "skills.desktopInstall" : "skills.desktopUpdate")}
          </Button>
        )}
      </div>
      {shownPermissions.length > 0 && status.installed !== null && (
        <ul className="desk-ctl__perms" data-testid="settings-desktop-permissions">
          {shownPermissions.map((p) => {
            const open = blocking(p);
            const again = status.stale.includes(p.name);
            return (
              <li
                key={p.name}
                className="desk-ctl__perm"
                data-testid={`settings-desktop-perm-${p.name}`}
              >
                <span id={`${ids}-${p.name}`}>{permissionName(p.name)}</span>
                <span className="desk-ctl__perm-end">
                  <span className={`desk-ctl__state${open ? " desk-ctl__state--missing" : ""}`}>
                    {open && again ? t("skills.permStale") : permissionState(p)}
                  </span>
                  {open && (
                    <Button
                      variant="primary"
                      // Not `disabled` while asking: the button keeps focus during its run (#337).
                      aria-disabled={asking !== null}
                      // Named by its visible text (#337); the row's permission describes it.
                      aria-describedby={`${ids}-${p.name}`}
                      onClick={() => {
                        request(p.name);
                      }}
                      data-testid={`settings-desktop-request-${p.name}`}
                    >
                      {t(
                        asking === p.name
                          ? "skills.permRequesting"
                          : again
                            ? "skills.permRequestAgain"
                            : "skills.permRequest",
                      )}
                    </Button>
                  )}
                </span>
              </li>
            );
          })}
        </ul>
      )}
      {missing.length > 0 && (
        <p className="settings-status" data-testid="settings-desktop-grant-hint">
          {t(stale ? "skills.desktopStaleHint" : "skills.desktopGrantHint")}
        </p>
      )}
      {status.error !== null && failure === null && (
        <p className="desk-ctl__detail" role="alert" data-testid="settings-desktop-error">
          {t("skills.desktopFailed", { message: status.error })}
        </p>
      )}
      {failure !== null && (
        <p className="desk-ctl__detail" role="alert" data-testid="settings-desktop-failed">
          {t("skills.desktopFailed", { message: failure })}
        </p>
      )}
    </div>
  );
}

/** The Agent Desktop section of the skill page. */
export function DesktopControl() {
  const [hosts, setHosts] = useState<readonly HostEntry[] | null>(null);
  const [supported, setSupported] = useState(true);
  useEffect(() => {
    let alive = true;
    hostsList().then(
      (reply) => {
        if (!alive) return;
        setHosts(reply.hosts);
      },
      () => {
        if (alive) setHosts([]);
      },
    );
    return () => {
      alive = false;
    };
  }, []);
  const onStatus = useCallback((status: DesktopStatus) => {
    setSupported(status.supported);
  }, []);
  return (
    <section
      className="desk-ctl"
      aria-labelledby="settings-desktop-title"
      data-testid="settings-desktop"
    >
      <h3
        className="desk-ctl__title"
        id="settings-desktop-title"
        data-testid="settings-desktop-title"
      >
        {t("skills.desktopTitle")}
      </h3>
      <p className="settings-status">{t("skills.desktopIntro")}</p>
      <LocalDesktop onStatus={onStatus} />
      {supported && hosts !== null && hosts.length > 0 && (
        <div className="desk-ctl__part" data-testid="settings-desktop-hosts">
          <h4 className="desk-ctl__subhead">{t("skills.desktopHosts")}</h4>
          <p className="settings-status">{t("skills.desktopHostsHint")}</p>
          <ul className="desk-ctl__hosts">
            {hosts.map((host) => (
              <WorkerDesktop key={host.name} host={host} />
            ))}
          </ul>
        </div>
      )}
      {supported && (
        <p className="settings-status" data-testid="settings-desktop-where">
          {t("skills.desktopWhere")}
        </p>
      )}
    </section>
  );
}

/** The optional offer in the setup assistants: what Agent Desktop is for, its state and button. */
export function DesktopOffer({ testId }: { readonly testId: string }) {
  return (
    <div className="desk-ctl__part" data-testid={testId}>
      <p className="settings-switch__hint">{t("skills.desktopOffer")}</p>
      <LocalDesktop compact />
    </div>
  );
}

/**
 * The desktop system of a machine as the setup reports it (`uname -sm` such as `Darwin arm64`,
 * `Windows x86_64`, or `macos`/`windows`); `null` for a system without desktop tests.
 */
export function desktopSystem(system: string): "macos" | "windows" | "linux" | null {
  const first = (system.trim().split(/\s+/)[0] ?? "").toLowerCase();
  if (first === "darwin" || first === "macos") return "macos";
  if (first === "windows" || first === "linux") return first;
  return null;
}

/** What a desktop system needs for desktop tests, with what each item is for (#1487). */
export function checklistItems(
  system: "macos" | "windows" | "linux",
): readonly { readonly name: string; readonly purpose: MessageKey }[] {
  if (system === "linux")
    return [{ name: "accessibility", purpose: "skills.purposeAccessibility" }];
  return system === "macos"
    ? [
        { name: "accessibility", purpose: "skills.purposeAccessibility" },
        { name: "screen_recording", purpose: "skills.purposeScreen" },
      ]
    : [{ name: "interactive_session", purpose: "skills.purposeSession" }];
}

/**
 * The checklist of the setup assistant (#1487): before workers use the desktop of a new
 * machine, which permissions it needs there, what each is for and how the person there grants
 * them. Nothing for a system without desktop tests.
 */
export function DesktopChecklist({
  system,
  name,
  testId,
}: {
  readonly system: string;
  readonly name: string;
  readonly testId: string;
}) {
  const kind = desktopSystem(system);
  const titleId = useId();
  if (kind === null) return null;
  return (
    <section
      className="desk-ctl desk-ctl--checklist"
      aria-labelledby={titleId}
      data-testid={testId}
      data-system={kind}
    >
      <h3 className="desk-ctl__title" id={titleId}>
        {t("skills.checklistTitle", { name })}
      </h3>
      <p className="settings-status">
        {t(
          (
            {
              macos: "skills.checklistMac",
              windows: "skills.checklistWindows",
              linux: "skills.checklistLinux",
            } as const
          )[kind],
          { name },
        )}
      </p>
      <ul className="desk-ctl__checklist" data-testid={`${testId}-items`}>
        {checklistItems(kind).map((item) => (
          <li key={item.name} data-testid={`${testId}-${item.name}`}>
            <span className="desk-ctl__check-name">{permissionName(item.name)}</span>{" "}
            <span className="desk-ctl__check-purpose">{t(item.purpose)}</span>
          </li>
        ))}
      </ul>
      {kind === "macos" && (
        <p className="settings-status" data-testid={`${testId}-how`}>
          {t("skills.checklistHow", { name })}
        </p>
      )}
    </section>
  );
}
