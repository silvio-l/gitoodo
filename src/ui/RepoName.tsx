import { repoNameParts } from "./repoNameParts";
import "./RepoName.css";

/**
 * A repository name that keeps its distinguishing parts visible when it is cut (#1165): the
 * owner stays (cut itself only beyond a share of the width), the middle shrinks with an
 * ellipsis, the last segment (`-012`, `-legacy`) stays, so similar names remain
 * distinguishable. Latin path, so it is an isolated left-to-right run in every layout direction.
 */
export function RepoName({
  name,
  className,
}: {
  readonly name: string;
  readonly className?: string;
}) {
  const [owner, middle, tail] = repoNameParts(name);
  return (
    <span className={className === undefined ? "repo-name" : `repo-name ${className}`} dir="ltr">
      {owner !== "" && <span className="repo-name__owner">{owner}</span>}
      <span className="repo-name__head">{middle}</span>
      {tail !== "" && <span className="repo-name__tail">{tail}</span>}
    </span>
  );
}
