// The app's one "working now" mark (#723, #740): a teal arc turning slowly, with reduced motion a
// still play triangle instead. Decorative: the row it stands in names the state in its text.

import { Icon } from "./Icon";
import "./WorkingMark.css";

export function WorkingMark({ testId }: { readonly testId?: string | undefined }) {
  return (
    <span className="repo-status repo-status--working" aria-hidden="true" data-testid={testId}>
      <span className="repo-status__spin" />
      <span className="repo-status__still">
        <Icon name="play" />
      </span>
    </span>
  );
}
