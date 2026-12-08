// The clone folder below its field in Settings › Orchestrierung (#755): what it holds and what is
// free on its drive, a hint once it is large, and what a change means for the copies already
// there. After a saved change the copies can be moved along; nothing moves on its own.

import { useEffect, useRef, useState } from "react";
import { copiesMove, copiesSpace, type CloneSpace, type MovedClones } from "../../core/api";
import { formatBytes, t, tp } from "../../i18n";
import { Button } from "../../ui/Button";
import { errorMessage } from "../quit/model";
import "./CloneFolderInfo.css";

/** One line on the clone folder: used and free bytes; `null` while unknown. */
function folderUseText(space: CloneSpace | null): string | null {
  if (space === null) return null;
  const used = formatBytes(space.used_bytes);
  return space.free_bytes === null
    ? t("copies.folderUseNoFree", { used })
    : t("copies.folderUse", { used, free: formatBytes(space.free_bytes) });
}

function useCloneSpace(cloneRoot: string | null, revision = 0): CloneSpace | null {
  const [space, setSpace] = useState<CloneSpace | null>(null);
  useEffect(() => {
    let live = true;
    copiesSpace(cloneRoot).then(
      (next) => {
        if (live) setSpace(next);
      },
      () => {
        if (live) setSpace(null);
      },
    );
    return () => {
      live = false;
    };
  }, [cloneRoot, revision]);
  return space;
}

type Move =
  | { readonly state: "idle" }
  | { readonly state: "moving" }
  | { readonly state: "done"; readonly result: MovedClones }
  | { readonly state: "failed"; readonly message: string };

export function CloneFolderInfo({
  stored,
  draft,
  testId,
}: {
  /** The saved clone folder. */
  readonly stored: string;
  /** The folder in the field, maybe not saved yet. */
  readonly draft: string;
  readonly testId: string;
}) {
  // The folder saved when the page opened, or before the last saved change: where the copies are.
  const previous = useRef(stored);
  const [from, setFrom] = useState<string | null>(null);
  useEffect(() => {
    if (stored.trim() !== previous.current.trim()) {
      setFrom(previous.current);
      previous.current = stored;
    }
  }, [stored]);
  const [move, setMove] = useState<Move>({ state: "idle" });
  const space = useCloneSpace(stored, move.state === "done" ? 1 : 0);
  const changed = draft.trim() !== "" && draft.trim() !== stored.trim();
  const use = folderUseText(space);

  return (
    <div className="clone-folder-info" data-testid={testId}>
      {use !== null && (
        <span className="wizard-hint" data-testid={`${testId}-use`}>
          {use}
        </span>
      )}
      {space?.large === true && (
        <span className="wizard-hint" data-testid={`${testId}-large`}>
          {t("copies.folderLarge")}
        </span>
      )}
      {changed && (
        <span className="wizard-hint" role="status" data-testid={`${testId}-changed`}>
          {t("copies.folderChanged", { old: stored, new: draft.trim() })}
        </span>
      )}
      {!changed && from !== null && move.state !== "done" && (
        <div className="clone-folder-info__move">
          <span className="wizard-hint">
            {t("copies.folderChanged", { old: from, new: stored })}
          </span>
          <Button
            variant="secondary"
            busy={move.state === "moving"}
            aria-busy={move.state === "moving"}
            onClick={() => {
              setMove({ state: "moving" });
              copiesMove(from, stored).then(
                (result) => {
                  setMove({ state: "done", result });
                },
                (err: unknown) => {
                  setMove({ state: "failed", message: errorMessage(err) });
                },
              );
            }}
            data-testid={`${testId}-move`}
          >
            {move.state === "moving" ? t("copies.moving") : t("copies.move", { new: stored })}
          </Button>
          {move.state === "failed" && (
            <span className="wizard-hint" role="alert" data-testid={`${testId}-move-error`}>
              {t("copies.moveFailed", { message: move.message })}
            </span>
          )}
        </div>
      )}
      {move.state === "done" && (
        <span className="wizard-hint" role="status" data-testid={`${testId}-moved`}>
          {tp("copies.moved", move.result.moved.length)}
          {move.result.left.length > 0 && ` ${tp("copies.movedLeft", move.result.left.length)}`}
        </span>
      )}
    </div>
  );
}
