// "Take screenshot" (#1857): the core hands the choice of area or window to the system's capture
// tool and returns a PNG. The dialogs open it in the annotation editor before attaching it.

import { useEffect, useState } from "react";
import { screenshotCapture, screenshotSupported } from "../../core/api";

export type Capture =
  | { readonly kind: "ok"; readonly data: string }
  | { readonly kind: "cancelled" }
  | { readonly kind: "failed" }
  | { readonly kind: "unsupported" };

/** The core's answer to `screenshot_capture`; anything unexpected counts as failed. */
export function parseCapture(raw: unknown): Capture {
  if (typeof raw !== "object" || raw === null) return { kind: "failed" };
  const kind = (raw as { kind?: unknown }).kind;
  if (kind === "ok") {
    const data = (raw as { data?: unknown }).data;
    return typeof data === "string" && data !== "" ? { kind: "ok", data } : { kind: "failed" };
  }
  if (kind === "cancelled" || kind === "unsupported") return { kind };
  return { kind: "failed" };
}

export async function captureScreenshot(): Promise<Capture> {
  try {
    return parseCapture(await screenshotCapture());
  } catch {
    return { kind: "failed" };
  }
}

let known: boolean | null = null;

/** Whether "Take screenshot" is offered here; asked once per app run. */
export function useCaptureSupported(): boolean {
  const [supported, setSupported] = useState(known ?? false);
  useEffect(() => {
    if (known !== null) return;
    let live = true;
    screenshotSupported().then(
      (value) => {
        known = value;
        if (live) setSupported(value);
      },
      () => {
        known = false;
      },
    );
    return () => {
      live = false;
    };
  }, []);
  return supported;
}

/** A name for a capture taken at `now`, as pasted screenshots get: `screenshot-2026-11-23-140501.png`. */
export function captureName(now: Date): string {
  const pad = (n: number) => String(n).padStart(2, "0");
  const date = `${String(now.getFullYear())}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
  const time = `${pad(now.getHours())}${pad(now.getMinutes())}${pad(now.getSeconds())}`;
  return `screenshot-${date}-${time}.png`;
}

/** The bytes of standard Base64 `data`. */
export function fromBase64(data: string): Uint8Array<ArrayBuffer> {
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) bytes[i] = binary.charCodeAt(i);
  return bytes;
}
