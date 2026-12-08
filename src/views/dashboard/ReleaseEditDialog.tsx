// "Bearbeiten …" of a release (#1499): version, due date and description in one sheet, saved
// through the core on every forge. The version is checked against the other releases at once;
// whether it fits the repository's version scheme and whether the next release changes comes
// from the core, which asks first ("Trotzdem speichern"). "Datum verschieben" opens the same
// sheet with the date in focus. A GitLab group milestone is edited in the group and says so.

import { useEffect, useId, useRef, useState } from "react";
import {
  editRelease,
  releaseEditView,
  type ReleaseDueChange,
  type ReleaseEdited,
  type ReleaseEditRefusal,
  type ReleaseEditRequest,
  type ReleaseEditView,
  type ReleaseEditWarning,
} from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Input } from "../../ui/Input";
import { Sheet, type ReleaseTarget } from "./ReleaseDialogs";
import type { ReleaseRef } from "./ReleaseRunDialogs";
import { isVersionTitle } from "./releaseEdit";
import "./ReleaseEditDialog.css";

type Read =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "gone" }
  | { readonly state: "ready"; readonly view: ReleaseEditView };

/** What the sheet hands back once saved, for the optimistic row and the note. */
export interface ReleaseSaved {
  readonly title: string;
  /** `null`: no date any more. */
  readonly due: string | null;
}

const DATE = /^\d{4}-\d{2}-\d{2}$/;

/** The text of a core refusal. */
function editRefusalText(refusal: ReleaseEditRefusal, title: string): string {
  switch (refusal.reason) {
    case "group_milestone":
      return t("releaseMenu.group", { title });
    case "not_found":
      return t("releaseMenu.notFound");
    case "not_version":
      return t("releasePlan.nameInvalid");
    case "taken":
      return t("releaseMenu.versionTaken", { title: refusal.title });
    case "bad_date":
      return t("releaseMenu.badDate");
    case "clear_due":
      return t("releaseMenu.noDueForge");
    case "run_active":
      return t("releaseMenu.versionRun", { version: refusal.version });
  }
}

/** The text of a warning the person confirms before saving. */
export function editWarningText(warning: ReleaseEditWarning): string {
  if (warning.warning === "off_scheme") return t("releaseMenu.warnScheme");
  if (warning.warning === "tag_exists") {
    return t("releaseMenu.warnTag", { tag: warning.tag, commit: warning.commit });
  }
  if (warning.tie) return t("releaseMenu.warnNextTie");
  if (warning.after === null) return t("releaseMenu.warnNextNone");
  if (warning.before === null) return t("releaseMenu.warnNextFirst", { after: warning.after });
  return t("releaseMenu.warnNext", { before: warning.before, after: warning.after });
}

/** The request for what changed between `view` and the form; `null` when nothing did. */
export function editRequest(
  view: ReleaseEditView,
  form: { readonly title: string; readonly due: string; readonly description: string },
  trigger: "edit_dialog" | "move_date",
): ReleaseEditRequest | null {
  const title = form.title.trim();
  const due: ReleaseDueChange =
    form.due === (view.due ?? "")
      ? { kind: "keep" }
      : form.due === ""
        ? { kind: "clear" }
        : { kind: "set", date: form.due };
  const description = form.description === view.description ? undefined : form.description;
  const retitled = title !== view.title;
  if (!retitled && due.kind === "keep" && description === undefined) return null;
  return {
    milestone: view.id,
    ...(retitled ? { title } : {}),
    due,
    ...(description === undefined ? {} : { description }),
    trigger,
  };
}

export function ReleaseEditDialog({
  target,
  release,
  moveDate = false,
  suggestedDate,
  onSaving,
  onDone,
  onFailed,
  onClose,
}: {
  readonly target: ReleaseTarget;
  readonly release: ReleaseRef;
  /** "Datum verschieben": the date in focus, prefilled with `suggestedDate`. */
  readonly moveDate?: boolean;
  readonly suggestedDate?: string | undefined;
  /** Before the write: the row shows the change at once. */
  readonly onSaving: (saved: ReleaseSaved) => void;
  readonly onDone: (done: Extract<ReleaseEdited, { outcome: "done" }>) => void;
  /** The write failed or was refused: the row goes back. */
  readonly onFailed: () => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const [read, setRead] = useState<Read>({ state: "loading" });
  const [title, setTitle] = useState(release.title);
  const [due, setDue] = useState("");
  const [description, setDescription] = useState("");
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [refusal, setRefusal] = useState<ReleaseEditRefusal | null>(null);
  const [warnings, setWarnings] = useState<readonly ReleaseEditWarning[]>([]);
  const dateRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    let live = true;
    releaseEditView(target.accountId, target.fullName, release.id).then(
      (view) => {
        if (!live) return;
        if (view === null) {
          setRead({ state: "gone" });
          return;
        }
        setRead({ state: "ready", view });
        setTitle(view.title);
        setDue(moveDate && suggestedDate !== undefined ? suggestedDate : (view.due ?? ""));
        setDescription(view.description);
      },
      () => {
        if (live) setRead({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [target.accountId, target.fullName, release.id, moveDate, suggestedDate]);

  const view = read.state === "ready" ? read.view : null;
  useEffect(() => {
    if (view !== null && moveDate) dateRef.current?.focus();
  }, [view, moveDate]);

  const shown = view?.title ?? release.title;
  const trimmed = title.trim();
  const taken = view?.taken.find((other) => other.toLowerCase() === trimmed.toLowerCase()) ?? null;
  const retitled = view !== null && trimmed !== view.title;
  const titleError = !retitled
    ? null
    : view.run !== null
      ? t("releaseMenu.versionRun", { version: view.run })
      : !isVersionTitle(trimmed)
        ? t("releasePlan.nameInvalid")
        : taken !== null
          ? t("releaseMenu.versionTaken", { title: taken })
          : null;
  const dateError = due !== "" && !DATE.test(due) ? t("releaseMenu.badDate") : null;
  // Forgejo and Gitea keep a due date once set; the field then cannot be emptied.
  const keepsDate = view !== null && !view.can_clear_due && view.due !== null;
  const request =
    view === null
      ? null
      : editRequest(view, { title, due, description }, moveDate ? "move_date" : "edit_dialog");
  // Forgejo and Gitea cannot empty a date again: said only once someone tries.
  const dueHint = dateError ?? (keepsDate && due === "" ? t("releaseMenu.noDueForge") : null);
  const blocked = titleError !== null || dateError !== null || (keepsDate && due === "");

  const save = () => {
    if (busy || view === null || request === null || blocked) return;
    setBusy(true);
    setFailed(false);
    setRefusal(null);
    const confirmed = warnings.length > 0;
    onSaving({ title: trimmed, due: due === "" ? null : due });
    editRelease(target.accountId, target.fullName, { ...request, confirmed }).then(
      (edited) => {
        setBusy(false);
        if (edited.outcome === "done") {
          onDone(edited);
          return;
        }
        onFailed();
        if (edited.outcome === "confirm") setWarnings(edited.warnings);
        else setRefusal(edited.refusal);
      },
      () => {
        setBusy(false);
        setFailed(true);
        onFailed();
      },
    );
  };

  const group = view?.group === true;
  const dead = read.state === "failed" || read.state === "gone" || group;

  return (
    <Sheet testId="release-edit-dialog" busy={busy} titleId={`${ids}-title`} onClose={onClose}>
      <form
        className="release-edit"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          <bdi>
            {t(moveDate ? "releaseMenu.moveTitle" : "releaseMenu.editTitle", { title: shown })}
          </bdi>
        </h2>
        <p className="release-dialog__repo">{target.fullName}</p>
        {read.state === "loading" && (
          <p className="label-dialog__text" role="status">
            {t("releaseMenu.loading")}
          </p>
        )}
        {read.state === "failed" && (
          <ErrorBar message={t("releaseMenu.loadFailed")} testId="release-edit-load-error" />
        )}
        {read.state === "gone" && (
          <p className="label-dialog__text" data-testid="release-edit-gone">
            {t("releaseMenu.notFound")}
          </p>
        )}
        {group && (
          <p className="label-dialog__text" data-testid="release-edit-group">
            {t("releaseMenu.group", { title: shown })}
          </p>
        )}
        {view !== null && !group && (
          <fieldset className="release-edit__fields" disabled={busy}>
            {!moveDate && (
              <>
                <label className="label-dialog__field" htmlFor={`${ids}-title-input`}>
                  {t("releaseMenu.version")}
                </label>
                <Input
                  id={`${ids}-title-input`}
                  value={title}
                  required
                  autoComplete="off"
                  dir="ltr"
                  disabled={view.run !== null}
                  aria-invalid={titleError !== null}
                  aria-describedby={titleError === null ? undefined : `${ids}-title-hint`}
                  onChange={(event) => {
                    setTitle(event.target.value);
                    setWarnings([]);
                  }}
                  data-testid="release-edit-title"
                />
                {(titleError !== null || view.run !== null) && (
                  <p
                    className="label-dialog__hint label-dialog__hint--error"
                    id={`${ids}-title-hint`}
                    data-testid="release-edit-title-hint"
                  >
                    {titleError ?? t("releaseMenu.versionRun", { version: view.run ?? "" })}
                  </p>
                )}
              </>
            )}
            <label className="label-dialog__field" htmlFor={`${ids}-due`}>
              {t("releaseMenu.dueLabel")}
            </label>
            <span className="release-edit__due">
              <Input
                ref={dateRef}
                id={`${ids}-due`}
                type="date"
                value={due}
                dir="ltr"
                aria-invalid={dateError !== null}
                aria-describedby={dueHint === null ? undefined : `${ids}-due-hint`}
                onChange={(event) => {
                  setDue(event.target.value);
                  setWarnings([]);
                }}
                data-testid="release-edit-due"
              />
              {!keepsDate && due !== "" && (
                <Button
                  variant="secondary"
                  onClick={() => {
                    setDue("");
                    setWarnings([]);
                  }}
                  data-testid="release-edit-no-due"
                >
                  {t("releaseMenu.noDue")}
                </Button>
              )}
            </span>
            {dueHint !== null && (
              <p
                className={
                  dateError === null
                    ? "label-dialog__hint"
                    : "label-dialog__hint label-dialog__hint--error"
                }
                id={`${ids}-due-hint`}
                data-testid="release-edit-due-hint"
              >
                {dueHint}
              </p>
            )}
            {!moveDate && (
              <>
                <label className="label-dialog__field" htmlFor={`${ids}-description`}>
                  {t("releaseMenu.description")}
                </label>
                <textarea
                  id={`${ids}-description`}
                  className="input release-edit__description"
                  rows={4}
                  value={description}
                  onChange={(event) => {
                    setDescription(event.target.value);
                  }}
                  data-testid="release-edit-description"
                />
              </>
            )}
          </fieldset>
        )}
        {warnings.length > 0 && (
          <ul className="release-edit__warnings" role="alert" data-testid="release-edit-warnings">
            {warnings.map((w) => (
              <li key={w.warning}>{editWarningText(w)}</li>
            ))}
          </ul>
        )}
        {refusal !== null && (
          <ErrorBar message={editRefusalText(refusal, shown)} testId="release-edit-refusal" />
        )}
        {failed && <ErrorBar message={t("releaseMenu.failed")} testId="release-edit-error" />}
        <p className="visually-hidden" role="status">
          {busy ? t("releaseMenu.busy") : ""}
        </p>
        <div className="label-dialog__actions">
          {dead ? (
            <Button variant="primary" onClick={onClose} data-testid="release-edit-dismiss">
              {t("releaseRemove.dismiss")}
            </Button>
          ) : (
            <>
              <Button
                variant="secondary"
                busy={busy}
                onClick={onClose}
                data-testid="release-edit-cancel"
              >
                {t("releasePlan.cancel")}
              </Button>
              <Button
                variant="primary"
                type="submit"
                busy={busy}
                disabled={request === null || blocked}
                data-testid="release-edit-submit"
              >
                {busy
                  ? t("releaseMenu.busy")
                  : t(warnings.length > 0 ? "releaseMenu.saveAnyway" : "releaseMenu.save")}
              </Button>
            </>
          )}
        </div>
      </form>
    </Sheet>
  );
}
