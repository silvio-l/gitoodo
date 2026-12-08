// Which kind of work a session or a queued issue is: a worker on the issue (the unmarked default),
// the resolver's attempt on a stuck issue, or triage's short assessment of a new one. The two
// kinds of the orchestrator's own work carry the violet of its stations on the landing page, an
// icon of their own and their name, so they stay apart without colour.

import { t, type MessageKey } from "../i18n";
import { Icon } from "./Icon";
import "./WorkKindMark.css";

/** The kind of work a session or queue entry stands for. */
export type WorkKind = "worker" | "resolver" | "triage";

const LABEL: Readonly<Record<Exclude<WorkKind, "worker">, MessageKey>> = {
  resolver: "workers.kindResolver",
  triage: "workers.kindTriage",
};

/** The kind's name for text alternatives; `null` for a worker, which goes unnamed. */
export function workKindName(kind: WorkKind): string | null {
  return kind === "worker" ? null : t(LABEL[kind]);
}

/**
 * The marker of a non-worker kind, nothing for a worker. Decorative where the row's accessible
 * name already says the kind (`decorative`); `title` explains what it means on hover.
 */
export function WorkKindMark({
  kind,
  title,
  decorative = false,
  testId,
}: {
  readonly kind: WorkKind;
  readonly title?: string | undefined;
  readonly decorative?: boolean;
  readonly testId?: string | undefined;
}) {
  if (kind === "worker") return null;
  return (
    <span
      className={`work-kind work-kind--${kind}`}
      title={title}
      aria-hidden={decorative ? "true" : undefined}
      data-kind={kind}
      data-testid={testId}
    >
      <Icon name={kind} />
      <span className="work-kind__label">{t(LABEL[kind])}</span>
    </span>
  );
}
