import { useEffect, useId, useState, type ReactNode } from "react";
import {
  desktopAccessCheck,
  fullDiskAccessStatus,
  notificationStatus,
  type DesktopPermission,
  type FullDiskAccess,
  type FullDiskStatus,
  type NotificationPermission,
  type SettingsPane,
} from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Card } from "../../ui/Card";
import { ErrorBar } from "../../ui/ErrorBar";
import { SectionHeader } from "../../ui/SectionHeader";
import { Page } from "./GeneralPages";
import { NotifyAllowHint } from "./NotifyAllow";
import { useOpenSettings } from "./SettingsHint";

type Access = FullDiskAccess | "unavailable" | "checking";

const accessText = {
  granted: "skills.permGranted",
  missing: "skills.permMissing",
  unknown: "permissions.unknown",
  unavailable: "permissions.unavailable",
  checking: "permissions.checking",
} as const;

function AccessRow({
  label,
  state,
  id,
}: {
  readonly label: ReactNode;
  readonly state: Access;
  readonly id: string;
}) {
  return (
    <li className="settings-permission-row">
      <span>{label}</span>
      <span aria-live="polite" data-testid={id}>
        {t(accessText[state])}
      </span>
    </li>
  );
}

function PermissionSection({
  pane,
  title,
  id,
  children,
  action,
}: {
  readonly pane: SettingsPane;
  readonly title: string;
  readonly id: string;
  readonly children?: ReactNode;
  readonly action?: ReactNode;
}) {
  const titleId = useId();
  const buttonId = useId();
  const { open, failed } = useOpenSettings(pane);
  return (
    <section
      className="settings-section"
      aria-labelledby={titleId}
      data-testid={`permissions-${id}`}
    >
      <SectionHeader title={title} id={titleId} />
      {children}
      {action ?? (
        <div className="wizard-actions wizard-actions--start">
          <Button
            id={buttonId}
            aria-labelledby={`${buttonId} ${titleId}`}
            variant="secondary"
            onClick={open}
            data-testid={`${id}-open`}
          >
            {t("permissions.openSettings")}
          </Button>
        </div>
      )}
      {failed && <ErrorBar message={t("permissions.openFailed")} testId={`${id}-error`} />}
    </section>
  );
}

function diskState(
  status: FullDiskStatus | null | undefined,
  process: "app" | "classifier" | "dispatcher",
): Access {
  if (status === undefined) return "checking";
  if (status === null) return "unknown";
  return status[process] ?? "unavailable";
}

function accessibilityState(permission: DesktopPermission): Access {
  if (permission.state === "granted") return "granted";
  if (permission.state === "denied" || permission.state === "not_determined") return "missing";
  return "unknown";
}

export function watchPermissionRefresh(
  target: {
    readonly isHidden: () => boolean;
    readonly onFocus: (listener: () => void) => () => void;
    readonly onVisibility: (listener: () => void) => () => void;
  },
  load: (isCurrent: () => boolean) => void,
  debounceMs = 50,
): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let generation = 0;
  const refresh = () => {
    if (target.isHidden()) return;
    clearTimeout(timer);
    const current = ++generation;
    // A return from System Settings can trigger both focus and visibility events.
    timer = setTimeout(() => {
      load(() => current === generation);
    }, debounceMs);
  };
  refresh();
  const offFocus = target.onFocus(refresh);
  const offVisibility = target.onVisibility(refresh);
  return () => {
    generation++;
    clearTimeout(timer);
    offFocus();
    offVisibility();
  };
}

export function PermissionsContent({
  store,
  disk,
  notifications,
  accessibility,
  onBack,
  onNotificationAnswer,
}: {
  readonly store: boolean;
  readonly disk: FullDiskStatus | null | undefined;
  readonly notifications: NotificationPermission | undefined;
  readonly accessibility: DesktopPermission | null;
  readonly onBack: () => void;
  readonly onNotificationAnswer: (permission: NotificationPermission) => void;
}) {
  const notificationAccess = notifications === "denied" ? "missing" : (notifications ?? "checking");
  return (
    <Page page="permissions" title={t("permissions.title")} onBack={onBack}>
      {!store && disk?.supported !== false && (
        <PermissionSection
          pane="full_disk_access"
          title={t("permissions.fullDiskAccess")}
          id="full-disk-access"
        >
          <p className="settings-page__hint">{t("permissions.fullDiskAccessHint")}</p>
          <Card as="ul">
            <AccessRow
              label={t("permissions.app")}
              state={diskState(disk, "app")}
              id="full-disk-access-app"
            />
            <AccessRow
              label={t("permissions.classifier")}
              state={diskState(disk, "classifier")}
              id="full-disk-access-classifier"
            />
            <AccessRow
              label={t("permissions.dispatcher")}
              state={diskState(disk, "dispatcher")}
              id="full-disk-access-dispatcher"
            />
          </Card>
        </PermissionSection>
      )}
      <PermissionSection
        pane="local_network"
        title={t("permissions.localNetwork")}
        id="local-network"
      >
        <p className="settings-page__hint">{t("permissions.localNetworkOverview")}</p>
      </PermissionSection>
      <PermissionSection
        pane="notifications"
        title={t("permissions.notifications")}
        id="notifications"
        action={
          notificationAccess === "undecided" ? (
            <NotifyAllowHint testId="notifications" onAnswer={onNotificationAnswer} />
          ) : undefined
        }
      >
        {notificationAccess !== "undecided" && (
          <Card as="ul">
            <AccessRow
              label={t("permissions.app")}
              state={notificationAccess}
              id="notifications-status"
            />
          </Card>
        )}
      </PermissionSection>
      {!store && (
        <PermissionSection
          pane="accessibility"
          title={t("skills.permAccessibility")}
          id="accessibility"
        >
          <p className="settings-page__hint">{t("permissions.accessibilityOverview")}</p>
          {accessibility !== null && (
            <Card as="ul">
              <AccessRow
                label={<bdi>Gitoodo Service</bdi>}
                state={accessibilityState(accessibility)}
                id="accessibility-status"
              />
            </Card>
          )}
        </PermissionSection>
      )}
    </Page>
  );
}

export function PermissionsPage({
  store,
  onBack,
}: {
  readonly store: boolean;
  readonly onBack: () => void;
}) {
  const [disk, setDisk] = useState<FullDiskStatus | null>();
  const [notifications, setNotifications] = useState<NotificationPermission>();
  const [accessibility, setAccessibility] = useState<DesktopPermission | null>(null);
  const [notificationAnswer, setNotificationAnswer] = useState(0);

  useEffect(
    () =>
      watchPermissionRefresh(
        {
          isHidden: () => document.visibilityState === "hidden",
          onFocus: (listener) => {
            window.addEventListener("focus", listener);
            return () => {
              window.removeEventListener("focus", listener);
            };
          },
          onVisibility: (listener) => {
            document.addEventListener("visibilitychange", listener);
            return () => {
              document.removeEventListener("visibilitychange", listener);
            };
          },
        },
        (isCurrent) => {
          void notificationStatus()
            .catch(() => "unknown" as const)
            .then((status) => {
              if (isCurrent()) setNotifications(status);
            });
          if (store) return;
          void fullDiskAccessStatus()
            .catch(() => null)
            .then((status) => {
              if (isCurrent()) setDisk(status);
            });
          void desktopAccessCheck()
            .catch(() => null)
            .then((status) => {
              if (!isCurrent()) return;
              const permission = status?.checked
                ? status.permissions.find(({ name }) => name === "accessibility")
                : undefined;
              setAccessibility(permission ?? null);
            });
        },
      ),
    [store, notificationAnswer],
  );

  return (
    <PermissionsContent
      store={store}
      disk={disk}
      notifications={notifications}
      accessibility={accessibility}
      onBack={onBack}
      onNotificationAnswer={(answer) => {
        setNotifications(answer);
        setNotificationAnswer((previous) => previous + 1);
      }}
    />
  );
}
