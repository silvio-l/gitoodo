// Orphaned work on the workers page (#337): issues labelled "in progress" that nobody works on.
// They are listed apart, never counted as workers, and the user puts the picked ones back into
// the queue after one confirmation. The core reads each fresh and leaves any a worker runs for.

import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { resetOrphans, type OrphanResult } from "../../core/api";
import type { IssueModel, RepoModel } from "../../core/types";
import { t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { ErrorBar } from "../../ui/ErrorBar";
import { showModalWithOpener } from "../../ui/modalDialog";
import type { Orphan } from "./boardPages";
import {
  ORPHAN_CAUSE_KEY,
  orphanGroups,
  orphanRefs,
  resetTally,
  settledKeys,
  unknownCount,
} from "./orphans";
import { idPart } from "./boardModel";
import { workerKey } from "./terminal";
import "./LabelDialog.css";

const TALLY_KEY = {
  reset: "board.orphanDone",
  unchanged: "board.orphanUnchanged",
  running: "board.orphanRunning",
  failed: "board.orphanFailed",
} as const;

/** A checkbox that can also show "some picked". */
function TriCheck({
  checked,
  mixed,
  disabled,
  label,
  onChange,
  testId,
}: {
  readonly checked: boolean;
  readonly mixed: boolean;
  readonly disabled: boolean;
  readonly label: string;
  readonly onChange: (checked: boolean) => void;
  readonly testId: string;
}) {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (ref.current !== null) ref.current.indeterminate = mixed;
  }, [mixed]);
  return (
    <label className="orphans__check">
      <input
        ref={ref}
        type="checkbox"
        checked={checked}
        disabled={disabled}
        onChange={(event) => {
          onChange(event.target.checked);
        }}
        data-testid={testId}
      />
      <span>{label}</span>
    </label>
  );
}

function ConfirmDialog({
  count,
  unknown,
  busy,
  onConfirm,
  onClose,
}: {
  readonly count: number;
  readonly unknown: number;
  readonly busy: boolean;
  readonly onConfirm: () => void;
  readonly onClose: () => void;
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
    if (!busy) onClose();
  };
  return (
    <dialog
      ref={dialog}
      className="label-dialog"
      aria-labelledby={`${ids}-title`}
      aria-describedby={`${ids}-text`}
      aria-busy={busy}
      onCancel={(event) => {
        event.preventDefault();
        if (!busy) onClose();
      }}
      onKeyDown={onKeyDown}
      data-testid="orphans-confirm"
    >
      <h2 className="label-dialog__title" id={`${ids}-title`}>
        {tp("board.orphanConfirmTitle", count)}
      </h2>
      <div id={`${ids}-text`}>
        <p className="label-dialog__text">{t("board.orphanConfirmText")}</p>
        {unknown > 0 && (
          <p className="label-dialog__text orphans__warn" data-testid="orphans-confirm-unknown">
            {tp("board.orphanConfirmUnknown", unknown)}
          </p>
        )}
      </div>
      <div className="label-dialog__actions">
        <Button
          variant="secondary"
          busy={busy}
          onClick={onClose}
          data-testid="orphans-confirm-cancel"
        >
          {t("board.orphanCancel")}
        </Button>
        <Button
          variant="primary"
          busy={busy}
          onClick={onConfirm}
          data-testid="orphans-confirm-reset"
        >
          {busy ? t("board.orphanBusy") : t("board.orphanConfirm")}
        </Button>
      </div>
    </dialog>
  );
}

/**
 * The orphan list: a lead that says how many and why they do not count, per repo the issues to
 * pick, "Reset" with a confirmation, and what the reset did. Nothing renders without orphans.
 */
export function OrphanPanel({
  orphans,
  onOpen,
}: {
  readonly orphans: readonly Orphan[];
  readonly onOpen: (repo: RepoModel, issue: IssueModel) => void;
}) {
  // Reset or already moved on: hidden until the next poll stops listing them.
  const [settled, setSettled] = useState<ReadonlySet<string>>(() => new Set());
  const shown = orphans.filter((o) => !settled.has(o.key));
  const [picked, setPicked] = useState<ReadonlySet<string>>(() => new Set());
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);
  const [results, setResults] = useState<readonly OrphanResult[] | null>(null);
  const [failed, setFailed] = useState(false);
  const ids = useId();

  // Picks of issues the poll no longer lists are dropped (adjusting state while rendering).
  const live = new Set(shown.map((o) => o.key));
  if ([...picked].some((k) => !live.has(k))) {
    setPicked(new Set([...picked].filter((k) => live.has(k))));
  }
  // A settled key the poll no longer lists as an orphan is done with.
  const listed = new Set(orphans.map((o) => o.key));
  if ([...settled].some((k) => !listed.has(k))) {
    setSettled(new Set([...settled].filter((k) => listed.has(k))));
  }

  if (shown.length === 0 && results === null) return null;

  const groups = orphanGroups(shown);
  const pickedCount = shown.filter((o) => picked.has(o.key)).length;
  const toggle = (keys: readonly string[], on: boolean) => {
    const next = new Set(picked);
    for (const key of keys) {
      if (on) next.add(key);
      else next.delete(key);
    }
    setPicked(next);
    setResults(null);
    setFailed(false);
  };

  const reset = () => {
    const items = orphanRefs(shown, picked);
    setBusy(true);
    setFailed(false);
    resetOrphans(items).then(
      (reply) => {
        setBusy(false);
        setConfirm(false);
        setResults(reply);
        setPicked(new Set());
        const done = settledKeys(reply, (r) => workerKey(r.account, r.repo, r.number));
        setSettled(new Set([...settled, ...done]));
      },
      () => {
        setBusy(false);
        setConfirm(false);
        setFailed(true);
      },
    );
  };

  const tally =
    results === null
      ? ""
      : resetTally(results)
          .map(({ outcome, count }) => tp(TALLY_KEY[outcome], count))
          .join(", ");

  return (
    <section className="orphans" aria-labelledby={`${ids}-title`} data-testid="orphans">
      <h3 className="orphans__title" id={`${ids}-title`}>
        {t("board.orphanTitle")}
        {shown.length > 0 && <span className="board-count">{shown.length}</span>}
      </h3>
      {shown.length > 0 && (
        <>
          <p className="orphans__lead" data-testid="orphans-lead">
            {tp("board.orphanLead", shown.length)}
          </p>
          <p className="orphans__hint">{t("board.orphanHint")}</p>
          <div className="orphans__bar">
            <TriCheck
              checked={pickedCount === shown.length}
              mixed={pickedCount > 0 && pickedCount < shown.length}
              disabled={busy}
              label={t("board.orphanAll")}
              onChange={(on) => {
                toggle(
                  shown.map((o) => o.key),
                  on,
                );
              }}
              testId="orphans-all"
            />
            <Button
              variant="primary"
              busy={busy}
              disabled={pickedCount === 0}
              onClick={() => {
                setConfirm(true);
              }}
              data-testid="orphans-reset"
            >
              {t("board.orphanReset", { count: pickedCount })}
            </Button>
          </div>
          {groups.map((group) => {
            const keys = group.items.map((o) => o.key);
            const n = keys.filter((k) => picked.has(k)).length;
            return (
              <fieldset key={group.key} className="orphans__group">
                <legend className="orphans__repo">
                  <TriCheck
                    checked={n === keys.length}
                    mixed={n > 0 && n < keys.length}
                    disabled={busy}
                    label={group.repo}
                    onChange={(on) => {
                      toggle(keys, on);
                    }}
                    testId={`orphans-repo-${idPart(group.key)}`}
                  />
                </legend>
                <ul className="orphans__items">
                  {group.items.map((o) => (
                    <li key={o.key} className="orphans__item">
                      <input
                        type="checkbox"
                        id={`${ids}-${idPart(o.key)}`}
                        checked={picked.has(o.key)}
                        disabled={busy}
                        onChange={(event) => {
                          toggle([o.key], event.target.checked);
                        }}
                        aria-describedby={`${ids}-${idPart(o.key)}-cause`}
                        data-testid={`orphans-item-${idPart(o.key)}`}
                      />
                      <label className="orphans__label" htmlFor={`${ids}-${idPart(o.key)}`}>
                        <span className="orphans__number">#{o.issue.number}</span>{" "}
                        <span className="orphans__issue">{o.issue.title}</span>
                      </label>
                      <span className="orphans__cause" id={`${ids}-${idPart(o.key)}-cause`}>
                        {t(ORPHAN_CAUSE_KEY[o.cause])}
                      </span>
                      <button
                        type="button"
                        className="board-link orphans__open"
                        aria-haspopup="dialog"
                        aria-label={`${t("board.orphanOpen")}: ${group.repo} #${String(o.issue.number)}`}
                        onClick={() => {
                          onOpen(o.repo, o.issue);
                        }}
                        data-testid={`orphans-open-${idPart(o.key)}`}
                      >
                        {t("board.orphanOpen")}
                      </button>
                    </li>
                  ))}
                </ul>
              </fieldset>
            );
          })}
        </>
      )}
      <p className="orphans__result" role="status" data-testid="orphans-result">
        {tally}
      </p>
      {failed && <ErrorBar message={t("board.orphanError")} testId="orphans-error" />}
      {confirm && (
        <ConfirmDialog
          count={pickedCount}
          unknown={unknownCount(shown, picked)}
          busy={busy}
          onConfirm={reset}
          onClose={() => {
            setConfirm(false);
          }}
        />
      )}
    </section>
  );
}
