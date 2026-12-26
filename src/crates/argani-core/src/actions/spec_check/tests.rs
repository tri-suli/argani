use super::super::testing::fixture;
use crate::actions::Refusal;
use crate::stage::tests::Folder;

#[test]
fn keeps_each_copy_once_and_only_during_a_spec_check() {
    let folder = Folder::built(&[1])
        .reviewed(1, "CHANGES", "PASS")
        .checked(1);
    let fixture = fixture(folder.opened(2));
    let actions = fixture.actions();
    let before = fixture.artifacts();
    actions.keep_spec_copies(&fixture.task).unwrap();
    assert_eq!(fixture.artifacts(), before);

    actions.rework(&fixture.task, "note").unwrap();
    let (spec, verification) = (fixture.read("spec.md"), fixture.read("verification.md"));
    let stage = actions.keep_spec_copies(&fixture.task).unwrap();
    assert_eq!(stage.name(), "needs-spec-check");
    assert_eq!(fixture.read("review/round-3/spec-before.md"), spec);
    assert_eq!(
        fixture.read("review/round-3/verification-before.md"),
        verification
    );
    // The writer changes the spec; the copy stays what it was.
    fixture.put("spec.md", "changed\n");
    actions.keep_spec_copies(&fixture.task).unwrap();
    assert_eq!(fixture.read("review/round-3/spec-before.md"), spec);
    // A copy is enough for a second note to be taken.
    assert!(!matches!(
        actions.rework(&fixture.task, "more"),
        Err(crate::actions::Error::Refused(
            Refusal::ReworkNoReview { .. }
        ))
    ));
}
