// "Release zuordnen …" from wherever an issue shows (#1439): the queue, the steering of a
// worker, "Fragen an mich", a repo's issue list and the sidebar's issue lines. One provider holds
// the release choice of the board (`ReleaseChoiceDialog`) for the whole shell and reads the
// releases from the shared read model; after a change the toast says where the issue went and
// the read model is polled again.

import { createContext, use, useState, type ReactNode } from "react";
import type { IssueModel, RepoModel } from "../../core/types";
import { t } from "../../i18n";
import { announceRepoNote, retryRepoPoll } from "../../state/repoWork";
import { Icon } from "../../ui/Icon";
import { useWorkspace } from "../sidebar/workspace";
import { ReleaseChoiceDialog } from "./ReleaseDialogs";
import { fixedReason } from "./releaseEdit";
import { memberRelease } from "./releaseMembers";
import "./ReleaseAssign.css";

/** An issue the release choice can open for. */
export interface AssignRef {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
}

/**
 * The issue of a worker by its key (`account/owner/name#n`, `workerKey`) and repo; `null` when the
 * key does not end in them.
 */
export function workerRef(key: string, repo: string, number: number): AssignRef | null {
  const tail = `/${repo}#${String(number)}`;
  if (!key.endsWith(tail) || key.length === tail.length) return null;
  return { account: key.slice(0, key.length - tail.length), repo, number };
}

/** What a place may offer for an issue: nothing, a fixed release (p0) or the choice. */
export type AssignOffer = "none" | "fixed" | "choose";

export interface ReleaseAssign {
  readonly offer: (ref: AssignRef) => AssignOffer;
  /** The issue is a member of a release (#1530): the choice reads "Release ändern …". */
  readonly member: (ref: AssignRef) => boolean;
  readonly open: (ref: AssignRef) => void;
}

const NONE: ReleaseAssign = {
  offer: () => "none",
  member: () => false,
  open: () => undefined,
};

/** The release choice for the shell; tests provide their own value. */
export const ReleaseAssignContext = createContext<ReleaseAssign>(NONE);

/** The issue and its repo in the read model, when planning is on for the repo. */
function assignable(
  repos: readonly RepoModel[],
  ref: AssignRef,
): { readonly repo: RepoModel; readonly issue: IssueModel } | null {
  const repo = repos.find((r) => r.account_id === ref.account && r.full_name === ref.repo);
  if (repo === undefined || repo.release?.enabled === false) return null;
  const issue = repo.issues.find((i) => i.number === ref.number);
  return issue === undefined ? null : { repo, issue };
}

/** What the place offers for `ref` in `repos` (see [`AssignOffer`]). */
export function assignOffer(repos: readonly RepoModel[], ref: AssignRef): AssignOffer {
  const found = assignable(repos, ref);
  if (found === null) return "none";
  return fixedReason(found.issue.release) ? "fixed" : "choose";
}

export function ReleaseAssignProvider({ children }: { readonly children: ReactNode }) {
  const { readModel } = useWorkspace();
  const [target, setTarget] = useState<AssignRef | null>(null);
  const value: ReleaseAssign = {
    offer: (ref) => assignOffer(readModel, ref),
    member: (ref) => {
      const found = assignable(readModel, ref);
      return found !== null && memberRelease(found.repo, found.issue) !== undefined;
    },
    open: (ref) => {
      if (assignOffer(readModel, ref) === "choose") setTarget(ref);
    },
  };
  const found = target === null ? null : assignable(readModel, target);
  return (
    <ReleaseAssignContext value={value}>
      {children}
      {target !== null && found !== null && (
        <ReleaseChoiceDialog
          target={{
            key: `${target.account}/${target.repo}`,
            accountId: target.account,
            fullName: target.repo,
            number: target.number,
            item: `${target.repo} #${String(target.number)}`,
            title: found.issue.release_title,
            inNext: found.issue.release !== undefined,
            dependency: found.issue.release === "dependency",
          }}
          releases={found.repo.release?.releases ?? []}
          nextItems={found.repo.release?.items ?? []}
          onDone={({ option, changed }) => {
            const item = `${target.repo} #${String(target.number)}`;
            setTarget(null);
            if (!changed) return;
            announceRepoNote(
              option.key === "none"
                ? t("releasePlan.removed", { item })
                : option.title === null
                  ? t("releasePlan.boardAdded", { item })
                  : t("releasePlan.moved", { item, title: option.title }),
            );
            void retryRepoPoll();
          }}
          onClose={() => {
            setTarget(null);
          }}
        />
      )}
    </ReleaseAssignContext>
  );
}

export function useReleaseAssign(): ReleaseAssign {
  return use(ReleaseAssignContext);
}

/**
 * The flag button "Release zuordnen …" for one issue; nothing where planning is off or the issue
 * is not in the read model. A p0 issue shows the flag without a choice, like the board's toggle.
 */
export function ReleaseAssignButton({
  target,
  testId,
  always = false,
  tabbable = true,
  className = "",
}: {
  readonly target: AssignRef;
  readonly testId: string;
  /** Shown at all times; otherwise on hover or focus of its row (`.priority-host`). */
  readonly always?: boolean;
  /**
   * In the tab order; `false` inside a grid with one tab stop (the worker tiles), whose keyboard
   * way to the choice is the enlarged tile's steering.
   */
  readonly tabbable?: boolean;
  /** Extra class for the place's layout. */
  readonly className?: string;
}) {
  const assign = useReleaseAssign();
  const offer = assign.offer(target);
  if (offer === "none") return null;
  const item = `${target.repo} #${String(target.number)}`;
  const fixed = offer === "fixed";
  const member = !fixed && assign.member(target);
  const text = fixed
    ? t("releasePick.assignFixed")
    : member
      ? t("releaseMembers.change")
      : t("releasePick.assign");
  return (
    <button
      type="button"
      className={["release-assign", always ? "release-assign--always" : "", className]
        .filter((c) => c !== "")
        .join(" ")}
      tabIndex={tabbable ? undefined : -1}
      aria-haspopup={fixed ? undefined : "dialog"}
      aria-disabled={fixed || undefined}
      aria-label={
        fixed
          ? `${item}: ${text}`
          : member
            ? t("releaseMembers.changeFor", { item })
            : t("releasePick.assignItem", { item })
      }
      title={text}
      data-fixed={fixed || undefined}
      data-testid={testId}
      onClick={(event) => {
        event.stopPropagation();
        if (!fixed) assign.open(target);
      }}
    >
      <Icon name="flag" />
    </button>
  );
}
