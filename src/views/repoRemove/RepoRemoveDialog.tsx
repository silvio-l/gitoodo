// "Aus Gitoodo entfernen …": takes one or several repos out of Gitoodo (lists, orchestration,
// notifications), optionally puts its local files in the trash and, only after a typed confirmation and
// a rights check, deletes them on the forge for good. The safe default "Abbrechen" has the focus;
// the delete is never the default action. The result comes as a toast, with an undo for a plain
// removal.

import {
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent,
  type Ref,
} from "react";
import {
  checkRepoDelete,
  deleteReposOnForge,
  removeLocalFiles,
  removeRepos,
  repoRemovePreview,
  undoRepoRemoval,
  type DeleteCheckResult,
  type RemovePreview,
  type RepoTarget,
} from "../../core/api";
import { t, tp } from "../../i18n";
import { useRouter } from "../../state/router";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { showModalWithOpener } from "../../ui/modalDialog";
import {
  actionLabel,
  blockers,
  causeText,
  cleanLocal,
  confirmMatches,
  confirmPrompt,
  errorText,
  forgeName,
  holdReason,
  keptLocal,
  lineText,
  promptParts,
  renewable,
  restoresOf,
  restoreText,
  roleName,
  scopeUnknown,
  summarize,
  toastFocus,
  totals,
  updateToast,
  type Blocker,
  type Line,
  type Summary,
  type ToastState,
} from "./model";
import { notifyRepoRemovalChange, registerRemoveOpener, type RemoveRequest } from "./store";
import "./RepoRemoveDialog.css";

/** How long the result toast stays (paused while pointer or focus is on it). */
const TOAST_MS = 30_000;
const SHORT_TOAST_MS = 6_000;

/** Mounts the dialog and its toast; `openRepoRemove` opens it. Needs the router (token renewal). */
export function RepoRemoveHost() {
  const router = useRouter();
  const [targets, setTargets] = useState<readonly RemoveRequest[] | null>(null);
  const [toast, setToast] = useState<ToastState | null>(null);
  useEffect(() => registerRemoveOpener(setTargets), []);

  const show = useCallback((summary: Summary) => {
    setToast({ summary, id: Date.now() });
  }, []);
  // The result of an undo updates the open toast in place (same key): a remount would drop the
  // focus of the "Undo" button the keyboard just pressed (#1318).
  const update = useCallback((summary: Summary) => {
    setToast((old) => updateToast(old, summary, Date.now()));
  }, []);

  return (
    <>
      {targets !== null && (
        <RepoRemoveDialog
          targets={targets}
          onClose={() => {
            setTargets(null);
          }}
          onDone={(summary) => {
            setTargets(null);
            notifyRepoRemovalChange();
            show(summary);
          }}
          onRenew={(account) => {
            setTargets(null);
            router.openRenew(account);
          }}
        />
      )}
      {toast !== null && (
        <RemoveToast
          key={toast.id}
          summary={toast.summary}
          onClose={() => {
            setToast(null);
          }}
          onUndo={(id) => {
            undoRepoRemoval(id).then(
              (undone) => {
                notifyRepoRemovalChange();
                update({
                  lines: [
                    { key: undone ? "repoRemove.undone" : "repoRemove.undoExpired", vars: {} },
                  ],
                  undo: null,
                  renew: [],
                });
              },
              (err: unknown) => {
                update({
                  lines: [{ key: "repoRemove.failed", vars: { message: errorText(err) } }],
                  undo: null,
                  renew: [],
                });
              },
            );
          }}
          onRenew={(account) => {
            setToast(null);
            router.openRenew(account);
          }}
        />
      )}
    </>
  );
}

function plain(targets: readonly RemoveRequest[]): RepoTarget[] {
  return targets.map((r) => ({ account: r.account, repo: r.repo }));
}

function RepoRemoveDialog({
  targets,
  onClose,
  onDone,
  onRenew,
}: {
  readonly targets: readonly RemoveRequest[];
  readonly onClose: () => void;
  readonly onDone: (summary: Summary) => void;
  readonly onRenew: (account: string) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const [previews, setPreviews] = useState<readonly RemovePreview[] | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  // `null` until the user chooses: then the default of `cleanLocal` applies.
  const [cleanChoice, setCleanChoice] = useState<boolean | null>(null);
  const [deleteOn, setDeleteOn] = useState(false);
  const [typed, setTyped] = useState("");
  const [checks, setChecks] = useState<readonly DeleteCheckResult[] | null>(null);
  const [busy, setBusy] = useState<"removing" | "deleting" | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    const close = showModalWithOpener(node);
    // The safe default: Enter or Space right after opening cancels.
    cancel.current?.focus();
    return close;
  }, []);

  useEffect(() => {
    let live = true;
    repoRemovePreview(plain(targets)).then(
      (list) => {
        if (live) setPreviews(list);
      },
      (err: unknown) => {
        if (live) setLoadError(errorText(err));
      },
    );
    return () => {
      live = false;
    };
  }, [targets]);

  useEffect(() => {
    if (!deleteOn || checks !== null) return;
    let live = true;
    checkRepoDelete(plain(targets)).then(
      (list) => {
        if (live) setChecks(list);
      },
      (err: unknown) => {
        if (!live) return;
        const error = errorText(err);
        setChecks(
          targets.map((r) => ({
            account: r.account,
            repo: r.repo,
            forge: r.forge ?? null,
            check: null,
            error,
            worker_account: false,
          })),
        );
      },
    );
    return () => {
      live = false;
    };
  }, [deleteOn, checks, targets]);

  const names = targets.map((r) => r.repo);
  const clean = cleanLocal(cleanChoice, totals(previews ?? []).own, deleteOn);
  const run = () => {
    if (holdReason({ names, deleteOn, typed, checks, busy: busy !== null }) !== null) return;
    setError(null);
    setBusy("removing");
    void (async () => {
      try {
        const removed = await removeRepos(plain(targets), clean);
        let deleted = null;
        if (deleteOn) {
          setBusy("deleting");
          deleted = await deleteReposOnForge(plain(targets), typed);
        }
        const local =
          removed.local === null
            ? []
            : await removeLocalFiles(removed.local, keptLocal(plain(targets), deleted));
        onDone(summarize(names, removed, deleted, local));
      } catch (err: unknown) {
        setBusy(null);
        setError(errorText(err));
      }
    })();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    event.preventDefault();
    event.stopPropagation();
    if (busy === null) onClose();
  };

  return (
    <RepoRemoveView
      dialogRef={dialog}
      cancelRef={cancel}
      targets={targets}
      previews={previews}
      loadError={loadError}
      clean={clean}
      deleteOn={deleteOn}
      typed={typed}
      checks={checks}
      busy={busy}
      error={error}
      onKeyDown={onKeyDown}
      onClean={setCleanChoice}
      onDeleteOn={(on) => {
        setDeleteOn(on);
        if (!on) {
          setTyped("");
          // A failed check is not kept: ticking again asks the forge again.
          setChecks((old) => (old?.some((c) => c.error !== null) ? null : old));
        }
      }}
      onTyped={setTyped}
      onCancel={() => {
        if (busy === null) onClose();
      }}
      onConfirm={run}
      onRenew={onRenew}
      onRecheck={() => {
        setChecks(null);
      }}
    />
  );
}

export interface ViewProps {
  readonly dialogRef?: Ref<HTMLDialogElement>;
  readonly cancelRef?: Ref<HTMLButtonElement>;
  readonly targets: readonly RemoveRequest[];
  readonly previews: readonly RemovePreview[] | null;
  readonly loadError: string | null;
  readonly clean: boolean;
  readonly deleteOn: boolean;
  readonly typed: string;
  readonly checks: readonly DeleteCheckResult[] | null;
  readonly busy: "removing" | "deleting" | null;
  readonly error: string | null;
  readonly onKeyDown?: (event: KeyboardEvent<HTMLDialogElement>) => void;
  readonly onClean: (on: boolean) => void;
  readonly onDeleteOn: (on: boolean) => void;
  readonly onTyped: (text: string) => void;
  readonly onCancel: () => void;
  readonly onConfirm: () => void;
  readonly onRenew: (account: string) => void;
  readonly onRecheck: () => void;
}

/** The dialog without its effects, so every state can be rendered in a test. */
export function RepoRemoveView({ dialogRef, cancelRef, ...props }: ViewProps) {
  const { targets, previews, deleteOn, busy } = props;
  const ids = useId();
  const names = targets.map((r) => r.repo);
  const one = names.length === 1;
  const sum = totals(previews ?? []);
  const hold = holdReason({
    names,
    deleteOn,
    typed: props.typed,
    checks: props.checks,
    busy: busy !== null,
  });
  return (
    <dialog
      ref={dialogRef}
      role="alertdialog"
      aria-modal="true"
      className="repo-remove"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-intro`}
      aria-busy={busy !== null}
      onKeyDown={props.onKeyDown}
      onCancel={(event) => {
        event.preventDefault();
        props.onCancel();
      }}
      data-testid="repo-remove-dialog"
    >
      <h2 className="repo-remove__title" id={`${ids}-title`}>
        {one ? t("repoRemove.titleOne") : tp("repoRemove.titleMany", names.length)}
      </h2>
      <p className="repo-remove__intro" id={`${ids}-intro`}>
        {one ? t("repoRemove.introOne", { name: names[0] ?? "" }) : t("repoRemove.introMany")}
      </p>
      {!one && (
        <ul className="repo-remove__names" data-testid="repo-remove-names">
          {names.map((name, i) => (
            <li key={`${targets[i]?.account ?? ""}/${name}`}>{name}</li>
          ))}
        </ul>
      )}
      <ul className="repo-remove__points">
        <li>
          {t("repoRemove.pointStops")}
          {sum.running > 0 && (
            <>
              {" "}
              <strong data-testid="repo-remove-running">
                {tp("repoRemove.runningNow", sum.running)}
              </strong>
            </>
          )}
        </li>
        <li>{t("repoRemove.pointKept")}</li>
        <li>{t("repoRemove.pointBack")}</li>
      </ul>
      {/* The mechanics on demand: what leaves the lists, what is freed, what stays (#1315). */}
      <details className="repo-remove__details" data-testid="repo-remove-details">
        <summary data-testid="repo-remove-details-toggle">{t("repoRemove.detailsSummary")}</summary>
        <p className="repo-remove__hint">{t("repoRemove.details")}</p>
      </details>
      {props.loadError !== null && (
        <ErrorBar
          message={t("repoRemove.loadFailed", { message: props.loadError })}
          testId="repo-remove-load-error"
        />
      )}
      {(sum.worktrees > 0 || sum.copies.length > 0) && (
        <label className="repo-remove__option">
          <input
            type="checkbox"
            checked={props.clean}
            disabled={busy !== null}
            aria-describedby={`${ids}-clean`}
            onChange={(event) => {
              props.onClean(event.target.checked);
            }}
            data-testid="repo-remove-clean"
          />
          <span className="repo-remove__option-text">
            <span>{t("repoRemove.cleanLocal")}</span>
            <span className="repo-remove__hint" id={`${ids}-clean`}>
              {[
                sum.copies.length === 1
                  ? t("repoRemove.cleanCopyOne", { path: sum.copies[0] ?? "" })
                  : sum.copies.length > 1
                    ? tp("repoRemove.cleanCopyMany", sum.copies.length)
                    : null,
                sum.own ? t("repoRemove.cleanOwn") : null,
                sum.worktrees > 0 ? tp("repoRemove.cleanWorktrees", sum.worktrees) : null,
              ]
                .filter((part) => part !== null)
                .join(" ")}
            </span>
          </span>
        </label>
      )}
      <label className="repo-remove__option">
        <input
          type="checkbox"
          checked={deleteOn}
          disabled={busy !== null}
          aria-controls={`${ids}-danger`}
          aria-expanded={deleteOn}
          onChange={(event) => {
            props.onDeleteOn(event.target.checked);
          }}
          data-testid="repo-remove-delete-toggle"
        />
        <span className="repo-remove__option-text">{t("repoRemove.deleteToggle")}</span>
      </label>
      {deleteOn && <DangerSection {...props} id={`${ids}-danger`} names={names} />}
      {props.error !== null && (
        <ErrorBar
          message={t("repoRemove.failed", { message: props.error })}
          log
          testId="repo-remove-error"
        />
      )}
      <div className="repo-remove__actions">
        {busy !== null && (
          <span className="repo-remove__hint" role="status" data-testid="repo-remove-busy">
            {t(busy === "removing" ? "repoRemove.removing" : "repoRemove.deleting")}
          </span>
        )}
        <Button
          ref={cancelRef}
          variant="secondary"
          busy={busy !== null}
          onClick={props.onCancel}
          data-testid="repo-remove-cancel"
        >
          {t("repoRemove.cancel")}
        </Button>
        <Button
          variant={deleteOn ? "secondary" : "primary"}
          className={deleteOn ? "repo-remove__destroy" : undefined}
          disabled={hold !== null || props.loadError !== null}
          onClick={props.onConfirm}
          data-testid="repo-remove-confirm"
        >
          {t(actionLabel(deleteOn))}
        </Button>
      </div>
    </dialog>
  );
}

function DangerSection(
  props: ViewProps & { readonly id: string; readonly names: readonly string[] },
) {
  const { checks, names, targets } = props;
  const kinds = targets.flatMap((r) => (r.forge === undefined ? [] : [r.forge]));
  const blocked = checks === null ? [] : blockers(checks);
  const prompt = confirmPrompt(names);
  const typedOk = confirmMatches(props.typed, names);
  const hintId = `${props.id}-hint`;
  const promptId = `${props.id}-prompt`;
  const parts = promptParts(names);
  return (
    <section
      className="repo-remove__danger"
      id={props.id}
      aria-labelledby={`${props.id}-title`}
      data-testid="repo-remove-danger"
    >
      <h3 className="repo-remove__danger-title" id={`${props.id}-title`}>
        {t("repoRemove.dangerTitle")}
      </h3>
      <p className="repo-remove__text">{t("repoRemove.dangerLose")}</p>
      {restoresOf(checks ?? [], kinds).map((restore) => (
        <p
          key={restore}
          className="repo-remove__text"
          data-testid={`repo-remove-restore-${restore}`}
        >
          {t(restoreText(restore))}
        </p>
      ))}
      {names.length > 1 && (
        <>
          <p className="repo-remove__text">{t("repoRemove.deleteList")}</p>
          <ul className="repo-remove__names repo-remove__names--danger">
            {names.map((name, i) => (
              <li key={`${targets[i]?.account ?? ""}/${name}`}>{name}</li>
            ))}
          </ul>
        </>
      )}
      <Rights
        checks={checks}
        blocked={blocked}
        onRenew={props.onRenew}
        onRecheck={props.onRecheck}
        busy={props.busy !== null}
      />
      {checks !== null && blocked.length === 0 && (
        <div className="repo-remove__confirm">
          <span id={promptId}>
            {parts === null ? (
              lineText(prompt)
            ) : (
              <>
                {parts.before}
                <span className="repo-remove__name" dir="ltr" data-testid="repo-remove-name">
                  {parts.name}
                </span>
                {parts.after}
              </>
            )}
          </span>
          <input
            aria-labelledby={promptId}
            type="text"
            className="input"
            value={props.typed}
            disabled={props.busy !== null}
            autoComplete="off"
            autoCapitalize="off"
            spellCheck={false}
            dir="ltr"
            aria-invalid={props.typed !== "" && !typedOk}
            aria-describedby={hintId}
            onChange={(event) => {
              props.onTyped(event.target.value);
            }}
            data-testid="repo-remove-typed"
          />
          <span className="repo-remove__hint" id={hintId} aria-live="polite">
            {props.typed !== "" && !typedOk ? t("repoRemove.confirmMismatch") : ""}
          </span>
        </div>
      )}
    </section>
  );
}

function blockerText(b: Blocker): Line {
  switch (b.kind) {
    case "scope":
      return { key: "repoRemove.blockScope", vars: { name: b.repo, scope: b.scope } };
    case "role":
      return {
        key: "repoRemove.blockRole",
        vars: { name: b.repo, login: b.login, role: roleName(b.role) },
      };
    case "worker":
      return { key: "repoRemove.blockWorker", vars: { name: b.repo } };
    case "not_found":
      return { key: "repoRemove.blockNotFound", vars: { name: b.repo } };
    case "error":
      return { key: "repoRemove.blockError", vars: { name: b.repo, error: causeText(b.error) } };
  }
}

function Rights({
  checks,
  blocked,
  busy,
  onRenew,
  onRecheck,
}: {
  readonly checks: readonly DeleteCheckResult[] | null;
  readonly blocked: readonly Blocker[];
  readonly busy: boolean;
  readonly onRenew: (account: string) => void;
  readonly onRecheck: () => void;
}) {
  if (checks === null) {
    return (
      <p className="repo-remove__hint" role="status" data-testid="repo-remove-checking">
        {t("repoRemove.checking")}
      </p>
    );
  }
  if (blocked.length > 0) {
    return (
      <div className="repo-remove__rights" data-testid="repo-remove-blocked">
        <ul className="repo-remove__blockers">
          {blocked.map((b) => (
            <li
              key={`${b.account}/${b.repo}/${b.kind}`}
              data-testid={`repo-remove-block-${b.kind}`}
            >
              {lineText(blockerText(b))}
            </li>
          ))}
        </ul>
        {renewable(blocked).map((account) => (
          <Button
            key={account}
            variant="secondary"
            busy={busy}
            onClick={() => {
              onRenew(account);
            }}
            data-testid="repo-remove-renew"
          >
            {t("repoRemove.renew")}
          </Button>
        ))}
        {blocked.some((b) => b.kind === "error") && (
          <Button
            variant="secondary"
            busy={busy}
            onClick={onRecheck}
            data-testid="repo-remove-recheck"
          >
            {t("repoRemove.recheck")}
          </Button>
        )}
      </div>
    );
  }
  const unknown = scopeUnknown(checks);
  return (
    <div className="repo-remove__rights" data-testid="repo-remove-rights-ok">
      {checks.length > 1 ? (
        <p className="repo-remove__hint">{tp("repoRemove.rightsOkAll", checks.length)}</p>
      ) : (
        checks.map((c) =>
          c.check === null ? null : (
            <p key={`${c.account}/${c.repo}`} className="repo-remove__hint">
              {t("repoRemove.rightsOk", {
                login: c.check.login,
                name: c.repo,
                forge: forgeName(c.forge),
              })}
            </p>
          ),
        )
      )}
      {unknown.length > 0 && (
        <p className="repo-remove__hint" data-testid="repo-remove-scope-unknown">
          {t("repoRemove.scopeUnknown", {
            forge: forgeName(unknown[0]?.forge ?? null),
            scope: unknown[0]?.check?.scope ?? "",
          })}
        </p>
      )}
    </div>
  );
}

/** The result: what happened, with undo for a plain removal and token renewal for a refusal. */
function RemoveToast({
  summary,
  onClose,
  onUndo,
  onRenew,
}: {
  readonly summary: Summary;
  readonly onClose: () => void;
  readonly onUndo: (id: string) => void;
  readonly onRenew: (account: string) => void;
}) {
  const [held, setHeld] = useState(false);
  const undoButton = useRef<HTMLButtonElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);
  const hadUndo = useRef(false);
  const actions = summary.undo !== null || summary.renew.length > 0;
  // The removed row takes its focus with it; the keyboard continues at "Undo" (#1122). Runs after
  // the dialog's own close, which returned the focus to the opener.
  useEffect(() => {
    // Once "Undo" was pressed and its result replaced it, the focus stays in the toast (#1318).
    const target = toastFocus(hadUndo.current, summary.undo !== null);
    if (target === "undo") undoButton.current?.focus();
    else if (target === "close") closeButton.current?.focus();
    hadUndo.current = summary.undo !== null;
  }, [summary.undo]);
  useEffect(() => {
    if (held) return;
    const id = window.setTimeout(onClose, actions ? TOAST_MS : SHORT_TOAST_MS);
    return () => {
      window.clearTimeout(id);
    };
  }, [held, actions, onClose]);
  return (
    <div className="toast-region repo-remove-toast-region" role="status" aria-live="polite">
      <div
        className="toast repo-remove-toast"
        onPointerEnter={() => {
          setHeld(true);
        }}
        onPointerLeave={() => {
          setHeld(false);
        }}
        onFocus={() => {
          setHeld(true);
        }}
        onBlur={() => {
          setHeld(false);
        }}
        data-testid="repo-remove-toast"
      >
        <div className="repo-remove-toast__lines">
          {summary.lines.map((line) => {
            const text = lineText(line);
            return <span key={text}>{text}</span>;
          })}
        </div>
        <div className="repo-remove-toast__actions">
          {summary.undo !== null && (
            <button
              ref={undoButton}
              type="button"
              className="repo-remove-toast__action"
              onClick={() => {
                const id = summary.undo;
                if (id !== null) onUndo(id);
              }}
              data-testid="repo-remove-undo"
            >
              {t("repoRemove.undo")}
            </button>
          )}
          {summary.renew.map((account) => (
            <button
              key={account}
              type="button"
              className="repo-remove-toast__action"
              onClick={() => {
                onRenew(account);
              }}
              data-testid="repo-remove-toast-renew"
            >
              {t("repoRemove.renew")}
            </button>
          ))}
          <button
            ref={closeButton}
            type="button"
            className="repo-remove-toast__action"
            aria-label={t("repoRemove.dismiss")}
            onClick={onClose}
            data-testid="repo-remove-toast-close"
          >
            ×
          </button>
        </div>
      </div>
    </div>
  );
}
