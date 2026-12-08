import { useEffect, useId, useRef, useState } from "react";

import { isValidEmail, newMessageId } from "../views/feedback/model";
import { MobileError, type Session } from "./client";
import { h, type HelpKey } from "./help";
import type { Platform } from "./platform";
import {
  EMPTY_REPORT,
  MAX_REPORT_CHARS,
  REPORT_CATEGORIES,
  canSendReport,
  reportArgs,
  reportFacts,
  sendReport,
  type ReportCategory,
  type ReportDraft,
  type ReportFacts,
  type ReportState,
} from "./report";
import { m } from "./texts";

const CATEGORY_LABEL: Readonly<Record<ReportCategory, HelpKey>> = {
  problem: "reportProblem",
  idea: "reportIdea",
  other: "reportOther",
};

/** What the phone says about itself, in a line the person reads before sending. */
function factsText(facts: ReportFacts): string {
  const system =
    facts.system === "ios"
      ? "iOS"
      : facts.system === "android"
        ? "Android"
        : h("reportSystemOther");
  const own =
    facts.client === "app"
      ? h("reportFactsApp", {}, { version: facts.version ?? "?", system })
      : h("reportFactsBrowser", {}, { system });
  return h("reportFacts", {}, { facts: own });
}

/** Why the desktop did not take it: offline, too old for feedback, or anything else. */
function failureText(error: unknown): string {
  if (error instanceof MobileError) {
    if (error.category === "network") return m("offline");
    if (error.category === "unsupported") return m("unsupported");
  }
  return h("reportFailed");
}

type Shown = ReportState | { readonly kind: "error"; readonly text: string };

/**
 * Feedback from the phone (#2116) inside the sheet: a category, the text and an optional reply
 * address. The paired desktop adds its version and sends it like its own feedback dialog.
 */
export default function Feedback({
  titleId,
  session,
  platform,
  onBack,
}: {
  readonly titleId: string;
  readonly session: Session;
  readonly platform: Platform;
  readonly onBack: () => void;
}) {
  const [draft, setDraft] = useState<ReportDraft>(EMPTY_REPORT);
  const [shown, setShown] = useState<Shown>({ kind: "idle" });
  const [facts, setFacts] = useState<ReportFacts | null>(null);
  // One id per message: sending it again after a failure never delivers it twice.
  const id = useRef(newMessageId());
  const textId = useId();
  const emailId = useId();
  useEffect(() => {
    let live = true;
    void platform.version().then((version) => {
      if (!live) return;
      setFacts(
        reportFacts(platform.kind, version, {
          userAgent: navigator.userAgent,
          touchPoints: navigator.maxTouchPoints,
        }),
      );
    });
    return () => {
      live = false;
    };
  }, [platform]);

  const sending = shown.kind === "sending";
  const done = shown.kind === "sent" || shown.kind === "queued";
  const email = draft.email.trim();
  const emailInvalid = email !== "" && !isValidEmail(email);
  const tooLong = Array.from(draft.text.trim()).length > MAX_REPORT_CHARS;

  const send = () => {
    if (facts === null || !canSendReport(draft) || sending) return;
    setShown({ kind: "sending" });
    sendReport(session, reportArgs(draft, facts, id.current)).then(
      (state) => {
        setShown(state);
        if (state.kind === "sent" || state.kind === "queued") platform.feel("success");
        else if (state.kind === "failed") platform.feel("error");
      },
      (err: unknown) => {
        platform.feel("error");
        setShown({ kind: "error", text: failureText(err) });
      },
    );
  };

  const another = () => {
    id.current = newMessageId();
    setDraft(EMPTY_REPORT);
    setShown({ kind: "idle" });
  };

  return (
    <>
      <div className="m-bar">
        <h2 className="m-subtitle" id={titleId}>
          {m("feedback")}
        </h2>
        <button
          type="button"
          className="m-button m-quiet"
          data-testid="mobile-feedback-back"
          onClick={onBack}
        >
          {m("back")}
        </button>
      </div>
      {done ? (
        <div className="m-card" role="status" data-testid="mobile-feedback-done">
          <p className="m-report-done">
            {/* Non-breaking hyphens keep the reference on one line. */}
            {shown.kind === "sent"
              ? h("reportThanks", {}, { reference: shown.reference.replaceAll("-", "\u2011") })
              : h("reportQueued")}
          </p>
          <button
            type="button"
            className="m-button m-quiet m-start"
            data-testid="mobile-feedback-another"
            onClick={another}
          >
            {h("reportAnother")}
          </button>
        </div>
      ) : (
        <form
          className="m-report"
          data-testid="mobile-feedback"
          onSubmit={(event) => {
            event.preventDefault();
            send();
          }}
        >
          <p className="m-muted">{h("reportLead")}</p>
          <fieldset className="m-options m-report-categories">
            <legend className="m-label">{h("reportCategory")}</legend>
            {REPORT_CATEGORIES.map((category) => (
              <label key={category} className="m-option">
                <input
                  type="radio"
                  name="category"
                  data-testid={`mobile-feedback-${category}`}
                  checked={draft.category === category}
                  onChange={() => {
                    setDraft({ ...draft, category });
                  }}
                />
                <span className="m-option-label">{h(CATEGORY_LABEL[category])}</span>
              </label>
            ))}
          </fieldset>
          <label className="m-label" htmlFor={textId}>
            {h("reportText")}
          </label>
          <textarea
            id={textId}
            data-testid="mobile-feedback-text"
            className="m-input"
            rows={5}
            aria-describedby={`${textId}-hint`}
            value={draft.text}
            onChange={(event) => {
              setDraft({ ...draft, text: event.target.value });
            }}
          />
          <p className="m-muted m-small" id={`${textId}-hint`}>
            {tooLong ? h("reportTooLong", {}, { max: MAX_REPORT_CHARS }) : h("reportShort")}
          </p>
          <label className="m-label" htmlFor={emailId}>
            {h("reportEmail")}
          </label>
          <input
            id={emailId}
            data-testid="mobile-feedback-email"
            className="m-input"
            type="email"
            inputMode="email"
            autoComplete="email"
            aria-invalid={emailInvalid}
            value={draft.email}
            onChange={(event) => {
              setDraft({ ...draft, email: event.target.value });
            }}
          />
          {emailInvalid ? (
            <p className="m-small m-danger-text" role="alert">
              {h("reportEmailInvalid")}
            </p>
          ) : null}
          {facts === null ? null : (
            <p className="m-muted m-small" data-testid="mobile-feedback-facts">
              {factsText(facts)}
            </p>
          )}
          {shown.kind === "failed" || shown.kind === "expired" ? (
            <p className="m-failure" role="alert" data-testid="mobile-feedback-failed">
              {h("reportFailed")}
            </p>
          ) : shown.kind === "error" ? (
            <p className="m-failure" role="alert" data-testid="mobile-feedback-failed">
              {shown.text}
            </p>
          ) : shown.kind === "cooldown" ? (
            <p className="m-failure" role="alert" data-testid="mobile-feedback-cooldown">
              {h("reportCooldown", {}, { seconds: shown.waitSecs })}
            </p>
          ) : null}
          <button
            type="submit"
            className="m-button"
            data-testid="mobile-feedback-send"
            disabled={sending || facts === null || !canSendReport(draft)}
          >
            {sending ? m("sending") : h("reportSend")}
          </button>
        </form>
      )}
    </>
  );
}
