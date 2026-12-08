// Settings → Notifications & feedback → Phone (#1687): pair a phone by QR code, see where the
// phone page is reachable and unpair phones. The port is open only while a pairing is open or
// a phone is paired; the page says which.

import { useCallback, useEffect, useState } from "react";

import {
  cancelMobilePairing,
  getMobileStatus,
  onMobileChanged,
  removeMobileDevice,
  setMobilePush,
  setMobilePushRelay,
  setMobileRemote,
  startMobilePairing,
  type MobileStatus,
  type PairedDevice,
} from "../../core/mobileApi";
import { formatClock, formatDateTime, t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Input } from "../../ui/Input";
import { SectionHeader } from "../../ui/SectionHeader";
import { Page, Switch, type PageProps } from "./GeneralPages";
import { remoteStateText } from "./mobileRemote";
import "./MobilePage.css";

const PAGE = "settings-page-mobile";

/** The text of a failed command, by the reason Rust gives (`CmdError::Host`). */
function failureText(err: unknown): string {
  const reason = (err as { reason?: unknown } | null)?.reason;
  switch (reason) {
    case "no_network":
      return t("mobile.failNoNetwork");
    case "listen":
      return t("mobile.failListen");
    case "full":
      return t("mobile.failFull");
    case "keychain":
      return t("mobile.failKeychain");
    case "address":
      return t("mobile.failRelay");
    default: {
      const message = (err as { message?: unknown } | null)?.message;
      return t("mobile.failOther", { message: typeof message === "string" ? message : "" });
    }
  }
}

function svgUrl(svg: string): string {
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

function CopyAddress({ url }: { readonly url: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <div className="mobile-address">
      <code className="mobile-address__url" data-testid={`${PAGE}-url`}>
        {url}
      </code>
      <Button
        variant="secondary"
        data-testid={`${PAGE}-copy`}
        onClick={() => {
          navigator.clipboard.writeText(url).then(
            () => {
              setCopied(true);
            },
            () => {
              setCopied(false);
            },
          );
        }}
      >
        {copied ? t("mobile.copied") : t("mobile.copy")}
      </Button>
    </div>
  );
}

function DeviceRow({
  device,
  confirming,
  busy,
  onAsk,
  onCancel,
  onRemove,
  onPush,
}: {
  readonly device: PairedDevice;
  readonly confirming: boolean;
  readonly busy: boolean;
  readonly onAsk: () => void;
  readonly onCancel: () => void;
  readonly onRemove: () => void;
  readonly onPush: (enabled: boolean, preview: boolean) => void;
}) {
  const testId = `${PAGE}-device-${device.id}`;
  return (
    <li className="mobile-device" data-testid={testId}>
      <div className="mobile-device__row">
        <div className="mobile-device__text">
          <span className="mobile-device__name">{device.name}</span>
          <span className="mobile-device__meta">
            {t("mobile.pairedAt", { date: formatDateTime(device.paired_at * 1000) })}
            {device.last_seen > 0
              ? ` · ${t("mobile.lastSeen", { date: formatDateTime(device.last_seen * 1000) })}`
              : ""}
          </span>
        </div>
        {confirming ? null : (
          <Button
            variant="secondary"
            onClick={onAsk}
            aria-label={t("mobile.removeLabel", { name: device.name })}
            data-testid={`${testId}-remove`}
          >
            {t("mobile.remove")}
          </Button>
        )}
      </div>
      {device.push === null ? null : (
        <div className="mobile-device__push" data-testid={`${testId}-push`}>
          <Switch
            testId={`${testId}-push-switch`}
            label={t("mobile.pushOn", { name: device.name })}
            hint={t("mobile.pushHint")}
            checked={device.push_enabled}
            disabled={busy}
            onChange={(on) => {
              onPush(on, device.push_preview);
            }}
          />
          {device.push_enabled ? (
            <Switch
              testId={`${testId}-push-preview`}
              label={t("mobile.pushPreview")}
              hint={t("mobile.pushPreviewHint")}
              checked={device.push_preview}
              disabled={busy}
              onChange={(on) => {
                onPush(true, on);
              }}
            />
          ) : null}
        </div>
      )}
      {confirming ? (
        <div className="account-confirm" role="group" data-testid={`${testId}-confirm`}>
          <span>{t("mobile.confirmRemove", { name: device.name })}</span>
          <div className="account-confirm__actions">
            <Button
              variant="secondary"
              busy={busy}
              onClick={onCancel}
              data-testid={`${testId}-confirm-cancel`}
            >
              {t("mobile.cancel")}
            </Button>
            <Button
              variant="primary"
              busy={busy}
              onClick={onRemove}
              data-testid={`${testId}-confirm-remove`}
            >
              {t("mobile.remove")}
            </Button>
          </div>
        </div>
      ) : null}
    </li>
  );
}

/**
 * An address form for a relay: empty = Gitoodo's own, shown as the placeholder. The parent keys
 * it by the stored address, so a saved change starts a fresh draft.
 */
function AddressForm({
  id,
  label,
  hintId,
  stored,
  placeholder,
  busy,
  onSave,
}: {
  readonly id: string;
  readonly label: string;
  readonly hintId: string;
  readonly stored: string;
  readonly placeholder: string;
  readonly busy: boolean;
  readonly onSave: (address: string | null) => void;
}) {
  const [draft, setDraft] = useState(stored);
  const changed = draft.trim() !== stored;
  return (
    <form
      className="mobile-relay__form"
      onSubmit={(event) => {
        event.preventDefault();
        if (changed) onSave(draft.trim() === "" ? null : draft.trim());
      }}
    >
      <label className="visually-hidden" htmlFor={`${id}-input`}>
        {label}
      </label>
      <Input
        id={`${id}-input`}
        mono
        type="url"
        inputMode="url"
        spellCheck={false}
        autoComplete="off"
        value={draft}
        placeholder={placeholder}
        aria-describedby={hintId}
        onChange={(event) => {
          setDraft(event.target.value);
        }}
        data-testid={`${id}-input`}
      />
      <Button
        variant="secondary"
        type="submit"
        busy={busy}
        disabled={!changed}
        data-testid={`${id}-save`}
      >
        {t("mobile.relaySave")}
      </Button>
    </form>
  );
}

/** The push relay's address (#1897): empty = the GbR's relay; another one for a self-hosted relay. */
function RelaySection({
  status,
  busy,
  onSave,
}: {
  readonly status: MobileStatus;
  readonly busy: boolean;
  readonly onSave: (address: string | null) => void;
}) {
  return (
    <section
      className="settings-section mobile-relay"
      aria-labelledby={`${PAGE}-relay-title`}
      data-testid={`${PAGE}-relay`}
    >
      <SectionHeader title={t("mobile.relayTitle")} id={`${PAGE}-relay-title`} />
      <p className="mobile-muted" id={`${PAGE}-relay-hint`}>
        {t("mobile.relayHint")}
      </p>
      <AddressForm
        key={status.push_relay ?? ""}
        id={`${PAGE}-relay`}
        label={t("mobile.relayLabel")}
        hintId={`${PAGE}-relay-hint`}
        stored={status.push_relay ?? ""}
        placeholder={status.default_relay}
        busy={busy}
        onSave={onSave}
      />
    </section>
  );
}

/**
 * Access on the go (#2127): the switch (on by default; off = the same Wi-Fi only) and the relay's
 * address. A change acts at once: the desktop connects to the relay or closes the connection.
 */
function RemoteSection({
  status,
  busy,
  onChange,
}: {
  readonly status: MobileStatus;
  readonly busy: boolean;
  readonly onChange: (enabled: boolean, relay: string | null) => void;
}) {
  const remote = status.remote;
  const stateText = remoteStateText(status);
  return (
    <section
      className="settings-section mobile-remote"
      aria-labelledby={`${PAGE}-remote-title`}
      data-testid={`${PAGE}-remote`}
    >
      <SectionHeader title={t("mobile.remoteTitle")} id={`${PAGE}-remote-title`} />
      <Switch
        testId={`${PAGE}-remote-switch`}
        label={t("mobile.remoteSwitch")}
        hint={t("mobile.remoteSwitchHint")}
        checked={remote.enabled}
        disabled={busy}
        onChange={(on) => {
          onChange(on, remote.relay);
        }}
      />
      {stateText === null ? null : (
        <p
          className="mobile-muted"
          role="status"
          data-state={remote.state}
          data-testid={`${PAGE}-remote-state`}
        >
          {stateText}
        </p>
      )}
      {remote.enabled ? (
        <>
          <p className="mobile-muted" id={`${PAGE}-remote-relay-hint`}>
            {t("mobile.remoteRelayHint")}
          </p>
          <AddressForm
            key={remote.relay ?? ""}
            id={`${PAGE}-remote-relay`}
            label={t("mobile.remoteRelayLabel")}
            hintId={`${PAGE}-remote-relay-hint`}
            stored={remote.relay ?? ""}
            placeholder={remote.default_relay}
            busy={busy}
            onSave={(address) => {
              onChange(true, address);
            }}
          />
        </>
      ) : null}
    </section>
  );
}

export function MobilePage({
  onBack,
  pairRequest,
}: Pick<PageProps, "onBack"> & {
  /**
   * Counter of the requests from the top bar or the status bar to pair a phone (#1836): each new
   * value starts a pairing once the status is in, unless one is open or a phone paired meanwhile.
   */
  readonly pairRequest?: number | undefined;
}) {
  const [status, setStatus] = useState<MobileStatus | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirm, setConfirm] = useState<string | null>(null);

  const reload = useCallback(() => {
    getMobileStatus().then(setStatus, (err: unknown) => {
      setProblem(failureText(err));
    });
  }, []);

  useEffect(() => {
    reload();
    let stop: (() => void) | null = null;
    let gone = false;
    void onMobileChanged(reload).then((unlisten) => {
      if (gone) unlisten();
      else stop = unlisten;
    });
    return () => {
      gone = true;
      stop?.();
    };
  }, [reload]);

  const run = useCallback((action: () => Promise<MobileStatus>) => {
    setBusy(true);
    setProblem(null);
    action().then(
      (next) => {
        setStatus(next);
        setBusy(false);
        setConfirm(null);
      },
      (err: unknown) => {
        setProblem(failureText(err));
        setBusy(false);
      },
    );
  }, []);

  // Asked from the top bar or the status bar: pair at once. An open pairing already shows its
  // code, and a phone paired meanwhile needs none, so a fresh status decides.
  useEffect(() => {
    if (pairRequest === undefined) return;
    let gone = false;
    getMobileStatus().then(
      (current) => {
        if (gone) return;
        if (current.pairing === null && current.devices.length === 0) run(startMobilePairing);
        else setStatus(current);
      },
      (err: unknown) => {
        if (!gone) setProblem(failureText(err));
      },
    );
    return () => {
      gone = true;
    };
  }, [pairRequest, run]);

  const pairing = status?.pairing ?? null;
  const devices = status?.devices ?? [];
  return (
    <Page page="mobile" title={t("mobile.title")} hint={t("mobile.hint")} onBack={onBack}>
      <section className="settings-section mobile-state" data-testid={`${PAGE}-state`}>
        {status?.running === true ? (
          <>
            <p>{t("mobile.stateOn")}</p>
            {status.urls.slice(0, 1).map((url) => (
              <CopyAddress key={url} url={url} />
            ))}
          </>
        ) : (
          <p>{t("mobile.stateOff")}</p>
        )}
        {status === null ? null : (
          <p className="mobile-muted">
            {status.remote.enabled ? t("mobile.remoteNoteOn") : t("mobile.remoteNoteOff")}
          </p>
        )}
      </section>

      {pairing === null ? (
        <div className="mobile-actions">
          <Button
            variant="primary"
            busy={busy}
            disabled={status === null}
            onClick={() => {
              run(startMobilePairing);
            }}
            data-testid={`${PAGE}-pair`}
          >
            {devices.length === 0 ? t("mobile.pair") : t("mobile.pairAnother")}
          </Button>
        </div>
      ) : (
        <section
          className="settings-section mobile-pairing"
          aria-labelledby={`${PAGE}-pair-title`}
          data-testid={`${PAGE}-pairing`}
        >
          <SectionHeader title={t("mobile.pairTitle")} id={`${PAGE}-pair-title`} />
          <img
            className="mobile-qr"
            src={svgUrl(pairing.qr)}
            alt={t("mobile.qrAlt")}
            width={220}
            height={220}
            data-testid={`${PAGE}-qr`}
          />
          <p>{t("mobile.pairHint", { time: formatClock(pairing.expires_at * 1000) })}</p>
          <p className="mobile-muted">{t("mobile.pairLink")}</p>
          <CopyAddress url={pairing.url} />
          <div className="mobile-actions">
            <Button
              variant="secondary"
              busy={busy}
              onClick={() => {
                run(cancelMobilePairing);
              }}
              data-testid={`${PAGE}-pair-cancel`}
            >
              {t("mobile.cancel")}
            </Button>
          </div>
        </section>
      )}

      {problem === null ? null : (
        <p className="automation-failure" role="alert" data-testid={`${PAGE}-problem`}>
          {problem}
        </p>
      )}

      <section
        className="settings-section"
        aria-labelledby={`${PAGE}-devices-title`}
        data-testid={`${PAGE}-devices`}
      >
        <SectionHeader title={t("mobile.devicesTitle")} id={`${PAGE}-devices-title`} />
        {devices.length === 0 ? (
          <p className="mobile-muted">{t("mobile.devicesEmpty")}</p>
        ) : (
          <ul className="mobile-devices">
            {devices.map((device) => (
              <DeviceRow
                key={device.id}
                device={device}
                busy={busy}
                confirming={confirm === device.id}
                onAsk={() => {
                  setConfirm(device.id);
                }}
                onCancel={() => {
                  setConfirm(null);
                }}
                onRemove={() => {
                  run(() => removeMobileDevice(device.id));
                }}
                onPush={(enabled, preview) => {
                  run(() => setMobilePush(device.id, enabled, preview));
                }}
              />
            ))}
          </ul>
        )}
      </section>

      {status === null ? null : (
        <RemoteSection
          status={status}
          busy={busy}
          onChange={(enabled, relay) => {
            run(() => setMobileRemote(enabled, relay));
          }}
        />
      )}

      {status === null ? null : (
        <RelaySection
          status={status}
          busy={busy}
          onSave={(address) => {
            run(() => setMobilePushRelay(address));
          }}
        />
      )}
    </Page>
  );
}
