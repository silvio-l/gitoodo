// The files a form holds before they go to the forge, as chips: a thumbnail (images) or a file
// icon, the name and size, the form's own actions and "Remove". One list for every place that
// takes files: a new task (#1459), the idea interview (#2062) and an answer (#2196).

import type { ReactNode } from "react";
import { formatBytes, t } from "../../i18n";
import { Icon, type IconName } from "../Icon";
import "./FileChips.css";

/** What a chip shows of a file. */
export interface ChipFile {
  readonly id: string;
  readonly name: string;
  readonly size: number;
  /** `data:` URL of an image, `null` for any other file. */
  readonly preview: string | null;
}

export function FileChips<F extends ChipFile>({
  files,
  onRemove,
  actions,
  disabled = false,
  label,
  testId,
}: {
  readonly files: readonly F[];
  readonly onRemove: (file: F) => void;
  /** Buttons before "Remove" (`FileChipAction`), e.g. mark up or insert. */
  readonly actions?: (file: F) => ReactNode;
  readonly disabled?: boolean;
  /** The list's accessible name. */
  readonly label?: string;
  /** Prefix of `-file` and `-file-remove`. */
  readonly testId: string;
}) {
  if (files.length === 0) return null;
  return (
    <ul className="file-chips" aria-label={label}>
      {files.map((file) => (
        <li key={file.id} className="file-chip" data-testid={`${testId}-file`}>
          {file.preview !== null ? (
            <img className="file-chip__thumb" src={file.preview} alt="" />
          ) : (
            <span className="file-chip__thumb file-chip__thumb--file">
              <Icon name="file" />
            </span>
          )}
          <span className="file-chip__text">
            <bdi className="file-chip__name" title={file.name}>
              {file.name}
            </bdi>
            <span className="file-chip__size">{formatBytes(file.size)}</span>
          </span>
          {actions?.(file)}
          <FileChipAction
            label={t("newTask.fileRemove", { name: file.name })}
            icon="close"
            disabled={disabled}
            onClick={() => {
              onRemove(file);
            }}
            testId={`${testId}-file-remove`}
          />
        </li>
      ))}
    </ul>
  );
}

/** A small icon button on a chip; its label is its name and tooltip. */
export function FileChipAction({
  label,
  icon,
  disabled = false,
  onClick,
  testId,
}: {
  readonly label: string;
  readonly icon: IconName;
  readonly disabled?: boolean;
  readonly onClick: () => void;
  readonly testId: string;
}) {
  return (
    <button
      type="button"
      className="file-chip__action"
      disabled={disabled}
      aria-label={label}
      title={label}
      onClick={onClick}
      data-testid={testId}
    >
      <Icon name={icon} />
    </button>
  );
}
