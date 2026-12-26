use super::{Context, Document, Method, Moment, Report, check, entries};
use crate::checker::{Environment, Violation};

const INTENT: &str = "## Acceptance criteria\n1. [ ] One\n2. [ ] Two\n3. [ ] Three\n";
const LOGO: &str =
    "Method: agent-check\nCheck: logo tampil di kepala halaman\nEvidence: screenshot";
const HUMAN: &str = "Method: human-action\nReason: privileged-access\n\
    Searched: README.md#testing, scripts/, docs/deploy.md — tidak ada cara tanpa sudo\n\
    Steps: jalankan sudo systemctl restart app, lalu buka /health";

fn entry(heading: &str, verification: &str) -> String {
    format!(
        "## {heading}\n### Reasoning\nObservable: a\nRationale: b\nFails when: c\n\
         ### Verification\n{verification}\n"
    )
}

fn found(content: &str, intent: &str, reasons: &[&str]) -> Vec<Violation> {
    let context = Context {
        intent,
        human_reasons: reasons,
        ..Context::EMPTY
    };
    let environment = Environment {
        program_exists: &|program| program == "npm",
        screenshot_tool: true,
        recorded_criteria: &[],
        working_file: &|_| None,
    };
    let mut report = Report::new("verification.md".to_owned());
    check(
        &Document::read(content),
        &Document::read(context.spec),
        &context,
        Moment::Write(&environment),
        &mut report,
    );
    report.found
}

/// The rules and criteria reported for the one entry of a one-criterion intent.
fn single(body: &str) -> Vec<(&'static str, Option<u32>)> {
    keys(&found(body, "## Acceptance criteria\n1. [ ] One\n", &[]))
}

fn keys(violations: &[Violation]) -> Vec<(&'static str, Option<u32>)> {
    violations.iter().map(|v| (v.key.name(), v.ac)).collect()
}

fn of(verification: &str) -> Vec<(&'static str, Option<u32>)> {
    single(&entry("AC-1: One", verification))
}

// req: FR-ART-027 AC 3, FR-ART-027 AC 8
#[test]
fn reads_the_method_of_every_lawful_entry() {
    let content = entry("AC-1: One", "Method: command\nRun: npm test -- totals")
        + &entry("AC-2: Two", LOGO)
        + &entry("AC-3: Three", HUMAN);
    assert_eq!(found(&content, INTENT, &[]), []);
    let document = Document::read(&content);
    let methods: Vec<_> = entries(&document).iter().map(|e| e.method()).collect();
    assert_eq!(
        methods,
        [Method::Command, Method::AgentCheck, Method::HumanAction].map(Some)
    );
}

// req: FR-ART-027, FR-ART-027 AC 1
#[test]
fn reports_missing_double_and_unknown_entries() {
    let command = "Method: command\nRun: npm test";
    let content = entry("AC-1: One", command)
        + &entry("AC-1: One", command)
        + &entry("AC-4: Four", command)
        + &entry("AC-x: Nothing", command)
        + "## AC-2 without a claim\n## Notes\n";
    let problems = found(&content, INTENT, &[]);
    assert_eq!(
        keys(&problems),
        [Some(1), Some(2), Some(3), Some(4), None, None].map(|n| ("verification-entry-missing", n))
    );
}

// req: FR-ART-027 AC 7
#[test]
fn wants_reasoning_before_verification_with_its_three_lines() {
    let method = "### Verification\nMethod: command\nRun: npm test\n";
    let lines = "Observable: a\nRationale: b\nFails when: c\n";
    for body in [
        format!("### Reasoning\nObservable: a\nRationale: b\n{method}"),
        format!("{method}### Reasoning\n{lines}"),
        format!("### Reasoning\nRationale: b\nObservable: a\nFails when: c\n{method}"),
        format!("### Reasoning\n{lines}More prose\n{method}"),
        format!("### Reasoning\nObservable: TBD\nRationale: b\nFails when: c\n{method}"),
        format!("### Reasoning\n```\n{lines}```\n{method}"),
        method.to_owned(),
        format!("### Reasoning\n{lines}Method: command\nRun: npm test\n"),
    ] {
        let found = single(&format!("## AC-1: One\n{body}"));
        assert_eq!(
            found.first(),
            Some(&("verification-reasoning-invalid", Some(1))),
            "{body}"
        );
    }
}

// req: FR-ART-027 AC 12
#[test]
fn refuses_fields_of_another_method_and_a_second_method() {
    for body in [
        format!("{HUMAN}\nRun: npm test"),
        "Method: agent-check\nCheck: x\nEvidence: log\nRun: npm test".to_owned(),
        "Method: command\nRun: npm test\nCheck: x".to_owned(),
        "Method: command\nRun: npm test\nEvidence: log".to_owned(),
        "Method: command\nRun: npm test\nSteps: x".to_owned(),
        "Method: command\nRun: npm test\nRun: npm test".to_owned(),
        "Method: script\nRun: npm test".to_owned(),
        "Run: npm test".to_owned(),
    ] {
        assert_eq!(of(&body), [("ac-method-invalid", Some(1))], "{body}");
    }
    let above = "## AC-1: One\nMethod: command\nRun: npm test\n\
        ### Reasoning\nObservable: a\nRationale: b\nFails when: c\n### Verification\n";
    assert_eq!(single(above), [("ac-method-invalid", Some(1))]);
}

// req: FR-ART-027, FR-ART-027 AC 2
#[test]
fn refuses_manual_and_empty_run_or_check() {
    for method in ["manual", "Manual", "MANUAL"] {
        assert_eq!(
            of(&format!("Method: {method}")),
            [("ac-verify-manual", Some(1))]
        );
    }
    for body in [
        "Method: command",
        "Method: command\nRun: ``",
        "Method: command\nRun: none",
        "Method: agent-check\nEvidence: log",
    ] {
        assert_eq!(of(body), [("ac-verify-missing", Some(1))], "{body}");
    }
}

// req: FR-ART-027 AC 4, FR-ART-027 AC 5
#[test]
fn refuses_a_check_that_is_empty_or_names_a_human() {
    let check = |text: &str| {
        of(&format!(
            "Method: agent-check\nCheck: {text}\nEvidence: log"
        ))
    };
    assert_eq!(check("TBD"), [("ac-verify-missing", Some(1))]);
    for text in [
        "Manusia memeriksa tampilan halaman",
        "Dibuka SECARA MANUAL.",
        "verified by a human",
        "compare the pages by hand, then stop",
    ] {
        assert_eq!(check(text), [("ac-check-names-human", Some(1))], "{text}");
    }
    for text in ["buku manual tersedia", "the manuallyOpened flag is set"] {
        assert_eq!(check(text), [], "{text}");
    }
}

// req: FR-ART-027
#[test]
fn wants_known_evidence_kinds() {
    for evidence in [
        "",
        "\nEvidence:",
        "\nEvidence: log, video",
        "\nEvidence: log,",
    ] {
        assert_eq!(
            of(&format!("Method: agent-check\nCheck: x{evidence}")),
            [("ac-evidence-kind-invalid", Some(1))],
            "{evidence}"
        );
    }
    assert_eq!(
        of("Method: agent-check\nCheck: x\nEvidence: output, quote,log, screenshot"),
        []
    );
}

// req: FR-ART-027 AC 9, FR-ART-027 AC 10, FR-ART-027 AC 11
#[test]
fn judges_the_reason_and_the_search_of_a_human_action() {
    let intent = "## Acceptance criteria\n1. [ ] One\n";
    let with = |body: String, reasons: &[&str]| found(&entry("AC-1: One", &body), intent, reasons);
    let searched =
        "Searched: README.md#testing, scripts/, docs/deploy.md — tidak ada cara tanpa sudo";
    for body in [
        HUMAN.replace(searched, ""),
        HUMAN.replace(searched, "Searched: TBD"),
    ] {
        let found = with(body, &[]);
        assert_eq!(keys(&found), [("ac-human-action-invalid", Some(1))]);
        assert!(
            found[0]
                .message(argani_messages::Language::En)
                .contains("Searched:")
        );
    }
    let slow = HUMAN.replace("privileged-access", "slow-network");
    let found = with(slow, &[]);
    assert_eq!(keys(&found), [("ac-human-reason-invalid", Some(1))]);
    assert!(
        found[0]
            .message(argani_messages::Language::En)
            .contains("slow-network")
    );
    let lab = HUMAN.replace("privileged-access", "lab-instrument");
    assert_eq!(with(lab, &["lab-instrument"]), []);
    for body in [
        HUMAN.replace("Reason: privileged-access", ""),
        format!("{HUMAN}\nReason: credentials"),
    ] {
        assert_eq!(
            keys(&with(body, &[])),
            [("ac-human-reason-invalid", Some(1))]
        );
    }
}

// req: FR-ART-008 AC 1, FR-ART-008 AC 2, FR-ART-008 AC 3
#[test]
fn finds_the_program_without_running_it() {
    let run = |command: &str, areas: &str| {
        let spec = format!("## Affected areas\n{areas}\n");
        let context = Context {
            intent: "## Acceptance criteria\n1. [ ] One\n2. [ ] Two\n",
            spec: &spec,
            ..Context::EMPTY
        };
        let environment = Environment {
            program_exists: &|program| program == "npm",
            screenshot_tool: true,
            recorded_criteria: &[],
            working_file: &|_| None,
        };
        let content = entry("AC-1: One", "Method: command\nRun: npm test")
            + &entry("AC-2: Two", &format!("Method: command\nRun: {command}"));
        let mut report = Report::new("verification.md".to_owned());
        check(
            &Document::read(&content),
            &Document::read(context.spec),
            &context,
            Moment::Action(&environment),
            &mut report,
        );
        report.found
    };
    let unknown = run("halaman kontak tampil benar", "- None");
    assert_eq!(keys(&unknown), [("ac-command-not-found", Some(2))]);
    assert!(
        unknown[0]
            .message(argani_messages::Language::En)
            .contains("'halaman'")
    );

    let script = "./scripts/check-links.sh";
    for areas in [
        "- scripts/check-links.sh (dibuat)",
        "- `scripts/check-links.sh`: baru",
        "- ./scripts/check-links.sh, baru",
    ] {
        assert_eq!(run(script, areas), [], "{areas}");
    }
    for areas in [
        "- None",
        "- `scripts/check-links.sh",
        "scripts/check-links.sh",
        "- ",
    ] {
        assert_eq!(run(script, areas).len(), 1, "{areas}");
    }
    assert_eq!(run("CI=1 npm test -- totals", "- None"), []);
    assert_eq!(run("test -f index.html", "- None"), []);
    assert_eq!(run("X=1", "- None").len(), 1);
}

// req: FR-ART-027 AC 6
#[test]
fn wants_the_entries_in_the_order_of_the_criteria() {
    let command = "Method: command\nRun: npm test";
    let content = entry("AC-2: Two", command) + &entry("AC-1: One", command);
    let intent = "## Acceptance criteria\n1. [ ] One\n2. [ ] Two\n";
    assert_eq!(
        keys(&found(&content, intent, &[])),
        [("verification-order-invalid", Some(1))]
    );
}

#[test]
fn reports_a_heading_that_is_no_entry() {
    for heading in ["## AC-9", "## AC-03: c", "## AC-0: c", "## AC-x: c"] {
        let content = entry("AC-1: One", "Method: command\nRun: npm test") + heading + "\n";
        let found = found(&content, "## Acceptance criteria\n1. [ ] One\n", &[]);
        assert_eq!(found.len(), 1, "{heading}");
        assert_eq!(found[0].key.name(), "verification-entry-missing");
        assert!(
            found[0]
                .message(argani_messages::Language::En)
                .contains(&heading[3..])
        );
    }
}

#[test]
fn finds_a_phrase_across_double_spaces() {
    let body = "Method: agent-check\nCheck: diuji secara  manual\nEvidence: log";
    assert_eq!(of(body), [("ac-check-names-human", Some(1))]);
}

#[test]
fn lists_no_path_from_a_code_block() {
    let context = Context {
        intent: "## Acceptance criteria\n1. [ ] One\n",
        spec: "## Affected areas\n```\n- tools/x.sh\n```\n",
        ..Context::EMPTY
    };
    let environment = Environment {
        program_exists: &|_| false,
        screenshot_tool: true,
        recorded_criteria: &[],
        working_file: &|_| None,
    };
    let content = entry("AC-1: One", "Method: command\nRun: tools/x.sh");
    let mut report = Report::new("verification.md".to_owned());
    check(
        &Document::read(&content),
        &Document::read(context.spec),
        &context,
        Moment::Action(&environment),
        &mut report,
    );
    assert_eq!(keys(&report.found), [("ac-command-not-found", Some(1))]);
}

#[test]
fn knows_all_ten_phrases_and_wants_steps() {
    for phrase in [
        "oleh Manusia",
        "Manusia memeriksa",
        "Manusia menguji",
        "secara manual",
        "diperiksa manual",
        "by a human",
        "a human checks",
        "human verifies",
        "manually",
        "by hand",
    ] {
        let body = format!("Method: agent-check\nCheck: {phrase}\nEvidence: log");
        assert_eq!(of(&body), [("ac-check-names-human", Some(1))], "{phrase}");
    }
    let empty = HUMAN.replace(
        "Steps: jalankan sudo systemctl restart app, lalu buka /health",
        "Steps:",
    );
    assert_eq!(of(&empty), [("ac-human-action-invalid", Some(1))]);
    assert_eq!(
        of(&HUMAN.replace("privileged-access", "external-device")),
        []
    );
}

#[test]
fn knows_the_built_in_reasons_as_they_are_spelled() {
    for reason in ["external-device", "privileged-access", "credentials"] {
        assert_eq!(
            of(&HUMAN.replace("privileged-access", reason)),
            [],
            "{reason}"
        );
    }
}

#[test]
fn asks_for_a_capture_tool_only_for_a_screenshot() {
    let found = |evidence: &str| {
        let context = Context {
            intent: "## Acceptance criteria\n1. [ ] One\n",
            ..Context::EMPTY
        };
        let environment = Environment {
            program_exists: &|_| true,
            screenshot_tool: false,
            recorded_criteria: &[],
            working_file: &|_| None,
        };
        let body = format!("Method: agent-check\nCheck: x\nEvidence: {evidence}");
        let content = entry("AC-1: One", &body);
        let mut report = Report::new("verification.md".to_owned());
        let spec = Document::read(context.spec);
        let moment = Moment::Write(&environment);
        check(
            &Document::read(&content),
            &spec,
            &context,
            moment,
            &mut report,
        );
        keys(&report.found)
    };
    assert_eq!(found("log"), []);
    assert_eq!(
        found("screenshot"),
        [("screenshot-tool-not-found", Some(1))]
    );
}
