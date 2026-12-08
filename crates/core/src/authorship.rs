//! Who wrote a comment: Gitoodo (dispatcher, classifier, a worker) or a person (#764).
//!
//! The orchestrator may write with the user's own account. Then a comparison by login cannot tell
//! a worker's question or a status note from the person's reply, so the decision is made by the
//! machine markers every Gitoodo comment carries (`docs/question-format.md`, "Gitoodo comments").
//! The login stays a fallback only where the writing account differs from the person.

/// Appended to every comment Gitoodo writes that carries no other Gitoodo marker.
pub const AUTO_MARKER: &str = "<!-- gitoodo:auto -->";

/// Markers of comments Gitoodo or a worker writes (status notes, leases, question cards, intake).
const MACHINE: [&str; 4] = [
    "<!-- gitoodo:auto",
    "<!-- gitoodo:lease",
    "<!-- gitoodo:questions",
    "<!-- gitoodo:intake-",
];

/// Markers of comments a person writes through the app (an answer, a forward, the instruction of a
/// hand-back); they win.
const PERSON: [&str; 3] = [
    "<!-- gitoodo:answer",
    "<!-- gitoodo:forwarded",
    "<!-- gitoodo:instruction",
];

/// Unmarked status notes written before the marker existed (backward compatibility).
const LEGACY_PREFIXES: [&str; 2] = [
    "gitoodo: ",
    "Gitoodo could not bring this branch up to date with",
];

/// Whether `body` was written by Gitoodo or a worker, judged by its markers alone.
#[must_use]
pub fn is_automated(body: &str) -> bool {
    if PERSON.iter().any(|m| body.contains(m)) {
        return false;
    }
    if MACHINE.iter().any(|m| body.contains(m)) {
        return true;
    }
    let text = body.trim_start();
    LEGACY_PREFIXES.iter().any(|p| text.starts_with(p))
        || (text.starts_with("Milestone ")
            && text.contains(" is closed; removed from it (backlog)."))
}

/// Whether a comment by `author` with `body` was written by the person `login` by hand: same
/// login (ASCII case ignored) and no Gitoodo marker.
#[must_use]
pub fn by_person(author: &str, body: &str, login: &str) -> bool {
    author.eq_ignore_ascii_case(login) && !is_automated(body)
}

/// The last of `comments` a person wrote, skipping Gitoodo's own (lease, status note, a further
/// card): what decides whether a question was answered (#903). Without this, a worker's lease after
/// the answer would bring the answered card back.
#[must_use]
pub fn last_by_a_person(comments: &[crate::model::Comment]) -> Option<&crate::model::Comment> {
    comments.iter().rfind(|c| !is_automated(&c.body))
}

/// `body` with the [`AUTO_MARKER`] on its own last line, unless it already carries a Gitoodo
/// machine marker.
#[must_use]
pub fn mark(body: &str) -> String {
    if MACHINE.iter().any(|m| body.contains(m)) {
        return body.to_owned();
    }
    format!("{}\n\n{AUTO_MARKER}", body.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_decide_and_person_markers_win() {
        assert!(is_automated(&mark("Status changed.")));
        assert!(is_automated("<!-- gitoodo:lease v1\n{}\n-->\nWorker: w"));
        assert!(is_automated(
            "<!-- gitoodo:questions v2 id=\"q\" kind=\"worker\" -->\n1. Go? (yes/no)\n<!-- /gitoodo:questions -->"
        ));
        assert!(is_automated("x\n<!-- gitoodo:intake-rejected -->"));
        assert!(!is_automated("<!-- gitoodo:answer v2 id=\"q\" -->\n1 yes"));
        assert!(!is_automated(
            "<!-- gitoodo:forwarded v2 id=\"q\" -->\n<!-- gitoodo:questions v2 id=\"r\" kind=\"worker\" -->"
        ));
        assert!(!is_automated(
            "Back.\n\n<!-- gitoodo:instruction v2 -->\nDo it\n<!-- /gitoodo:instruction -->"
        ));
        assert!(!is_automated("1 yes"));
        assert!(!is_automated("Sounds good, gitoodo: go ahead"));
    }

    #[test]
    fn unmarked_legacy_notes_still_count_as_gitoodo() {
        assert!(is_automated(
            "gitoodo: dependencies closed or no blocking reason; blocked -> ready."
        ));
        assert!(is_automated(
            "Gitoodo could not bring this branch up to date with `dev`: conflicts in a.rs. Resolve them and push."
        ));
        assert!(is_automated(
            "Milestone v1 is closed; removed from it (backlog)."
        ));
    }

    #[test]
    fn mark_is_idempotent() {
        let once = mark("Done.");
        assert_eq!(mark(&once), once);
        assert!(once.ends_with(AUTO_MARKER));
    }

    #[test]
    fn a_person_is_the_login_without_a_marker() {
        assert!(by_person("Me", "1 yes", "me"));
        assert!(!by_person("me", &mark("note"), "me"));
        assert!(!by_person("other", "1 yes", "me"));
    }
}
