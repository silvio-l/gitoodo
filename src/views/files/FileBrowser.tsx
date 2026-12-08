// File browser of a repository's working copy (#2057), opened from the repo page: one folder at a
// time with its trail, and the chosen text file in a plain editor beside it. A save only goes
// through while the file is as it was opened, so an agent's or another editor's change is never
// overwritten unseen; a file with unsaved changes asks before another one replaces it.

import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import {
  browseCreate,
  browseDelete,
  browseList,
  browseRead,
  browseRoot,
  browseSave,
  type BrowseReason,
  type BrowseReply,
  type CopyRef,
  type FileEntry,
} from "../../core/filesApi";
import { t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Icon } from "../../ui/Icon";
import { showModalWithOpener } from "../../ui/modalDialog";
import {
  NAME_PROBLEM_TEXT,
  REASON_TEXT,
  afterSave,
  childPath,
  crumbs,
  entryOpens,
  isDirty,
  lineCount,
  nameOf,
  nameProblem,
  parentOf,
  type OpenFile,
} from "./filesModel";
import { FileEntryRow } from "./FileEntryRow";
import "./FileBrowser.css";

type Folder =
  | { readonly state: "loading" }
  | { readonly state: "noCopy" }
  | { readonly state: "failed"; readonly message: string }
  | {
      readonly state: "ready";
      readonly entries: readonly FileEntry[];
      readonly more: number;
      /** Where the folder really lies when a link led there: then only for viewing. */
      readonly target: string | null;
    };

type Shown =
  | { readonly state: "none" }
  | { readonly state: "loading"; readonly path: string }
  | { readonly state: "failed"; readonly path: string; readonly message: string }
  | { readonly state: "ready"; readonly file: OpenFile };

/** What waits for the person's word on unsaved changes. */
type Leave =
  | { readonly kind: "file"; readonly path: string }
  | { readonly kind: "dir"; readonly path: string }
  | { readonly kind: "reload" }
  | { readonly kind: "close" };

const reasonText = (reason: BrowseReason) => t(REASON_TEXT[reason]);

/** The text for a reply that brought no value; `null` for one that did. */
function replyProblem<T>(reply: BrowseReply<T>): string | null {
  if (reply.kind === "ok") return null;
  return reply.kind === "no_copy" ? t("files.noCopy") : reasonText(reply.reason);
}

export function FileBrowser({
  copy: target,
  onClose,
}: {
  readonly copy: CopyRef;
  readonly onClose: () => void;
}) {
  // A new object on every render of the page must not load the folder again.
  const { account, repo } = target;
  const copy = useMemo(() => ({ account, repo }), [account, repo]);
  const id = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const editor = useRef<HTMLTextAreaElement>(null);
  const nameField = useRef<HTMLInputElement>(null);
  const [root, setRoot] = useState("");
  const [dir, setDir] = useState("");
  // The last listing with the folder it belongs to; another folder shows "loading" until its own
  // arrives, a reload of the same one keeps the old entries meanwhile.
  const [loaded, setLoaded] = useState<{ readonly dir: string; readonly folder: Folder } | null>(
    null,
  );
  const [shown, setShown] = useState<Shown>({ state: "none" });
  const [leave, setLeave] = useState<Leave | null>(null);
  const [creating, setCreating] = useState<string | null>(null);
  const [createError, setCreateError] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [reload, setReload] = useState(0);

  const folder: Folder = loaded?.dir === dir ? loaded.folder : { state: "loading" };
  const file = shown.state === "ready" ? shown.file : null;
  const dirty = isDirty(file);
  // A file or folder a link leads to is only for viewing: the core never writes through a link.
  const fileViaLink = file?.target ?? null;
  const folderViaLink = folder.state === "ready" ? folder.target : null;

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);

  useEffect(() => {
    let active = true;
    browseRoot(copy)
      .then((found) => {
        if (active) setRoot(found);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, [copy]);

  useEffect(() => {
    let active = true;
    const setFolder = (shownFolder: Folder) => {
      setLoaded({ dir, folder: shownFolder });
    };
    browseList(copy, dir)
      .then((reply) => {
        if (!active) return;
        if (reply.kind === "ok") {
          setFolder({
            state: "ready",
            entries: reply.value.entries,
            more: reply.value.more,
            target: reply.value.target ?? null,
          });
        } else if (reply.kind === "no_copy") {
          setFolder({ state: "noCopy" });
        } else {
          setFolder({ state: "failed", message: reasonText(reply.reason) });
        }
      })
      .catch(() => {
        if (active) setFolder({ state: "failed", message: t("files.callFailed") });
      });
    return () => {
      active = false;
    };
  }, [copy, dir, reload]);

  const openFile = useCallback(
    async (path: string) => {
      setShown({ state: "loading", path });
      setProblem(null);
      setNotice(null);
      setConfirmDelete(false);
      try {
        const reply = await browseRead(copy, path);
        if (reply.kind === "ok") {
          const { content, revision, target: real } = reply.value;
          setShown({
            state: "ready",
            file: {
              path,
              saved: content,
              draft: content,
              revision,
              ...(real === undefined ? {} : { target: real }),
            },
          });
        } else {
          setShown({ state: "failed", path, message: replyProblem(reply) ?? "" });
        }
      } catch {
        setShown({ state: "failed", path, message: t("files.callFailed") });
      }
    },
    [copy],
  );

  const go = useCallback(
    (next: Leave) => {
      setLeave(null);
      switch (next.kind) {
        case "file":
          void openFile(next.path);
          break;
        case "dir":
          setCreating(null);
          setDir(next.path);
          break;
        case "reload":
          if (file !== null) void openFile(file.path);
          break;
        case "close":
          onClose();
          break;
      }
    },
    [file, onClose, openFile],
  );

  /** Goes on to `next`, after asking while the open file has unsaved changes. */
  const request = (next: Leave) => {
    if (dirty) setLeave(next);
    else go(next);
  };

  const save = async (): Promise<boolean> => {
    if (file === null || fileViaLink !== null || busy) return false;
    setBusy(true);
    setProblem(null);
    setNotice(null);
    const content = file.draft;
    try {
      const reply = await browseSave(copy, file.path, content, file.revision);
      if (reply.kind === "ok") {
        setShown({ state: "ready", file: afterSave(file, content, reply.value) });
        setNotice(t("files.saved"));
        setReload((n) => n + 1);
        return true;
      }
      setProblem(replyProblem(reply));
      return false;
    } catch {
      setProblem(t("files.callFailed"));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const create = async () => {
    if (creating === null || busy || folder.state !== "ready") return;
    const issue = nameProblem(creating, folder.entries);
    if (issue !== null) {
      setCreateError(t(NAME_PROBLEM_TEXT[issue]));
      nameField.current?.focus();
      return;
    }
    const path = childPath(dir, creating.trim());
    setBusy(true);
    try {
      const reply = await browseCreate(copy, path);
      if (reply.kind === "ok") {
        setCreating(null);
        setCreateError(null);
        setReload((n) => n + 1);
        setShown({
          state: "ready",
          file: { path, saved: "", draft: "", revision: reply.value },
        });
        setNotice(null);
        setProblem(null);
        window.requestAnimationFrame(() => editor.current?.focus());
      } else {
        setCreateError(replyProblem(reply));
      }
    } catch {
      setCreateError(t("files.callFailed"));
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (file === null || busy) return;
    setBusy(true);
    try {
      const reply = await browseDelete(copy, file.path, file.revision);
      if (reply.kind === "ok") {
        setShown({ state: "none" });
        setConfirmDelete(false);
        setProblem(null);
        setNotice(t("files.deleted", { name: nameOf(file.path) }));
        setReload((n) => n + 1);
      } else {
        setConfirmDelete(false);
        setProblem(replyProblem(reply));
      }
    } catch {
      setProblem(t("files.callFailed"));
    } finally {
      setBusy(false);
    }
  };

  // The name field takes the focus when it appears, not on every keystroke.
  const naming = creating !== null;
  useEffect(() => {
    if (naming) nameField.current?.focus();
  }, [naming]);

  const shownPath =
    shown.state === "none" ? null : shown.state === "ready" ? shown.file.path : shown.path;
  const folderName = dir === "" ? copy.repo : nameOf(dir);

  return (
    <dialog
      ref={dialog}
      className="files-dialog"
      aria-labelledby={`${id}-title`}
      aria-busy={busy}
      data-testid="files-dialog"
      onCancel={(event) => {
        event.preventDefault();
        request({ kind: "close" });
      }}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          if (leave !== null) setLeave(null);
          else if (creating !== null) setCreating(null);
          else request({ kind: "close" });
        }
      }}
    >
      <header className="files-dialog__head" data-testid="files-head">
        <div className="files-dialog__heading">
          <h2 className="files-dialog__title" id={`${id}-title`}>
            {t("files.title", { repo: copy.repo })}
          </h2>
          {root !== "" && (
            <p className="files-dialog__where" title={root} data-testid="files-root">
              {t("files.where", { path: root })}
            </p>
          )}
          <p className="files-dialog__hint">{t("files.hint")}</p>
        </div>
        <button
          type="button"
          className="files-dialog__close"
          aria-label={t("files.close")}
          title={t("files.close")}
          onClick={() => {
            request({ kind: "close" });
          }}
          data-testid="files-close"
        >
          <Icon name="close" />
        </button>
      </header>

      {leave !== null && file !== null && (
        <div className="files-dialog__leave" role="alert" data-testid="files-leave">
          <span>{t("files.leaveText", { name: nameOf(file.path) })}</span>
          <span className="files-dialog__actions">
            <Button
              variant="primary"
              busy={busy}
              onClick={() => {
                void save().then((ok) => {
                  if (ok) go(leave);
                  else setLeave(null);
                });
              }}
              data-testid="files-leave-save"
            >
              {t("files.leaveSave")}
            </Button>
            <Button
              variant="secondary"
              onClick={() => {
                go(leave);
              }}
              data-testid="files-leave-discard"
            >
              {t("files.leaveDiscard")}
            </Button>
            <Button
              variant="secondary"
              onClick={() => {
                setLeave(null);
                editor.current?.focus();
              }}
              data-testid="files-leave-stay"
            >
              {t("files.leaveStay")}
            </Button>
          </span>
        </div>
      )}

      <div className="files-dialog__body">
        <section
          data-testid="files-folder"
          className="files-dialog__tree"
          aria-label={t("files.list", { folder: folderName })}
        >
          <nav
            className="files-dialog__crumbs"
            aria-label={t("files.path")}
            data-testid="files-crumbs"
          >
            <ol>
              <li>
                <button
                  type="button"
                  className="files-dialog__crumb"
                  aria-current={dir === "" ? "location" : undefined}
                  onClick={() => {
                    request({ kind: "dir", path: "" });
                  }}
                  data-testid="files-crumb-top"
                >
                  {copy.repo}
                </button>
              </li>
              {crumbs(dir).map((crumb) => (
                <li key={crumb.path}>
                  <button
                    data-testid="files-crumb"
                    type="button"
                    className="files-dialog__crumb"
                    aria-current={crumb.path === dir ? "location" : undefined}
                    onClick={() => {
                      request({ kind: "dir", path: crumb.path });
                    }}
                  >
                    {crumb.name}
                  </button>
                </li>
              ))}
            </ol>
          </nav>
          {folderViaLink !== null && (
            <p className="files-dialog__link" title={folderViaLink} data-testid="files-folder-link">
              <Icon name="link" />
              <span className="files-dialog__link-text">
                {t("files.linkTo", { target: folderViaLink })}
              </span>
            </p>
          )}
          <div className="files-dialog__tools">
            <Button
              variant="secondary"
              disabled={folder.state !== "ready" || folderViaLink !== null}
              title={folderViaLink === null ? undefined : t("files.viewOnly")}
              onClick={() => {
                setCreating("");
                setCreateError(null);
              }}
              data-testid="files-new"
            >
              <Icon name="plus" />
              {t("files.newFile")}
            </Button>
          </div>
          {creating !== null && (
            <form
              className="files-dialog__create"
              onSubmit={(event) => {
                event.preventDefault();
                void create();
              }}
            >
              <label className="files-dialog__label" htmlFor={`${id}-name`}>
                {t("files.newFileName", { folder: folderName })}
              </label>
              <input
                ref={nameField}
                id={`${id}-name`}
                className="files-dialog__name"
                value={creating}
                spellCheck={false}
                autoComplete="off"
                aria-invalid={createError !== null}
                aria-describedby={createError === null ? undefined : `${id}-name-error`}
                onChange={(event) => {
                  setCreating(event.target.value);
                  setCreateError(null);
                }}
                data-testid="files-new-name"
              />
              {createError !== null && (
                <p className="files-dialog__field-error" id={`${id}-name-error`}>
                  {createError}
                </p>
              )}
              <span className="files-dialog__actions">
                <Button variant="primary" type="submit" busy={busy} data-testid="files-new-create">
                  {t("files.create")}
                </Button>
                <Button
                  data-testid="files-new-cancel"
                  variant="secondary"
                  onClick={() => {
                    setCreating(null);
                    setCreateError(null);
                  }}
                >
                  {t("files.cancel")}
                </Button>
              </span>
            </form>
          )}
          <FolderList
            folder={folder}
            dir={dir}
            shownPath={shownPath}
            onUp={() => {
              request({ kind: "dir", path: parentOf(dir) });
            }}
            onOpen={(entry) => {
              const path = childPath(dir, entry.name);
              const opens = entryOpens(entry);
              if (opens === "dir") request({ kind: "dir", path });
              else if (opens === "file" && path !== shownPath) request({ kind: "file", path });
            }}
            onRetry={() => {
              setReload((n) => n + 1);
            }}
          />
        </section>

        <section
          className="files-dialog__file"
          aria-labelledby={`${id}-file`}
          data-testid="files-file"
        >
          {shown.state === "none" ? (
            <p className="files-dialog__placeholder" data-testid="files-pick">
              {notice ?? t("files.pick")}
            </p>
          ) : (
            <>
              <div className="files-dialog__file-head">
                <h3 className="files-dialog__file-name" id={`${id}-file`} title={shownPath ?? ""}>
                  {shownPath}
                </h3>
                {file !== null && fileViaLink !== null && (
                  <span className="files-dialog__actions">
                    <Button
                      variant="secondary"
                      onClick={() => {
                        request({ kind: "reload" });
                      }}
                      data-testid="files-reload"
                    >
                      {t("files.reload")}
                    </Button>
                  </span>
                )}
                {file !== null && fileViaLink === null && (
                  <span className="files-dialog__actions">
                    <Button
                      variant="primary"
                      busy={busy}
                      onClick={() => {
                        void save();
                      }}
                      data-testid="files-save"
                    >
                      {t("files.save")}
                    </Button>
                    {dirty && (
                      <Button
                        variant="secondary"
                        onClick={() => {
                          setShown({ state: "ready", file: { ...file, draft: file.saved } });
                          editor.current?.focus();
                        }}
                        data-testid="files-revert"
                      >
                        {t("files.revert")}
                      </Button>
                    )}
                    <Button
                      variant="secondary"
                      onClick={() => {
                        request({ kind: "reload" });
                      }}
                      data-testid="files-reload"
                    >
                      {t("files.reload")}
                    </Button>
                    <Button
                      variant="secondary"
                      onClick={() => {
                        setConfirmDelete(true);
                      }}
                      data-testid="files-delete"
                    >
                      <Icon name="remove" />
                      {t("files.delete")}
                    </Button>
                  </span>
                )}
              </div>
              {fileViaLink !== null && (
                <p className="files-dialog__link" title={fileViaLink} data-testid="files-file-link">
                  <Icon name="link" />
                  <span className="files-dialog__link-text">
                    {t("files.linkTo", { target: fileViaLink })}
                  </span>
                </p>
              )}
              {confirmDelete && file !== null && (
                <div
                  className="files-dialog__confirm"
                  role="alert"
                  data-testid="files-delete-confirm"
                >
                  <span>{t("files.deleteConfirm", { name: nameOf(file.path) })}</span>
                  <span className="files-dialog__actions">
                    <Button
                      variant="primary"
                      busy={busy}
                      onClick={() => {
                        void remove();
                      }}
                      data-testid="files-delete-yes"
                    >
                      {t("files.deleteYes")}
                    </Button>
                    <Button
                      data-testid="files-delete-no"
                      variant="secondary"
                      onClick={() => {
                        setConfirmDelete(false);
                      }}
                    >
                      {t("files.cancel")}
                    </Button>
                  </span>
                </div>
              )}
              {problem !== null && (
                <ErrorBar
                  message={problem}
                  testId="files-problem"
                  {...(file === null
                    ? {}
                    : {
                        actionLabel: t("files.reload"),
                        onAction: () => {
                          go({ kind: "reload" });
                        },
                      })}
                />
              )}
              {shown.state === "loading" && (
                <p className="files-dialog__placeholder" role="status">
                  {t("files.loading")}
                </p>
              )}
              {shown.state === "failed" && (
                <p className="files-dialog__placeholder" data-testid="files-unreadable">
                  {shown.message}
                </p>
              )}
              {file !== null && (
                <>
                  <textarea
                    ref={editor}
                    className="files-dialog__editor"
                    aria-label={t("files.editor", { name: nameOf(file.path) })}
                    value={file.draft}
                    readOnly={fileViaLink !== null}
                    spellCheck={false}
                    autoCapitalize="off"
                    autoCorrect="off"
                    wrap="off"
                    onChange={(event) => {
                      const draft = event.target.value;
                      setShown({ state: "ready", file: { ...file, draft } });
                      setNotice(null);
                    }}
                    onKeyDown={(event) => {
                      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "s") {
                        event.preventDefault();
                        if (dirty) void save();
                      }
                    }}
                    data-testid="files-editor"
                  />
                  <p className="files-dialog__status" role="status">
                    <span>{tp("files.lines", lineCount(file.draft))}</span>
                    {fileViaLink !== null ? (
                      <span data-testid="files-view-only">{t("files.viewOnly")}</span>
                    ) : dirty ? (
                      <span className="files-dialog__unsaved" data-testid="files-unsaved">
                        {t("files.unsaved")}
                      </span>
                    ) : (
                      notice !== null && <span data-testid="files-saved">{notice}</span>
                    )}
                  </p>
                </>
              )}
            </>
          )}
        </section>
      </div>
    </dialog>
  );
}

function FolderList({
  folder,
  dir,
  shownPath,
  onUp,
  onOpen,
  onRetry,
}: {
  readonly folder: Folder;
  readonly dir: string;
  readonly shownPath: string | null;
  readonly onUp: () => void;
  readonly onOpen: (entry: FileEntry) => void;
  readonly onRetry: () => void;
}) {
  switch (folder.state) {
    case "loading":
      return (
        <p className="files-dialog__placeholder" role="status">
          {t("files.loading")}
        </p>
      );
    case "noCopy":
      return (
        <p className="files-dialog__placeholder" data-testid="files-no-copy">
          {t("files.noCopy")}
        </p>
      );
    case "failed":
      return (
        <ErrorBar
          message={folder.message}
          actionLabel={t("files.retry")}
          onAction={onRetry}
          testId="files-list-failed"
        />
      );
    case "ready":
      break;
  }
  return (
    <>
      <ul className="files-dialog__list" data-testid="files-list">
        {dir !== "" && (
          <li>
            <button
              type="button"
              className="files-dialog__entry"
              onClick={onUp}
              data-testid="files-up"
            >
              <Icon name="up" />
              <span className="files-dialog__entry-name">{t("files.up")}</span>
            </button>
          </li>
        )}
        {folder.entries.map((entry) => (
          <li key={entry.name}>
            <FileEntryRow
              entry={entry}
              current={childPath(dir, entry.name) === shownPath}
              onOpen={onOpen}
            />
          </li>
        ))}
      </ul>
      {folder.entries.length === 0 && (
        <p className="files-dialog__placeholder" data-testid="files-empty">
          {t("files.empty")}
        </p>
      )}
      {folder.more > 0 && <p className="files-dialog__more">{tp("files.more", folder.more)}</p>}
    </>
  );
}
