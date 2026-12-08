//! Event names of the question flow (`docs/logging.md`, "Questions"). Every line carries the
//! issue key; texts of questions or answers are never logged.

/// A question block was posted on the forge (`question_id`, `kind`, `via`: `classifier`
/// or `worker`).
pub const POSTED: &str = "question.posted";
/// Posting a question failed (`question_id`, `via`, `error`).
pub const POST_FAILED: &str = "question.post_failed";
/// The app posted an answer (`question_id`, `comment_id`, `answers`).
pub const ANSWER_POSTED: &str = "question.answer_posted";
/// The app could not post an answer (`question_id`, `category`).
pub const ANSWER_FAILED: &str = "question.answer_failed";
/// The app refused a second answer to a question already answered (`question_id`,
/// `answered_via`: `computer`, `phone` or `forge`; #1873).
pub const ANSWER_REFUSED: &str = "question.answer_refused";
/// The app posted a free comment (`comment_id`); it may answer a question too.
pub const COMMENT_POSTED: &str = "question.comment_posted";
/// The classifier recognised an answer (`via`, `question_id` or `comment_id`, `verdict`).
pub const ANSWER_SEEN: &str = "question.answer_seen";
/// The classifier acted on an answer (`outcome`: `ready`, `closed`, `unblocked`, `review`).
pub const ANSWER_APPLIED: &str = "question.answer_applied";
/// A person replied on a `needs-human` issue, but the reply does not count as the answer
/// (`reason`, `comment_id`); logged once per reply and reason.
pub const ANSWER_PENDING: &str = "question.answer_pending";
/// A worker question was posted, but the classifier did not confirm queuing `needs-human`
/// after the retries, or refused the queued label when it delivered it (`question_id`, empty
/// from the classifier, `attempts`, `error`; #848).
pub const FLAG_FAILED: &str = "question.flag_failed";

/// All question events, for readers.
pub const ALL: [&str; 10] = [
    POSTED,
    POST_FAILED,
    ANSWER_POSTED,
    ANSWER_FAILED,
    ANSWER_REFUSED,
    COMMENT_POSTED,
    ANSWER_SEEN,
    ANSWER_APPLIED,
    ANSWER_PENDING,
    FLAG_FAILED,
];
