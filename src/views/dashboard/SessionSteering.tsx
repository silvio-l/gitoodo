// Session controls in an enlarged tile of the repository view (#884): pause softly or continue,
// restart, cancel. Same buttons, confirmations and message line as the board's sessions page,
// with the state of the one tile kept here; the worker list shows the effect on its next poll.

import { useEffect, useRef, useState } from "react";
import { cancelWorker, holdWorker, restartWorker, unholdWorker } from "../../core/api";
import type { Steered } from "../../core/types";
import { workerRef } from "./ReleaseAssign";
import { IssueSteering } from "./SteeringControls";
import { steerFailure, workerActions, type SteerPhase, type WorkerAction } from "./steering";
import type { WorkerTileModel } from "./workerGrid";

/** How long "done" stays before the line clears. */
const DONE_MS = 4000;

function command(action: WorkerAction, key: string): Promise<Steered> {
  switch (action) {
    case "hold":
      return holdWorker(key);
    case "unhold":
      return unholdWorker(key);
    case "cancel":
      return cancelWorker(key);
    case "restart":
      return restartWorker(key);
  }
}

export function SessionSteering({ tile }: { readonly tile: WorkerTileModel }) {
  const [phase, setPhase] = useState<SteerPhase | undefined>(undefined);
  // Until the next poll shows it, the tile is taken as held after "Pause" and as running after
  // "Continue", so the toggle flips at once. The guess holds only while the poll still reports
  // the state it was made against.
  const [guess, setGuess] = useState<{ readonly from: boolean; readonly held: boolean } | null>(
    null,
  );
  const held = guess !== null && guess.from === tile.held ? guess.held : tile.held;
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(
    () => () => {
      clearTimeout(timer.current);
    },
    [],
  );

  const run = (action: WorkerAction) => {
    clearTimeout(timer.current);
    setPhase({ kind: "pending", action });
    command(action, tile.key).then(
      () => {
        if (action === "hold" || action === "unhold")
          setGuess({ from: tile.held, held: action === "hold" });
        setPhase({ kind: "done", action });
        timer.current = setTimeout(() => {
          setPhase(undefined);
        }, DONE_MS);
      },
      (err: unknown) => {
        setPhase({ kind: "failed", action, failure: steerFailure(err) });
      },
    );
  };

  return (
    <IssueSteering
      target={`repo-${tile.key.replace(/[^a-zA-Z0-9]+/g, "-")}`}
      issue={tile.number}
      workerActions={workerActions(true, held)}
      boost={null}
      phase={phase}
      onSteer={(action) => {
        if (action === "hold" || action === "unhold" || action === "cancel" || action === "restart")
          run(action);
      }}
      onDismiss={() => {
        setPhase(undefined);
      }}
      release={workerRef(tile.key, tile.repo, tile.number)}
    />
  );
}
