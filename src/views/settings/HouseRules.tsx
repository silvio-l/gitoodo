// House rules for looking after pull requests (#2137), in the repository settings (section
// "Merging") and, once the repository is active, in the setup assistant. Gitoodo reads them only
// from the default branch, so the text here is a proposal: "Propose as pull request" opens a pull
// request with `.gitoodo/pr-care.md`, and the rules count once it is merged. The preview beside
// the text shows what Gitoodo reads from it while it is edited; without rules on the default
// branch the text starts as Gitoodo's suggestion from the reported checks.

import { useEffect, useState } from "react";
import {
  houseRules,
  houseRulesPreview,
  openUrl,
  proposeHouseRules,
  type HouseRules,
  type HouseRulesProposal,
  type HouseRulesView,
} from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Chip } from "../../ui/Chip";
import { ErrorBar } from "../../ui/ErrorBar";
import { errorText } from "../detail/errors";
import "./HouseRules.css";

type Loaded =
  | { readonly state: "loading" }
  | { readonly state: "failed" }
  | { readonly state: "ready"; readonly view: HouseRulesView };

/** How long typing pauses before the preview reads the text again. */
const PREVIEW_DELAY_MS = 300;

/** The text the editor starts with: the rules on the default branch, else the suggestion. */
export function startText(view: HouseRulesView): string {
  return view.found?.text ?? view.suggestion;
}

/** Whether `text` proposes anything new: not empty and not the rules already in force. */
export function canPropose(view: HouseRulesView, text: string): boolean {
  if (text.trim() === "") return false;
  return text.trim() !== view.found?.text.trim();
}

export function HouseRulesPanel({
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
  const [text, setText] = useState("");
  const [preview, setPreview] = useState<HouseRules | null>(null);
  const [busy, setBusy] = useState(false);
  const [proposed, setProposed] = useState<HouseRulesProposal | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    houseRules(account, repo).then(
      (view) => {
        if (!live) return;
        setLoaded({ state: "ready", view });
        setText(startText(view));
        setPreview(view.rules);
      },
      () => {
        if (live) setLoaded({ state: "failed" });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, round]);

  useEffect(() => {
    if (loaded.state !== "ready") return;
    let live = true;
    const timer = setTimeout(() => {
      houseRulesPreview(text).then(
        (rules) => {
          if (live) setPreview(rules);
        },
        () => {
          // The preview stays as it was; the text is still proposed as typed.
        },
      );
    }, PREVIEW_DELAY_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [text, loaded.state]);

  if (loaded.state === "loading") {
    return (
      <p className="settings-switch__hint" role="status" data-testid={`${testId}-loading`}>
        {t("houseRules.loading")}
      </p>
    );
  }
  if (loaded.state === "failed") {
    return (
      <ErrorBar
        message={t("houseRules.loadFailed")}
        actionLabel={t("houseRules.retry")}
        onAction={() => {
          setLoaded({ state: "loading" });
          setRound((n) => n + 1);
        }}
        testId={`${testId}-load-error`}
      />
    );
  }
  const view = loaded.view;
  const branch = view.found?.branch ?? view.branch;
  const propose = () => {
    setBusy(true);
    setError(null);
    proposeHouseRules(account, repo, text).then(
      (pull) => {
        setBusy(false);
        setProposed(pull);
      },
      (err: unknown) => {
        setBusy(false);
        setError(errorText(err));
      },
    );
  };
  const inputId = `${testId}-input`;
  return (
    <div className="repo-options house-rules" data-testid={testId}>
      <div className="settings-labels wizard-field">
        <div className="house-rules__head">
          <label className="wizard-label" htmlFor={inputId}>
            {t("houseRules.label")}
          </label>
          <Chip tone={view.found === null ? "outline" : "selected"} data-testid={`${testId}-state`}>
            {view.found === null ? t("houseRules.stateNone") : t("houseRules.stateActive")}
          </Chip>
        </div>
        <p className="wizard-hint" id={`${testId}-hint`}>
          {view.found === null
            ? t("houseRules.hintNone", { branch: branch === "" ? "–" : branch })
            : t("houseRules.hintActive", { path: view.found.path, branch })}
        </p>
        <div className="house-rules__body">
          <div className="house-rules__editor">
            <textarea
              id={inputId}
              className="input input--mono house-rules__text"
              rows={14}
              spellCheck={false}
              value={text}
              aria-describedby={`${testId}-hint`}
              onChange={(event) => {
                setText(event.target.value);
                setProposed(null);
              }}
              data-testid={inputId}
            />
          </div>
          {preview !== null && <Preview rules={preview} testId={`${testId}-preview`} />}
        </div>
        <div className="wizard-actions wizard-actions--start house-rules__actions">
          <Button
            variant="primary"
            busy={busy}
            disabled={!canPropose(view, text) || busy}
            onClick={propose}
            data-testid={`${testId}-propose`}
          >
            {busy ? t("houseRules.proposing") : t("houseRules.propose")}
          </Button>
          {text !== view.suggestion && (
            <Button
              variant="secondary"
              onClick={() => {
                setText(view.suggestion);
                setProposed(null);
              }}
              data-testid={`${testId}-suggest`}
            >
              {t("houseRules.useSuggestion")}
            </Button>
          )}
        </div>
        <p className="wizard-hint">{t("houseRules.proposeHint", { branch })}</p>
        {proposed !== null && (
          <p className="house-rules__done" role="status" data-testid={`${testId}-proposed`}>
            {t("houseRules.proposed", { number: String(proposed.number) })}{" "}
            {proposed.url !== "" && (
              <button
                type="button"
                className="house-rules__link"
                onClick={() => {
                  void openUrl(proposed.url);
                }}
                data-testid={`${testId}-open`}
              >
                {t("houseRules.openPull")}
              </button>
            )}
          </p>
        )}
        {error !== null && (
          <ErrorBar
            message={error}
            actionLabel={t("houseRules.retry")}
            onAction={propose}
            testId={`${testId}-error`}
          />
        )}
      </div>
    </div>
  );
}

/** What Gitoodo reads from the text, one row per rule. */
function Preview({ rules, testId }: { readonly rules: HouseRules; readonly testId: string }) {
  const names = (list: readonly string[], none: string) =>
    list.length === 0 ? (
      <span className="house-rules__none">{none}</span>
    ) : (
      <span className="house-rules__chips">
        {list.map((name) => (
          <Chip key={name} tone="neutral" className="house-rules__chip">
            {name}
          </Chip>
        ))}
      </span>
    );
  return (
    <section
      className="house-rules__preview"
      aria-label={t("houseRules.preview")}
      data-testid={testId}
    >
      <h4 className="house-rules__preview-title">{t("houseRules.preview")}</h4>
      <dl className="house-rules__list">
        <dt>{t("houseRules.counted")}</dt>
        <dd data-testid={`${testId}-counted`}>
          {names(rules.counted, t("houseRules.countedNone"))}
        </dd>
        <dt>{t("houseRules.flaky")}</dt>
        <dd data-testid={`${testId}-flaky`}>{names(rules.flaky, t("houseRules.flakyNone"))}</dd>
        <dt>{t("houseRules.generated")}</dt>
        <dd data-testid={`${testId}-generated`}>
          {rules.generated.length === 0 ? (
            <span className="house-rules__none">{t("houseRules.generatedNone")}</span>
          ) : (
            <ul className="house-rules__generated">
              {rules.generated.map((g) => (
                <li key={g.path}>
                  <code>{g.path}</code>
                  {g.command !== "" && (
                    <>
                      {" "}
                      <span aria-hidden="true">→</span>{" "}
                      <span className="visually-hidden">{t("houseRules.madeBy")}</span>
                      <code>{g.command}</code>
                    </>
                  )}
                </li>
              ))}
            </ul>
          )}
        </dd>
        <dt>{t("houseRules.comments")}</dt>
        <dd data-testid={`${testId}-comments`}>
          {rules.comments === "handle"
            ? t("houseRules.commentsHandle")
            : t("houseRules.commentsAuthor")}
        </dd>
        <dt>{t("houseRules.baseUpdate")}</dt>
        <dd data-testid={`${testId}-base`}>
          {rules.base_update === "always"
            ? t("houseRules.baseAlways")
            : rules.base_update === "never"
              ? t("houseRules.baseNever")
              : t("houseRules.baseOnConflict")}
        </dd>
        <dt>{t("houseRules.notes")}</dt>
        <dd>{rules.notes === "" ? t("houseRules.notesNone") : t("houseRules.notesSome")}</dd>
      </dl>
      {rules.problems.map((value) => (
        <p
          key={value}
          className="house-rules__problem"
          role="note"
          data-testid={`${testId}-problem`}
        >
          {t("houseRules.problem", { value })}
        </p>
      ))}
    </section>
  );
}
