// Explains the fallback keychain grant (#529): Gitoodo sets the access up, usually without a
// prompt (#594); only if macOS asks, "choose Always Allow". For ad-hoc signed dev builds it adds
// that the prompt returns after each new build (#364).

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { adHocBuild } from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { showModalWithOpener } from "../../ui/modalDialog";
import "./KeychainGrantDialog.css";

export function KeychainGrantDialog({
  testId,
  accountName,
  onContinue,
  onCancel,
}: {
  readonly testId: string;
  readonly accountName: string;
  readonly onContinue: () => void;
  readonly onCancel: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const ids = useId();
  const [adHoc, setAdHoc] = useState(false);

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  useEffect(() => {
    let live = true;
    adHocBuild().then(
      (found) => {
        if (live) setAdHoc(found);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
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
      className="keychain-dialog"
      aria-labelledby={`${ids}-title`}
      onKeyDown={onKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        onCancel();
      }}
      data-testid={testId}
    >
      <h2 className="keychain-dialog__title" id={`${ids}-title`}>
        {t("services.keychainTitle")}
      </h2>
      <p className="keychain-dialog__text">
        {t("services.keychainBody", { account: accountName })}
      </p>
      {adHoc && (
        <p className="keychain-dialog__note" data-testid={`${testId}-dev-note`}>
          {t("services.keychainDevNote")}
        </p>
      )}
      <div className="keychain-dialog__actions">
        <Button variant="secondary" onClick={onCancel} data-testid={`${testId}-cancel`}>
          {t("services.keychainCancel")}
        </Button>
        <Button variant="primary" onClick={onContinue} data-testid={`${testId}-continue`}>
          {t("services.keychainContinue")}
        </Button>
      </div>
    </dialog>
  );
}
