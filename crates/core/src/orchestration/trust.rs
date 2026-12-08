//! Trust and approval (spec 5.3). Pure decision, security-critical: workers run without
//! permission prompts, so only trusted authors may put work on the dispatcher's path.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Admin,
    Maintain,
    Write,
    Read,
    /// The adapter does not know the permission (treated as untrusted).
    Unknown,
}

impl Permission {
    pub const fn trusted(self) -> bool {
        matches!(self, Self::Admin | Self::Maintain | Self::Write)
    }

    /// GitHub (`admin`, `maintain`, `write`, `triage`, `read`, `none`) and Gitea/Forgejo
    /// (`owner`, `admin`, `write`, `read`, `none`) permission names. Any other word is
    /// [`Permission::Unknown`], so a changed API never grants trust (spec 5.3).
    pub fn from_repo_role(role: &str) -> Self {
        match role.to_ascii_lowercase().as_str() {
            "owner" | "admin" => Self::Admin,
            "maintain" => Self::Maintain,
            "write" => Self::Write,
            "triage" | "read" | "none" => Self::Read,
            _ => Self::Unknown,
        }
    }

    /// GitLab member `access_level`: 50 Owner, 40 Maintainer, 30 Developer, below that reporting
    /// or guest access only.
    pub const fn from_gitlab_level(level: u64) -> Self {
        match level {
            50.. => Self::Admin,
            40..=49 => Self::Maintain,
            30..=39 => Self::Write,
            _ => Self::Read,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Actor<'a> {
    pub login: &'a str,
    pub permission: Permission,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    Issue,
    PullRequest,
}

/// Who counts as trusted besides maintainers.
#[derive(Debug, Clone, Copy)]
pub struct TrustRules<'a> {
    pub own_bot: &'a str,
    pub trusted_authors: &'a [String],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Decision {
    /// An issue may become `ready` without a question.
    pub may_be_ready: bool,
    /// A pull request is eligible for auto-merge.
    pub auto_merge: bool,
    /// An approval question (`needs-human`, kind `approval`) must be asked.
    pub needs_approval: bool,
}

pub fn is_trusted(actor: Actor<'_>, rules: TrustRules<'_>) -> bool {
    actor.permission.trusted()
        || actor.login.eq_ignore_ascii_case(rules.own_bot)
        || rules
            .trusted_authors
            .iter()
            .any(|t| t.eq_ignore_ascii_case(actor.login))
}

/// `reopened_by` is the person who reopened a closed item, if it was reopened. A trusted
/// reopener is the approval; anyone else means the question is asked again.
pub fn decide(
    subject: Subject,
    author: Actor<'_>,
    reopened_by: Option<Actor<'_>>,
    rules: TrustRules<'_>,
) -> Decision {
    let author_trusted = is_trusted(author, rules);
    let approved = match reopened_by {
        Some(reopener) => is_trusted(reopener, rules),
        None => author_trusted,
    };
    Decision {
        may_be_ready: subject == Subject::Issue && approved,
        // Auto-merge needs a trusted author, whatever happened afterwards.
        auto_merge: subject == Subject::PullRequest && author_trusted && approved,
        needs_approval: !approved,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn a(login: &str, permission: Permission) -> Actor<'_> {
        Actor { login, permission }
    }

    #[test]
    fn forge_roles_map_to_permissions_and_unknown_words_never_trust() {
        let cases = [
            ("admin", Permission::Admin),
            ("owner", Permission::Admin),
            ("maintain", Permission::Maintain),
            ("WRITE", Permission::Write),
            ("triage", Permission::Read),
            ("read", Permission::Read),
            ("none", Permission::Read),
            ("superuser", Permission::Unknown),
            ("", Permission::Unknown),
        ];
        for (role, want) in cases {
            assert_eq!(Permission::from_repo_role(role), want, "{role}");
        }
        let levels = [
            (50, Permission::Admin),
            (40, Permission::Maintain),
            (30, Permission::Write),
            (20, Permission::Read),
            (10, Permission::Read),
            (0, Permission::Read),
        ];
        for (level, want) in levels {
            assert_eq!(Permission::from_gitlab_level(level), want, "{level}");
        }
    }

    #[test]
    fn trust_decisions_cover_authors_reopening_and_pull_requests() {
        use Permission::{Admin, Maintain, Read, Unknown, Write};
        use Subject::{Issue, PullRequest};
        let list = vec!["Friend".to_owned()];
        let rules = TrustRules {
            own_bot: "gitoodo-bot",
            trusted_authors: &list,
        };
        // (subject, author, reopened_by, ready, auto_merge, approval)
        let cases = [
            (Issue, a("m", Admin), None, true, false, false),
            (Issue, a("m", Maintain), None, true, false, false),
            (Issue, a("m", Write), None, true, false, false),
            (Issue, a("x", Read), None, false, false, true),
            (Issue, a("x", Unknown), None, false, false, true),
            (Issue, a("GITOODO-BOT", Unknown), None, true, false, false),
            (Issue, a("friend", Read), None, true, false, false),
            // reopened by a trusted person = approval, even for a stranger's issue
            (Issue, a("x", Read), Some(a("m", Admin)), true, false, false),
            // reopened by anyone else = ask again, even for a trusted author's issue
            (Issue, a("m", Admin), Some(a("x", Read)), false, false, true),
            (
                Issue,
                a("x", Read),
                Some(a("y", Unknown)),
                false,
                false,
                true,
            ),
            (PullRequest, a("m", Write), None, false, true, false),
            (
                PullRequest,
                a("gitoodo-bot", Unknown),
                None,
                false,
                true,
                false,
            ),
            (PullRequest, a("x", Read), None, false, false, true),
            // untrusted PRs never auto-merge, not even when a maintainer reopens them
            (
                PullRequest,
                a("x", Read),
                Some(a("m", Admin)),
                false,
                false,
                false,
            ),
            (
                PullRequest,
                a("m", Write),
                Some(a("x", Read)),
                false,
                false,
                true,
            ),
        ];
        for (subject, author, reopened, ready, auto_merge, approval) in cases {
            let d = decide(subject, author, reopened, rules);
            assert_eq!(
                (d.may_be_ready, d.auto_merge, d.needs_approval),
                (ready, auto_merge, approval),
                "{subject:?} author {} reopened {:?}",
                author.login,
                reopened.map(|r| r.login)
            );
        }
    }
}
