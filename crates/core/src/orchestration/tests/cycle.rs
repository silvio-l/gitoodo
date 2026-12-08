//! Dependency cycles (#2109): the question on the smallest issue, its answer carried out per
//! origin of the edge, and the cycle through a split that Gitoodo settles itself.

use super::*;

/// An approved issue (`ready`) with `body`; it has comments, so every pass reads them.
fn waiting(number: u64, body: &str) -> ManagedIssue {
    let mut issue = item(number, &["ready"]);
    issue.issue.body = format!("{LONG_BODY}\n\n{body}");
    issue.issue.comments = 1;
    issue
}

fn forge_with(issues: Vec<ManagedIssue>) -> Arc<Forge> {
    let forge = Arc::new(Forge::default());
    forge.0.lock().unwrap().issues = issues;
    forge
}

fn bodies(forge: &Arc<Forge>, number: u64) -> Vec<String> {
    forge
        .0
        .lock()
        .unwrap()
        .comments
        .get(&number)
        .map(|c| c.iter().map(|c| c.body.clone()).collect())
        .unwrap_or_default()
}

fn questions(forge: &Arc<Forge>, number: u64) -> Vec<crate::question::QuestionBlock> {
    bodies(forge, number)
        .iter()
        .flat_map(|b| crate::question::parse_questions(b))
        .filter(|b| b.id.starts_with("dep-cycle-"))
        .collect()
}

fn body_of(forge: &Arc<Forge>, number: u64) -> String {
    forge
        .0
        .lock()
        .unwrap()
        .issues
        .iter()
        .find(|i| i.issue.number == number)
        .unwrap()
        .issue
        .body
        .clone()
}

async fn pass(forge: &Arc<Forge>) {
    reconcile_with(forge, |_| {}).await;
}

/// The read model's view of `number`.
async fn model_of(forge: &Arc<Forge>, number: u64) -> super::super::read_model::IssueModel {
    let model = super::super::read_model::collect(
        forge.as_ref(),
        "a",
        "bot",
        &[],
        &[(repo(), super::super::config::RepoState::Active)],
        &[],
        &Config::default(),
        OffsetDateTime::now_utc(),
    )
    .await
    .unwrap();
    model[0]
        .issues
        .iter()
        .find(|i| i.number == number)
        .unwrap()
        .clone()
}

/// #3 waits for #5 (body), #5 for #4 (a person's comment), #4 for #3 (the forge): one question on
/// #3, the smallest issue, to the maintainer, naming every edge with its origin and offering each
/// one; it is not asked again while open, and the cycle shows as needing clarification.
#[tokio::test]
async fn a_cycle_is_asked_once_on_its_smallest_issue_with_its_edges() {
    let forge = forge_with(vec![
        waiting(3, "Depends on #5"),
        waiting(4, ""),
        waiting(5, ""),
    ]);
    reply(&forge, 5, "human", "Wartet auf #4");
    forge
        .0
        .lock()
        .unwrap()
        .blockers
        .insert(4, vec![("owner/repo".into(), 3)]);
    assert!(model_of(&forge, 4).await.cycle);
    pass(&forge).await;
    let asked = questions(&forge, 3);
    assert_eq!(asked.len(), 1, "one question");
    assert!(questions(&forge, 4).is_empty() && questions(&forge, 5).is_empty());
    let block = &asked[0];
    assert_eq!(block.id, "dep-cycle-1");
    assert_eq!(block.kind, crate::question::BlockKind::Clarification);
    assert_eq!(block.mention.as_deref(), Some("human"));
    let context = block.context.join("\n");
    for edge in [
        "#3 waits for #5 (line in the description)",
        "#5 waits for #4 (comment)",
        "#4 waits for #3 (forge)",
    ] {
        assert!(context.contains(edge), "{edge} in {context}");
    }
    let options: Vec<String> = block.questions[0]
        .options
        .iter()
        .flatten()
        .map(|o| o.label.clone())
        .collect();
    assert_eq!(
        options,
        [
            "#3 no longer waits for #5",
            "#5 no longer waits for #4",
            "#4 no longer waits for #3",
        ]
    );
    assert!(block.questions[0].recommended.is_empty());
    pass(&forge).await;
    pass(&forge).await;
    assert_eq!(questions(&forge, 3).len(), 1, "not asked again while open");
    // Nobody but a trusted person answers it.
    reply(&forge, 3, "stranger", "1a");
    pass(&forge).await;
    assert_eq!(questions(&forge, 3).len(), 1);
    assert!(body_of(&forge, 3).contains("Depends on #5"));
}

/// The answer takes out a line in the description by editing it.
#[tokio::test]
async fn an_answer_removes_a_description_line() {
    let forge = forge_with(vec![
        waiting(1, "Depends on #2 and #9 (shared index)"),
        waiting(2, "Blocked by #1"),
    ]);
    pass(&forge).await;
    // Options in the cycle's order: a) #1 -> #2, b) #2 -> #1.
    reply(&forge, 1, "human", "1a");
    pass(&forge).await;
    assert!(
        body_of(&forge, 1).ends_with("Depends on #9 (shared index)"),
        "{}",
        body_of(&forge, 1)
    );
    assert!(body_of(&forge, 2).contains("Blocked by #1"));
    let notes = bodies(&forge, 1);
    assert!(
        notes
            .last()
            .unwrap()
            .contains("After @human's answer #1 no longer waits for #2")
    );
    assert!(!model_of(&forge, 1).await.cycle);
    // Carried out once: no new question, no second note.
    let count = notes.len();
    pass(&forge).await;
    assert_eq!(bodies(&forge, 1).len(), count);
}

/// The answer takes out a forge dependency through the forge.
#[tokio::test]
async fn an_answer_removes_a_forge_dependency() {
    let forge = forge_with(vec![waiting(1, "Depends on #2"), waiting(2, "")]);
    forge
        .0
        .lock()
        .unwrap()
        .blockers
        .insert(2, vec![("owner/repo".into(), 1), ("owner/repo".into(), 7)]);
    pass(&forge).await;
    reply(&forge, 1, "human", "1b");
    pass(&forge).await;
    assert_eq!(
        forge.0.lock().unwrap().blockers[&2],
        [("owner/repo".to_owned(), 7)]
    );
    assert!(body_of(&forge, 1).contains("Depends on #2"));
    assert!(!model_of(&forge, 2).await.cycle);
}

/// A line in a person's comment stays (Gitoodo does not edit it) and counts no more after the
/// answer; a person naming the dependency again later brings it back.
#[tokio::test]
async fn an_answer_passes_over_a_comment_line() {
    let forge = forge_with(vec![waiting(1, "Depends on #2"), waiting(2, "")]);
    reply(&forge, 2, "maintainer2", "Depends on #1");
    pass(&forge).await;
    reply(&forge, 1, "human", "1b");
    pass(&forge).await;
    let notes = bodies(&forge, 2);
    assert_eq!(notes[0], "Depends on #1", "the person's comment stays");
    assert!(
        notes
            .last()
            .unwrap()
            .contains("<!-- gitoodo:dep-skip owner/repo#1 -->")
    );
    let two = model_of(&forge, 2).await;
    assert!(!two.cycle);
    assert!(two.dependencies.is_empty(), "{:?}", two.dependencies);
    reply(&forge, 2, "maintainer2", "Blocked by #1");
    assert!(model_of(&forge, 2).await.cycle, "named again");
}

/// A cycle with more edges than options is asked in steps: three edges and "another edge", whose
/// answer asks again with the rest; then the chosen edge goes.
#[tokio::test]
async fn a_large_cycle_is_asked_in_steps() {
    let forge = forge_with(vec![
        waiting(1, "Depends on #2"),
        waiting(2, "Depends on #3"),
        waiting(3, "Depends on #4"),
        waiting(4, "Depends on #5"),
        waiting(5, "Depends on #1"),
    ]);
    pass(&forge).await;
    let first = questions(&forge, 1);
    let labels = |block: &crate::question::QuestionBlock| -> Vec<String> {
        block.questions[0]
            .options
            .iter()
            .flatten()
            .map(|o| o.label.clone())
            .collect()
    };
    assert_eq!(
        labels(&first[0]),
        [
            "#1 no longer waits for #2",
            "#2 no longer waits for #3",
            "#3 no longer waits for #4",
            "Another edge",
        ]
    );
    reply(&forge, 1, "human", "1d");
    pass(&forge).await;
    let second = questions(&forge, 1);
    assert_eq!(second.len(), 2);
    assert_eq!(second[1].id, "dep-cycle-2");
    assert_eq!(
        labels(&second[1]),
        ["#4 no longer waits for #5", "#5 no longer waits for #1"]
    );
    assert!(second[1].context.iter().any(|c| c.starts_with("Step 2")));
    reply(&forge, 1, "human", "1b");
    pass(&forge).await;
    assert!(!body_of(&forge, 5).contains("#1"));
    assert!(body_of(&forge, 4).contains("Depends on #5"));
    assert_eq!(questions(&forge, 1).len(), 2, "no further question");
}

/// The smallest issue of a cycle is still in the intake: the question waits for its approval,
/// then it is asked there even though a stranger wrote it (the exception to spec 5.3).
#[tokio::test]
async fn a_foreign_contribution_gets_the_question_after_its_approval() {
    let mut foreign = waiting(1, "Depends on #2");
    foreign.issue.labels.clear();
    foreign.issue.author = "stranger".into();
    let forge = forge_with(vec![foreign, waiting(2, "Depends on #1")]);
    pass(&forge).await;
    assert!(questions(&forge, 1).is_empty(), "approval first");
    reply(&forge, 1, "human", "1 yes");
    pass(&forge).await;
    pass(&forge).await;
    assert_eq!(questions(&forge, 1).len(), 1);
}

/// A parent waits for its open part, which waits for the parent: Gitoodo wrote the parent's
/// wait, so it does not count. No question; a note on the parent once; the parent is ready and
/// the dispatcher takes it, while the part waits for it.
#[tokio::test]
async fn a_cycle_through_a_split_settles_itself() {
    let mut part = own_part(11, 10, None);
    part.issue.body.push_str("\n\nDepends on #10");
    part.issue.comments = 1;
    let forge = forge_with(vec![waiting(10, ""), part]);
    pass(&forge).await;
    pass(&forge).await;
    assert!(questions(&forge, 10).is_empty() && questions(&forge, 11).is_empty());
    let notes: Vec<String> = bodies(&forge, 10)
        .into_iter()
        .filter(|b| b.contains("<!-- gitoodo:cycle-part owner/repo#11 -->"))
        .collect();
    assert_eq!(notes.len(), 1, "noted once");
    assert!(notes[0].contains("#11 is an open part of this issue"));
    let parent = model_of(&forge, 10).await;
    assert!(!parent.cycle);
    assert_eq!(parent.cycle_parts, [11]);
    assert_eq!(parent.readiness, super::super::read_model::Readiness::Ready);
    let child = model_of(&forge, 11).await;
    assert_eq!(
        child.readiness,
        super::super::read_model::Readiness::Blocked
    );
    // The claim follows the read model.
    let model = super::super::read_model::collect(
        forge.as_ref(),
        "a",
        "bot",
        &[],
        &[(repo(), super::super::config::RepoState::Active)],
        &[],
        &Config::default(),
        OffsetDateTime::now_utc(),
    )
    .await
    .unwrap();
    let writer = Writer::default();
    let targets = [target(&forge)];
    assert!(
        writer
            .next(&targets, &Config::default(), "w0", "local")
            .await
            .unwrap()
            .is_none(),
        "without the read model the parent waits for its part"
    );
    writer.note_focus(&model);
    let taken = writer
        .next(&targets, &Config::default(), "w1", "local")
        .await
        .unwrap()
        .expect("the parent starts");
    assert_eq!(taken.issue.number, 10);
}
