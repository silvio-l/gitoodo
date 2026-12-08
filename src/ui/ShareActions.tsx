// "Copy link" and, where the system offers a share sheet, "Share…" on a card. Shares only the
// cleaned issue URL. The copy button keeps its size and swaps its icon for a check, so the
// confirmation causes no layout shift; a polite live region announces it.

import { useEffect, useRef, useState } from "react";
import {
  canShare,
  copyText,
  reportLinkShared,
  shareLink,
  shareableUrl,
  type ShareSource,
} from "../core/share";
import { t } from "../i18n";
import { Icon } from "./Icon";
import "./ShareActions.css";

/** How long the check and the "copied" text stay. */
const CONFIRM_MS = 1600;

type Status = "idle" | "copied" | "failed";

export function ShareActions({
  url,
  title,
  source,
  testIdBase,
}: {
  /** Issue URL of the card; nothing is rendered unless it is a web URL. */
  readonly url: string;
  /** Card title, used only in the accessible labels, never shared. */
  readonly title: string;
  readonly source: ShareSource;
  /** Prefix and suffix of the test IDs, e.g. `["question", "acc-12"]`. */
  readonly testIdBase: readonly [string, string];
}) {
  const [status, setStatus] = useState<Status>("idle");
  const timer = useRef<number | undefined>(undefined);
  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
    },
    [],
  );
  const link = shareableUrl(url);
  if (link === null) return null;
  const [screen, id] = testIdBase;

  const flash = (next: Status) => {
    setStatus(next);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      setStatus("idle");
    }, CONFIRM_MS);
  };

  const copy = async () => {
    const ok = await copyText(link);
    flash(ok ? "copied" : "failed");
    if (ok) reportLinkShared("copy", source, link);
  };

  const share = async () => {
    const result = await shareLink(link);
    if (result === "shared") reportLinkShared("share", source, link);
    else if (result === "failed") await copy();
  };

  const copyLabel = t("shell.copyLinkOf", { title });
  let announcement = "";
  if (status === "copied") announcement = t("shell.linkCopied");
  else if (status === "failed") announcement = t("shell.copyFailed");

  return (
    <span className="share-actions" data-status={status}>
      <button
        type="button"
        className="share-action"
        aria-label={copyLabel}
        title={status === "idle" ? t("shell.copyLink") : announcement}
        onClick={() => {
          void copy();
        }}
        data-testid={`${screen}-copy-${id}`}
      >
        <span className="share-action__icon" key={status === "copied" ? "check" : "link"}>
          <Icon name={status === "copied" ? "check" : "link"} />
        </span>
      </button>
      {canShare() && (
        <button
          type="button"
          className="share-action"
          aria-label={t("shell.shareLinkOf", { title })}
          title={t("shell.shareLink")}
          onClick={() => {
            void share();
          }}
          data-testid={`${screen}-share-${id}`}
        >
          <span className="share-action__icon">
            <Icon name="share" />
          </span>
        </button>
      )}
      <span className="visually-hidden" role="status" aria-live="polite">
        {announcement}
      </span>
    </span>
  );
}
