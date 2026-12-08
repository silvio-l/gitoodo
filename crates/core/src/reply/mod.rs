//! Replying to an external reporter (#1853): find where an issue was reported first
//! ([`origin`]), let the user's AI draft a reply without internal details ([`prompt`]) and post
//! it there after the user's explicit confirmation, noted on the internal issue ([`post`]). A
//! reporter known only by e-mail gets the reply as an e-mail the person sends (#2066), and done
//! issues whose reporter got no reply yet are remembered ([`reminder`]).
//! Documented in `docs/ai-assist.md` ("Replies to external reporters").

pub mod inquiry;
pub mod origin;
pub mod post;
pub mod prompt;
pub mod reminder;
pub mod translate;
pub mod work;

pub use origin::{
    Found, IssueFacts, Origin, account_for, detect, mail_origin, parse_issue_url, parse_item_url,
};
pub use prompt::{
    DraftRequest, Internals, MAX_SUBJECT_CHARS, MailDraft, ReleaseFact, ReplyFacts, ReplySource,
    SourceComment, SourceKind, Stage, Template, clean_mail_reply, clean_reply, mail_source,
    pasted_source, read_draft, reply_prompt, reply_prompt_with, thread_source,
};
