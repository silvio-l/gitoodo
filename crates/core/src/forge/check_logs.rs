//! Where the CI log of a failed check lives (#1568): the forge names a failed check with a link
//! to its run page; these parsers turn that link into the job the forge API can read the log of.
//! A link to anything else (an external CI, another repository) yields nothing, so that check
//! keeps only its name and link.

use url::Url;

/// The raw end of one job log, as the forge returned it: unredacted, so it never leaves the
/// dispatcher before [`crate::failed_checks::excerpt`] cleaned it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobLog {
    /// The failed check (or, on GitLab, the failed job of the pipeline) the log belongs to.
    pub name: String,
    /// The last bytes of the log.
    pub raw: Vec<u8>,
}

/// The path segments of `url` after `owner/name` of `full_name` (compared without case), or
/// `None` when the link points elsewhere. A forge below a sub path keeps that prefix in front.
fn after_repo<'a>(url: &'a Url, full_name: &str) -> Option<Vec<&'a str>> {
    let (owner, name) = full_name.split_once('/')?;
    let segments: Vec<&str> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    let at = segments.windows(2).position(|pair| {
        pair[0].eq_ignore_ascii_case(owner) && pair[1].eq_ignore_ascii_case(name)
    })?;
    Some(segments[at + 2..].to_vec())
}

/// Forgejo/Gitea Actions: `…/{owner}/{name}/actions/runs/{run}/jobs/{index}` → `(run, index)`.
#[must_use]
pub fn gitea_job(link: &str, full_name: &str) -> Option<(u64, usize)> {
    let url = Url::parse(link).ok()?;
    match after_repo(&url, full_name)?.as_slice() {
        ["actions", "runs", run, "jobs", index, ..] => {
            Some((run.parse().ok()?, index.parse().ok()?))
        }
        _ => None,
    }
}

/// GitHub Actions: `…/{owner}/{name}/actions/runs/{run}/job/{id}` → the job id.
#[must_use]
pub fn github_job(link: &str, full_name: &str) -> Option<u64> {
    let url = Url::parse(link).ok()?;
    match after_repo(&url, full_name)?.as_slice() {
        ["actions", "runs", _, "job", id, ..] => id.parse().ok(),
        _ => None,
    }
}

/// GitLab: `…/{namespace}/{name}/-/pipelines/{id}` → the pipeline id.
#[must_use]
pub fn gitlab_pipeline(link: &str, full_name: &str) -> Option<u64> {
    let url = Url::parse(link).ok()?;
    let rest = url.path().strip_suffix('/').unwrap_or(url.path());
    let (project, id) = rest.split_once("/-/pipelines/")?;
    let project = project.trim_start_matches('/').to_ascii_lowercase();
    let full_name = full_name.to_ascii_lowercase();
    if project != full_name && !project.ends_with(&format!("/{full_name}")) {
        return None;
    }
    id.parse().ok()
}

/// Whether the job named `job` is the one behind the check named `check` (Forgejo/Gitea name a
/// check `workflow / job (event)`): guards against a run number that is not the API's run id.
#[must_use]
pub fn names_job(check: &str, job: &str) -> bool {
    let job = job.trim();
    !job.is_empty() && check.contains(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_links_name_their_job_and_others_none() {
        let repo = "Alice/Shop";
        assert_eq!(
            gitea_job(
                "https://git.example.com/alice/shop/actions/runs/12/jobs/1",
                repo
            ),
            Some((12, 1))
        );
        assert_eq!(
            gitea_job(
                "https://git.example.com/sub/alice/shop/actions/runs/3/jobs/0/",
                repo
            ),
            Some((3, 0))
        );
        assert_eq!(
            gitea_job(
                "https://git.example.com/bob/other/actions/runs/12/jobs/1",
                repo
            ),
            None
        );
        assert_eq!(gitea_job("https://ci.example.com/build/7", repo), None);
        assert_eq!(
            github_job(
                "https://github.example/alice/shop/actions/runs/1/job/42?pr=5",
                repo
            ),
            Some(42)
        );
        assert_eq!(
            github_job("https://github.example/alice/shop/actions/runs/1", repo),
            None
        );
        assert_eq!(
            gitlab_pipeline("https://lab.example/group/alice/shop/-/pipelines/7", repo),
            Some(7)
        );
        assert_eq!(
            gitlab_pipeline("https://lab.example/bob/other/-/pipelines/7", repo),
            None
        );
        assert!(names_job("ci / test (pull_request)", "test"));
        assert!(!names_job("ci / lint (pull_request)", "test"));
        assert!(!names_job("ci / lint", " "));
    }
}
