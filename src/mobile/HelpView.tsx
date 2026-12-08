import { helpSections, h, type HelpEnv } from "./help";
import { m } from "./texts";

/**
 * The help (#2116) inside the sheet: what the app does, the terms, the gestures, pairing and
 * notifications. A separate chunk with its texts, loaded only when opened.
 */
export default function Help({
  titleId,
  env,
  onBack,
}: {
  /** The sheet's label: the dialog is named by this view's heading. */
  readonly titleId: string;
  readonly env: HelpEnv;
  readonly onBack: () => void;
}) {
  return (
    <>
      <div className="m-bar">
        <h2 className="m-subtitle" id={titleId}>
          {h("title")}
        </h2>
        <button
          type="button"
          className="m-button m-quiet"
          data-testid="mobile-help-back"
          onClick={onBack}
        >
          {m("back")}
        </button>
      </div>
      <div className="m-help" data-testid="mobile-help">
        {helpSections(env).map((section) => (
          <section
            key={section.id}
            className="m-help-section"
            aria-labelledby={`${titleId}-${section.id}`}
            data-testid={`mobile-help-${section.id}`}
          >
            <h3 className="m-help-heading" id={`${titleId}-${section.id}`}>
              {section.title}
            </h3>
            {section.lines.map((line) =>
              line.kind === "term" ? (
                <p key={line.text} className="m-help-text">
                  <strong className="m-help-term">{line.term}</strong> {line.text}
                </p>
              ) : (
                <p key={line.text} className="m-help-text">
                  {line.text}
                </p>
              ),
            )}
          </section>
        ))}
      </div>
    </>
  );
}
