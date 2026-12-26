//! The findings that a spec check takes in.

use crate::stage::tests::*;

#[test]
fn a_spec_check_lists_the_findings_no_rework_has_handled() {
    // Round 1 found, the human reworked before the automatic rework ran.
    let early = Folder::built(&[])
        .reviewed(1, "CHANGES", "FAIL")
        .with("review/round-1/review-notes.txt", "not a review")
        .noted(2);
    let round_1 = [
        finding(1),
        Finding::Criterion {
            round: 1,
            criterion: 2,
        },
    ];
    assert_eq!(early.stage(), spec_check_of(2, &round_1));
    // A second note before the first is handled.
    let twice = early.noted(3);
    let mut three = round_1.to_vec();
    three.push(Finding::HumanNote { round: 2 });
    assert_eq!(twice.stage(), spec_check_of(3, &three));
    // The rework of round 3 handles them all.
    let handled = twice
        .checked(3)
        .with("build.md", build(&[3]))
        .reviewed(3, "CHANGES", "PASS")
        .noted(4);
    assert_eq!(handled.stage(), spec_check_of(4, &[finding(3)]));
}

#[test]
fn a_human_round_is_reviewed_after_its_rework_so_its_findings_need_a_later_one() {
    let folder = Folder::built(&[1, 3])
        .reviewed(1, "PASS", "PASS")
        .noted(2)
        .checked(2)
        .reviewed(2, "PASS", "FAIL")
        .noted(3)
        .checked(3)
        .with("build.md", build(&[2]));
    // The rework of round 2 took in its note but not what its reviewers found afterwards.
    let folder = folder.noted(4);
    assert_eq!(
        folder.stage(),
        spec_check_of(
            4,
            &[
                Finding::Criterion {
                    round: 2,
                    criterion: 2
                },
                Finding::HumanNote { round: 3 },
            ]
        )
    );
}

#[test]
fn a_rework_heading_without_a_passing_spec_check_handles_nothing() {
    let folder = Folder::built(&[])
        .reviewed(1, "CHANGES", "PASS")
        .noted(2)
        .with("build.md", build(&[2]))
        .noted(3);
    let expected = [finding(1), Finding::HumanNote { round: 2 }];
    assert_eq!(folder.stage(), spec_check_of(3, &expected));
}
