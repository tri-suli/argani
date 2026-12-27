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
        ("<klaim yang bisa diverifikasi>", "Halaman kontak ada"),
        ("<klaim persis dari intent>", "Halaman kontak ada"),
        ("<perintah verifikasi AC ini>", "npm test"),
        ("<nomor ronde ini>", "1"),
        ("<nomor pengembalian ini>", "1"),
        ("<APPROVE|ESCALATE>", "APPROVE"),
        ("<PASS|CHANGES>", "CHANGES"),
        ("<spec|implementation>", "spec"),
        ("<berkas yang berubah, atau none>", "verification.md"),
        ("<berkas yang berubah>", "verification.md"),
        ("<nama berkas hulu>", "spec.md"),
        ("<path:baris temuan>", "a.html:1"),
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
        ..Context::EMPTY
    };
    // A decision is written after its round; a return is not allowed by then.
    let reviewed = Context {
        task_files: &["intent.md", "review/round-1/review-code.md"],
        ..context
    };
    let environment = environment();
    for artifact in every_artifact() {
        let context = if artifact == Artifact::Decision {
            &reviewed
        } else {
            &context
        };
        let content = filled(&artifact);
        let source = Source::Bytes(content.as_bytes());
        // The spec gate returns a spec that exists, before there is a plan.
        for moment in [Moment::Write(&environment), Moment::Stage] {
            assert_eq!(
                check(&artifact, source, context, moment),
                [],
                "{artifact:?}"
            );
        }
    }
}

#[test]
fn every_template_left_unfilled_is_refused() {
    for artifact in every_artifact() {
        // A verdict file is refused by the line that still offers both words.
        let found = at_stage(&artifact, template(&artifact), &Context::EMPTY);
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
        let found = check(&Artifact::Plan, source, &Context::EMPTY, Moment::Stage);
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
    let found = at_stage(&Artifact::Intent, &content, &Context::EMPTY);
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
    let context = Context::EMPTY;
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
    let found = at_stage(&Artifact::Spec, &content, &Context::EMPTY);
    assert_eq!(keys(&found), ["section-missing"]);
}

// req: FR-ART-003 AC 3
#[test]
fn refuses_front_matter_and_placeholders_but_not_other_angle_brackets() {
    let intent = |name: &str| {
        let found = at_stage(&Artifact::Intent, &text(name), &Context::EMPTY);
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
    let found = at_stage(&review, &text("review/valid-changes.md"), &Context::EMPTY);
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
    let context = Context::EMPTY;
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

// req: FR-ART-005 AC 2, FR-ART-005 AC 1
#[test]
fn names_the_criterion_that_holds_its_verification() {
    let content = text("intent/valid-contact-page.md").replace(
        "Formulir kontak mengirim pesan ke alamat proyek",
        "Total dibulatkan ke dua desimal — verify: npm test -- totals",
    );
    let found = at_stage(&Artifact::Intent, &content, &Context::EMPTY);
    assert_eq!(keys(&found), ["ac-verify-in-intent"]);
    assert_eq!(found[0].ac, Some(1));
    assert!(found[0].message(Language::En).starts_with("AC-1 "));

    let manual = text("intent/valid-contact-page.md").replace(
        "Halaman kontak memakai tata letak situs",
        "Total dibulatkan — verify: manual: Manusia membuka halaman",
    );
    let found = at_stage(&Artifact::Intent, &manual, &Context::EMPTY);
    assert_eq!(keys(&found), ["ac-verify-in-intent"]);
    assert!(found[0].message(Language::En).starts_with("AC-2 "));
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
            ..Context::EMPTY
        };
        at_stage(&Artifact::Intent, &intent(count), &context)
    };
    assert_eq!(found(10, 10), []);
    assert_eq!(found(5, 5), []);
    assert_eq!(keys(&found(6, 5)), ["ac-count-over-limit"]);
    let message = found(11, 10)[0].message(Language::En);
    assert!(
        message.contains("11") && message.contains("10"),
        "{message}"
    );
}

// req: FR-ART-007 AC 1, FR-ART-007 AC 2, FR-ART-009 AC 1, FR-ART-010 AC 1, FR-ART-010 AC 2
#[test]
fn refuses_the_retired_sections_and_keeps_fences_apart() {
    let context = Context::EMPTY;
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
        ..Context::EMPTY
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
    let context = Context::EMPTY;
    let three = text("intent/valid-three-questions.md");
    assert_eq!(at_stage(&Artifact::Intent, &three, &context), []);
    let four = text("intent/invalid-four-questions.md");
    assert_eq!(
        keys(&at_stage(&Artifact::Intent, &four, &context)),
        ["question-count-invalid"]
    );
}

// req: FR-ART-030 AC 3, FR-ART-001 AC 2
#[test]
fn judges_the_status_and_the_return_line_of_an_approvable_file() {
    let intent = text("intent/valid-contact-page.md");
    let found = |content: &str, task_files: &[&str], writing: bool| {
        let context = Context {
            task_files,
            ..Context::EMPTY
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
    let self_approved = intent.replace("Status: draft", "Status: approved by argani on 2026-12-03");
    assert_eq!(found(&self_approved, &[], true), ["status-not-draft"]);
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
    assert_eq!(at_stage(&Artifact::Intent, &intent, &Context::EMPTY), []);
    let verification = text("verification/invalid-human-reason.md");
    let lawful_intent = text("intent/valid-contact-page.md");
    let spec = "Status: approved by argani on 2026-12-03\n";
    let context = Context {
        intent: &lawful_intent,
        spec,
        ..Context::EMPTY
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

// req: NFR-ART-006, FR-QAS-005 AC 4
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
            ..Context::EMPTY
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

/// The verification and the acceptance of `claim`, as the second criterion.
fn with_claim(claim: &str) -> (String, String, String) {
    let old = "Halaman kontak memakai tata letak situs";
    (
        text("intent/valid-contact-page.md").replace(old, claim),
        text("verification/valid-command-and-agent-check.md").replace(old, claim),
        text("acceptance/valid-command-and-agent-check.md").replace(old, claim),
    )
}

#[test]
fn lets_a_claim_hold_any_angle_brackets() {
    for claim in [
        "Judul halaman berbunyi Halaman <N>",
        "CLI mencetak bantuan untuk <perintah>",
        "Halaman memuat <prosa> apa adanya",
    ] {
        let (intent, verification, acceptance) = with_claim(claim);
        for (artifact, content) in [
            (Artifact::Verification, &verification),
            (Artifact::Acceptance { round: 1 }, &acceptance),
        ] {
            let context = Context {
                intent: &intent,
                verification: &verification,
                ..Context::EMPTY
            };
            let found = at_stage(&artifact, content, &context);
            assert!(!keys(&found).contains(&"placeholder-left"), "{claim}");
        }
    }
    let spec = text("spec/valid-contact-page.md").replace(
        "## Approach\n",
        "## Approach\nOpsi --output <path> dan <N>.\n",
    );
    let found = at_stage(&Artifact::Spec, &spec, &Context::EMPTY);
    assert_eq!(keys(&found), [""; 0]);
}

// req: NFR-ART-005
#[test]
fn refuses_every_template_of_a_verdict_left_as_it_is() {
    for (artifact, rule) in [
        (
            Artifact::Review {
                round: 1,
                checklist: "code".to_owned(),
            },
            "verdict-invalid",
        ),
        (Artifact::Decision, "verdict-invalid"),
        (Artifact::SpecCheck { round: 1 }, "spec-check-invalid"),
    ] {
        let found = at_stage(&artifact, template(&artifact), &Context::EMPTY);
        assert!(
            keys(&found).contains(&rule),
            "{artifact:?}: {:?}",
            keys(&found)
        );
    }
}

#[test]
fn does_not_drop_a_criterion_written_as_code() {
    let intent = text("intent/valid-contact-page.md");
    let criteria = "1. [ ] Formulir kontak mengirim pesan ke alamat proyek\n2. [ ] Halaman kontak memakai tata letak situs\n";
    for written in [
        format!("```\n{criteria}```\n"),
        "\n    1. [ ] a\n    2. [ ] b\n".to_owned(),
    ] {
        let content = intent.replace(criteria, &written);
        let found = at_stage(&Artifact::Intent, &content, &Context::EMPTY);
        assert!(keys(&found).contains(&"ac-shape-invalid"), "{written}");
    }
}

#[test]
fn wants_at_least_one_criterion() {
    let content = text("intent/valid-contact-page.md")
        .replace(
            "1. [ ] Formulir kontak mengirim pesan ke alamat proyek\n",
            "",
        )
        .replace("2. [ ] Halaman kontak memakai tata letak situs\n", "");
    let found = at_stage(&Artifact::Intent, &content, &Context::EMPTY);
    assert_eq!(keys(&found), ["ac-numbering-invalid"]);
    assert_eq!(
        found[0].message(Language::En),
        "Acceptance criteria must be numbered 1 to n in order (got -). Renumber them."
    );
    assert_eq!(
        found[0].message(Language::Id),
        "AC harus bernomor 1 sampai n berurutan (didapat -). Nomori ulang."
    );
}

#[test]
fn reads_comments_as_commonmark_does() {
    let intent = text("intent/valid-contact-page.md");
    // An opening that never closes within its paragraph is text, so it hides no heading.
    let hidden = intent.replace(
        "## Problem\n",
        "## Problem\nx <!-- y\n\n## Pending human verification\n\nz --> w\n",
    );
    let found = Document::read(&hidden);
    assert!(found.has_section("Pending human verification"));
    // `<!-->` is a whole comment.
    let short = intent.replace("## Problem\n", "## Problem\n<!-->\n");
    assert!(Document::read(&short).has_section("Desired outcome"));
    assert_eq!(at_stage(&Artifact::Intent, &short, &Context::EMPTY), []);
}

#[test]
fn holds_a_question_to_its_order_and_to_none_alone() {
    let intent = text("intent/valid-contact-page.md");
    let asked = |body: &str| {
        let content = intent.replace(
            "## Questions for human\nNone",
            &format!("## Questions for human\n{body}"),
        );
        keys(&at_stage(&Artifact::Intent, &content, &Context::EMPTY))
    };
    assert_eq!(
        asked("Question: a?\nChoice: single\n1. x\n2. y\nContext: b."),
        ["question-invalid"]
    );
    assert_eq!(asked("None\n```\nQuestion: a?\n```"), ["question-invalid"]);
    for context in [
        "Format ada, e.g. png vs. jpeg. Batasnya approx. 80 persen. Pilih satu.",
        "Lihat hlm. 3 di panduan. Dua. Tiga.",
    ] {
        assert_eq!(asked(&format!("Question: a?\nContext: {context}")), [""; 0]);
    }
}

#[test]
fn ignores_code_the_body_status_and_year_zero() {
    let dated = text("spec/valid-contact-page.md").replace("2026-12-03", "0000-01-01");
    let found = at_stage(&Artifact::Spec, &dated, &Context::EMPTY);
    assert_eq!(keys(&found), ["date-invalid"]);
}

#[test]
fn keeps_no_request_in_a_revision() {
    for file in [
        "revisions/1/request.md",
        "revisions/1/cancel.md",
        "revisions/1/task.json",
    ] {
        assert_eq!(
            super::unknown_files(&[file], Moment::Audit).len(),
            1,
            "{file}"
        );
    }
}

#[test]
fn names_the_line_when_there_is_one() {
    let context = Context::EMPTY;
    let line_of = |content: &str, rule: &str| {
        let found = at_stage(&Artifact::Intent, content, &context);
        found
            .iter()
            .find(|violation| violation.key.name() == rule)
            .and_then(|violation| violation.line)
    };
    let intent = text("intent/valid-contact-page.md");
    for (old, new, rule) in [
        ("Status: draft", "Status: ready", "status-invalid"),
        ("Risk: low", "Risk: none", "risk-invalid"),
        ("Date: 2026-12-03", "Date: soon", "date-invalid"),
        ("# Intent:", "# Spec:", "title-invalid"),
        ("2. [ ] Halaman", "3. [ ] Halaman", "ac-numbering-invalid"),
    ] {
        let content = intent.replace(old, new);
        let at = content
            .lines()
            .position(|line| line.starts_with(new.split('\n').next().unwrap_or(new)));
        assert_eq!(line_of(&content, rule), at.map(|at| at + 1), "{rule}");
    }
}

/// What the shape of one kind of artifact asks for and forbids, written out from the PRD.
#[test]
fn holds_every_kind_to_its_shape() {
    let gate = |gate| Artifact::Return { gate, number: 1 };
    let review = Artifact::Review {
        round: 1,
        checklist: "code".to_owned(),
    };
    let table: [(Artifact, &[&str], &[&str]); 11] = [
        (
            Artifact::Intent,
            &[
                "Problem",
                "Desired outcome",
                "Affected users and systems",
                "Constraints",
                "Acceptance criteria",
                "Out of scope",
                "Open questions",
                "Questions for human",
            ],
            &[],
        ),
        (
            Artifact::Spec,
            &[
                "Summary",
                "Approach",
                "Affected areas",
                "Flagged concerns",
                "Open questions carried forward",
                "Questions for human",
                "Out of scope",
            ],
            &["Acceptance criteria mapping"],
        ),
        (Artifact::Verification, &[], &[]),
        (
            Artifact::Plan,
            &["Files that change", "Order of work", "Risks"],
            &["Proof"],
        ),
        (
            Artifact::Build,
            &[
                "What was done",
                "Verification output",
                "Deviations from plan",
                "Questions for human",
            ],
            &["Pending human verification"],
        ),
        (
            Artifact::Decision,
            &["Summary", "Questions for human"],
            &["Human verification before merge"],
        ),
        (review, &[], &[]),
        (Artifact::Acceptance { round: 1 }, &[], &[]),
        (Artifact::SpecCheck { round: 1 }, &["Changes"], &[]),
        (gate(Gate::Intent), &["Problems"], &[]),
        (gate(Gate::Spec), &["Problems"], &[]),
    ];
    let context = Context::EMPTY;
    for (artifact, required, forbidden) in table {
        let content = filled(&artifact);
        let found = |content: &str| keys(&at_stage(&artifact, content, &context));
        for section in required {
            let without = content.replace(&format!("## {section}\n"), "## Lain\n");
            assert!(
                found(&without).contains(&"section-missing"),
                "{artifact:?} {section}"
            );
        }
        for section in forbidden {
            let with = content.replace("\n=== END OF", &format!("\n## {section}\n\n=== END OF"));
            assert!(
                found(&with).contains(&"section-forbidden"),
                "{artifact:?} {section}"
            );
        }
        if content.starts_with("# ") {
            let renamed = content.replacen("# ", "# Other ", 1);
            assert!(found(&renamed).contains(&"title-invalid"), "{artifact:?}");
        }
        let open = content.replace("=== END OF", "=== END");
        assert!(
            found(&open).contains(&"closing-line-missing"),
            "{artifact:?}"
        );
    }
}

#[test]
fn finds_verify_in_any_case_and_numbers_the_broken_question() {
    let intent = text("intent/valid-contact-page.md")
        .replace("proyek\n", "proyek VERIFY: npm test\n")
        .replace(
            "## Questions for human\nNone",
            "## Questions for human\nQuestion: a?\nContext: b.\nQuestion: c?",
        );
    let found = at_stage(&Artifact::Intent, &intent, &Context::EMPTY);
    assert_eq!(keys(&found), ["question-invalid", "ac-verify-in-intent"]);
    assert!(found[0].message(Language::En).starts_with("Question 2:"));
}

/// A claim may read like a placeholder of the files that copy it, which the intent does not have.
#[test]
fn lets_a_copied_claim_read_like_a_placeholder_of_its_new_file() {
    for (claim, artifact) in [
        (
            "Bantuan memuat <perintah verifikasi AC ini>",
            Artifact::Verification,
        ),
        (
            "Laporan memuat <nomor ronde ini>",
            Artifact::Acceptance { round: 1 },
        ),
    ] {
        let (intent, verification, acceptance) = with_claim(claim);
        let context = Context {
            intent: &intent,
            verification: &verification,
            ..Context::EMPTY
        };
        assert_eq!(at_stage(&Artifact::Intent, &intent, &context), []);
        let content = match artifact {
            Artifact::Verification => &verification,
            _ => &acceptance,
        };
        let found = at_stage(&artifact, content, &context);
        assert!(!keys(&found).contains(&"placeholder-left"), "{claim}");
    }
}

/// The `<...>` of the PRD examples and of the question form, which are not in code blocks.
#[test]
fn refuses_each_placeholder_of_the_prd_examples() {
    let context = Context::EMPTY;
    let questions = [
        "Question: <pertanyaan spesifik>\nContext: b.",
        "Question: a?\nContext: <paling banyak tiga kalimat>",
        "Question: a?\nContext: b.\nChoice: single\n1. <pilihan>\n2. x",
    ];
    // `placeholder-left` does not apply to `decision.md` (PRD-03 10.6.1).
    for artifact in [Artifact::Intent, Artifact::Spec, Artifact::Build] {
        for question in questions {
            let content = filled(&artifact).replace(
                "## Questions for human\nNone",
                &format!("## Questions for human\n{question}"),
            );
            let found = keys(&at_stage(&artifact, &content, &context));
            assert!(
                found.contains(&"placeholder-left"),
                "{artifact:?} {question}"
            );
        }
    }
    let build = filled(&Artifact::Build).replace(
        "=== END OF BUILD",
        "## Rework after round 1\n- <temuan dan cara menanganinya>\n\n=== END OF BUILD",
    );
    let found = at_stage(&Artifact::Build, &build, &context);
    assert_eq!(keys(&found), ["placeholder-left"]);
}

#[test]
fn takes_verification_output_from_its_own_section_alone() {
    let content = text("build/valid-contact-page.md")
        .replace("~~~text\n2 passed\n```\n~~~", "2 passed")
        .replace("## What was done\n", "## What was done\n~~~\nok\n~~~\n");
    let found = at_stage(&Artifact::Build, &content, &Context::EMPTY);
    assert_eq!(keys(&found), ["build-output-missing"]);
}

#[test]
fn wants_the_round_of_a_decision_on_the_line_below_the_verdict() {
    let content = text("decision/valid-approve.md").replace("\nRound:", "\n\nRound:");
    let found = at_stage(&Artifact::Decision, &content, &Context::EMPTY);
    assert_eq!(keys(&found), ["round-line-invalid"]);
}

#[test]
fn finds_verify_without_a_space_after_it() {
    let intent = text("intent/valid-contact-page.md").replace("proyek\n", "proyek verify:npm\n");
    let found = at_stage(&Artifact::Intent, &intent, &Context::EMPTY);
    assert_eq!(keys(&found), ["ac-verify-in-intent"]);
}

#[test]
fn holds_the_round_of_a_decision_against_the_last_round_only_while_it_is_recorded() {
    let approve = text("decision/valid-approve.md");
    let round: u32 = approve
        .lines()
        .find_map(|line| line.strip_prefix("Round: "))
        .unwrap()
        .parse()
        .unwrap();
    let folder = |round: u32| format!("review/round-{round}/review-code.md");
    let (same, later, spelled) = (
        folder(round),
        folder(round + 1),
        "review/round-x/a".to_owned(),
    );
    let environment = environment();
    for (files, lawful) in [
        (vec![same.as_str(), spelled.as_str()], true),
        (vec![same.as_str(), later.as_str()], false),
        (Vec::new(), false),
    ] {
        let context = Context {
            task_files: &files,
            ..Context::EMPTY
        };
        for moment in [Moment::Write(&environment), Moment::Action(&environment)] {
            let found = check(
                &Artifact::Decision,
                Source::Bytes(approve.as_bytes()),
                &context,
                moment,
            );
            assert_eq!(found.is_empty(), lawful, "{files:?} {found:?}");
        }
        for moment in [Moment::Stage, Moment::Audit] {
            let found = check(
                &Artifact::Decision,
                Source::Bytes(approve.as_bytes()),
                &context,
                moment,
            );
            assert_eq!(keys(&found), [""; 0], "{files:?}");
        }
    }
}
