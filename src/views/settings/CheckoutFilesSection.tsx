// "Checkout files" in a repository's Workers settings: git-ignored files every worktree gets as a
// private copy, by their paths only. Proposals from the working copy wait for the user's "Add".

import { useEffect, useRef, useState, type SyntheticEvent } from "react";
import {
  repoCheckoutFilesSurvey,
  type CheckoutFile,
  type CheckoutFilesSurvey,
} from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { Input } from "../../ui/Input";
import { fieldDescribedBy } from "../../ui/field";
import {
  MAX_CHECKOUT_FILES,
  addProposals,
  addTyped,
  isMissing,
  openProposals,
  removeAt,
  targetLabel,
  type CheckoutFileProblem,
} from "./checkoutFiles";
import { shortPath } from "./worktreeFiles";

/**
 * The survey for the list as it is stored, read again after each change; `null` while it loads
 * or when the call fails.
 */
export function useCheckoutSurvey(
  account: string,
  repo: string,
  files: readonly CheckoutFile[],
): CheckoutFilesSurvey | null {
  const [found, setFound] = useState<{
    readonly key: string;
    readonly survey: CheckoutFilesSurvey | null;
  } | null>(null);
  const key = `${account}\u0000${repo}\u0000${files.map((f) => `${f.source}\u0001${f.target}`).join("\n")}`;
  useEffect(() => {
    let live = true;
    repoCheckoutFilesSurvey(account, repo).then(
      (survey) => {
        if (live) setFound({ key, survey });
      },
      () => {
        if (live) setFound({ key, survey: null });
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, key]);
  return found?.key === key ? found.survey : null;
}

/** The message for a typed entry that cannot be added. */
function problemText(problem: CheckoutFileProblem): string {
  switch (problem.kind) {
    case "source":
      return t("repoDetail.checkoutFilesErrorSource", { path: shortPath(problem.path) });
    case "parent":
      return t("repoDetail.checkoutFilesErrorParent", { path: shortPath(problem.path) });
    case "target":
      return t("repoDetail.checkoutFilesErrorTarget", { path: shortPath(problem.path) });
    case "twice":
      return t("repoDetail.checkoutFilesErrorTwice", { path: shortPath(problem.path) });
    case "many":
      return t("repoDetail.checkoutFilesErrorMany", { max: MAX_CHECKOUT_FILES });
  }
}

/** One `source → target` pair; the arrow follows the reading direction. */
function Paths({ file }: { readonly file: CheckoutFile }) {
  const root = file.target.trim() === "" || file.target.trim() === ".";
  return (
    <span className="checkout-files__paths">
      <code className="checkout-files__path" dir="ltr">
        {file.source}
      </code>
      <span className="checkout-files__arrow">
        <Icon name="arrowForward" />
        <span className="visually-hidden">{t("repoDetail.checkoutFilesTo")}</span>
      </span>
      {root ? (
        <span className="checkout-files__root">{t("repoDetail.checkoutFilesRoot")}</span>
      ) : (
        <code className="checkout-files__path" dir="ltr">
          {targetLabel(file.target, "")}
        </code>
      )}
    </span>
  );
}

/**
 * The section itself: the configured list with "Remove", the warning for a source missing on this
 * computer, the working copy's proposals with "Add" and "Add all", and a form to add one by path.
 * `onChange` gets the whole list to store.
 */
export function CheckoutFilesSection({
  testId,
  files,
  survey,
  onChange,
  focus = false,
}: {
  readonly testId: string;
  /** Scrolls the section into view and focuses its heading when it shows (a deep link). */
  readonly focus?: boolean;
  readonly files: readonly CheckoutFile[];
  readonly survey: CheckoutFilesSurvey | null;
  readonly onChange: (files: CheckoutFile[]) => void;
}) {
  const [source, setSource] = useState("");
  const [target, setTarget] = useState("");
  const [error, setError] = useState<string | null>(null);
  const id = `${testId}-checkout`;
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    if (!focus) return;
    heading.current?.scrollIntoView({ block: "start" });
    heading.current?.focus({ preventScroll: true });
  }, [focus]);
  const missing = survey?.missing ?? [];
  const proposals = survey === null ? [] : openProposals(files, survey.proposals);
  const submit = (event: SyntheticEvent) => {
    event.preventDefault();
    const added = addTyped(files, source, target);
    if ("problem" in added) {
      setError(problemText(added.problem));
      return;
    }
    setError(null);
    setSource("");
    setTarget("");
    onChange(added.files);
  };
  return (
    <section
      className="wizard-field checkout-files"
      aria-labelledby={`${id}-label`}
      data-testid={id}
    >
      <h3
        className="wizard-label checkout-files__title"
        id={`${id}-label`}
        ref={heading}
        tabIndex={-1}
      >
        {t("repoDetail.checkoutFilesLabel")}
      </h3>
      <span className="wizard-hint" id={`${id}-hint`}>
        {t("repoDetail.checkoutFilesHint")}
      </span>
      {files.length === 0 ? (
        <p className="wizard-hint checkout-files__none" data-testid={`${id}-none`}>
          {t("repoDetail.checkoutFilesNone")}
        </p>
      ) : (
        <ul className="checkout-files__list" data-testid={`${id}-list`}>
          {files.map((file, index) => (
            <li
              className="checkout-files__item"
              key={`${file.source}\u0000${file.target}`}
              data-testid={`${id}-item`}
            >
              <div className="checkout-files__text">
                <Paths file={file} />
                {isMissing(file, missing) && (
                  <span
                    className="wizard-hint wizard-hint--problem checkout-files__note"
                    data-testid={`${id}-missing`}
                  >
                    {t("repoDetail.checkoutFilesMissing")}
                  </span>
                )}
              </div>
              <Button
                variant="secondary"
                aria-label={t("repoDetail.checkoutFilesRemoveFor", { path: file.source })}
                onClick={() => {
                  onChange(removeAt(files, index));
                }}
                data-testid={`${id}-remove`}
              >
                {t("repoDetail.checkoutFilesRemove")}
              </Button>
            </li>
          ))}
        </ul>
      )}
      {survey?.copy === false && (
        <p className="wizard-hint" data-testid={`${id}-no-copy`}>
          {t("repoDetail.checkoutFilesNoCopy")}
        </p>
      )}
      {proposals.length > 0 && (
        <div className="checkout-files__proposals" role="status" data-testid={`${id}-proposals`}>
          <span className="wizard-hint">{t("repoDetail.checkoutFilesProposals")}</span>
          <ul className="checkout-files__list">
            {proposals.map((proposal) => (
              <li
                className="checkout-files__item"
                key={`${proposal.source}\u0000${proposal.target}`}
                data-testid={`${id}-proposal`}
              >
                <div className="checkout-files__text">
                  <Paths file={proposal} />
                  {proposal.link && (
                    <span className="wizard-hint checkout-files__note" data-testid={`${id}-link`}>
                      {t("repoDetail.checkoutFilesLink")}
                    </span>
                  )}
                </div>
                <Button
                  variant="secondary"
                  aria-label={t("repoDetail.checkoutFilesAddFor", { path: proposal.source })}
                  onClick={() => {
                    onChange(addProposals(files, [proposal]));
                  }}
                  data-testid={`${id}-proposal-add`}
                >
                  {t("repoDetail.checkoutFilesAdd")}
                </Button>
              </li>
            ))}
          </ul>
          {proposals.length > 1 && (
            <div className="wizard-actions wizard-actions--start">
              <Button
                variant="secondary"
                onClick={() => {
                  onChange(addProposals(files, proposals));
                }}
                data-testid={`${id}-add-all`}
              >
                {t("repoDetail.checkoutFilesAddAll")}
              </Button>
            </div>
          )}
        </div>
      )}
      <form className="checkout-files__form" onSubmit={submit} data-testid={`${id}-form`}>
        <label className="checkout-files__field">
          <span className="wizard-hint">{t("repoDetail.checkoutFilesSource")}</span>
          <Input
            mono
            type="text"
            dir="ltr"
            autoComplete="off"
            autoCapitalize="off"
            spellCheck={false}
            value={source}
            placeholder={t("repoDetail.checkoutFilesSourcePlaceholder")}
            aria-invalid={error === null ? undefined : true}
            aria-describedby={fieldDescribedBy(
              `${id}-hint`,
              error === null ? undefined : `${id}-error`,
            )}
            onChange={(e) => {
              setSource(e.target.value);
              setError(null);
            }}
            data-testid={`${id}-source`}
          />
        </label>
        <label className="checkout-files__field">
          <span className="wizard-hint">{t("repoDetail.checkoutFilesTarget")}</span>
          <Input
            mono
            type="text"
            autoComplete="off"
            autoCapitalize="off"
            spellCheck={false}
            value={target}
            placeholder={t("repoDetail.checkoutFilesTargetPlaceholder")}
            onChange={(e) => {
              setTarget(e.target.value);
              setError(null);
            }}
            data-testid={`${id}-target`}
          />
        </label>
        <Button
          variant="secondary"
          type="submit"
          className="checkout-files__submit"
          data-testid={`${id}-add`}
        >
          {t("repoDetail.checkoutFilesAdd")}
        </Button>
      </form>
      {error !== null && (
        <span
          className="wizard-hint wizard-hint--problem list-field__message"
          id={`${id}-error`}
          role="alert"
          data-testid={`${id}-error`}
        >
          {error}
        </span>
      )}
    </section>
  );
}
