// A choose-folder button beside a path field (#728): the native folder picker fills the path, so no
// one has to type it. Cancelling leaves the field as it is.

import { useState } from "react";
import { chooseFolder } from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import "./FolderButton.css";

export function FolderButton({
  testId,
  start,
  disabled,
  add = false,
  onPick,
}: {
  readonly testId: string;
  /** Folder the dialog opens at (`~` allowed); blank opens at the home folder. */
  readonly start: string;
  readonly disabled: boolean;
  /** "Add folder …" for a list of folders instead of "Choose folder …". */
  readonly add?: boolean;
  readonly onPick: (path: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const label = t(add ? "picker.addFolder" : "picker.chooseFolder");
  return (
    <Button
      variant="secondary"
      busy={busy}
      disabled={disabled}
      aria-busy={busy}
      onClick={() => {
        setBusy(true);
        chooseFolder(
          t("picker.folderTitle"),
          "",
          t("picker.folderPrompt"),
          start.trim() === "" ? null : start.trim(),
        ).then(
          (chosen) => {
            setBusy(false);
            if (chosen !== null) onPick(chosen);
          },
          () => {
            setBusy(false);
          },
        );
      }}
      data-testid={testId}
    >
      <Icon name="folder" />
      {label}
    </Button>
  );
}
