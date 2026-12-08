// Rows of repositories that are still on their way (#940), shared by the sidebar's start and
// the foot of its list while an account's repos are not listed yet. Styles in RepoSidebar.css.

import { LoadLine } from "../shell/LoadLine";

/** Widths of the placeholder names, so the rows do not look like one block. */
const GHOST_WIDTHS = [58, 72, 46, 64, 52, 68] as const;

/**
 * Rows of repos not known yet (#940): the shape of the list, calmly shimmering. The load line
 * above them says what loads and how far (#1421); the rows themselves are decoration.
 * `pending`: the list has nothing at all yet, so the line stays until it has.
 */
export function Placeholders({
  count,
  testId,
  pending = false,
}: {
  readonly count: number;
  readonly testId?: string;
  readonly pending?: boolean;
}) {
  return (
    <div className="repo-sidebar__placeholders" aria-busy="true" data-testid={testId}>
      <div className="repo-sidebar__load">
        <LoadLine what="repos" pending={pending} />
      </div>
      {GHOST_WIDTHS.slice(0, count).map((width) => (
        <div className="repo-sidebar__ghost-row" key={width} aria-hidden="true">
          <span className="repo-sidebar__ghost-icon shimmer" />
          <span className="repo-row__ghost shimmer" style={{ width: `${String(width)}%` }} />
        </div>
      ))}
    </div>
  );
}
