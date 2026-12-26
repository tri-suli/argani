//! The files of a task as its rounds leave them, and what the tests read back from it.

use super::cli_actions::*;
use super::*;

/// The document with `questions` in place of `None`.
pub(crate) fn asking(document: &str, questions: &str) -> String {
    document.replace(
        "## Questions for human\nNone",
        &format!("## Questions for human\n{questions}"),
    )
}

pub(crate) const QUESTION: &str = "Question: Warna apa?\nContext: Situs punya dua warna.";

pub(crate) fn build(questions: &str, reworked: &[u32]) -> String {
    let rework: String = reworked
        .iter()
        .map(|round| format!("## Rework after round {round}\n- fixed\n\n"))
        .collect();
    fixture_file("build/valid-contact-page.md")
        .replace(
            "## Rework after round 1\n- Label formulir ditambahkan\n\n",
            "",
        )
        .replace(
            "## Questions for human\nNone\n\n",
            &format!("## Questions for human\n{questions}\n\n{rework}"),
        )
}

/// The spec approved, planned, and built.
pub(crate) fn built(fixture: &Fixture, reworked: &[u32]) {
    specified(fixture, true);
    let verification = fixture_file("verification/valid-command-and-agent-check.md");
    put(fixture, "verification.md", &verification);
    put(
        fixture,
        "plan.md",
        &fixture_file("plan/valid-contact-page.md"),
    );
    put(fixture, "build.md", &build("None", reworked));
}

fn in_round(fixture: &Fixture, round: u32, name: &str, content: &str) {
    put(fixture, &format!("review/round-{round}/{name}"), content);
}

/// Round `round` with its review and the result `second` of `AC-2`.
pub(crate) fn reviewed(fixture: &Fixture, round: u32, verdict: &str, second: &str) {
    let finding = match verdict {
        "PASS" => "",
        _ => "- [Important] a.html:1 - What: x Why: y Fix: z\n",
    };
    let review = format!("{verdict}\n{finding}=== END OF REVIEW ===\n");
    let passed = fixture_file("acceptance/valid-command-and-agent-check.md")
        .replace("Round: 1", &format!("Round: {round}"));
    let (first, rest) = passed.split_once("## AC-2").unwrap();
    let acceptance = format!("{first}## AC-2{}", rest.replacen("PASS", second, 1));
    let checklists = format!("# Checklists: round {round}\n- code\n");
    in_round(fixture, round, "checklists.md", &checklists);
    in_round(fixture, round, "change.diff", "diff\n");
    in_round(fixture, round, "review-code.md", &review);
    in_round(fixture, round, "acceptance.md", &acceptance);
    let picture = "evidence/ac-2-halaman-kontak.png";
    in_round(fixture, round, picture, "\u{89}PNG\r\n\u{1a}\n.");
}

/// The spec check of the findings of `round`, with the copies it was made against.
pub(crate) fn checked(fixture: &Fixture, round: u32) {
    in_round(fixture, round, "spec-before.md", &read(fixture, "spec.md"));
    let verification = read(fixture, "verification.md");
    in_round(fixture, round, "verification-before.md", &verification);
    let check = fixture_file("spec-check/valid-implementation-cause.md")
        .replace("Round: 1", &format!("Round: {round}"));
    in_round(fixture, round, "spec-check.md", &check);
}

pub(crate) fn sync(fixture: &Fixture) {
    let (exit, value) = fixture.json(&["task", "sync", "WEB-12"], "");
    assert_eq!(exit, 0, "{value}");
}

pub(crate) fn answer(fixture: &Fixture, words: &str) -> (i32, Value) {
    let input = format!("answer WEB-12 {words}\n");
    fixture.json(&["task", "command", "--from-skill"], &input)
}

pub(crate) fn answered(fixture: &Fixture, words: &str) {
    let (exit, value) = answer(fixture, words);
    assert_eq!(exit, 0, "{words}: {value}");
}

fn find<'v>(value: &'v Value, code: &str) -> Option<&'v Value> {
    match value {
        Value::Object(map) if map.get("code") == Some(&json!(code)) => Some(value),
        Value::Object(map) => map.values().find_map(|value| find(value, code)),
        Value::Array(all) => all.iter().find_map(|value| find(value, code)),
        _ => None,
    }
}

/// `WEB-12` as `board --json` shows it.
pub(crate) fn shown(fixture: &Fixture) -> Value {
    let (_, value) = fixture.json(&["board"], "");
    find(&value, "WEB-12").cloned().unwrap_or(value)
}

pub(crate) fn stage(fixture: &Fixture) -> String {
    let task = shown(fixture);
    task["stage"]
        .as_str()
        .map_or_else(|| task.to_string(), str::to_owned)
}

/// The entries of `needs-human.md`, each as its text.
pub(crate) fn entries(fixture: &Fixture) -> Vec<String> {
    let content = read(fixture, "needs-human.md");
    content
        .split("\n## Visit ")
        .skip(1)
        .map(str::to_owned)
        .collect()
}
