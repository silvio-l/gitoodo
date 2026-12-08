// Sharing an issue link from a card: copy to the clipboard or hand it to the system share sheet
// (Web Share API, offered by the macOS webview). Only the bare issue URL leaves the app: no title,
// no text, no account. The log gets a `link_shared` event through Rust (`log_link_shared`), which
// keeps only the host class; wire format `LinkShared` in crates/core/src/logging/share.rs.

import { invoke } from "../platform/platform";

export type ShareVia = "copy" | "share";
/** Where the link was shared from; mirrors `ShareSource` in crates/core/src/logging/share.rs. */
export type ShareSource = "question" | "board" | "release";

interface LinkSharedReport {
  readonly via: ShareVia;
  readonly source: ShareSource;
  readonly url: string;
}

/**
 * The URL as it may be shared: http(s) only, without credentials, query or fragment (they can
 * carry tokens or tracking). `null` when the input is not such a URL.
 */
export function shareableUrl(raw: string): string | null {
  let parsed: URL;
  try {
    parsed = new URL(raw.trim());
  } catch {
    return null;
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") return null;
  parsed.username = "";
  parsed.password = "";
  parsed.search = "";
  parsed.hash = "";
  return parsed.toString();
}

/** Records the share action in the app log. Never throws. */
export function reportLinkShared(via: ShareVia, source: ShareSource, url: string): void {
  try {
    const report: LinkSharedReport = { via, source, url };
    invoke("log_link_shared", { report }).catch(() => {
      // Outside the Tauri webview there is no log; sharing itself already succeeded.
    });
  } catch {
    // Same as above, thrown synchronously.
  }
}

/** Fallback for webviews without the async clipboard API. */
function copyWithSelection(text: string): boolean {
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.append(area);
  const active = document.activeElement;
  area.select();
  try {
    // eslint-disable-next-line @typescript-eslint/no-deprecated -- only path left without navigator.clipboard
    return document.execCommand("copy");
  } catch {
    return false;
  } finally {
    area.remove();
    if (active instanceof HTMLElement) active.focus();
  }
}

/** Writes `text` to the clipboard; resolves whether it worked. */
export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // No clipboard API (insecure context), permission denied or no focus: use the fallback.
  }
  return copyWithSelection(text);
}

/** Whether the system offers a share sheet for links. */
export function canShare(): boolean {
  return typeof navigator !== "undefined" && typeof navigator.share === "function";
}

/** Hands `url` to the system share sheet. Closing the sheet is `cancelled`, not a failure. */
export async function shareLink(url: string): Promise<"shared" | "cancelled" | "failed"> {
  try {
    await navigator.share({ url });
    return "shared";
  } catch (error) {
    return error instanceof DOMException && error.name === "AbortError" ? "cancelled" : "failed";
  }
}
