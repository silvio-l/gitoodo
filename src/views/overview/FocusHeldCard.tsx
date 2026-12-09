// The queue's card for a repository whose release focus holds (`docs/orchestrator/release.md`,
// "Release focus"): in one short line that nothing in the release can start, in one sentence
// what the autopilot does now (it stops, or — when the person allowed it — takes the ready issues
// in no release), and the few issues that hold the release up, each with what it waits for
// itself and how many others wait on it. A click opens the issue, as in the queue below.
// Urgent issues without a release that wait meanwhile come first, with the person's choice:
// into the release, or start them without one.

import { useState } from "react";
import { assignRelease, openUrl, releaseFocusAdmit } from "../../core/api";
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
      {view.urgent !== null && (
        // A changed set of issues is a new question: its buttons start afresh.
        <Urgent key={view.urgent.numbers.join()} urgent={view.urgent} onOpen={onOpen} />
      )}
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
                  <IssueButton
                    issue={root}
                    onOpen={onOpen}
                    testId={`repo-queue-focus-root-${String(root.number)}`}
                  />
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

/** What a click on one of the two choices does; both act on every listed and counted issue. */
export function chooseUrgent(
  urgent: NonNullable<FocusHeldView["urgent"]>,
  choice: "include" | "start",
): Promise<unknown> {
  const { account, repo, numbers, destination } = urgent;
  return choice === "include"
    ? assignRelease(account, repo, numbers, destination)
    : releaseFocusAdmit(account, repo, numbers);
}

function Urgent({
  urgent,
  onOpen,
}: {
  readonly urgent: NonNullable<FocusHeldView["urgent"]>;
  readonly onOpen?: ((number: number) => void) | undefined;
}) {
  // Stays busy after success until the next read model takes the issues off the card.
  const [state, setState] = useState<"idle" | "busy" | "failed">("idle");
  const choose = (choice: "include" | "start") => {
    setState("busy");
    chooseUrgent(urgent, choice).catch(() => {
      setState("failed");
    });
  };
  return (
    <div className="focus-held__urgent" data-testid="repo-queue-focus-urgent">
      <h3 className="focus-held__cause">{urgent.title}</h3>
      <ul className="focus-held__roots">
        {urgent.shown.map((issue) => (
          <li key={issue.number} className="focus-held__root">
            <IssueButton
              issue={issue}
              onOpen={onOpen}
              testId={`repo-queue-focus-urgent-${String(issue.number)}`}
            />
          </li>
        ))}
      </ul>
      {urgent.more !== null && <p className="focus-held__more">{urgent.more}</p>}
      <div className="focus-held__choices">
        <button
          type="button"
          className="button button--primary"
          disabled={state === "busy"}
          onClick={() => {
            choose("include");
          }}
          data-testid="repo-queue-focus-include"
        >
          {urgent.include}
        </button>
        <button
          type="button"
          className="button button--secondary"
          disabled={state === "busy"}
          onClick={() => {
            choose("start");
          }}
          data-testid="repo-queue-focus-start"
        >
          {t("releaseFocus.urgentStart")}
        </button>
      </div>
      {state === "failed" && (
        <p className="focus-held__failed" role="alert">
          {t("releaseFocus.failed")}
        </p>
      )}
    </div>
  );
}

function IssueButton({
  issue,
  onOpen,
  testId,
}: {
  readonly issue: { readonly number: number; readonly title: string; readonly url: string };
  readonly onOpen?: ((number: number) => void) | undefined;
  readonly testId: string;
}) {
  return (
    <button
      type="button"
      className="focus-held__open"
      title={`#${String(issue.number)} ${issue.title}`}
      aria-description={onOpen === undefined ? t("workers.queueOpensBrowser") : undefined}
      onClick={() => {
        if (onOpen !== undefined) onOpen(issue.number);
        else openUrl(issue.url).catch(() => undefined);
      }}
      data-testid={testId}
    >
      <span className="focus-held__number">#{issue.number}</span>
      {/* A title in another script keeps its own direction and its ellipsis at its end. */}
      <span className="focus-held__name" dir="auto">
        {issue.title}
      </span>
    </button>
  );
}
