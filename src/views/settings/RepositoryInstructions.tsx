import { useEffect, useState } from "react";
import ar from "../../../crates/core/src/repository_instructions/ar.md?raw";
import de from "../../../crates/core/src/repository_instructions/de.md?raw";
import en from "../../../crates/core/src/repository_instructions/en.md?raw";
import es from "../../../crates/core/src/repository_instructions/es.md?raw";
import hi from "../../../crates/core/src/repository_instructions/hi.md?raw";
import zhHans from "../../../crates/core/src/repository_instructions/zh-Hans.md?raw";
import {
  repositoryInstructions,
  type RepositoryInstructionsData,
  type RepositoryInstructionSource,
} from "../../core/api";
import { t, useLanguage, type Lang } from "../../i18n";
import { ErrorBar } from "../../ui/ErrorBar";
import { Markdown } from "../detail/MarkdownText";
import { AdvancedSection } from "./AdvancedSection";
import "./RepositoryInstructions.css";

const defaults: Readonly<Record<Lang, string>> = { ar, de, en, es, hi, "zh-Hans": zhHans };
const ID = "repo-settings-instructions";

export function RepositoryInstructionsText({
  sources,
}: {
  readonly sources: readonly RepositoryInstructionSource[];
}) {
  const language = useLanguage();
  return (
    <>
      <p className="settings-switch__hint">{t("houseRules.instructionsPrecedence")}</p>
      <Markdown text={defaults[language]} withoutQuestions={false} testId={`${ID}-defaults`} />
      {sources.map(({ path, text, local }) => (
        <details key={path} className="repository-instructions__source">
          <summary data-testid={`${ID}-source-${path}`}>
            <bdi dir="ltr">{path}</bdi>
            {local && <> · {t("houseRules.instructionsLocal")}</>}
          </summary>
          <pre dir="auto">{text}</pre>
        </details>
      ))}
    </>
  );
}

function RepositoryInstructionsBody({
  account,
  repo,
}: {
  readonly account: string;
  readonly repo: string;
}) {
  const [instructions, setInstructions] = useState<RepositoryInstructionsData | null>(null);
  const [failed, setFailed] = useState(false);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let live = true;
    repositoryInstructions(account, repo).then(
      (next) => {
        if (live) setInstructions(next);
      },
      () => {
        if (live) setFailed(true);
      },
    );
    return () => {
      live = false;
    };
  }, [account, repo, round]);

  const unreadable = instructions?.unreadable_local ?? [];
  return (
    <>
      <RepositoryInstructionsText sources={instructions?.sources ?? []} />
      {failed || unreadable.length > 0 ? (
        <ErrorBar
          message={
            failed
              ? t("houseRules.instructionsFailed")
              : t("houseRules.instructionsLocalFailed", { files: unreadable.join(", ") })
          }
          actionLabel={t("houseRules.retry")}
          onAction={() => {
            setFailed(false);
            setInstructions((current) => current && { ...current, unreadable_local: [] });
            setRound((value) => value + 1);
          }}
          testId={`${ID}-error`}
        />
      ) : instructions === null ? (
        <p className="settings-switch__hint" role="status">
          {t("houseRules.instructionsLoading")}
        </p>
      ) : null}
    </>
  );
}

export function RepositoryInstructions({
  account,
  repo,
  revision,
}: {
  readonly account: string;
  readonly repo: string;
  readonly revision: number;
}) {
  const [open, setOpen] = useState(false);
  return (
    <AdvancedSection
      label={t("houseRules.instructions")}
      testId={ID}
      open={open}
      onToggle={setOpen}
    >
      {open && (
        <RepositoryInstructionsBody
          key={JSON.stringify([account, repo, revision])}
          account={account}
          repo={repo}
        />
      )}
    </AdvancedSection>
  );
}
