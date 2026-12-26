use argani_messages::Language;

use super::corpus::tests::{fixtures, read};

use super::document::Document;
use super::{Artifact, Context, Environment, Gate, Moment, Source, Violation, check, template};

fn environment() -> Environment<'static> {
    Environment {
        program_exists: &|_| true,
        screenshot_tool: true,
        recorded_criteria: &[1],
        working_file: &|_| None,
    }
}

fn keys(violations: &[Violation]) -> Vec<&'static str> {
    violations.iter().map(|v| v.key.name()).collect()
}

fn at_stage(artifact: &Artifact, content: &str, context: &Context<'_>) -> Vec<Violation> {
    check(
        artifact,
        Source::Bytes(content.as_bytes()),
        context,
        Moment::Stage,
    )
}

fn text(name: &str) -> String {
    String::from_utf8_lossy(&read(name)).into_owned()
}

fn every_artifact() -> [Artifact; 11] {
    let gate = |gate| Artifact::Return { gate, number: 1 };
    [
        Artifact::Intent,
        Artifact::Spec,
        Artifact::Verification,
        Artifact::Plan,
        Artifact::Build,
        Artifact::Decision,
        Artifact::Review {
            round: 1,
            checklist: "code".to_owned(),
        },
        Artifact::Acceptance { round: 1 },
        Artifact::SpecCheck { round: 1 },
        gate(Gate::Intent),
        gate(Gate::Spec),
    ]
}

/// Puts plain content where the template leaves a placeholder.
fn filled(artifact: &Artifact) -> String {
    let mut content = template(artifact).to_owned();
    for (placeholder, value) in [
        ("<judul>", "Halaman kontak"),
        ("<low|medium|high>", "low"),
        ("<YYYY-MM-DD>", "2026-12-03"),
        ("<klaim>", "Halaman kontak ada"),
        ("<perintah>", "npm test"),
        ("<N>", "1"),
        ("<n>", "1"),
        ("<bagian atau AC-n>", "AC-1"),
    ] {
        content = content.replace(placeholder, value);
    }
    for placeholder in super::template::placeholders(template(artifact)) {
        content = content.replace(placeholder, "isi");
    }
    content
}

// req: NFR-ART-005
#[test]
fn every_template_passes_once_filled_in() {
    let intent = filled(&Artifact::Intent);
    let spec = filled(&Artifact::Spec);
    let verification = filled(&Artifact::Verification);
    let before = verification.replace("npm test", "pytest");
    let context = Context {
        intent: &intent,
        spec: &spec,
        verification: &verification,
        spec_before: Some(&spec),
        verification_before: Some(&before),
        task_files: &["intent.md"],
        ..Context::default()
    };
    let environment = environment();
    for artifact in every_artifact() {
        let content = filled(&artifact);
        let source = Source::Bytes(content.as_bytes());
        // The spec gate returns a spec that exists, before there is a plan.
        for moment in [Moment::Write(&environment), Moment::Stage] {
            assert_eq!(
                check(&artifact, source, &context, moment),
                [],
                "{artifact:?}"
            );
        }
    }
}

#[test]
fn every_template_left_unfilled_is_refused() {
    for artifact in every_artifact() {
        // Review files have no placeholder rule: the hook and the verdict rules judge them.
        if matches!(artifact, Artifact::Review { .. }) {
            continue;
        }
        let found = at_stage(&artifact, template(&artifact), &Context::default());
        assert!(!found.is_empty(), "{artifact:?}");
    }
}

// req: FR-ART-019
#[test]
fn reports_a_missing_or_unreadable_file_alone() {
    for (source, rule) in [
        (Source::Missing, "file-missing"),
        (Source::Unreadable, "file-unreadable"),
        (Source::Bytes(b"# Plan: \xff"), "file-unreadable"),
    ] {
        let found = check(&Artifact::Plan, source, &Context::default(), Moment::Stage);
        assert_eq!(keys(&found), [rule]);
        assert!(found[0].message(Language::En).starts_with("plan.md"));
    }
}

// req: FR-ART-019 AC 1, FR-ART-019 AC 2
#[test]
fn reports_every_broken_rule_at_once_in_the_project_language() {
    let content = text("intent/valid-contact-page.md")
        .replace("Risk: low\n", "")
        .replace("## Problem", "## Masalah")
        .replace("=== END OF INTENT ===", "");
    let found = at_stage(&Artifact::Intent, &content, &Context::default());
    assert_eq!(
        keys(&found),
        ["closing-line-missing", "section-missing", "risk-invalid"]
    );
    let indonesian = found[1].message(Language::Id);
    assert!(
        indonesian.starts_with("Bagian '## Problem' tidak ada"),
        "{indonesian}"
    );
}

#[test]
fn wants_the_checkbox_and_the_title_of_the_kind() {
    let intent = text("intent/valid-contact-page.md");
    let context = Context::default();
    for (old, new, rule) in [
        ("2. [ ] ", "2. ", "ac-shape-invalid"),
        (
            "2. [ ] Halaman kontak memakai tata letak situs",
            "2. [ ] ",
            "ac-shape-invalid",
        ),
        ("# Intent:", "# Spec:", "title-invalid"),
    ] {
        let content = intent.replace(old, new);
        assert_eq!(
            keys(&at_stage(&Artifact::Intent, &content, &context)),
            [rule]
        );
    }
}

// req: FR-ART-003 AC 2
#[test]
fn does_not_read_a_heading_inside_a_code_block() {
    let content = text("spec/invalid-summary-only-in-code-block.md");
    let found = at_stage(&Artifact::Spec, &content, &Context::default());
    assert_eq!(keys(&found), ["section-missing"]);
}

// req: FR-ART-003 AC 3
#[test]
fn refuses_front_matter_and_placeholders_but_not_other_angle_brackets() {
    let intent = |name: &str| {
        let found = at_stage(&Artifact::Intent, &text(name), &Context::default());
        keys(&found)
    };
    assert!(intent("intent/invalid-front-matter.md").contains(&"title-invalid"));
    assert_eq!(
        intent("intent/invalid-placeholder.md"),
        ["placeholder-left"]
    );
    let review = Artifact::Review {
        round: 1,
        checklist: "ux".to_owned(),
    };
    let found = at_stage(
        &review,
        &text("review/valid-changes.md"),
        &Context::default(),
    );
    assert_eq!(found, []);
}

// req: FR-ART-004 AC 1, FR-ART-004 AC 2, FR-ART-005 AC 3, FR-ART-026 AC 1
#[test]
fn accepts_the_lawful_intent_and_wants_its_risk() {
    let intent = text("intent/valid-contact-page.md")
        .replace(
            "Formulir kontak mengirim pesan ke alamat proyek",
            "Total dibulatkan ke dua desimal",
        )
        .replace(
            "2. [ ] Halaman kontak memakai tata letak situs",
            "2. [x] Logo tampil di kepala halaman",
        );
    let context = Context::default();
    assert_eq!(at_stage(&Artifact::Intent, &intent, &context), []);
    let without = intent.replace("Risk: low\n", "");
    assert_eq!(
        keys(&at_stage(&Artifact::Intent, &without, &context)),
        ["risk-invalid"]
    );
    let translated = intent.replace("## Problem", "## Masalah");
    assert_eq!(
        keys(&at_stage(&Artifact::Intent, &translated, &context)),
        ["section-missing"]
    );
}

// req: FR-ART-005 AC 2
#[test]
fn names_the_criterion_that_holds_its_verification() {
    let content = text("intent/valid-contact-page.md").replace(
        "Formulir kontak mengirim pesan ke alamat proyek",
        "Total dibulatkan ke dua desimal — verify: npm test -- totals",
    );
    let found = at_stage(&Artifact::Intent, &content, &Context::default());
    assert_eq!(keys(&found), ["ac-verify-in-intent"]);
    assert_eq!(found[0].ac, Some(1));
    assert!(found[0].message(Language::En).starts_with("AC-1 "));
}

// req: FR-ART-006 AC 1, FR-ART-006 AC 2
#[test]
fn limits_the_criteria_to_the_project_limit() {
    let intent = |count: usize| {
        let criteria: String = (1..=count).map(|n| format!("{n}. [ ] c\n")).collect();
        text("intent/valid-contact-page.md").replace(
            "1. [ ] Formulir kontak mengirim pesan ke alamat proyek\n2. [ ] Halaman kontak memakai tata letak situs\n",
            &criteria,
        )
    };
    let found = |count, criteria_limit| {
        let context = Context {
            criteria_limit,
            ..Context::default()
        };
        at_stage(&Artifact::Intent, &intent(count), &context)
    };
    assert_eq!(found(10, None), []);
    assert_eq!(found(5, Some(5)), []);
    assert_eq!(keys(&found(6, Some(5))), ["ac-count-over-limit"]);
    let message = found(11, None)[0].message(Language::En);
    assert!(
        message.contains("11") && message.contains("10"),
        "{message}"
    );
}

// req: FR-ART-007 AC 1, FR-ART-007 AC 2, FR-ART-009 AC 1, FR-ART-010 AC 1, FR-ART-010 AC 2
#[test]
fn refuses_the_retired_sections_and_keeps_fences_apart() {
    let context = Context::default();
    for (artifact, name) in [
        (Artifact::Spec, "spec/invalid-criteria-mapping.md"),
        (Artifact::Plan, "plan/invalid-proof-section.md"),
        (Artifact::Build, "build/invalid-pending-verification.md"),
    ] {
        assert_eq!(
            keys(&at_stage(&artifact, &text(name), &context)),
            ["section-forbidden"]
        );
    }
    // The fixture holds a line of three backticks inside a `~~~` fence.
    let build = text("build/valid-contact-page.md");
    assert!(build.contains("\n```\n"));
    assert_eq!(at_stage(&Artifact::Build, &build, &context), []);

    let intent = text("intent/valid-contact-page.md");
    let context = Context {
        intent: &intent,
        ..Context::default()
    };
    let verification = text("verification/valid-command-and-agent-check.md");
    let heading = "## AC-2: Halaman kontak memakai tata letak situs";
    let changed = verification.replace(heading, "## AC-2: Halaman kontak tampil rapi");
    let found = at_stage(&Artifact::Verification, &changed, &context);
    assert_eq!(keys(&found), ["ac-claim-changed"]);
    assert_eq!(found[0].ac, Some(2));
    let spaced = verification.replace("kontak memakai", "kontak  memakai");
    assert_eq!(at_stage(&Artifact::Verification, &spaced, &context), []);
}

// req: FR-ART-015 AC 2
#[test]
fn allows_three_questions_and_refuses_four() {
    let context = Context::default();
    let three = text("intent/valid-three-questions.md");
    assert_eq!(at_stage(&Artifact::Intent, &three, &context), []);
    let four = text("intent/invalid-four-questions.md");
    assert_eq!(
        keys(&at_stage(&Artifact::Intent, &four, &context)),
        ["question-count-invalid"]
    );
}

// req: FR-ART-030 AC 3
#[test]
fn judges_the_status_and_the_return_line_of_an_approvable_file() {
    let intent = text("intent/valid-contact-page.md");
    let found = |content: &str, task_files: &[&str], writing: bool| {
        let context = Context {
            task_files,
            ..Context::default()
        };
        let environment = environment();
        let moment = if writing {
            Moment::Write(&environment)
        } else {
            Moment::Stage
        };
        keys(&check(
            &Artifact::Intent,
            Source::Bytes(content.as_bytes()),
            &context,
            moment,
        ))
    };
    for status in [
        "approved",
        "approved by agent on 2026-12-03",
        "approved by argani on today",
    ] {
        let content = intent.replace("Status: draft", &format!("Status: {status}"));
        assert_eq!(found(&content, &[], false), ["status-invalid"], "{status}");
    }
    let returned =
        |line: &str| intent.replace("Date: 2026-12-03\n", &format!("Date: 2026-12-03\n{line}"));
    let files = [
        "returns/intent-1.md",
        "returns/intent-2.md",
        "returns/spec-5.md",
    ];
    for line in [
        "Return: 0\n",
        "Return: x\n",
        "Return: 1\nReturn: 1\n",
        "Return: 3\n",
    ] {
        assert_eq!(
            found(&returned(line), &files, false),
            ["return-line-invalid"],
            "{line}"
        );
    }
    // Only the writer must answer the newest return.
    for line in ["", "Return: 1\n"] {
        assert_eq!(found(&returned(line), &files, false), [""; 0], "{line}");
        assert_eq!(
            found(&returned(line), &files, true),
            ["return-line-invalid"],
            "{line}"
        );
    }
    assert_eq!(found(&returned("Return: 2\n"), &files, true), [""; 0]);
    assert_eq!(found(&intent, &[], true), [""; 0]);
}

#[test]
fn applies_the_limits_of_an_approved_document_only_while_it_is_written_or_accepted() {
    let intent = text("intent/invalid-eleven-criteria.md")
        .replace("Status: draft", "Status: approved by argani on 2026-12-03");
    assert_eq!(
        at_stage(&Artifact::Intent, &intent, &Context::default()),
        []
    );
    let verification = text("verification/invalid-human-reason.md");
    let lawful_intent = text("intent/valid-contact-page.md");
    let spec = "Status: approved by argani on 2026-12-03\n";
    let context = Context {
        intent: &lawful_intent,
        spec,
        ..Context::default()
    };
    assert_eq!(
        at_stage(&Artifact::Verification, &verification, &context),
        []
    );
    let environment = environment();
    let source = Source::Bytes(verification.as_bytes());
    let found = check(
        &Artifact::Verification,
        source,
        &context,
        Moment::Action(&environment),
    );
    assert_eq!(keys(&found), ["ac-human-reason-invalid"]);
}

// req: NFR-ART-006
#[test]
fn every_lawful_fixture_reads_as_commonmark_with_its_headings() {
    let mut headings = 0;
    for folder in std::fs::read_dir(fixtures())
        .into_iter()
        .flatten()
        .flatten()
    {
        for file in std::fs::read_dir(folder.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            if !file.file_name().to_string_lossy().starts_with("valid-")
                || folder.file_name() == "time-limit"
            {
                continue;
            }
            let content = std::fs::read_to_string(file.path()).unwrap_or_default();
            for line in Document::read(&content).lines {
                if !line.code && line.text.starts_with("## ") {
                    assert!(
                        line.section_name().is_some(),
                        "{:?}: {}",
                        file.path(),
                        line.text
                    );
                    headings += 1;
                }
            }
        }
    }
    assert!(headings > 50, "{headings}");
}

/// A fixed pseudo-random sequence, so that a failure repeats.
fn noise(seed: u64, length: usize) -> Vec<u8> {
    let pieces: [&str; 16] = [
        "## ",
        "```",
        "~~~",
        "<!--",
        "-->",
        "`",
        "\n",
        "- ",
        "1. ",
        "AC-1: ",
        "Evidence: ",
        "Question: ",
        "Method: ",
        "é<x>",
        "\r\n",
        "[ ] ",
    ];
    let mut state = seed;
    let mut content = Vec::new();
    while content.len() < length {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let pick = usize::try_from(state >> 40).unwrap_or_default();
        match pick % 20 {
            index @ 0..16 => content.extend_from_slice(pieces[index].as_bytes()),
            _ => content.push(state.to_le_bytes()[6] & 0x7f),
        }
    }
    content
}

#[test]
fn survives_broken_and_very_long_content() {
    let environment = environment();
    let long = [
        "<!--".repeat(20_000),
        "x <!--".repeat(20_000),
        "`".repeat(40_000),
        "> ".repeat(10_000),
        "## AC-1\nEvidence: output\n".repeat(4_000),
        "## AC-1: a\n".repeat(4_000),
        "Question: a\n".repeat(4_000),
        "<".repeat(20_000),
    ];
    let generated = (0..100).map(|seed| noise(seed, 600));
    let contents = generated.chain(long.map(String::into_bytes));
    for content in contents {
        let text = String::from_utf8_lossy(&content);
        let context = Context {
            intent: &text,
            spec: &text,
            verification: &text,
            spec_before: Some(&text),
            verification_before: Some(&text),
            ..Context::default()
        };
        for artifact in every_artifact() {
            check(
                &artifact,
                Source::Bytes(&content),
                &context,
                Moment::Write(&environment),
            );
        }
    }
}
