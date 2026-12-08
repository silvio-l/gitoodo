// Wake devices: the devices Gitoodo turns on with Wake-on-LAN, by hand or each time it starts.
// The list comes first (name, start switch, wake now, remove), then the network scan that
// offers the running devices, and adding one by its MAC address behind a collapsed part.

import { useEffect, useRef, useState } from "react";
import {
  loadWakeDevices,
  newlyFound,
  normalizeMac,
  saveWakeDevices,
  scanWakeDevices,
  wakeDevice,
  type FoundDevice,
  type WakeConfig,
  type WakeDevice,
} from "../../core/wakeApi";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { SectionHeader } from "../../ui/SectionHeader";
import { AdvancedSection } from "./AdvancedSection";
import { Page, Switch } from "./GeneralPages";

type Scan =
  | { readonly kind: "idle" }
  | { readonly kind: "running" }
  | { readonly kind: "done"; readonly found: readonly FoundDevice[] }
  | { readonly kind: "failed" };

/** Test id part of a MAC address. */
function macId(mac: string): string {
  return mac.replaceAll(":", "");
}

export function WakeDevicesPage({ onBack }: { readonly onBack: () => void }) {
  const [config, setConfig] = useState<WakeConfig | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [saveFailed, setSaveFailed] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const [waking, setWaking] = useState<string | null>(null);
  const [scan, setScan] = useState<Scan>({ kind: "idle" });
  const [names, setNames] = useState<Readonly<Record<string, string>>>({});
  const [manualName, setManualName] = useState("");
  const [manualMac, setManualMac] = useState("");
  const [manualProblem, setManualProblem] = useState<"macInvalid" | "duplicate" | null>(null);
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    loadWakeDevices().then(
      (value) => {
        if (alive.current) setConfig(value);
      },
      () => {
        if (alive.current) setLoadFailed(true);
      },
    );
    return () => {
      alive.current = false;
    };
  }, []);

  const save = (devices: readonly WakeDevice[]) => {
    setConfig({ devices });
    setSaveFailed(false);
    saveWakeDevices({ devices }).then(
      (saved) => {
        if (alive.current) setConfig(saved);
      },
      () => {
        if (alive.current) setSaveFailed(true);
      },
    );
  };

  const devices = config?.devices ?? [];

  const update = (mac: string, change: Partial<WakeDevice>) => {
    save(devices.map((d) => (d.mac === mac ? { ...d, ...change } : d)));
  };

  const wake = (device: WakeDevice) => {
    if (waking !== null) return;
    setWaking(device.mac);
    setStatus(null);
    wakeDevice(device.mac)
      .then(
        () => {
          if (alive.current) setStatus(t("wakeDevices.woken", { name: device.name }));
        },
        () => {
          if (alive.current) setStatus(t("wakeDevices.wakeFailed", { name: device.name }));
        },
      )
      .finally(() => {
        if (alive.current) setWaking(null);
      });
  };

  const runScan = () => {
    if (scan.kind === "running") return;
    setScan({ kind: "running" });
    scanWakeDevices().then(
      (found) => {
        if (alive.current) setScan({ kind: "done", found });
      },
      () => {
        if (alive.current) setScan({ kind: "failed" });
      },
    );
  };

  const addFound = (found: FoundDevice) => {
    save([
      ...devices,
      {
        name: found.name ?? found.model ?? t("wakeDevices.unnamed", { address: found.address }),
        mac: found.mac,
        address: found.address,
        on_start: true,
      },
    ]);
  };

  const addManual = () => {
    const mac = normalizeMac(manualMac);
    if (mac === null) {
      setManualProblem("macInvalid");
      return;
    }
    if (devices.some((d) => normalizeMac(d.mac) === mac)) {
      setManualProblem("duplicate");
      return;
    }
    setManualProblem(null);
    save([...devices, { name: manualName.trim() || mac, mac, on_start: true }]);
    setManualName("");
    setManualMac("");
  };

  const offered = scan.kind === "done" ? newlyFound(scan.found, devices) : [];

  return (
    <Page
      page="wakeDevices"
      title={t("wakeDevices.title")}
      hint={t("wakeDevices.hint")}
      onBack={onBack}
    >
      <section
        className="settings-section"
        aria-labelledby="settings-wake-list-title"
        data-testid="settings-wake-list"
      >
        <SectionHeader title={t("wakeDevices.listTitle")} id="settings-wake-list-title" />
        {config === null && !loadFailed && <p role="status">{t("wakeDevices.loading")}</p>}
        {loadFailed && (
          <ErrorBar message={t("wakeDevices.loadFailed")} testId="settings-wake-load-error" />
        )}
        {config !== null && devices.length === 0 && (
          <p className="settings-status" data-testid="settings-wake-empty">
            {t("wakeDevices.empty")}
          </p>
        )}
        {devices.length > 0 && (
          <ul className="wake-list" aria-label={t("wakeDevices.listTitle")}>
            {devices.map((device) => {
              const id = `settings-wake-device-${macId(device.mac)}`;
              const draft = names[device.mac] ?? device.name;
              const commitName = () => {
                const name = draft.trim();
                if (name !== "" && name !== device.name) update(device.mac, { name });
                setNames((n) =>
                  Object.fromEntries(Object.entries(n).filter(([mac]) => mac !== device.mac)),
                );
              };
              return (
                <li key={device.mac} className="wake-row" data-testid={id}>
                  <div className="wake-row__info">
                    <Input
                      className="wake-row__name"
                      value={draft}
                      aria-label={t("wakeDevices.nameLabel", { mac: device.mac })}
                      onChange={(e) => {
                        setNames((n) => ({ ...n, [device.mac]: e.target.value }));
                      }}
                      onBlur={commitName}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") commitName();
                      }}
                      data-testid={`${id}-name`}
                    />
                    <span className="settings-status" dir="ltr">
                      {device.mac}
                      {device.address
                        ? ` · ${t("wakeDevices.lastSeen", { address: device.address })}`
                        : ""}
                    </span>
                  </div>
                  <div className="wake-row__actions">
                    <Switch
                      testId={`${id}-start`}
                      label={t("wakeDevices.onStart")}
                      checked={device.on_start}
                      disabled={false}
                      onChange={(on) => {
                        update(device.mac, { on_start: on });
                      }}
                    />
                    <Button
                      variant="secondary"
                      busy={waking === device.mac}
                      onClick={() => {
                        wake(device);
                      }}
                      data-testid={`${id}-wake`}
                    >
                      {t("wakeDevices.wakeNow")}
                    </Button>
                    <Button
                      variant="secondary"
                      aria-label={t("wakeDevices.removeLabel", { name: device.name })}
                      title={t("wakeDevices.removeLabel", { name: device.name })}
                      onClick={() => {
                        save(devices.filter((d) => d.mac !== device.mac));
                      }}
                      data-testid={`${id}-remove`}
                    >
                      <Icon name="remove" />
                    </Button>
                  </div>
                </li>
              );
            })}
          </ul>
        )}
        {status !== null && (
          <p className="settings-status" role="status" data-testid="settings-wake-status">
            {status}
          </p>
        )}
        {saveFailed && (
          <ErrorBar message={t("wakeDevices.saveFailed")} testId="settings-wake-save-error" />
        )}
      </section>

      <section
        className="settings-section"
        aria-labelledby="settings-wake-scan-title"
        aria-busy={scan.kind === "running"}
        data-testid="settings-wake-scan"
      >
        <SectionHeader title={t("wakeDevices.scanTitle")} id="settings-wake-scan-title" />
        <div className="skill-catalog-toolbar">
          <p className="settings-switch__hint">{t("wakeDevices.scanHint")}</p>
          <Button
            variant={devices.length === 0 ? "primary" : "secondary"}
            busy={scan.kind === "running"}
            onClick={runScan}
            data-testid="settings-wake-scan-run"
          >
            {t(scan.kind === "idle" ? "wakeDevices.scan" : "wakeDevices.scanAgain")}
          </Button>
        </div>
        {scan.kind === "running" && (
          <p className="settings-status" role="status">
            {t("wakeDevices.scanning")}
          </p>
        )}
        {scan.kind === "failed" && (
          <ErrorBar message={t("wakeDevices.scanFailed")} testId="settings-wake-scan-error" />
        )}
        {scan.kind === "done" && offered.length === 0 && (
          <p className="settings-status" role="status" data-testid="settings-wake-scan-empty">
            {t("wakeDevices.scanEmpty")}
          </p>
        )}
        {offered.length > 0 && (
          <ul className="wake-list" aria-label={t("wakeDevices.scanTitle")}>
            {offered.map((found) => {
              const label =
                found.name ?? found.model ?? t("wakeDevices.unnamed", { address: found.address });
              const detail = found.name ? found.model : null;
              return (
                <li
                  key={found.mac}
                  className="wake-row"
                  data-testid={`settings-wake-found-${macId(found.mac)}`}
                >
                  <div className="wake-row__info">
                    <strong>{label}</strong>
                    <span className="settings-status" dir="ltr">
                      {[detail, found.address, found.mac].filter(Boolean).join(" · ")}
                    </span>
                  </div>
                  <Button
                    variant="secondary"
                    aria-label={t("wakeDevices.addLabel", { name: label })}
                    onClick={() => {
                      addFound(found);
                    }}
                    data-testid={`settings-wake-found-${macId(found.mac)}-add`}
                  >
                    <Icon name="plus" />
                    {t("wakeDevices.add")}
                  </Button>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <AdvancedSection label={t("wakeDevices.manualTitle")} testId="settings-wake-manual">
        <form
          className="wake-manual"
          onSubmit={(e) => {
            e.preventDefault();
            addManual();
          }}
        >
          <label className="wake-manual__field">
            <span className="wizard-label">{t("wakeDevices.manualName")}</span>
            <Input
              value={manualName}
              autoComplete="off"
              onChange={(e) => {
                setManualName(e.target.value);
              }}
              data-testid="settings-wake-manual-name"
            />
          </label>
          <label className="wake-manual__field">
            <span className="wizard-label">{t("wakeDevices.manualMac")}</span>
            <Input
              mono
              value={manualMac}
              autoComplete="off"
              spellCheck={false}
              placeholder={t("wakeDevices.manualMacHint")}
              aria-invalid={manualProblem !== null || undefined}
              onChange={(e) => {
                setManualMac(e.target.value);
                setManualProblem(null);
              }}
              data-testid="settings-wake-manual-mac"
            />
          </label>
          <Button variant="secondary" type="submit" data-testid="settings-wake-manual-add">
            <Icon name="plus" />
            {t("wakeDevices.manualAdd")}
          </Button>
        </form>
        {manualProblem !== null && (
          <p className="dispatcher-error" role="alert" data-testid="settings-wake-manual-error">
            {t(`wakeDevices.${manualProblem}`)}
          </p>
        )}
      </AdvancedSection>

      <p className="settings-status" data-testid="settings-wake-requirement">
        {t("wakeDevices.requirement")}
      </p>
    </Page>
  );
}
