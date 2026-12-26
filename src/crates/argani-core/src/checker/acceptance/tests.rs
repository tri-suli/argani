use super::{Context, Document, EvidenceFile, JPEG, Moment, PNG, Report, check};
use crate::checker::{Environment, HumanAnswer, Redacted, Violation};

const VERIFICATION: &str = "## AC-1: One\n### Verification\nMethod: command\nRun: npm test\n\
    ## AC-2: Two\n### Verification\nMethod: agent-check\nCheck: x\nEvidence: quote, screenshot\n\
    ## AC-3: Three\n### Verification\nMethod: command\nRun: npm test\n\
    ## AC-4: Four\n### Verification\nMethod: human-action\n";
const COMMAND: &str = "Claim: One\nResult: PASS\nExit code: 0\nEvidence: output\n~~~\nok\n~~~";
const CHECKED: &str = "Claim: Two\nResult: PASS\nEvidence: quote a b.html:2\n~~~\ntwo\n~~~\n\
    Evidence: screenshot evidence/ac-2-page.png — the page";
const THIRD: &str = "Claim: Three\nResult: FAIL\nExit code: 124\nEvidence: output\n~~~\nx\n~~~";
const HUMAN: &str = "Claim: Four\nResult: FAIL\nEvidence: human 2\n~~~text\nbroken\n~~~";
const ANSWER: HumanAnswer<'static> = HumanAnswer {
    visit: 2,
    criterion: 4,
    passed: false,
    note: "broken\n",
};
const SCREENSHOT: EvidenceFile<'static> = EvidenceFile {
    path: "evidence/ac-2-page.png",
    size: 8,
    content: Some(PNG),
};

fn document(entries: [&str; 4]) -> String {
    let body: String = (1..)
        .zip(entries)
        .filter(|(_, entry)| !entry.is_empty())
        .map(|(number, entry)| format!("## AC-{number}\n{entry}\n\n"))
        .collect();
    format!("Round: 1\n\n{body}")
}

fn found(
    content: &str,
    evidence: &[EvidenceFile<'_>],
    answers: &[HumanAnswer<'_>],
) -> Vec<Violation> {
    let context = Context {
        verification: VERIFICATION,
        evidence,
        answers,
        ..Context::EMPTY
    };
    let environment = Environment {
        program_exists: &|_| true,
        screenshot_tool: true,
        recorded_criteria: &[2],
        working_file: &|path| (path == "a b.html").then(|| Redacted("one\ntwo\n".to_owned())),
    };
    let mut report = Report::new("review/round-1/acceptance.md".to_owned());
    check(
        1,
        &Document::read(content),
        &context,
        Moment::Write(&environment),
        &mut report,
    );
    report.found
}

fn keys(violations: &[Violation]) -> Vec<(&'static str, Option<u32>)> {
    violations.iter().map(|v| (v.key.name(), v.ac)).collect()
}

/// The violations when entry `number` is replaced, with all files and answers in place.
fn with(number: usize, entry: &str) -> Vec<(&'static str, Option<u32>)> {
    let mut entries = [COMMAND, CHECKED, THIRD, HUMAN];
    entries[number - 1] = entry;
    keys(&found(&document(entries), &[SCREENSHOT], &[ANSWER]))
}

#[test]
fn takes_no_quote_without_its_block() {
    let entry = CHECKED.replace("\n~~~\ntwo\n~~~", "");
    assert_eq!(with(2, &entry), [("evidence-missing", Some(2))]);
}

#[test]
fn takes_a_log_where_the_verification_asks_for_one() {
    let verification = VERIFICATION.replace("Evidence: quote, screenshot", "Evidence: log");
    let log = [EvidenceFile {
        path: "evidence/ac-2-run.log",
        size: 2,
        content: Some(b"ok"),
    }];
    let context = Context {
        verification: &verification,
        evidence: &log,
        ..Context::EMPTY
    };
    let content =
        "Round: 1\n## AC-2\nClaim: Two\nResult: PASS\nEvidence: log evidence/ac-2-run.log\n";
    let mut report = Report::new("acceptance.md".to_owned());
    check(
        1,
        &Document::read(content),
        &context,
        Moment::Audit,
        &mut report,
    );
    assert!(report.found.iter().all(|found| found.ac != Some(2)));
}

#[test]
fn passes_a_whole_round() {
    assert_eq!(with(1, COMMAND), []);
}

// req: FR-ART-013 AC 3
#[test]
fn refuses_a_pass_with_a_failing_exit_code() {
    let invalid = [("acceptance-result-invalid", Some(1))];
    assert_eq!(with(1, &COMMAND.replace("code: 0", "code: 1")), invalid);
    assert_eq!(with(1, &COMMAND.replace("code: 0", "code: x")), invalid);
    assert_eq!(with(1, &COMMAND.replace("Exit code: 0\n", "")), invalid);
    assert_eq!(
        with(1, &COMMAND.replace("code: 0", "code: 0\nExit code: 0")),
        invalid
    );
    assert_eq!(with(1, &COMMAND.replace("PASS", "OK")), invalid);
    assert_eq!(with(1, &COMMAND.replace("Result: PASS\n", "")), invalid);
}

#[test]
fn wants_the_claim_and_one_entry() {
    let claim = [("acceptance-claim-mismatch", Some(1))];
    assert_eq!(with(1, &COMMAND.replace("Claim: One\n", "")), claim);
    assert_eq!(with(1, &COMMAND.replace("One", "Uno")), claim);
    let twice = document([COMMAND, CHECKED, THIRD, HUMAN]) + &format!("## AC-1\n{COMMAND}\n");
    assert_eq!(
        keys(&found(&twice, &[SCREENSHOT], &[ANSWER])),
        [("acceptance-entry-missing", Some(1))]
    );
    // A criterion the verification does not know has no claim to repeat.
    let unknown = document([COMMAND, CHECKED, THIRD, HUMAN]) + "## AC-9\nClaim: x\nResult: PASS\n";
    assert_eq!(
        keys(&found(&unknown, &[SCREENSHOT], &[ANSWER])),
        [
            ("acceptance-claim-mismatch", Some(9)),
            ("evidence-missing", Some(9))
        ]
    );
}

#[test]
fn takes_only_whole_evidence_lines() {
    let missing = [("evidence-missing", Some(1))];
    for evidence in [
        "Evidence: output",
        "Evidence: output x\n~~~\nok\n~~~",
        "Evidence: video y",
        "Evidence: log",
        "Evidence: human x",
        "```\nEvidence: output\n```",
    ] {
        let entry = format!("Claim: One\nResult: PASS\nExit code: 0\n{evidence}");
        assert_eq!(with(1, &entry), missing, "{evidence}");
    }
    let missing = [
        ("evidence-missing", Some(2)),
        ("evidence-file-orphan", None),
    ];
    for screenshot in ["evidence/ac-2-page.png", "evidence/ac-2-page.png — "] {
        let entry = CHECKED.replace("evidence/ac-2-page.png — the page", screenshot);
        assert_eq!(with(2, &entry), missing, "{screenshot}");
    }
    for quote in [
        "a b.html",
        "a b.html:0",
        "a b.html:2-1",
        "a b.html:x",
        ":2",
        "a b.html:1-x",
        "a b.html:x-2",
    ] {
        let entry = CHECKED.replace("a b.html:2", quote);
        assert_eq!(with(2, &entry), [("evidence-missing", Some(2))], "{quote}");
    }
}

// req: FR-ART-013 AC 2
#[test]
fn does_not_compare_a_quote_again_once_the_file_has_changed() {
    let changed = CHECKED.replace("\ntwo\n", "\nTwo\n");
    let content = document([COMMAND, &changed, THIRD, HUMAN]);
    assert_eq!(
        with(2, &changed),
        [("evidence-quote-mismatch", Some(2))],
        "refused while it is written"
    );
    let context = Context {
        verification: VERIFICATION,
        evidence: &[SCREENSHOT],
        answers: &[ANSWER],
        ..Context::EMPTY
    };
    let mut report = Report::new("review/round-1/acceptance.md".to_owned());

    let read = Document::read(&content);
    check(1, &read, &context, Moment::Stage, &mut report);

    assert_eq!(keys(&report.found), []);
}

// req: FR-ART-013
#[test]
fn compares_only_the_quotes_being_recorded() {
    let mismatch = [("evidence-quote-mismatch", Some(2))];
    for (old, new) in [
        ("\ntwo\n", "\nTwo\n"),
        (".html:2", ".html:2-3"),
        ("a b.html", "c.html"),
    ] {
        assert_eq!(with(2, &CHECKED.replace(old, new)), mismatch, "{new}");
    }
    let both = CHECKED.replace(".html:2\n~~~\ntwo", ".html:1-2\n~~~\none\ntwo");
    assert_eq!(with(2, &both), []);
    let unrecorded = format!("{THIRD}\nEvidence: quote gone.html:1\n~~~\nx\n~~~");
    assert_eq!(with(3, &unrecorded), []);
}

// req: FR-ART-013 AC 4
#[test]
fn holds_human_evidence_against_the_answer() {
    let mismatch = [("evidence-human-mismatch", Some(4))];
    // The entry that repeats the answer passes.
    assert_eq!(with(4, HUMAN), []);
    for entry in [
        HUMAN.replace("FAIL", "PASS"),
        HUMAN.replace("broken", "fine"),
        HUMAN.replace("human 2", "human 3"),
        format!("{HUMAN}\nEvidence: human 2\n~~~\nbroken\n~~~"),
    ] {
        assert!(
            with(4, &entry).iter().all(|found| *found == mismatch[0]),
            "{entry}"
        );
        assert!(!with(4, &entry).is_empty(), "{entry}");
    }
    let elsewhere = format!("{COMMAND}\nEvidence: human 2");
    assert_eq!(with(1, &elsewhere), [("evidence-human-mismatch", Some(1))]);
    let passed = HumanAnswer {
        passed: true,
        note: "",
        ..ANSWER
    };
    let content = document([
        COMMAND,
        CHECKED,
        THIRD,
        "Claim: Four\nResult: PASS\nEvidence: human 2",
    ]);
    assert_eq!(found(&content, &[SCREENSHOT], &[passed]), []);
}

// req: FR-ART-013 AC 5
#[test]
fn waits_for_the_human_before_asking_for_the_entry() {
    let content = document([COMMAND, CHECKED, THIRD, ""]);
    assert_eq!(found(&content, &[SCREENSHOT], &[]), []);
    assert_eq!(
        keys(&found(&content, &[SCREENSHOT], &[ANSWER])),
        [("acceptance-entry-missing", Some(4))]
    );
}

// req: FR-ART-013 AC 6
#[test]
fn reports_every_fault_of_the_evidence_folder_at_once() {
    let content = document([
        &format!("{COMMAND}\nEvidence: log evidence/ac-1-output.log"),
        CHECKED,
        THIRD,
        HUMAN,
    ])
    .replace("ac-2-page.png", "ac-2-halaman-kontak.png");
    let file = |path, size, content| EvidenceFile {
        path,
        size,
        content,
    };
    let files = [
        file(
            "evidence/ac-2-halaman-kontak.png",
            6 * 1024 * 1024,
            Some(JPEG),
        ),
        file("evidence/Screenshot 1.PNG", 1, Some(PNG)),
        file("evidence/ac-3-catatan.log", 1, Some(b"x")),
        file("evidence/ac-1-output.log", 2, Some(b"\xff\xfe")),
    ];
    let violations = found(&content, &files, &[ANSWER]);
    let reported: Vec<(&str, String)> = violations
        .iter()
        .map(|v| (v.key.name(), v.message(argani_messages::Language::En)))
        .collect();
    for (rule, path) in [
        ("evidence-file-too-large", "ac-2-halaman-kontak.png"),
        ("evidence-file-name-invalid", "Screenshot 1.PNG"),
        ("evidence-file-orphan", "ac-3-catatan.log"),
        ("evidence-file-invalid", "ac-1-output.log"),
    ] {
        assert!(
            reported
                .iter()
                .any(|(key, text)| *key == rule && text.contains(path)),
            "{rule} {path}: {reported:?}"
        );
    }
    let other = document([COMMAND, CHECKED, THIRD, HUMAN]).replace("ac-2-page", "ac-3-page");
    let named = EvidenceFile {
        path: "evidence/ac-3-page.png",
        ..SCREENSHOT
    };
    assert_eq!(
        keys(&found(&other, &[named], &[ANSWER])),
        [("evidence-file-name-invalid", None)]
    );
}

#[test]
fn wants_a_name_of_lowercase_words_directly_in_evidence() {
    for path in [
        "evidence/ac-2.png",
        "evidence/ac-2-page",
        "evidence/ac-2-.png",
        "evidence/ac-2-page.PNG",
        "evidence/ac-x-page.png",
        "evidence/ac-2-a/page.png",
        "other/ac-2-page.png",
    ] {
        let content =
            document([COMMAND, CHECKED, THIRD, HUMAN]).replace("evidence/ac-2-page.png", path);
        let file = EvidenceFile { path, ..SCREENSHOT };
        assert_eq!(
            keys(&found(&content, &[file], &[ANSWER])),
            [("evidence-file-name-invalid", None)],
            "{path}"
        );
    }
}

// req: FR-ART-013 AC 7
#[test]
fn limits_the_output_block_and_asks_for_the_log() {
    let lines = |count: usize, width: usize| format!("{}\n", "x".repeat(width)).repeat(count);
    let entry = |output: &str, extra: &str| {
        document([
            &COMMAND.replace("ok\n~~~", &format!("{output}~~~{extra}")),
            CHECKED,
            THIRD,
            HUMAN,
        ])
    };
    let log = EvidenceFile {
        path: "evidence/ac-1-output.log",
        size: 300 * 1024,
        content: Some(b"x"),
    };
    let logged = "\nEvidence: log evidence/ac-1-output.log";
    let too_large = [("evidence-output-too-large", Some(1))];
    assert_eq!(
        keys(&found(
            &entry(&lines(5000, 60), ""),
            &[SCREENSHOT],
            &[ANSWER]
        )),
        too_large
    );
    assert_eq!(
        keys(&found(
            &entry(&lines(150, 2048), ""),
            &[SCREENSHOT],
            &[ANSWER]
        )),
        too_large
    );
    assert_eq!(
        found(
            &entry(&lines(200, 60), logged),
            &[SCREENSHOT, log],
            &[ANSWER]
        ),
        []
    );
    assert_eq!(
        keys(&found(
            &entry(&lines(201, 1), logged),
            &[SCREENSHOT, log],
            &[ANSWER]
        )),
        too_large
    );
}

#[test]
fn lets_a_failed_check_explain_missing_evidence() {
    let failed = "Claim: Two\nResult: FAIL\nExplanation: no page";
    let files: [EvidenceFile<'_>; 0] = [];
    let content = document([COMMAND, failed, THIRD, HUMAN]);
    assert_eq!(found(&content, &files, &[ANSWER]), []);
    for entry in [
        failed.replace("FAIL", "PASS"),
        failed.replace("no page", ""),
    ] {
        let content = document([COMMAND, &entry, THIRD, HUMAN]);
        let found = found(&content, &files, &[ANSWER]);
        assert_eq!(keys(&found), [("evidence-missing", Some(2))], "{entry}");
    }
}

// req: FR-ART-013 AC 8
#[test]
fn wants_items_under_request_deviations() {
    let whole = document([COMMAND, CHECKED, THIRD, HUMAN]) + "## Request deviations\n";
    let lawful = format!("{whole}- phone number left out\n=== END OF ACCEPTANCE ===\n");
    assert_eq!(found(&lawful, &[SCREENSHOT], &[ANSWER]), []);
    for body in ["", "None\n", "- TBD\n", "note\n", "```\n- x\n```\n"] {
        assert_eq!(
            keys(&found(&format!("{whole}{body}"), &[SCREENSHOT], &[ANSWER])),
            [("acceptance-deviation-invalid", None)],
            "{body}"
        );
    }
}

#[test]
fn passes_over_a_leftover_of_an_atomic_write() {
    let leftover = EvidenceFile {
        path: "evidence/.tmp-1-ab",
        size: 9 * 1024 * 1024,
        content: Some(b"\xff"),
    };
    let content = document([COMMAND, CHECKED, THIRD, HUMAN]);
    assert_eq!(found(&content, &[SCREENSHOT, leftover], &[ANSWER]), []);
}

#[test]
fn reports_a_heading_that_is_no_entry() {
    for heading in ["## AC-03", "## AC-0", "## AC-x", "## AC-1: One"] {
        let content = document([COMMAND, CHECKED, THIRD, HUMAN]) + heading + "\n";
        let found = found(&content, &[SCREENSHOT], &[ANSWER]);
        assert!(
            found.iter().any(
                |violation| violation.key.name() == "acceptance-entry-missing"
                    && !violation.message(argani_messages::Language::En).is_empty()
            ),
            "{heading}"
        );
    }
}

#[test]
fn reports_a_broken_evidence_line_beside_a_lawful_one() {
    for broken in [
        "video x",
        "quote a:9-1",
        "screenshot evidence/ac-1-a.png - b",
    ] {
        let entry = COMMAND.replace(
            "Evidence: output",
            &format!("Evidence: {broken}\nEvidence: output"),
        );
        assert_eq!(with(1, &entry), [("evidence-missing", Some(1))], "{broken}");
    }
}

#[test]
fn reads_each_quoted_file_once() {
    let read = std::cell::Cell::new(0);
    let entry = CHECKED.replace(
        "Evidence: screenshot",
        "Evidence: quote a b.html:1\n~~~\none\n~~~\nEvidence: screenshot",
    );
    let content = document([COMMAND, &entry, THIRD, HUMAN]);
    let context = Context {
        verification: VERIFICATION,
        evidence: &[SCREENSHOT],
        answers: &[ANSWER],
        ..Context::EMPTY
    };
    let environment = Environment {
        program_exists: &|_| true,
        screenshot_tool: true,
        recorded_criteria: &[2],
        working_file: &|_| {
            read.set(read.get() + 1);
            Some(Redacted("one\ntwo\n".to_owned()))
        },
    };
    let mut report = Report::new("acceptance.md".to_owned());
    check(
        1,
        &Document::read(&content),
        &context,
        Moment::Write(&environment),
        &mut report,
    );
    assert_eq!((report.found.len(), read.get()), (0, 1));
}

#[test]
fn accepts_each_size_limit_and_refuses_one_byte_more() {
    let output = |bytes: usize| {
        let block = format!("{}\n~~~", "x".repeat(bytes - 1));
        document([&COMMAND.replace("ok\n~~~", &block), CHECKED, THIRD, HUMAN])
    };
    assert_eq!(found(&output(200 * 1024), &[SCREENSHOT], &[ANSWER]), []);
    assert_eq!(
        keys(&found(&output(200 * 1024 + 1), &[SCREENSHOT], &[ANSWER])),
        [("evidence-output-too-large", Some(1))]
    );
    let whole = document([COMMAND, CHECKED, THIRD, HUMAN]);
    let sized = |size| EvidenceFile { size, ..SCREENSHOT };
    assert_eq!(found(&whole, &[sized(5 * 1024 * 1024)], &[ANSWER]), []);
    assert_eq!(
        keys(&found(&whole, &[sized(5 * 1024 * 1024 + 1)], &[ANSWER])),
        [("evidence-file-too-large", None)]
    );
    let photo = EvidenceFile {
        content: Some(JPEG),
        ..SCREENSHOT
    };
    assert_eq!(found(&whole, &[photo], &[ANSWER]), []);
}

#[test]
fn reads_the_answer_of_the_same_criterion_and_method_alone() {
    let other = |criterion| HumanAnswer {
        criterion,
        ..ANSWER
    };
    // An answer for another criterion asks for no entry of this one and proves nothing for it.
    let waiting = document([COMMAND, CHECKED, THIRD, ""]);
    assert_eq!(found(&waiting, &[SCREENSHOT], &[other(3)]), []);
    let whole = document([COMMAND, CHECKED, THIRD, HUMAN]);
    assert!(
        keys(&found(&whole, &[SCREENSHOT], &[other(3)]))
            .contains(&("evidence-human-mismatch", Some(4)))
    );
    // An answer recorded for a command does not make human evidence lawful there.
    let entry = format!(
        "{}\nEvidence: human 2\n~~~\nbroken\n~~~",
        COMMAND.replace("PASS", "FAIL")
    );
    let content = document([&entry, CHECKED, THIRD, HUMAN]);
    assert_eq!(
        keys(&found(&content, &[SCREENSHOT], &[ANSWER, other(1)])),
        [("evidence-human-mismatch", Some(1))]
    );
}

#[test]
fn quotes_a_broken_evidence_line_whole_and_once() {
    let message = |lines: &str| {
        let entry = COMMAND.replace("Evidence: output", &format!("{lines}Evidence: output"));
        let content = document([&entry, CHECKED, THIRD, HUMAN]);
        let found = found(&content, &[SCREENSHOT], &[ANSWER]);
        assert_eq!(keys(&found), [("evidence-missing", Some(1))], "{lines}");
        found[0].message(argani_messages::Language::En)
    };
    for broken in ["Evidence: video a", "Evidence:", "Evidence: output x"] {
        assert_eq!(
            message(&format!("{broken}\n{broken}\n")),
            format!(
                "AC-1: '{broken}' evidence is missing. Record evidence that can be checked again."
            )
        );
    }
}

#[test]
fn keeps_the_text_of_each_quoted_file_apart() {
    let entry = CHECKED.replace(
        "Evidence: screenshot",
        "Evidence: quote c.html:1\n~~~\nother\n~~~\nEvidence: screenshot",
    );
    let content = document([COMMAND, &entry, THIRD, HUMAN]);
    let context = Context {
        verification: VERIFICATION,
        evidence: &[SCREENSHOT],
        answers: &[ANSWER],
        ..Context::EMPTY
    };
    let environment = Environment {
        program_exists: &|_| true,
        screenshot_tool: true,
        recorded_criteria: &[2],
        working_file: &|path| {
            let text = if path == "c.html" {
                "other\n"
            } else {
                "one\ntwo\n"
            };
            Some(Redacted(text.to_owned()))
        },
    };
    let mut report = Report::new("acceptance.md".to_owned());
    check(
        1,
        &Document::read(&content),
        &context,
        Moment::Write(&environment),
        &mut report,
    );
    assert_eq!(report.found, []);
}

#[test]
fn refuses_a_log_that_could_not_be_read() {
    let entry = format!("{COMMAND}\nEvidence: log evidence/ac-1-output.log");
    let content = document([&entry, CHECKED, THIRD, HUMAN]);
    let log = EvidenceFile {
        path: "evidence/ac-1-output.log",
        size: 2,
        content: None,
    };
    assert_eq!(
        keys(&found(&content, &[SCREENSHOT, log], &[ANSWER])),
        [("evidence-file-invalid", Some(1))]
    );
}

#[test]
fn lets_only_an_agent_check_explain_missing_evidence() {
    let failed = "Claim: One\nResult: FAIL\nExit code: 1\nExplanation: broken";
    assert_eq!(with(1, failed), [("evidence-missing", Some(1))]);
}
