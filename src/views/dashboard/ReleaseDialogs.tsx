// The small sheets of release planning (spec 10, release management rules 2 and 6): the modal
// sheet they share, "Release abschließen" (confirm, close the milestone, create the next one only
// when ticked), "Release anlegen …" / "Neues Release" (a milestone named with a version,
// prefilled with the version suggestion) and "Release zuordnen" (one issue into a release,
// between releases or out); "Issues hinzufügen" is in ReleaseAddDialog.tsx, "Release entfernen …"
// in ReleaseRemoveDialog.tsx.
// Each writes once, only on the person's confirmation, and hands the result back; the panel shows
// it. Opening or showing a dialog never writes (#1476): a release appears only after a click on a
// button that names its version.

import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import {
  assignRelease,
  createRelease,
  cutRelease,
  plannedMilestone,
  suggestVersion,
  type CreatedRelease,
  type PlannedMilestone,
  type ReleaseCutOutcome,
} from "../../core/api";
import type { PlannedRelease, ReleaseItem } from "../../core/types";
import { t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { Input } from "../../ui/Input";
import { showModalWithOpener } from "../../ui/modalDialog";
import {
  choiceRank,
  currentChoice,
  isVersionTitle,
  releaseChoices,
  type ReleaseChoiceKey,
  type ReleaseChoiceOption,
} from "./releaseEdit";
import { followers } from "./releaseMembers";
import { suggestionView, type SuggestionView } from "./versionReason";
import "./LabelDialog.css";
import "./ReleaseView.css";

/** A repo the dialogs can work on. */
export interface ReleaseTarget {
  readonly key: string;
  readonly accountId: string;
  readonly fullName: string;
}

/** A modal sheet that closes on Escape unless it is busy. */
export function Sheet({
  testId,
  busy,
  titleId,
  wide = false,
  onClose,
  children,
}: {
  readonly testId: string;
  readonly busy: boolean;
  readonly titleId: string;
  readonly wide?: boolean;
  readonly onClose: () => void;
  readonly children: ReactNode;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const node = dialog.current;
    if (node === null) return;
    return showModalWithOpener(node);
  }, []);
  const onKeyDown = (event: KeyboardEvent<HTMLDialogElement>) => {
    if (event.key !== "Escape") return;
    // Handled here, so the shell does not also leave the view.
    event.preventDefault();
    event.stopPropagation();
    if (!busy) onClose();
  };
  return (
    <dialog
      ref={dialog}
      className={wide ? "label-dialog release-dialog--wide" : "label-dialog"}
      aria-labelledby={titleId}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid={testId}
    >
      {children}
    </dialog>
  );
}

type MilestoneRead =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly milestone: PlannedMilestone };

function useMilestone(target: ReleaseTarget): MilestoneRead {
  const [read, setRead] = useState<MilestoneRead>({ state: "loading" });
  useEffect(() => {
    let live = true;
    plannedMilestone(target.accountId, target.fullName).then(
      (milestone) => {
        if (live) setRead({ state: "ready", milestone });
      },
      () => {
        if (live) setRead({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [target.accountId, target.fullName]);
  return read;
}

/**
 * The version suggestion (#1142) for the next release of `target`, or with `fresh` for a release
 * created now after the open ones, with its reason, or why there is none (a failure, a script
 * that cannot run). The dialogs prefill it, show the reason and fall back to their own name.
 */
function useVersionSuggestion(target: ReleaseTarget, fresh: boolean): SuggestionView {
  const [view, setView] = useState<SuggestionView>({ state: "loading" });
  useEffect(() => {
    let live = true;
    suggestVersion(target.accountId, target.fullName, fresh).then(
      (outcome) => {
        if (live) setView(suggestionView(outcome));
      },
      () => {
        if (live) setView(suggestionView(null));
      },
    );
    return () => {
      live = false;
    };
  }, [target.accountId, target.fullName, fresh]);
  return view;
}

/** The version of `view`: `undefined` while it loads, `null` without one. */
function versionOf(view: SuggestionView): string | null | undefined {
  if (view.state === "loading") return undefined;
  return view.state === "suggested" ? view.version : null;
}

/**
 * Under a version field: the reason while the field holds the suggestion (with what the
 * repository's script wrote to stderr), why there is none with the details (a failed script's
 * stdout and stderr open below it), or nothing once the person typed another version.
 */
function SuggestionNote({
  view,
  name,
  testId,
}: {
  readonly view: SuggestionView;
  readonly name: string;
  readonly testId: string;
}) {
  if (view.state === "loading") return null;
  if (view.state === "suggested" && name.trim() !== view.version) return null;
  const output = view.state === "suggested" ? view.log : view.detail;
  return (
    <div className="release-dialog__why-block">
      <p
        className="label-dialog__hint release-dialog__why"
        data-testid={testId}
        data-state={view.state}
      >
        {view.state === "suggested" ? (
          <>
            {t("releasePlan.whyLead")} <bdi>{view.reason}</bdi>
          </>
        ) : (
          view.text
        )}
      </p>
      {output !== "" && (
        <details
          className="release-run__output"
          open={view.state === "failed" && view.script}
          data-testid={`${testId}-output`}
        >
          <summary data-testid={`${testId}-output-toggle`}>
            {t(view.state === "suggested" ? "releasePlan.whyLog" : "releasePlan.whyDetail")}
          </summary>
          <pre dir="ltr">{output}</pre>
        </details>
      )}
    </div>
  );
}

export function ReleaseCutDialog({
  target,
  count,
  later = null,
  onDone,
  onClose,
}: {
  readonly target: ReleaseTarget;
  /** Items in the release, all finished. */
  readonly count: number;
  /**
   * A release planned after this one: it becomes the next, so the dialog names it instead of
   * offering to create another.
   */
  readonly later?: string | null;
  readonly onDone: (outcome: ReleaseCutOutcome) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const read = useMilestone(target);
  const title = read.state === "ready" ? read.milestone.title : null;
  const [closeMilestone, setCloseMilestone] = useState(true);
  // Off until the person ticks it (#1476): completing a release never creates another unasked.
  const [chosenNext, setChosenNext] = useState(false);
  const startNext = later === null && chosenNext;
  const [name, setName] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  // The version suggestion for the release after this one, until the user types; without one the
  // field stays empty and the note says why: a failure never becomes a version.
  const suggestion = useVersionSuggestion(target, true);
  const nextName = name ?? versionOf(suggestion) ?? "";

  const save = () => {
    if (busy) return;
    setBusy(true);
    setFailed(false);
    const next = startNext && nextName.trim() !== "" ? nextName.trim() : null;
    cutRelease(target.accountId, target.fullName, title !== null && closeMilestone, next).then(
      onDone,
      () => {
        setBusy(false);
        setFailed(true);
      },
    );
  };

  return (
    <Sheet testId="release-cut-dialog" busy={busy} titleId={`${ids}-title`} onClose={onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          {t("releasePlan.cutTitle")}
        </h2>
        <p className="release-dialog__repo">{target.fullName}</p>
        <p className="label-dialog__text" data-testid="release-cut-text">
          {tp("releasePlan.cutText", count)}
        </p>
        {title !== null && (
          <label className="label-dialog__label label-dialog__check">
            <input
              type="checkbox"
              checked={closeMilestone}
              disabled={busy}
              onChange={(event) => {
                setCloseMilestone(event.target.checked);
              }}
              data-testid="release-cut-milestone"
            />
            <span>{t("releasePlan.cutMilestone", { title })}</span>
          </label>
        )}
        {later !== null ? (
          <p className="label-dialog__text" data-testid="release-cut-later">
            <bdi>{t("releasePlan.cutNextExists", { title: later })}</bdi>
          </p>
        ) : (
          <label className="label-dialog__label label-dialog__check">
            <input
              type="checkbox"
              checked={startNext}
              disabled={busy}
              onChange={(event) => {
                setChosenNext(event.target.checked);
              }}
              data-testid="release-cut-next"
            />
            <span>{t("releasePlan.cutNext")}</span>
          </label>
        )}
        {startNext && (
          <div className="release-dialog__name">
            <label className="label-dialog__field" htmlFor={`${ids}-name`}>
              {t("releasePlan.nameField")}
            </label>
            <Input
              id={`${ids}-name`}
              value={nextName}
              disabled={busy}
              autoComplete="off"
              aria-describedby={`${ids}-name-hint`}
              onChange={(event) => {
                setName(event.target.value);
              }}
              data-testid="release-cut-name"
            />
            <p className="label-dialog__hint" id={`${ids}-name-hint`}>
              {t("releasePlan.nameHint")}
            </p>
            <SuggestionNote view={suggestion} name={nextName} testId="release-cut-name-why" />
          </div>
        )}
        <p className="label-dialog__hint" data-testid="release-cut-pipeline">
          {t("releasePlan.cutPipeline")}
        </p>
        {failed && <ErrorBar message={t("releasePlan.cutFailed")} testId="release-cut-error" />}
        <p className="visually-hidden" role="status">
          {busy ? t("releasePlan.cutBusy") : ""}
        </p>
        <div className="label-dialog__actions">
          <Button
            variant="secondary"
            busy={busy}
            onClick={onClose}
            data-testid="release-cut-cancel"
          >
            {t("releasePlan.cancel")}
          </Button>
          <Button
            variant="primary"
            type="submit"
            busy={busy}
            disabled={read.state === "loading" || (startNext && nextName.trim() === "")}
            data-testid="release-cut-submit"
          >
            {busy ? t("releasePlan.cutBusy") : t("releasePlan.cutConfirm")}
          </Button>
        </div>
      </form>
    </Sheet>
  );
}

export function ReleaseNameDialog({
  target,
  fresh = false,
  onDone,
  onClose,
}: {
  readonly target: ReleaseTarget;
  /** "Neues Release": a release after the open ones; otherwise the next release gets its name. */
  readonly fresh?: boolean;
  readonly onDone: (created: CreatedRelease) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const suggestion = useVersionSuggestion(target, fresh);
  const suggested = versionOf(suggestion);
  const [typed, setTyped] = useState<string | null>(null);
  const name = typed ?? suggested ?? "";
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const valid = isVersionTitle(name);
  // Only once something is there: an empty field explains itself.
  const invalid = name.trim() !== "" && !valid;

  const save = () => {
    if (busy || !valid) return;
    setBusy(true);
    setFailed(false);
    const trigger = fresh ? "new_dialog" : "next_dialog";
    createRelease(target.accountId, target.fullName, name.trim(), trigger).then(onDone, () => {
      setBusy(false);
      setFailed(true);
    });
  };

  return (
    <Sheet testId="release-name-dialog" busy={busy} titleId={`${ids}-title`} onClose={onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          {t(fresh ? "releasePlan.newTitle" : "releasePlan.nameTitle")}
        </h2>
        <p className="release-dialog__repo">{target.fullName}</p>
        <label className="label-dialog__field" htmlFor={`${ids}-name`}>
          {t("releasePlan.nameField")}
        </label>
        <Input
          id={`${ids}-name`}
          value={name}
          disabled={busy}
          required
          autoComplete="off"
          placeholder={suggested === undefined ? t("releasePlan.nameSuggesting") : "v1.0.0"}
          dir="ltr"
          aria-invalid={invalid}
          aria-describedby={`${ids}-hint ${ids}-why`}
          onChange={(event) => {
            setTyped(event.target.value);
          }}
          data-testid="release-name-input"
        />
        <p
          className={
            invalid ? "label-dialog__hint label-dialog__hint--error" : "label-dialog__hint"
          }
          id={`${ids}-hint`}
          data-testid="release-name-hint"
        >
          {invalid
            ? t("releasePlan.nameInvalid")
            : t(fresh ? "releasePlan.newHint" : "releasePlan.nameHint")}
        </p>
        <div id={`${ids}-why`}>
          <SuggestionNote view={suggestion} name={name} testId="release-name-why" />
        </div>
        {failed && <ErrorBar message={t("releasePlan.nameFailed")} testId="release-name-error" />}
        <div className="label-dialog__actions">
          <Button
            variant="secondary"
            busy={busy}
            onClick={onClose}
            data-testid="release-name-cancel"
          >
            {t("releasePlan.cancel")}
          </Button>
          <Button
            variant="primary"
            type="submit"
            busy={busy}
            disabled={!valid}
            data-testid="release-name-submit"
          >
            {valid ? t("releasePlan.nameSave", { title: name.trim() }) : t("releasePlan.newSave")}
          </Button>
        </div>
      </form>
    </Sheet>
  );
}

/** One issue whose release the choice sets. */
export interface ReleaseChoiceTarget extends ReleaseTarget {
  readonly number: number;
  /** "owner/repo #n". */
  readonly item: string;
  /** Its release now (`IssueModel.release_title`). */
  readonly title: string | undefined;
  /** It is in the next release now. */
  readonly inNext: boolean;
  /** It is in the next release only as a dependency: "no release" cannot take it out. */
  readonly dependency: boolean;
}

/** What the choice did, for the caller's note and its marks until the next poll. */
export interface ReleaseChosen {
  readonly option: ReleaseChoiceOption;
  readonly changed: boolean;
}

/**
 * "Release zuordnen" (rule 6): the open releases (the next one marked), "next release" while it
 * has no version, and "no release" as one radio list; the issue's current place is preselected.
 */
export function ReleaseChoiceDialog({
  target,
  releases,
  nextItems,
  onDone,
  onClose,
}: {
  readonly target: ReleaseChoiceTarget;
  /** The repo's open releases, next first (`ReleaseModel.releases`). */
  readonly releases: readonly PlannedRelease[];
  /** The next release's items (`ReleaseModel.items`), for the issues that wait for this one. */
  readonly nextItems?: readonly ReleaseItem[];
  readonly onDone: (chosen: ReleaseChosen) => void;
  readonly onClose: () => void;
}) {
  const ids = useId();
  const options = releaseChoices(releases);
  const current = currentChoice(releases, target.title, target.inNext);
  const [picked, setPicked] = useState<ReleaseChoiceKey>(current);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const option = options.find((o) => o.key === picked);
  // The issues that wait for this one (#2046): into a later release the ones before it go along,
  // out of every release they stay and cannot be done.
  const next = nextItems ?? releases.find((r) => r.next === true)?.items ?? [];
  const rank = option === undefined ? null : choiceRank(releases, option);
  const along =
    picked === current || rank === null ? [] : followers(target.number, rank, next, releases);
  const waiting =
    picked === "none" && picked !== current && !target.dependency
      ? followers(target.number, Number.POSITIVE_INFINITY, next, releases)
      : [];
  const list = (numbers: readonly number[]) => numbers.map((n) => `#${String(n)}`).join(", ");

  const save = () => {
    if (busy || option === undefined) return;
    if (picked === current) {
      onClose();
      return;
    }
    setBusy(true);
    setFailed(false);
    assignRelease(target.accountId, target.fullName, [target.number], option.destination).then(
      (changed) => {
        onDone({ option, changed: changed.length > 0 });
      },
      () => {
        setBusy(false);
        setFailed(true);
      },
    );
  };

  return (
    <Sheet testId="release-choice-dialog" busy={busy} titleId={`${ids}-title`} onClose={onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        <h2 className="label-dialog__title" id={`${ids}-title`}>
          {t("releasePlan.moveTitle")}
        </h2>
        <p className="release-dialog__repo">{target.item}</p>
        <fieldset className="release-choice" disabled={busy}>
          <legend className="visually-hidden">{t("releasePlan.moveTitle")}</legend>
          {options.map((o) => (
            <label key={o.key} className="release-choice__option">
              <input
                type="radio"
                name={`${ids}-release`}
                checked={picked === o.key}
                onChange={() => {
                  setPicked(o.key);
                }}
                data-testid={`release-choice-${o.key.replace(":", "-")}`}
              />
              <span className="release-choice__name">
                <bdi>
                  {o.title ?? t(o.key === "none" ? "releasePlan.moveNone" : "releasePlan.moveNext")}
                </bdi>
              </span>
              {o.key === "next" && (
                <span className="release-choice__hint">{t("releasePlan.moveNextHint")}</span>
              )}
              {o.title !== null && o.next && (
                <span className="release-choice__hint">{t("releasePlan.moveIsNext")}</span>
              )}
            </label>
          ))}
        </fieldset>
        {picked === "none" && target.dependency && (
          <p className="label-dialog__hint" data-testid="release-choice-dependency">
            {t("releasePlan.moveDependency")}
          </p>
        )}
        {along.length > 0 && (
          <p className="label-dialog__hint" data-testid="release-choice-following">
            {tp("releaseMembers.following", along.length, { list: list(along) })}
          </p>
        )}
        {waiting.length > 0 && (
          <p className="label-dialog__hint" data-testid="release-choice-waited">
            {t("releaseMembers.waitedFor", { list: list(waiting) })}
          </p>
        )}
        {failed && <ErrorBar message={t("releasePlan.moveFailed")} testId="release-choice-error" />}
        <p className="visually-hidden" role="status">
          {busy ? t("releasePlan.moveBusy") : ""}
        </p>
        <div className="label-dialog__actions">
          <Button
            variant="secondary"
            busy={busy}
            onClick={onClose}
            data-testid="release-choice-cancel"
          >
            {t("releasePlan.cancel")}
          </Button>
          <Button
            variant="primary"
            type="submit"
            busy={busy}
            disabled={option === undefined}
            data-testid="release-choice-submit"
          >
            {busy ? t("releasePlan.moveBusy") : t("releasePlan.moveSave")}
          </Button>
        </div>
      </form>
    </Sheet>
  );
}
