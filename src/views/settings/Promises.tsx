// The repository's promises (#2349, `docs/orchestrator/promises.md`) in the repository settings
// (section "Merging"): each promise of `.gitoodo/promises.md` on the base branch (the branch pull
// requests are opened against, the one workers read it from) with its check, its paths and how it
// stands. "Stale" means its paths changed on that branch since the
// commit it was last green on; "never checked" means no delivery reported it passed yet. The file
// changes only through a pull request, so the list is read-only.

import { useEffect, useState } from "react";
import { repoPromises, type PromiseView, type PromisesView } from "../../core/api";
import { t, tp, type MessageKey } from "../../i18n";
import { Chip, type ChipTone } from "../../ui/Chip";
import { ErrorBar } from "../../ui/ErrorBar";
import "./Promises.css";

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly view: PromisesView };

const STANDING: Readonly<
  Record<PromiseView["standing"], { readonly key: MessageKey; readonly tone: ChipTone }>
> = {
  current: { key: "promises.current", tone: "selected" },
  stale: { key: "promises.stale", tone: "stale" },
  unchecked: { key: "promises.unchecked", tone: "outline" },
};

/** How many promises are not current: stale or never checked. */
export function staleCount(view: PromisesView): number {
  return view.promises.filter((p) => p.standing !== "current").length;
}

/** At most this many changed paths are named under a stale promise. */
const SHOWN_CHANGES = 5;

/** The changed paths of a stale promise on one line, cut after a few. */
export function changedText(files: readonly string[]): string {
  const shown = files.slice(0, SHOWN_CHANGES).join(", ");
  return files.length > SHOWN_CHANGES ? `${shown}, …` : shown;
}

export function PromisesPanel({
  account,
  repo,
  testId,
}: {
  readonly account: string;
  readonly repo: string;
  readonly testId: string;
}) {
  const [loaded, setLoaded] = useState<Loaded>({ state: "loading" });
  const [round, setRound] = useState(0);

  useEffect(() => {
    let live = true;
    repoPromises(account, repo).then(
      (view) => {
        if (live) setLoaded({ state: "ready", view });
      },
      () => {
        if (live) setLoaded({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, round]);

  if (loaded.state === "loading") {
    return (
      <p className="settings-switch__hint" role="status" data-testid={`${testId}-loading`}>
        {t("promises.loading")}
      </p>
    );
  }
  if (loaded.state === "failed") {
    return (
      <ErrorBar
        message={t("promises.loadFailed")}
        actionLabel={t("promises.retry")}
        onAction={() => {
          setLoaded({ state: "loading" });
          setRound((n) => n + 1);
        }}
        testId={`${testId}-load-error`}
      />
    );
  }
  const view = loaded.view;
  const branch = view.branch === "" ? "–" : view.branch;
  const none = view.promises.length === 0;
  const stale = staleCount(view);
  return (
    <div className="repo-options promises" data-testid={testId}>
      <div className="settings-labels wizard-field">
        <div className="promises__head">
          <span className="wizard-label">{t("promises.label")}</span>
          <Chip
            tone={none ? "outline" : stale > 0 ? "stale" : "selected"}
            data-testid={`${testId}-state`}
          >
            {none
              ? t("promises.stateNone")
              : stale > 0
                ? tp("promises.stateStale", stale)
                : t("promises.stateCurrent")}
          </Chip>
        </div>
        <p className="wizard-hint" data-testid={`${testId}-hint`}>
          {none
            ? t("promises.hintNone", { path: view.path, branch })
            : t("promises.hintActive", { path: view.path, branch })}
        </p>
        {!none && (
          <p className="wizard-hint" data-testid={`${testId}-merge`}>
            {view.merge === "allow" ? t("promises.allow") : t("promises.hold")}
          </p>
        )}
        {!none && (
          <ul className="promises__list" data-testid={`${testId}-list`}>
            {view.promises.map((promise, index) => (
              <Row
                key={promise.text}
                promise={promise}
                testId={`${testId}-item-${String(index)}`}
              />
            ))}
          </ul>
        )}
        {view.problems.length > 0 && (
          <ul className="promises__problems" data-testid={`${testId}-problems`}>
            {view.problems.map((problem) => (
              <li key={problem}>{t("promises.problem", { value: problem })}</li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}

function Row({ promise, testId }: { readonly promise: PromiseView; readonly testId: string }) {
  const standing = STANDING[promise.standing];
  return (
    <li className="promises__item" data-testid={testId} data-standing={promise.standing}>
      <div className="promises__item-head">
        <span className="promises__text">{promise.text}</span>
        <Chip tone={standing.tone} data-testid={`${testId}-standing`}>
          {t(standing.key)}
        </Chip>
      </div>
      <dl className="promises__facts">
        <dt>{t("promises.check")}</dt>
        <dd>
          {promise.check === "" ? (
            <span className="promises__none">{t("promises.noCheck")}</span>
          ) : (
            <code>{promise.check}</code>
          )}
        </dd>
        <dt>{t("promises.paths")}</dt>
        <dd className="promises__paths">
          {promise.paths.map((path) => (
            <code key={path}>{path}</code>
          ))}
        </dd>
      </dl>
      {promise.green !== undefined && (
        <p className="promises__note" data-testid={`${testId}-green`}>
          {t("promises.greenAt", {
            commit: promise.green.commit.slice(0, 8),
            pull: String(promise.green.pull),
          })}
        </p>
      )}
      {promise.standing === "stale" &&
        (promise.changed !== undefined && promise.changed.length > 0 ? (
          <p className="promises__note" data-testid={`${testId}-changed`}>
            {t("promises.changedSince", { files: changedText(promise.changed) })}
          </p>
        ) : (
          <p className="promises__note" data-testid={`${testId}-changed`}>
            {t("promises.changedUnknown")}
          </p>
        ))}
    </li>
  );
}
