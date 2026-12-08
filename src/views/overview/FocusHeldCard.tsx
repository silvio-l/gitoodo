// The queue's card for a repository whose release focus holds (`docs/orchestrator/release.md`,
// "Release focus"): in one short line that nothing in the release can start, in one sentence
// what the autopilot does now (it stops, or — when the person allowed it — takes the ready issues
// in no release), and the few issues that hold the release up, each with what it waits for
// itself and how many others wait on it. A click opens the issue, as in the queue below.

import { openUrl } from "../../core/api";
import { t } from "../../i18n";
import type { FocusHeldView } from "../dashboard/releaseFocus";
import "./FocusHeldCard.css";

export function FocusHeldCard({
  view,
  onOpen,
}: {
  readonly view: FocusHeldView;
  /** Opens an issue in the app; without it the issue opens on the forge. */
  readonly onOpen?: ((number: number) => void) | undefined;
}) {
  const causeId = `focus-held-${view.key.replace(/[^\w-]/g, "-")}-cause`;
  return (
    <section
      className="focus-held"
      data-overflow={view.overflow}
      aria-label={view.title}
      data-testid="repo-queue-focus-held"
    >
      <p className="focus-held__title">
        {view.repo !== null && <bdi className="focus-held__repo">{view.repo}</bdi>}
        <span data-testid="repo-queue-focus-held-title">{view.title}</span>
      </p>
      <p className="focus-held__sentence" data-testid="repo-queue-focus-held-sentence">
        {view.sentence}
      </p>
      {view.roots.length > 0 && (
        <>
          <h3 className="focus-held__cause" id={causeId}>
            {t("releaseFocus.heldCause")}
          </h3>
          <ul className="focus-held__roots" aria-labelledby={causeId}>
            {view.roots.map((root) => {
              const meta = [root.state, root.holds].filter((p): p is string => p !== null);
              return (
                <li key={root.number} className="focus-held__root">
                  <button
                    type="button"
                    className="focus-held__open"
                    title={`#${String(root.number)} ${root.title}`}
                    aria-description={
                      onOpen === undefined ? t("workers.queueOpensBrowser") : undefined
                    }
                    onClick={() => {
                      if (onOpen !== undefined) onOpen(root.number);
                      else openUrl(root.url).catch(() => undefined);
                    }}
                    data-testid={`repo-queue-focus-root-${String(root.number)}`}
                  >
                    <span className="focus-held__number">#{root.number}</span>
                    {/* A title in another script keeps its own direction and its ellipsis at its end. */}
                    <span className="focus-held__name" dir="auto">
                      {root.title}
                    </span>
                  </button>
                  {meta.length > 0 && <span className="focus-held__meta">{meta.join(" · ")}</span>}
                </li>
              );
            })}
          </ul>
          {view.more !== null && (
            <p className="focus-held__more" data-testid="repo-queue-focus-held-more">
              {view.more}
            </p>
          )}
        </>
      )}
    </section>
  );
}
