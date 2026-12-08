// "Mit KI klären" (#155): copies a prompt with the question card, the whole issue and the
// expected answer format, for any browser AI. The button keeps its size and swaps its icon for
// a check; a polite live region announces the result.

import { useCallback, useEffect, useRef, useState } from "react";
import { getIssueComments, getSettings, type IssueTarget } from "../../core/api";
import { copyText } from "../../core/share";
import type { QuestionEntry } from "../../core/types";
import { lang, t } from "../../i18n";
import {
  buildAiPrompt,
  issueLanguageText,
  resolveAiLanguage,
  type AiPromptSource,
} from "../../question/aiPrompt";
import type { QuestionBlock } from "../../question/types";
import { Icon } from "../../ui/Icon";
import { Button } from "../../ui/Button";
import { useSingleKeys } from "../../ui/useSingleKeys";

/** How long the check and the "copied" text stay. */
const CONFIRM_MS = 1600;

type Status = "idle" | "busy" | "copied" | "failed";

/** Builds and copies the prompt; `status` drives the button feedback. */
export function useAiPrompt(
  target: IssueTarget,
  entry: QuestionEntry,
  block: QuestionBlock | undefined,
) {
  const [status, setStatus] = useState<Status>("idle");
  const timer = useRef<number | undefined>(undefined);
  const busy = useRef(false);
  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
    },
    [],
  );

  const copy = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    setStatus("busy");
    // The snapshot carries only the latest comments; the prompt wants all of them.
    const [comments, settings] = await Promise.all([
      getIssueComments(target).catch(() => entry.comments),
      getSettings().catch(() => undefined),
    ]);
    const source: AiPromptSource = {
      repo: entry.repo,
      number: entry.number,
      title: entry.title,
      url: entry.url,
      body: entry.body,
      comments,
      block,
      task: block === undefined && entry.blocks.length === 0,
    };
    const language = resolveAiLanguage(settings?.ai, lang, issueLanguageText(source));
    const ok = await copyText(buildAiPrompt(source, language));
    busy.current = false;
    setStatus(ok ? "copied" : "failed");
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      setStatus("idle");
    }, CONFIRM_MS);
  }, [target, entry, block]);

  return { status, copy };
}

export function AiPromptButton({
  status,
  onCopy,
}: {
  readonly status: Status;
  readonly onCopy: () => void;
}) {
  const singleKeys = useSingleKeys();
  let announcement = "";
  if (status === "copied") announcement = t("detail.aiPromptCopied");
  else if (status === "failed") announcement = t("detail.aiPromptFailed");
  return (
    <>
      <Button
        variant="secondary"
        onClick={onCopy}
        busy={status === "busy"}
        title={t(singleKeys ? "detail.aiPromptHint" : "detail.aiPromptHintPlain")}
        aria-keyshortcuts={singleKeys ? "K" : undefined}
        data-status={status}
        data-testid="detail-ai-prompt"
      >
        <Icon name={status === "copied" ? "check" : "copy"} />
        {t("detail.aiPrompt")}
      </Button>
      <span className="visually-hidden" role="status" aria-live="polite">
        {announcement}
      </span>
    </>
  );
}
