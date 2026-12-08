// What a setup will do to the labels of the picked repos (#591), read before anything is written:
// per repo the labels used as they are, the legacy names renamed (#567) and the labels created.
// Used by the onboarding's setup step and by "Adopt several repositories" (#590).

import { useEffect, useRef, useState, type ReactNode } from "react";
import { activationPreview } from "../../core/api";
import { t } from "../../i18n";
import { Button } from "../../ui/Button";
import {
  dropFailed,
  eachLimited,
  summarize,
  toRead,
  totals,
  unchanged,
  type LabelSummary,
  type PreviewCache,
} from "./labelSummary";

/** Previews read at the same time; the label list is one cheap read per repo. */
const PARALLEL = 4;

export interface PreviewTarget {
  readonly account: string;
  readonly repo: string;
}

const keyOf = (target: PreviewTarget) => `${target.account}\n${target.repo}`;

export function LabelPreview({
  targets,
  testId,
}: {
  readonly targets: readonly PreviewTarget[];
  readonly testId: string;
}) {
  const [cache, setCache] = useState<PreviewCache>({});
  const reading = useRef(new Set<string>());
  const keys = targets.map(keyOf);
  const wanted = keys.join("\0");

  useEffect(() => {
    const missing = toRead(wanted === "" ? [] : wanted.split("\0"), cache, reading.current);
    if (missing.length === 0) return;
    for (const key of missing) reading.current.add(key);
    void eachLimited(missing, PARALLEL, async (key) => {
      const [account = "", repo = ""] = key.split("\n");
      let value: LabelSummary | "failed";
      try {
        value = summarize(await activationPreview(account, repo));
      } catch {
        value = "failed";
      }
      reading.current.delete(key);
      setCache((c) => ({ ...c, [key]: value }));
    });
  }, [wanted, cache]);

  if (targets.length === 0) return null;
  const read = keys.filter((k) => cache[k] !== undefined);
  const summaries = keys.flatMap((k) => {
    const v = cache[k];
    return v === undefined || v === "failed" ? [] : [v];
  });
  const failed = keys.filter((k) => cache[k] === "failed").length;
  const sum = totals(summaries);
  return (
    <section className="label-preview" aria-labelledby={`${testId}-title`} data-testid={testId}>
      <p className="wizard-label" id={`${testId}-title`}>
        {t("setup.previewTitle")}
      </p>
      <p className="settings-switch__hint">{t("setup.previewHint")}</p>
      {read.length < keys.length ? (
        <p className="settings-switch__hint" role="status" data-testid={`${testId}-reading`}>
          {t("setup.previewReading", { done: read.length, total: keys.length })}
        </p>
      ) : (
        <p className="label-preview__totals" role="status" data-testid={`${testId}-totals`}>
          {t("setup.previewTotals", { keep: sum.keep, rename: sum.rename, create: sum.create })}
        </p>
      )}
      {sum.both > 0 && (
        <p className="settings-switch__hint" data-testid={`${testId}-both-hint`}>
          {t("setup.previewBothHint")}
        </p>
      )}
      {failed > 0 && (
        <div className="label-preview__failed" data-testid={`${testId}-failed`}>
          <p className="settings-switch__hint">{t("setup.previewFailedHint")}</p>
          <Button
            variant="secondary"
            onClick={() => {
              setCache(dropFailed);
            }}
            data-testid={`${testId}-retry`}
          >
            {t("setup.retry")}
          </Button>
        </div>
      )}
      <ul className="label-preview__repos">
        {targets.map((target) => {
          const key = keyOf(target);
          const id = `${testId}-${target.account}-${target.repo}`.replace(/[^\w-]/g, "-");
          return <RepoPreview key={key} repo={target.repo} summary={cache[key]} testId={id} />;
        })}
      </ul>
    </section>
  );
}

function RepoPreview({
  repo,
  summary,
  testId,
}: {
  readonly repo: string;
  readonly summary: LabelSummary | "failed" | undefined;
  readonly testId: string;
}) {
  const note =
    summary === undefined
      ? t("setup.previewRepoReading")
      : summary === "failed"
        ? t("setup.previewRepoFailed")
        : unchanged(summary)
          ? t("setup.previewRepoNone")
          : t("setup.previewRepoNote", {
              rename: summary.rename.length,
              create: summary.create.length,
            });
  const head = (
    <>
      <code className="label-preview__repo" dir="ltr" title={repo}>
        {repo}
      </code>
      <span className="settings-switch__hint">{note}</span>
    </>
  );
  if (summary === undefined || summary === "failed") {
    return (
      <li className="label-preview__row" data-testid={testId} data-state={summary ?? "reading"}>
        <span className="label-preview__head">{head}</span>
      </li>
    );
  }
  return (
    <li className="label-preview__row" data-testid={testId} data-state="read">
      <details>
        <summary className="label-preview__summary" data-testid={`${testId}-toggle`}>
          <span className="label-preview__head">{head}</span>
        </summary>
        <Group title={t("setup.groupRename")} testId={`${testId}-rename`}>
          {summary.rename.map((r) => (
            <li key={r.existing}>
              <span dir="ltr">
                <code>{r.existing}</code> → <code>{r.catalog}</code>
              </span>
            </li>
          ))}
        </Group>
        <Group title={t("setup.groupCreate")} testId={`${testId}-create`}>
          {summary.create.map((name) => (
            <li key={name}>
              <code dir="ltr">{name}</code>
            </li>
          ))}
        </Group>
        <Group title={t("setup.groupBoth")} testId={`${testId}-both`}>
          {summary.both.map((r) => (
            <li key={r.existing}>
              <span dir="ltr">
                <code>{r.existing}</code> + <code>{r.catalog}</code>
              </span>
            </li>
          ))}
        </Group>
        <Group title={t("setup.groupKeep")} testId={`${testId}-keep`}>
          {summary.keep.map((name) => (
            <li key={name}>
              <code dir="ltr">{name}</code>
            </li>
          ))}
        </Group>
      </details>
    </li>
  );
}

function Group({
  title,
  testId,
  children,
}: {
  readonly title: string;
  readonly testId: string;
  readonly children: readonly ReactNode[];
}) {
  if (children.length === 0) return null;
  return (
    <div className="label-preview__group" data-testid={testId}>
      <p className="label-preview__group-title">{title}</p>
      <ul className="label-preview__labels">{children}</ul>
    </div>
  );
}
