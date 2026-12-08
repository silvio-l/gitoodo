// The release chip of an issue (#1530): the version of the release the issue is a member of, by
// its forge milestone, on every issue row and in the issue's sheet. A click opens the release on
// the release page. Issues a release only pulls in, and issues outside every release, get none.

import type { PlannedRelease } from "../../core/types";
import { t } from "../../i18n";
import { useRouter } from "../../state/router";
import { Icon } from "../../ui/Icon";
import { useWorkspace } from "../sidebar/workspace";
import { memberRelease } from "./releaseMembers";
import { storeReveal } from "./releaseReveal";
import "./ReleaseMemberChip.css";

/** The open release of `title` among `releases`; `undefined` when none is named so. */
function releaseNamed(
  releases: readonly PlannedRelease[] | undefined,
  title: string | undefined,
): PlannedRelease | undefined {
  return title === undefined ? undefined : releases?.find((r) => r.title === title);
}

export function ReleaseMemberChip({
  account,
  repo,
  number,
  title,
  testId,
  onGo,
}: {
  readonly account: string;
  readonly repo: string;
  readonly number: number;
  /**
   * The release to show, where the place knows better than the read model (a change waiting for
   * the next poll); otherwise the issue's milestone decides. `null`: none.
   */
  readonly title?: string | null | undefined;
  readonly testId: string;
  /** Runs before the page switches, e.g. to close the sheet the chip sits in. */
  readonly onGo?: (() => void) | undefined;
}) {
  const { readModel } = useWorkspace();
  const { showBoard } = useRouter();
  const model = readModel.find((r) => r.account_id === account && r.full_name === repo);
  if (model === undefined || title === null) return null;
  const releases = model.release?.releases;
  const issue = model.issues.find((i) => i.number === number);
  const release =
    title === undefined
      ? issue === undefined
        ? undefined
        : memberRelease(model, issue)
      : releaseNamed(releases, title);
  if (release === undefined) return null;
  const item = `${repo} #${String(number)}`;
  return (
    <button
      type="button"
      className="release-member-chip"
      aria-label={t("releaseMembers.chipFor", { item, title: release.title })}
      title={t("releaseMembers.chipHint", { title: release.title })}
      data-testid={testId}
      onClick={(event) => {
        event.stopPropagation();
        onGo?.();
        storeReveal(`${account}/${repo}`, release, Date.now());
        showBoard("release");
      }}
    >
      <Icon name="flag" />
      <bdi>{release.title}</bdi>
    </button>
  );
}
