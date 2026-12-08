// The person's permission for the autopilot to go on with ready issues in no release while its
// release has nothing to start (`docs/orchestrator/release.md`, "Release focus"). Off by default:
// a release the autopilot works on holds, and the autopilot stops until an issue of it is ready.
// One switch under the release focus, with one sentence on what "off" means; hidden for "All
// issues", where it has no meaning.

import { useState } from "react";
import { setReleaseFocusOverflow } from "../../core/api";
import type { ReleaseFocus } from "../../core/types";
import { t } from "../../i18n";
import { Switch } from "./GeneralPages";

/** Whether the switch shows for `focus`: not for "All issues". */
export function overflowShown(focus: ReleaseFocus | undefined): boolean {
  return focus?.choice.kind !== "all";
}

export function FocusOverflow({
  account,
  repo,
  focus,
  testId,
  onSaved,
  onFailed,
}: {
  readonly account: string;
  readonly repo: string;
  readonly focus: ReleaseFocus | undefined;
  readonly testId: string;
  /** After a stored change, with the stored value; the caller reloads and announces. */
  readonly onSaved: (allowed: boolean) => void;
  readonly onFailed: () => void;
}) {
  const stored = focus?.overflow_allowed === true;
  // The value shown while it is saved, until the stored one it was set over changes.
  const [pending, setPending] = useState<{ readonly on: boolean; readonly over: boolean } | null>(
    null,
  );
  const [busy, setBusy] = useState(false);
  if (!overflowShown(focus)) return null;
  const shown = pending !== null && pending.over === stored ? pending.on : stored;
  return (
    <Switch
      testId={testId}
      label={t("releaseFocus.overflow")}
      hint={t("releaseFocus.overflowHint")}
      checked={shown}
      disabled={busy}
      onChange={(on) => {
        setPending({ on, over: stored });
        setBusy(true);
        setReleaseFocusOverflow(account, repo, on).then(
          (saved) => {
            setBusy(false);
            onSaved(saved);
          },
          () => {
            setBusy(false);
            setPending(null);
            onFailed();
          },
        );
      }}
    />
  );
}
