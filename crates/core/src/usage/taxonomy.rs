//! The single list of what the usage statistics may say (#usage). Every category, action and name
//! that can reach Matomo is a fixed identifier from this file: the public API takes events built
//! from closed enums and count buckets, never a string from the user, a forge or an error. A repo
//! name, an issue title, a token, a host or an account name has no field to travel in.
//!
//! Wire shape per hit: `e_c` = category, `e_a` = action, `e_n` = name (optional), `e_v` = count
//! (only for counted events). See `docs/privacy.md` for the human-readable list.

use serde::{Deserialize, Serialize};

/// Declares a closed set of identifiers: the enum, its wire id and the list of all values.
macro_rules! ids {
    (
        $(#[$meta:meta])*
        $name:ident { $( $(#[$vmeta:meta])* $variant:ident => $id:literal ),+ $(,)? }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum $name {
            $( $(#[$vmeta])* #[serde(rename = $id)] $variant ),+
        }

        impl $name {
            /// Every value, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// The identifier sent on the wire.
            #[must_use]
            pub const fn id(self) -> &'static str {
                match self {
                    $(Self::$variant => $id),+
                }
            }
        }
    };
}

ids! {
    /// Onboarding pages by their step id (`src/views/onboarding/model.ts`).
    OnboardingStep {
        Language => "language",
        Mode => "mode",
        Account => "account",
        Repos => "repos",
        Copies => "copies",
        Worker => "worker",
        Work => "work",
        Orchestrator => "orchestrator",
        Workers => "workers",
        First => "first",
        Notifications => "notifications",
        Autostart => "autostart",
        Usage => "usage",
    }
}

ids! {
    /// How a step was reached or left.
    StepMove {
        /// The step came into view.
        Shown => "view",
        Next => "next",
        Skip => "skip",
        Back => "back",
        /// A run started again from Help or Settings was closed early.
        Leave => "leave",
    }
}

ids! {
    /// Forge type as the token wizard offers it (Forgejo and Gitea share one choice there).
    WizardForge {
        Gitea => "gitea",
        GitHub => "github",
        GitLab => "gitlab",
    }
}

ids! {
    /// Pages of the token wizard.
    WizardPage {
        Host => "host",
        Create => "create",
        Paste => "paste",
        Done => "done",
        Failed => "failed",
    }
}

ids! {
    /// Result of a token check in the wizard: passed, passed with missing rights, or the error
    /// category. Unknown kinds count as `other`.
    CheckResult {
        Ok => "ok",
        MissingScopes => "missing_scopes",
        EmptyToken => "empty_token",
        TokenRejected => "token_rejected",
        TokenForbidden => "token_forbidden",
        ForgeUnreachable => "forge_unreachable",
        Tls => "tls",
        NotFound => "not_found",
        ServerError => "server_error",
        UnexpectedResponse => "unexpected_response",
        RateLimited => "rate_limited",
        DuplicateAccount => "duplicate_account",
        AccountMismatch => "account_mismatch",
        Keychain => "keychain",
        UnsupportedUrl => "unsupported_url",
        #[serde(other)]
        Other => "other",
    }
}

ids! {
    /// Parts of the one-button orchestrator setup.
    SetupPart {
        Service => "service",
        Keychain => "keychain",
        Skill => "skill",
        Dispatcher => "dispatcher",
        /// One repo set up completely.
        Repo => "repo",
        Labels => "labels",
        Activate => "activate",
        Clone => "clone",
    }
}

ids! {
    /// What became of one setup part.
    PartResult {
        Done => "done",
        Skipped => "skipped",
        Failed => "failed",
        /// The forge or platform cannot do this part (not a failure).
        Unsupported => "unsupported",
    }
}

ids! {
    /// First times, each sent once per install.
    Milestone {
        FirstQuestionSeen => "first_question_seen",
        FirstAnswerSent => "first_answer_sent",
        FirstWorkerStarted => "first_worker_started",
        FirstPrMerged => "first_pr_merged",
        FirstChatMessage => "first_chat_message",
    }
}

ids! {
    /// The mode chosen on the mode step.
    Mode {
        Orchestrator => "orchestrator",
        Direct => "direct",
    }
}

ids! {
    /// Result of the one-button setup on the orchestrator step.
    SetupOutcome {
        Ok => "ok",
        Failed => "failed",
        Skipped => "skipped",
    }
}

ids! {
    /// Forge type of a connected account; never its host or the account name.
    Forge {
        Forgejo => "forgejo",
        Gitea => "gitea",
        GitHub => "github",
        GitLab => "gitlab",
    }
}

ids! {
    /// Where an answer came from: the question card or a plain comment, with or without the AI
    /// assistant's help.
    AnswerSource {
        Card => "card",
        CardAi => "card_ai",
        Comment => "comment",
        CommentAi => "comment_ai",
    }
}

ids! {
    /// Views and pages of the app.
    View {
        Overview => "overview",
        Questions => "questions",
        Board => "board",
        Chat => "chat",
        Detail => "detail",
        Settings => "settings",
        Repos => "repos",
        Repo => "repo",
        Status => "status",
    }
}

ids! {
    /// Entries of the Help menu; unknown ids count as `other`.
    HelpEntry {
        Center => "center",
        Tour => "tour",
        Shortcuts => "shortcuts",
        Feedback => "feedback",
        Onboarding => "onboarding",
        Updates => "updates",
        Restart => "restart",
        Docs => "docs",
        Changelog => "changelog",
        ContactGithub => "contact_github",
        ContactX => "contact_x",
        Repo => "repo",
        ReportBug => "report_bug",
        #[serde(other)]
        Other => "other",
    }
}

ids! {
    /// Slash commands of the orchestrator chat, by name only, never their argument. The agent's
    /// own commands count as `agent`; anything unknown as `other`.
    SlashCommand {
        Status => "status",
        Doctor => "doctor",
        Questions => "questions",
        Release => "release",
        Pause => "pause",
        Resume => "resume",
        Context => "context",
        Model => "model",
        Help => "help",
        Agent => "agent",
        #[serde(other)]
        Other => "other",
    }
}

ids! {
    /// Topics of the help center (`src/views/help/topics.ts`); unknown ids count as `other`.
    HelpTopic {
        Intro => "intro",
        Daily => "daily",
        Overview => "overview",
        Waiting => "waiting",
        Questions => "questions",
        Board => "board",
        Chat => "chat",
        Repos => "repos",
        Status => "status",
        Labels => "labels",
        Services => "services",
        Merge => "merge",
        Settings => "settings",
        Troubleshooting => "troubleshooting",
        #[serde(other)]
        Other => "other",
    }
}

ids! {
    /// What became of the introduction tour.
    TourAction {
        Started => "started",
        Finished => "finished",
        Skipped => "skipped",
    }
}

ids! {
    /// What became of the weekly review card.
    ReviewAction {
        Shown => "shown",
        Dismissed => "dismissed",
        SwitchedOff => "switched_off",
    }
}

ids! {
    /// Overall result of one `/doctor` run.
    DoctorState {
        Ok => "ok",
        Attention => "attention",
        Problem => "problem",
    }
}

ids! {
    /// Error categories: the stable `kind` of a command error (`src-tauri/src/error.rs`) and the
    /// causes the background services record. Never the message. Unknown kinds count as `other`.
    ErrorCategory {
        UnsupportedUrl => "unsupported_url",
        InvalidShortcut => "invalid_shortcut",
        ShortcutConflict => "shortcut_conflict",
        Autostart => "autostart",
        Store => "store",
        Window => "window",
        EmptyToken => "empty_token",
        TokenRejected => "token_rejected",
        TokenForbidden => "token_forbidden",
        TokenMissing => "token_missing",
        ForgeUnreachable => "forge_unreachable",
        Tls => "tls",
        NotFound => "not_found",
        ServerError => "server_error",
        UnexpectedResponse => "unexpected_response",
        ForgeFailure => "forge_failure",
        RateLimited => "rate_limited",
        InvalidAnswer => "invalid_answer",
        UnknownAccount => "unknown_account",
        DuplicateAccount => "duplicate_account",
        Keychain => "keychain",
        KeychainApproval => "keychain_approval",
        AccountMismatch => "account_mismatch",
        Skill => "skill",
        Chat => "chat",
        ImportRejected => "import_rejected",
        Orchestrator => "orchestrator",
        Terminal => "terminal",
        Steering => "steering",
        Agent => "agent",
        AgentLogin => "agent_login",
        AgentMissing => "agent_missing",
        Host => "host",
        Network => "network",
        #[serde(other)]
        Other => "other",
    }
}

ids! {
    /// Number of enabled repos, as a coarse bucket.
    RepoBucket {
        None => "0",
        One => "1",
        Few => "2_5",
        Some => "6_20",
        Many => "21_100",
        Lots => "gt100",
    }
}

impl RepoBucket {
    /// The bucket of `count` enabled repos.
    #[must_use]
    pub const fn of(count: u32) -> Self {
        match count {
            0 => Self::None,
            1 => Self::One,
            2..=5 => Self::Few,
            6..=20 => Self::Some,
            21..=100 => Self::Many,
            _ => Self::Lots,
        }
    }
}

/// One thing that happened. The frontend sends the variants without `skip_deserializing`; the
/// others come from the Rust side only (window, service activity, lifecycle, first times).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    /// An onboarding step was shown or left. `replay` = a run started again from Help or
    /// Settings; it never feeds the first-run funnel.
    OnboardingStep {
        step: OnboardingStep,
        #[serde(rename = "move")]
        how: StepMove,
        #[serde(default)]
        replay: bool,
    },
    /// The last step's main action.
    OnboardingComplete {
        #[serde(default)]
        replay: bool,
    },
    /// The window was closed while the first run was still open, on this step.
    #[serde(skip_deserializing)]
    OnboardingPaused { step: OnboardingStep },
    /// Mode stored on the mode step.
    ModeChosen { mode: Mode },
    /// Outcome of the orchestrator step.
    SetupOutcome { outcome: SetupOutcome },
    /// One part of the orchestrator setup finished.
    SetupPart { part: SetupPart, result: PartResult },
    /// Enabled repos when the repo step is left, as a bucket.
    ReposEnabled { count: u32 },
    /// The repo list of an account did not load, by error category.
    ReposLoadFailed { category: ErrorCategory },
    /// The token wizard showed a page.
    WizardStep {
        forge: WizardForge,
        page: WizardPage,
    },
    /// The token wizard checked a token.
    TokenCheck {
        forge: WizardForge,
        result: CheckResult,
    },
    /// An answer was posted.
    QuestionAnswered { source: AnswerSource },
    /// A view or page was opened.
    ViewOpened { view: View },
    /// A Help menu entry was used.
    HelpOpened { entry: HelpEntry },
    /// The help center was opened.
    HelpCenterOpened,
    /// A help center topic was shown, by topic id.
    HelpTopicOpened { topic: HelpTopic },
    /// The introduction tour started, ran to its end or was skipped.
    Tour { action: TourAction },
    /// The weekly review card was shown, dismissed or switched off.
    WeeklyReview { action: ReviewAction },
    /// A question was forwarded to someone else; whether the forge could assign them.
    ForwardSent { assigned: bool },
    /// A slash command was sent in the chat.
    SlashCommand { command: SlashCommand },
    /// A `/doctor` run finished.
    DoctorResult { state: DoctorState },
    /// A command of the app failed.
    CommandError { category: ErrorCategory },
    /// A message was sent to the orchestrator chat or the agent chat.
    #[serde(skip_deserializing)]
    ChatMessage,
    /// An account is present for the first time since the usage statistics were switched on.
    #[serde(skip_deserializing)]
    AccountConnected { forge: Forge, first: bool },
    /// The dispatcher started a worker (read from its activity records).
    #[serde(skip_deserializing)]
    WorkerStarted,
    /// The orchestrator merged a pull request (read from the forge write log).
    #[serde(skip_deserializing)]
    PullMerged,
    /// A background service recorded an error.
    #[serde(skip_deserializing)]
    ServiceError { category: ErrorCategory },
    /// A first time, once per install.
    #[serde(skip_deserializing)]
    Milestone { milestone: Milestone },
    /// The app started (once per process).
    #[serde(skip_deserializing)]
    Start,
    /// Once per calendar day while the app runs.
    #[serde(skip_deserializing)]
    Alive,
}

/// What goes on the wire for one event: fixed identifiers only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hit {
    pub category: &'static str,
    pub action: &'static str,
    pub name: Option<&'static str>,
}

const fn hit(category: &'static str, action: &'static str, name: Option<&'static str>) -> Hit {
    Hit {
        category,
        action,
        name,
    }
}

const fn step_action(how: StepMove, replay: bool) -> &'static str {
    match (how, replay) {
        (StepMove::Shown, false) => "step_view",
        (StepMove::Next, false) => "step_next",
        (StepMove::Skip, false) => "step_skip",
        (StepMove::Back, false) => "step_back",
        (StepMove::Leave, false) => "exit",
        (StepMove::Shown, true) => "review_view",
        (StepMove::Next, true) => "review_next",
        (StepMove::Skip, true) => "review_skip",
        (StepMove::Back, true) => "review_back",
        (StepMove::Leave, true) => "review_exit",
    }
}

impl Event {
    /// The hit this event becomes.
    #[must_use]
    pub const fn hit(self) -> Hit {
        match self {
            Self::OnboardingStep { step, how, replay } => {
                hit("onboarding", step_action(how, replay), Some(step.id()))
            }
            Self::OnboardingComplete { replay } => hit(
                "onboarding",
                if replay {
                    "review_complete"
                } else {
                    "complete"
                },
                None,
            ),
            Self::OnboardingPaused { step } => hit("onboarding", "paused", Some(step.id())),
            Self::ModeChosen { mode } => hit("onboarding", "mode", Some(mode.id())),
            Self::SetupOutcome { outcome } => hit("onboarding", "setup", Some(outcome.id())),
            Self::SetupPart { part, result } => hit("setup", part.id(), Some(result.id())),
            Self::ReposEnabled { count } => hit(
                "onboarding",
                "repos_enabled",
                Some(RepoBucket::of(count).id()),
            ),
            Self::ReposLoadFailed { category } => {
                hit("onboarding", "repos_failed", Some(category.id()))
            }
            Self::WizardStep { forge, page } => hit("token_wizard", forge.id(), Some(page.id())),
            Self::TokenCheck { forge, result } => hit("token_check", forge.id(), Some(result.id())),
            Self::AccountConnected { forge, first } => hit(
                "account",
                if first {
                    "first_connected"
                } else {
                    "connected"
                },
                Some(forge.id()),
            ),
            Self::QuestionAnswered { source } => hit("question", "answered", Some(source.id())),
            Self::ViewOpened { view } => hit("view", "open", Some(view.id())),
            Self::HelpOpened { entry } => hit("help", "open", Some(entry.id())),
            Self::HelpCenterOpened => hit("help_center", "open", None),
            Self::HelpTopicOpened { topic } => hit("help_center", "topic", Some(topic.id())),
            Self::Tour { action } => hit("tour", action.id(), None),
            Self::WeeklyReview { action } => hit("weekly_review", action.id(), None),
            Self::ForwardSent { assigned } => hit(
                "question",
                "forwarded",
                Some(if assigned { "assigned" } else { "unassigned" }),
            ),
            Self::SlashCommand { command } => hit("chat", "command", Some(command.id())),
            Self::DoctorResult { state } => hit("chat", "doctor", Some(state.id())),
            Self::ChatMessage => hit("chat", "message", None),
            Self::CommandError { category } => hit("error", "command", Some(category.id())),
            Self::ServiceError { category } => hit("error", "service", Some(category.id())),
            Self::WorkerStarted => hit("orchestrator", "worker_started", None),
            Self::PullMerged => hit("orchestrator", "pull_merged", None),
            Self::Milestone { milestone } => hit("milestone", milestone.id(), None),
            Self::Start => hit("lifecycle", "start", None),
            Self::Alive => hit("lifecycle", "alive", None),
        }
    }

    /// Frequent events are counted in memory and sent as one hit per kind with the count as
    /// value; the rest go out one by one with their own time (funnel order matters there).
    #[must_use]
    pub const fn counted(self) -> bool {
        matches!(
            self,
            Self::QuestionAnswered { .. }
                | Self::ViewOpened { .. }
                | Self::HelpOpened { .. }
                | Self::HelpCenterOpened
                | Self::HelpTopicOpened { .. }
                | Self::ForwardSent { .. }
                | Self::SlashCommand { .. }
                | Self::DoctorResult { .. }
                | Self::ChatMessage
                | Self::CommandError { .. }
                | Self::ServiceError { .. }
                | Self::WorkerStarted
                | Self::PullMerged
        )
    }

    /// Part of setting up (onboarding, token wizard, setup run): held in memory while the usage
    /// choice is still open, sent after a yes, dropped after a no. Everything else is dropped
    /// until the choice is made.
    #[must_use]
    pub const fn held(self) -> bool {
        matches!(
            self,
            Self::OnboardingStep { .. }
                | Self::OnboardingComplete { .. }
                | Self::OnboardingPaused { .. }
                | Self::ModeChosen { .. }
                | Self::SetupOutcome { .. }
                | Self::SetupPart { .. }
                | Self::ReposEnabled { .. }
                | Self::ReposLoadFailed { .. }
                | Self::WizardStep { .. }
                | Self::TokenCheck { .. }
        )
    }

    /// The first time this event marks, if any.
    #[must_use]
    pub const fn milestone(self) -> Option<Milestone> {
        match self {
            Self::QuestionAnswered { .. } => Some(Milestone::FirstAnswerSent),
            Self::WorkerStarted => Some(Milestone::FirstWorkerStarted),
            Self::PullMerged => Some(Milestone::FirstPrMerged),
            Self::ChatMessage => Some(Milestone::FirstChatMessage),
            _ => None,
        }
    }

    /// Every distinct event, for the whitelist and the lookup of stored hits.
    #[must_use]
    pub fn all() -> Vec<Self> {
        let mut all = Vec::new();
        for &step in OnboardingStep::ALL {
            for &how in StepMove::ALL {
                for replay in [false, true] {
                    all.push(Self::OnboardingStep { step, how, replay });
                }
            }
            all.push(Self::OnboardingPaused { step });
        }
        all.extend([false, true].map(|replay| Self::OnboardingComplete { replay }));
        all.extend(Mode::ALL.iter().map(|&mode| Self::ModeChosen { mode }));
        all.extend(
            SetupOutcome::ALL
                .iter()
                .map(|&outcome| Self::SetupOutcome { outcome }),
        );
        for &part in SetupPart::ALL {
            all.extend(
                PartResult::ALL
                    .iter()
                    .map(|&result| Self::SetupPart { part, result }),
            );
        }
        // One representative count per bucket.
        all.extend([0, 1, 2, 6, 21, 101].map(|count| Self::ReposEnabled { count }));
        for &forge in WizardForge::ALL {
            all.extend(
                WizardPage::ALL
                    .iter()
                    .map(|&page| Self::WizardStep { forge, page }),
            );
            all.extend(
                CheckResult::ALL
                    .iter()
                    .map(|&result| Self::TokenCheck { forge, result }),
            );
        }
        for &forge in Forge::ALL {
            all.extend([false, true].map(|first| Self::AccountConnected { forge, first }));
        }
        all.extend(
            AnswerSource::ALL
                .iter()
                .map(|&source| Self::QuestionAnswered { source }),
        );
        all.extend(View::ALL.iter().map(|&view| Self::ViewOpened { view }));
        all.extend(
            HelpEntry::ALL
                .iter()
                .map(|&entry| Self::HelpOpened { entry }),
        );
        all.push(Self::HelpCenterOpened);
        all.extend(
            HelpTopic::ALL
                .iter()
                .map(|&topic| Self::HelpTopicOpened { topic }),
        );
        all.extend(TourAction::ALL.iter().map(|&action| Self::Tour { action }));
        all.extend(
            ReviewAction::ALL
                .iter()
                .map(|&action| Self::WeeklyReview { action }),
        );
        all.extend([false, true].map(|assigned| Self::ForwardSent { assigned }));
        all.extend(
            SlashCommand::ALL
                .iter()
                .map(|&command| Self::SlashCommand { command }),
        );
        all.extend(
            DoctorState::ALL
                .iter()
                .map(|&state| Self::DoctorResult { state }),
        );
        for &category in ErrorCategory::ALL {
            all.push(Self::CommandError { category });
            all.push(Self::ServiceError { category });
            all.push(Self::ReposLoadFailed { category });
        }
        all.extend(
            Milestone::ALL
                .iter()
                .map(|&milestone| Self::Milestone { milestone }),
        );
        all.extend([
            Self::ChatMessage,
            Self::WorkerStarted,
            Self::PullMerged,
            Self::Start,
            Self::Alive,
        ]);
        all
    }
}

impl Hit {
    /// The known hit with these parts, or `None`: a stored queue entry that is not in the
    /// taxonomy (edited file, older build) is dropped instead of sent.
    #[must_use]
    pub fn lookup(category: &str, action: &str, name: Option<&str>) -> Option<Self> {
        Event::all()
            .into_iter()
            .map(Event::hit)
            .find(|h| h.category == category && h.action == action && h.name == name)
    }

    /// Path of the synthetic page URL `app://gitoodo/<path>`: the view for view events, the
    /// category otherwise.
    #[must_use]
    pub const fn path(self) -> &'static str {
        match (self.category.as_bytes(), self.name) {
            (b"view", Some(view)) => view,
            _ => self.category,
        }
    }
}

/// Maps a background-service cause (`activity::Cause`) to its category.
#[must_use]
pub const fn service_cause(cause: crate::activity::Cause) -> ErrorCategory {
    use crate::activity::Cause;
    match cause {
        Cause::KeychainApproval => ErrorCategory::KeychainApproval,
        Cause::TokenMissing => ErrorCategory::TokenMissing,
        Cause::AgentLogin => ErrorCategory::AgentLogin,
        Cause::AgentMissing => ErrorCategory::AgentMissing,
        Cause::Network => ErrorCategory::Network,
        Cause::ForgeServer => ErrorCategory::ServerError,
        Cause::Delivery | Cause::Other => ErrorCategory::Other,
    }
}

/// The step id of a stored onboarding index, if it is in range.
#[must_use]
pub fn step_at(index: u8) -> Option<OnboardingStep> {
    OnboardingStep::ALL.get(usize::from(index)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Identifier characters: lower-case ASCII, digits and `_`; nothing a sentence, path, host or
    /// token could hide in.
    fn identifier(text: &str) -> bool {
        !text.is_empty()
            && text.len() <= 32
            && text
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    }

    #[test]
    fn every_part_of_every_hit_is_a_plain_identifier() {
        for event in Event::all() {
            let h = event.hit();
            assert!(identifier(h.category), "{h:?}");
            assert!(identifier(h.action), "{h:?}");
            assert!(identifier(h.path()), "{h:?}");
            if let Some(name) = h.name {
                assert!(identifier(name), "{h:?}");
            }
        }
    }

    #[test]
    fn hits_are_distinct_and_found_again() {
        let hits: Vec<Hit> = Event::all().into_iter().map(Event::hit).collect();
        let unique: BTreeSet<Hit> = hits.iter().copied().collect();
        assert_eq!(unique.len(), hits.len(), "two events share one hit");
        for h in hits {
            assert_eq!(Hit::lookup(h.category, h.action, h.name), Some(h));
        }
        assert_eq!(Hit::lookup("view", "open", Some("my-private-repo")), None);
        assert_eq!(Hit::lookup("free", "text", None), None);
    }

    #[test]
    fn the_frontend_shape_parses_and_free_text_never_survives() {
        let parse = |json: &str| serde_json::from_str::<Event>(json);
        assert_eq!(
            parse(r#"{"type":"onboarding_step","step":"usage","move":"view"}"#).unwrap(),
            Event::OnboardingStep {
                step: OnboardingStep::Usage,
                how: StepMove::Shown,
                replay: false
            }
        );
        assert_eq!(
            parse(r#"{"type":"view_opened","view":"board"}"#).unwrap(),
            Event::ViewOpened { view: View::Board }
        );
        assert_eq!(
            parse(r#"{"type":"token_check","forge":"gitlab","result":"tls"}"#)
                .unwrap()
                .hit(),
            Hit {
                category: "token_check",
                action: "gitlab",
                name: Some("tls")
            }
        );
        // Closed sets reject anything else …
        assert!(parse(r#"{"type":"view_opened","view":"acme/secret-repo"}"#).is_err());
        assert!(parse(r#"{"type":"mode_chosen","mode":"alice"}"#).is_err());
        assert!(parse(r#"{"type":"wizard_step","forge":"git.acme.org","page":"host"}"#).is_err());
        // … extra fields are refused, so no text can ride along …
        assert!(parse(r#"{"type":"view_opened","view":"board","repo":"acme/secret"}"#).is_err());
        // … open sets fold unknown values into `other`, never echo them.
        let folded = parse(r#"{"type":"command_error","category":"token ghp_abc in git.acme"}"#)
            .unwrap()
            .hit();
        assert_eq!(folded.name, Some("other"));
        let slash = parse(r#"{"type":"slash_command","command":"deploy acme/secret"}"#)
            .unwrap()
            .hit();
        assert_eq!(slash.name, Some("other"));
    }

    #[test]
    fn rust_only_events_cannot_come_from_the_frontend() {
        for json in [
            r#"{"type":"account_connected","forge":"github","first":true}"#,
            r#"{"type":"worker_started"}"#,
            r#"{"type":"pull_merged"}"#,
            r#"{"type":"service_error","category":"network"}"#,
            r#"{"type":"start"}"#,
            r#"{"type":"alive"}"#,
            r#"{"type":"chat_message"}"#,
            r#"{"type":"onboarding_paused","step":"mode"}"#,
            r#"{"type":"milestone","milestone":"first_pr_merged"}"#,
        ] {
            assert!(serde_json::from_str::<Event>(json).is_err(), "{json}");
        }
    }

    #[test]
    fn repo_counts_fall_into_buckets() {
        let ids: Vec<&str> = [0, 1, 2, 5, 6, 20, 21, 100, 101, 5000]
            .map(|n| RepoBucket::of(n).id())
            .to_vec();
        assert_eq!(
            ids,
            [
                "0", "1", "2_5", "2_5", "6_20", "6_20", "21_100", "21_100", "gt100", "gt100"
            ]
        );
    }

    #[test]
    fn replays_never_feed_the_first_run_funnel() {
        let first = Event::OnboardingStep {
            step: OnboardingStep::Mode,
            how: StepMove::Next,
            replay: false,
        };
        let replay = Event::OnboardingStep {
            step: OnboardingStep::Mode,
            how: StepMove::Next,
            replay: true,
        };
        assert_eq!(first.hit().action, "step_next");
        assert_eq!(replay.hit().action, "review_next");
    }

    #[test]
    fn counted_and_held_are_disjoint() {
        for event in Event::all() {
            assert!(!(event.counted() && event.held()), "{event:?}");
        }
    }

    #[test]
    fn the_step_ids_follow_the_onboarding_model() {
        // The frontend's step list is the source; the stored progress indexes into it.
        let model = include_str!("../../../../src/views/onboarding/model.ts");
        let start = model.find("export const STEPS = [").unwrap();
        let rest = &model[start..];
        let list = &rest[rest.find('[').unwrap() + 1..rest.find(']').unwrap()];
        let ids: Vec<&str> = list
            .split(',')
            .map(|s| s.trim().trim_matches('"'))
            .filter(|s| !s.is_empty())
            .collect();
        let ours: Vec<&str> = OnboardingStep::ALL.iter().map(|s| s.id()).collect();
        assert_eq!(ids, ours);
        assert_eq!(
            ours.last(),
            Some(&"usage"),
            "the usage choice is the last step"
        );
        assert_eq!(step_at(12), Some(OnboardingStep::Usage));
        assert_eq!(step_at(13), None);
    }

    #[test]
    fn synthetic_paths_are_views_or_categories() {
        assert_eq!(
            Event::ViewOpened { view: View::Board }.hit().path(),
            "board"
        );
        assert_eq!(Event::Start.hit().path(), "lifecycle");
    }
}
