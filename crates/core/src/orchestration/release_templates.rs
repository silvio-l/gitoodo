//! Ready-made release setups and version schemes (release management rule 14, #1147).
//!
//! A [`Setup`] fills all release settings of a repository at once: the version logic
//! ([`super::version::VersionConfig`]), the assignment rules ([`super::assignment`]), the steps
//! that run when a release completes ([`super::release_run::ReleaseStep`]) and, where it helps,
//! the task of the release session. The app copies a setup into the settings sheet, where every
//! part stays editable before and after it is saved; nothing here is applied by itself.
//!
//! The setups come from real release flows, reduced to building blocks that hold for any
//! repository on any forge: no paths outside the repository, no accounts, hosts or secrets. A
//! command step points at a script in the repository (`scripts/release/…`) that the user writes
//! or points elsewhere; Gitoodo runs it in the local checkout with the release's values in
//! `GITOODO_RELEASE_*` and never with a token.
//!
//! - [`Setup::TagOnly`]: SemVer, the default rules, and only closing the milestone and the tag:
//!   for repositories whose releases are their tags.
//! - [`Setup::TagAndRelease`]: SemVer, the default rules, the default steps (milestone, notes,
//!   tag, forge release as a draft). The plain start for every forge.
//! - [`Setup::Library`]: SemVer from the issue types, bugs suggested for the next release, notes
//!   also as a CHANGELOG pull request, a published forge release and a publish script for the
//!   package registry.
//! - [`Setup::WebService`]: calendar versions (`YYYY.MM.N`), urgent issues and follow-ups only,
//!   and just a tag (a deployment usually follows the tag in the forge's CI).
//! - [`Setup::DesktopApp`]: a desktop app with signed builds, an update feed and app stores:
//!   build and check, notes from the issues (the hand-written CHANGELOG and the user-facing notes
//!   are the release session's task), tag, draft release, assets and feed, publish,
//!   package managers, stores. Every irreversible step waits for the confirmation in the app,
//!   which takes the place of an approval file.
//! - [`Setup::ReleaseSession`]: for repositories that prefer an agent: the release session does
//!   the preparation (checks, changelog, version files, user-facing notes) on a branch with a
//!   pull request, completing only closes, tags and drafts the forge release.
//!
//! Names and texts here are English, for the terminal and the logs. The app shows its own texts,
//! keyed by stable ids: a setup by [`Setup::id`], a rule by its [`RuleTemplate`], a command step
//! by its [`SetupCommand`] (in [`SetupTemplate::steps`]) and the session task by the setup. The
//! browser demo reads a copy of [`templates`] (`src/platform/demo/releaseTemplates.json`) that a
//! test keeps equal.

use super::assignment::{AssignmentRule, Template as RuleTemplate};
use super::release_run::{DEFAULT_COMMAND_TIMEOUT_SECS, MAX_COMMAND_TIMEOUT_SECS, ReleaseStep};
use super::version::{Scheme, VersionConfig};
use serde::{Deserialize, Serialize};

/// A ready-made release setup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Setup {
    /// Close the milestone and tag, nothing else.
    TagOnly,
    /// Tag and forge release with notes from the issues.
    TagAndRelease,
    /// A library or package: SemVer, CHANGELOG pull request, release, publish script.
    Library,
    /// A web service: calendar versions and a tag only.
    WebService,
    /// A desktop app with builds, update feed, package managers and stores.
    DesktopApp,
    /// The release session's agent prepares the release, completing tags and drafts.
    ReleaseSession,
}

impl Setup {
    pub const ALL: [Self; 6] = [
        Self::TagOnly,
        Self::TagAndRelease,
        Self::Library,
        Self::WebService,
        Self::DesktopApp,
        Self::ReleaseSession,
    ];

    /// Stable id, the app's texts are keyed by it.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::TagOnly => "tag_only",
            Self::TagAndRelease => "tag_and_release",
            Self::Library => "library",
            Self::WebService => "web_service",
            Self::DesktopApp => "desktop_app",
            Self::ReleaseSession => "release_session",
        }
    }

    /// English name for the terminal and the logs; the app shows its own text.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::TagOnly => "Tag only",
            Self::TagAndRelease => "Tag and forge release",
            Self::Library => "Library with SemVer and changelog",
            Self::WebService => "Web service with calendar versions",
            Self::DesktopApp => "Desktop app with stores",
            Self::ReleaseSession => "Release session with an agent",
        }
    }

    /// The version logic of the setup.
    #[must_use]
    pub fn version(self) -> VersionConfig {
        let scheme = match self {
            Self::WebService => Scheme::Calendar {
                pattern: "YYYY.MM.N".to_owned(),
            },
            Self::TagOnly
            | Self::TagAndRelease
            | Self::Library
            | Self::DesktopApp
            | Self::ReleaseSession => Scheme::Semver,
        };
        VersionConfig {
            scheme,
            ..VersionConfig::default()
        }
    }

    /// The assignment rules of the setup, in order.
    #[must_use]
    pub fn rules(self) -> Vec<AssignmentRule> {
        let templates: &[RuleTemplate] = match self {
            Self::TagOnly | Self::TagAndRelease | Self::WebService | Self::ReleaseSession => {
                &[RuleTemplate::FollowUps, RuleTemplate::Urgent]
            }
            Self::Library | Self::DesktopApp => &[
                RuleTemplate::FollowUps,
                RuleTemplate::Urgent,
                RuleTemplate::Bugs,
            ],
        };
        templates.iter().map(|t| t.rule()).collect()
    }

    /// The steps that run when a release completes.
    #[must_use]
    pub fn steps(self) -> Vec<ReleaseStep> {
        self.template_steps().into_iter().map(|s| s.step).collect()
    }

    /// The steps with the id of each command step.
    #[must_use]
    pub fn template_steps(self) -> Vec<TemplateStep> {
        let plain = |steps: Vec<ReleaseStep>| -> Vec<TemplateStep> {
            steps
                .into_iter()
                .map(|step| TemplateStep {
                    step,
                    template: None,
                })
                .collect()
        };
        match self {
            Self::TagOnly => plain(vec![
                ReleaseStep::CloseMilestone,
                ReleaseStep::CreateTag { message: None },
            ]),
            // The agent prepared everything on a branch; completing closes, tags and drafts, so
            // the person reads the forge release before it is public.
            Self::TagAndRelease | Self::ReleaseSession => {
                plain(super::release_run::default_steps())
            }
            Self::Library => {
                let mut steps = plain(vec![
                    ReleaseStep::CloseMilestone,
                    ReleaseStep::Notes {
                        changelog: Some(CHANGELOG.to_owned()),
                    },
                    ReleaseStep::CreateTag { message: None },
                    ReleaseStep::CreateRelease { draft: false },
                ]);
                steps.push(SetupCommand::PublishPackage.step());
                steps
            }
            Self::WebService => plain(vec![
                ReleaseStep::CloseMilestone,
                ReleaseStep::Notes { changelog: None },
                ReleaseStep::CreateTag { message: None },
            ]),
            Self::DesktopApp => {
                let mut steps = vec![SetupCommand::Build.step()];
                steps.extend(plain(vec![
                    ReleaseStep::Notes { changelog: None },
                    ReleaseStep::CloseMilestone,
                    ReleaseStep::CreateTag { message: None },
                    ReleaseStep::CreateRelease { draft: true },
                ]));
                steps.extend(
                    [
                        SetupCommand::Upload,
                        SetupCommand::PublishRelease,
                        SetupCommand::PackageManagers,
                        SetupCommand::Stores,
                    ]
                    .map(SetupCommand::step),
                );
                steps
            }
        }
    }

    /// The task of the release session, `None` for the default task.
    #[must_use]
    pub const fn session_task(self) -> Option<&'static str> {
        match self {
            Self::DesktopApp => Some(DESKTOP_TASK),
            Self::ReleaseSession => Some(SESSION_TASK),
            Self::TagOnly | Self::TagAndRelease | Self::Library | Self::WebService => None,
        }
    }

    /// The whole setup as the app reads it.
    #[must_use]
    pub fn template(self) -> SetupTemplate {
        SetupTemplate {
            id: self,
            name: self.name().to_owned(),
            version: self.version(),
            rules: self.rules(),
            steps: self.template_steps(),
            session_task: self.session_task().map(str::to_owned),
        }
    }
}

/// A command step of the setups. Each points at a script in the repository that the user writes
/// (`scripts/release/…`); the id names the step in the app's language when a setup is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupCommand {
    /// Checks and signed builds; runs before anything is written, so it may fail without harm.
    Build,
    /// Assets and the update feed.
    Upload,
    /// Publishes the drafted forge release.
    PublishRelease,
    /// Package manager manifests.
    PackageManagers,
    /// App store submissions.
    Stores,
    /// Publishes a library to its package registry.
    PublishPackage,
}

impl SetupCommand {
    pub const ALL: [Self; 6] = [
        Self::Build,
        Self::Upload,
        Self::PublishRelease,
        Self::PackageManagers,
        Self::Stores,
        Self::PublishPackage,
    ];

    /// English name for the terminal and the logs.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Build => "Check and build",
            Self::Upload => "Upload assets and update feed",
            Self::PublishRelease => "Publish the release",
            Self::PackageManagers => "Package managers",
            Self::Stores => "Submit to the stores",
            Self::PublishPackage => "Publish the package",
        }
    }

    /// The step with its script, time limit and whether it needs the confirmation.
    #[must_use]
    pub fn step(self) -> TemplateStep {
        let (script, timeout_secs, irreversible) = match self {
            Self::Build => ("build.sh", MAX_COMMAND_TIMEOUT_SECS, false),
            Self::Upload => ("upload.sh", MAX_COMMAND_TIMEOUT_SECS, true),
            Self::PublishRelease | Self::PublishPackage => {
                ("publish.sh", DEFAULT_COMMAND_TIMEOUT_SECS, true)
            }
            Self::PackageManagers => ("package-managers.sh", DEFAULT_COMMAND_TIMEOUT_SECS, true),
            Self::Stores => ("stores.sh", MAX_COMMAND_TIMEOUT_SECS, true),
        };
        TemplateStep {
            step: ReleaseStep::Command {
                name: self.name().to_owned(),
                command: format!("./scripts/release/{script}"),
                timeout_secs,
                irreversible,
            },
            template: Some(self),
        }
    }
}

/// A step of a setup: the step as it is stored, and for a command step the id it comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateStep {
    #[serde(flatten)]
    pub step: ReleaseStep,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<SetupCommand>,
}

/// The changelog file of the setups that keep one.
const CHANGELOG: &str = "CHANGELOG.md";

/// The release session's task of the desktop setup: the notes a person reads in the stores come
/// from the CHANGELOG, written by the agent before the release completes.
const DESKTOP_TASK: &str = "Prepare this release of the desktop app: check that its issues are \
done and nothing on the base branch is missing, make sure CHANGELOG.md has a section for the \
version and write short user-facing release notes from it, set the version in the build files \
where this repository keeps it, run the repository's checks and a test build, and tell me what \
is left before I complete the release in Gitoodo. Do not tag, publish or upload anything.";

/// The release session's task of the session setup: the agent does the whole preparation that
/// other setups leave to scripts or to the person, and changes the base branch only through a
/// pull request; tag, forge release and milestone stay with the completion in Gitoodo.
const SESSION_TASK: &str = "Prepare this release from start to finish, so that completing it in \
Gitoodo only has to close, tag and draft the forge release. Check that every issue of the release \
is done and its changes are on the base branch, and name what is missing. Add a section for the \
version to the repository's changelog (CHANGELOG.md unless it keeps another one) and set the \
version wherever this repository keeps it; commit these changes on a new branch and open a pull \
request into the base branch, never commit on the base branch itself. Run the repository's checks \
and fix what fails because of this release. Write short user-facing release notes from the notes \
Gitoodo gives you, for me to put into the draft release. Then tell me what is ready and what is \
left. Do not tag, publish or upload anything.";

/// A setup with every part filled in, for the app to copy into the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupTemplate {
    pub id: Setup,
    pub name: String,
    pub version: VersionConfig,
    pub rules: Vec<AssignmentRule>,
    pub steps: Vec<TemplateStep>,
    /// `None`: the default task of the release session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_task: Option<String>,
}

/// Version schemes to start from: every kind once, the common calendar and free patterns, and a
/// placeholder for the repository's own script.
#[must_use]
pub fn scheme_templates() -> Vec<Scheme> {
    let calendar = |p: &str| Scheme::Calendar {
        pattern: p.to_owned(),
    };
    let pattern = |p: &str| Scheme::Pattern {
        pattern: p.to_owned(),
    };
    vec![
        Scheme::Semver,
        calendar("YYYY.MM.N"),
        calendar("YY.M.N"),
        calendar("YYYY.N"),
        Scheme::Build,
        pattern("v{major}.{minor}.{patch}"),
        pattern("{major}.{minor}"),
        pattern("build-{n}"),
        Scheme::Script {
            command: "./scripts/release/next-version.sh".to_owned(),
        },
    ]
}

/// Everything the settings offer to start from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Templates {
    pub setups: Vec<SetupTemplate>,
    pub schemes: Vec<Scheme>,
    pub rules: Vec<AssignmentRule>,
}

/// The setups, version schemes and rule templates.
#[must_use]
pub fn templates() -> Templates {
    Templates {
        setups: Setup::ALL.iter().map(|s| s.template()).collect(),
        schemes: scheme_templates(),
        rules: super::assignment::templates(),
    }
}

#[cfg(test)]
mod tests;
