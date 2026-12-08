// Asks before many repos are switched on at once (sidebar multi-select, onboarding): names the
// count and the parallel worker limit, so a click on "play" never starts work in dozens of repos.

import { useEffect, useId, useRef, type KeyboardEvent } from "react";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { showModalWithOpener } from "../../ui/modalDialog";
import "./BulkActivateDialog.css";

export function BulkActivateDialog({
  count,
  maxWorkers,
  onConfirm,
  onCancel,
  testId = "bulk-activate",
}: {
  readonly count: number;
  readonly maxWorkers: number;
  readonly onConfirm: () => void;
  readonly onCancel: () => void;
  readonly testId?: string;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    onCancel();
  };

  return (
    <dialog
      ref={dialog}
      className="bulk-activate"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-text`}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        onCancel();
      }}
      data-testid={testId}
    >
      <h2 className="bulk-activate__title" id={`${ids}-title`}>
        {t("halt.bulkTitle", { count: String(count) })}
      </h2>
      <p className="bulk-activate__text" id={`${ids}-text`}>
        {t("halt.bulkText", { max: String(maxWorkers) })}
      </p>
      <div className="bulk-activate__actions">
        <Button variant="secondary" onClick={onCancel} data-testid={`${testId}-cancel`}>
          {t("halt.bulkCancel")}
        </Button>
        <Button variant="primary" onClick={onConfirm} data-testid={`${testId}-confirm`}>
          {t("halt.bulkConfirm")}
        </Button>
      </div>
    </dialog>
  );
}
