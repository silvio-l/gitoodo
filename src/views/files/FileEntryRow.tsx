// One entry of the file browser's folder list (#2057). A link opens like what it leads to and
// says where that is (row tooltip, read out to a screen reader); a link that leads nowhere stays
// closed and says "target missing".

import type { FileEntry } from "../../core/filesApi";
import { formatBytes, t } from "../../i18n";
import { Icon } from "../../ui/Icon";
import { entryOpens } from "./filesModel";

/** What the row's tooltip and screen-reader text say about a link; `null` for other entries. */
export function linkText(entry: FileEntry): string | null {
  if (entry.kind !== "link") return null;
  if (entry.to === "missing" || entry.to === undefined) {
    return entry.target === undefined
      ? t("files.linkMissing")
      : t("files.linkBroken", { target: entry.target });
  }
  return entry.target === undefined ? t("files.link") : t("files.linkTo", { target: entry.target });
}

export function FileEntryRow({
  entry,
  current,
  onOpen,
}: {
  readonly entry: FileEntry;
  /** Whether the row is the file shown beside the list. */
  readonly current: boolean;
  readonly onOpen: (entry: FileEntry) => void;
}) {
  const opens = entryOpens(entry);
  const link = linkText(entry);
  const broken = entry.kind === "link" && opens === null;
  return (
    <button
      type="button"
      className="files-dialog__entry"
      aria-current={current ? "true" : undefined}
      aria-disabled={broken ? true : undefined}
      title={link === null ? entry.name : `${entry.name}\n${link}`}
      onClick={() => {
        if (opens !== null) onOpen(entry);
      }}
      data-kind={entry.kind}
      data-to={entry.to}
      data-testid="files-entry"
    >
      <Icon name={entry.kind === "dir" ? "folder" : entry.kind === "link" ? "link" : "file"} />
      <span className="files-dialog__entry-name">{entry.name}</span>
      {opens === "dir" && <span className="visually-hidden">{t("files.folder")}</span>}
      {link !== null && <span className="visually-hidden">{link}</span>}
      {broken ? (
        <span
          className="files-dialog__missing"
          aria-hidden="true"
          data-testid="files-entry-missing"
        >
          {t("files.linkMissing")}
        </span>
      ) : (
        entry.size !== undefined && (
          <span className="files-dialog__size">{formatBytes(entry.size)}</span>
        )
      )}
    </button>
  );
}
