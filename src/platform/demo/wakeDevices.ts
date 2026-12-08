// Wake devices in the browser demo: a list in memory, a scan that finds a few made-up devices
// after a short wait, and a wake that always goes out.

import type { FoundDevice, WakeConfig } from "../../core/wakeApi";
import { normalizeMac } from "../../core/wakeApi";

type Args = Readonly<Record<string, unknown>>;

let saved: WakeConfig = {
  devices: [
    { name: "Build box", mac: "02:42:ac:11:00:02", address: "192.168.1.20", on_start: true },
  ],
};

const FOUND: readonly FoundDevice[] = [
  { address: "192.168.1.20", mac: "02:42:ac:11:00:02", name: "build-box" },
  {
    address: "192.168.1.31",
    mac: "02:42:ac:11:00:1f",
    name: "test-rig",
    model: "Example NAS 4-Bay",
  },
  { address: "192.168.1.44", mac: "02:42:ac:11:00:2c" },
];

export const wakeDevicesHandlers: Readonly<Record<string, (args: Args) => unknown>> = {
  wake_devices: () => saved,
  wake_devices_save: (args) => {
    const config = args["config"] as WakeConfig;
    const devices = config.devices.map((d, index) => {
      const mac = normalizeMac(d.mac);
      if (mac === null) throw new Error(`mac ${String(index)}`);
      return { ...d, mac, name: d.name.trim() || mac };
    });
    saved = { devices: devices.filter((d, i) => devices.findIndex((o) => o.mac === d.mac) === i) };
    return saved;
  },
  wake_devices_scan: () =>
    new Promise((resolve) => {
      setTimeout(() => {
        resolve(FOUND);
      }, 1200);
    }),
  wake_device: () => 1,
};
