// The one action that fixes a part (#885, #924), shared by the hint at the affected repository and
// the status page: its button text, what it runs, and its progress per part.

import { useState, type ReactNode } from "react";
import {
  claudeLogin,
  desktopPermissionRequest,
  type DesktopPermission,
  hygieneRequest,
  openLoginItems,
  serviceTokenGrant,
  setupServiceAction,
  unlockKeychain,
  type ServiceAction,
} from "../../core/api";
import { hostDesktopPermissions } from "../../core/hostsApi";
import { useRouter } from "../../state/router";
import { KeychainGrantDialog } from "../settings/KeychainGrantDialog";
import type { ComponentHealth, ComponentId, FixAction } from "./model";

/** Whether a permission still stops the workers' desktop control (`agent_desktop::blocking`). */
function blocking(permission: DesktopPermission): boolean {
  return permission.name !== "automation" && permission.state !== "granted";
}

/** The service command behind each service action. */
const SERVICE_ACTION = {
  restart_service: "restart",
  start_service: "start",
  install_service: "install",
} as const satisfies Record<string, ServiceAction>;

type ActionStatus = "idle" | "busy" | "done" | "failed";

export interface FixActions {
  /** Runs `action` for `part`; a step in another view first calls `onLeave`. */
  readonly run: (part: ComponentHealth, action: FixAction) => void;
  readonly status: (id: ComponentId) => ActionStatus;
  /** The keychain explanation while it is open; render it next to the buttons. */
  readonly dialog: ReactNode;
}

/**
 * Runs fixing actions and tracks their progress; `refresh` reads the health again after one
 * finished, `onLeave` runs before a step that opens another view (the status page closes then).
 */
export function useFixActions(
  refresh: () => void,
  testId: string,
  onLeave?: () => void,
): FixActions {
  const { openSettings, openRenew, openHosts, openStorage, openTriage } = useRouter();
  const [actions, setActions] = useState<Partial<Record<ComponentId, ActionStatus>>>({});
  const [explaining, setExplaining] = useState<{
    readonly part: ComponentHealth;
    readonly account: string;
  } | null>(null);

  const mark = (part: ComponentHealth, status: ActionStatus) => {
    setActions((prev) => ({ ...prev, [part.id]: status }));
  };
  const settle = (part: ComponentHealth, work: Promise<unknown>) => {
    mark(part, "busy");
    work.then(
      () => {
        mark(part, "done");
        refresh();
      },
      () => {
        mark(part, "failed");
      },
    );
  };
  const run = (part: ComponentHealth, action: FixAction) => {
    switch (action.kind) {
      case "sign_in":
        onLeave?.();
        openRenew(action.account);
        return;
      case "open_settings":
        onLeave?.();
        openSettings();
        return;
      case "open_hosts":
        onLeave?.();
        openHosts();
        return;
      case "open_storage":
        onLeave?.();
        openStorage(action.section);
        return;
      case "open_triage":
        onLeave?.();
        openTriage();
        return;
      case "grant_keychain":
        // Explain the coming prompt first; the dialog continues with the grant.
        setExplaining({ part, account: action.account });
        return;
      case "clean_up":
        settle(part, hygieneRequest("reconcile"));
        return;
      case "claude_login":
        settle(part, claudeLogin());
        return;
      case "open_login_items":
        settle(part, openLoginItems());
        return;
      case "request_desktop_permission":
        // The system's own dialog and the right pane of System Settings, for the program the
        // workers run under (#1450); a worker machine asks the person there.
        settle(
          part,
          action.host === null
            ? desktopPermissionRequest(action.permission)
            : hostDesktopPermissions(action.host, true),
        );
        return;
      case "recheck_desktop":
        // Checks (and repairs) the session there again; "failed" while it still does not work,
        // so the card stays with its steps.
        settle(
          part,
          hostDesktopPermissions(action.host, false).then((permissions) => {
            if (permissions.some(blocking)) throw new Error("desktop still down");
          }),
        );
        return;
      case "restart_service":
      case "start_service":
      case "install_service":
        settle(part, setupServiceAction(action.service, SERVICE_ACTION[action.kind]));
    }
  };

  const dialog =
    explaining === null ? null : (
      <KeychainGrantDialog
        testId={`${testId}-keychain-explain`}
        accountName={explaining.account}
        onCancel={() => {
          setExplaining(null);
        }}
        onContinue={() => {
          const { part, account: id } = explaining;
          setExplaining(null);
          settle(part, part.id === "app_sync" ? unlockKeychain(id) : serviceTokenGrant(id));
        }}
      />
    );
  return { run, status: (id) => actions[id] ?? "idle", dialog };
}
