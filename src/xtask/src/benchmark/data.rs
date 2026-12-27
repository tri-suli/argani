//! The generator of the Argani homes that are measured (PRD-14 section 10.5). It writes the files
//! itself, in the formats of the home, and gives the same content on every run; only the time of
//! the claims is that of the run, because an old claim is no longer held.

use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// The stage that every generated task with review rounds is in.
pub const STAGE: &str = "needs-decision";
/// The acceptance criteria of a task, and the entries of its history.
const CRITERIA: u32 = 10;
const HISTORY: u32 = 50;
const APPROVED: &str = "approved by argani on 2026-12-04";
/// Claimed tasks of the hook home, each with two running agents.
pub const CLAIMED: u32 = 5;
const WRITTEN_INTENT: usize = 20 * 1024;
pub const CHECKED_SPEC: usize = 200 * 1024;

/// An Argani home inside its user folder, next to the folders of its projects.
pub struct Home {
    pub user: PathBuf,
}

impl Home {
    /// An empty home below `folder`.
    pub fn create(folder: &Path) -> io::Result<Self> {
        let home = Self {
            user: folder.to_owned(),
        };
        write(
            &home.root().join("home.json"),
            "{\"schemaVersion\":1,\"createdAt\":\"2026-12-01T08:00:00.000Z\"}\n",
        )?;
        fs::create_dir_all(home.root().join("events"))?;
        Ok(home)
    }

    pub fn root(&self) -> PathBuf {
        self.user.join(".argani")
    }

    pub fn working_directory(&self, project: u32) -> PathBuf {
        self.user.join(name(project))
    }

    pub fn task(&self, project: u32, number: u32) -> PathBuf {
        self.project_folder(project)
            .join(format!("tasks/{number:02}-contact-page"))
    }

    pub fn activity_file(&self, project: u32, number: u32) -> PathBuf {
        self.project_folder(project)
            .join(format!("claims/{number}.activity.json"))
    }

    pub fn lock_file(&self, project: u32, number: u32) -> PathBuf {
        self.root()
            .join(format!("locks/tasks/{}/{number}.lock", name(project)))
    }

    fn project_folder(&self, project: u32) -> PathBuf {
        self.root().join("projects").join(name(project))
    }

    pub fn add_project(&self, project: u32) -> io::Result<()> {
        let directory = self.working_directory(project);
        fs::create_dir_all(&directory)?;
        let content = json!({"schemaVersion": 1, "name": name(project), "prefix": prefix(project),
            "paths": [directory], "verifyCommand": "npm test"});
        write(
            &self.project_folder(project).join("project.json"),
            &format!("{content}\n"),
        )
    }

    /// A task with 10 criteria and 3 review rounds that waits for a decision.
    pub fn add_reviewed_task(&self, project: u32, number: u32) -> io::Result<()> {
        let folder = self.task(project, number);
        self.add_task_data(project, number, STAGE, "Approve")?;
        write(&folder.join("intent.md"), &intent(APPROVED, 0))?;
        write(&folder.join("spec.md"), &spec(APPROVED, 0))?;
        write(&folder.join("verification.md"), &verification())?;
        write(&folder.join("plan.md"), PLAN)?;
        write(&folder.join("build.md"), BUILD)?;
        for round in 1..=3 {
            let review = folder.join(format!("review/round-{round}"));
            write(
                &review.join("checklists.md"),
                &format!("# Checklists: round {round}\n- code\n"),
            )?;
            write(&review.join("change.diff"), "diff --git a/x b/x\n+x\n")?;
            let verdict = if round == 1 {
                "CHANGES\n- [Important] a.html:1 - What: x Why: y Fix: z\n"
            } else {
                "PASS\n"
            };
            write(
                &review.join("review-code.md"),
                &format!("{verdict}=== END OF REVIEW ===\n"),
            )?;
            write(&review.join("acceptance.md"), &acceptance(round))?;
            // The first round asks for rework, and the human asks for the third one.
            if round != 2 {
                write(&review.join("spec-check.md"), &spec_check(round))?;
                write(&review.join("spec-before.md"), &spec(APPROVED, 0))?;
                write(&review.join("verification-before.md"), &verification())?;
            }
        }
        write(
            &folder.join("review/round-3/review-human.md"),
            "CHANGES\n- [Important] What: the label is missing\n=== END OF REVIEW ===\n",
        )
    }

    /// A task for the checker, whose draft specification has `bytes` bytes.
    pub fn add_large_task(&self, project: u32, number: u32, bytes: usize) -> io::Result<()> {
        let folder = self.task(project, number);
        self.add_task_data(project, number, "needs-spec-approval", "Spec")?;
        write(&folder.join("intent.md"), &intent(APPROVED, 0))?;
        write(&folder.join("verification.md"), &verification())?;
        write(&folder.join("spec.md"), &spec("draft", bytes))
    }

    /// A task at intake without its intent yet, claimed with a running intake and a running builder.
    pub fn add_claimed_task(&self, project: u32, number: u32, now: SystemTime) -> io::Result<()> {
        let folder = self.task(project, number);
        self.add_task_data(project, number, "needs-intake", "Intake")?;
        let at = timestamp(now);
        let run = |run: u32, role: &str, output: &str| {
            json!({"run": run, "role": role, "agent": format!("argani:{role}"), "mode": null,
                "paths": null, "scope": null, "criteria": null, "stage": "needs-intake",
                "round": null, "revision": 0, "model": null, "startedAt": at, "returnCount": 1,
                "write": [folder.join(output)]})
        };
        let claim = json!({"schemaVersion": 1, "session": "0".repeat(32),
            "agentSession": session(project), "claimedAt": at, "lastActivityAt": at,
            "hookCheckedAt": null, "waiting": false, "waitUntil": null,
            "runningAgents": [run(1, "intake", "intent.md"), run(2, "builder", "build.md")]});
        write(
            &self
                .project_folder(project)
                .join(format!("claims/{number}.json")),
            &format!("{claim}\n"),
        )
    }

    fn add_task_data(
        &self,
        project: u32,
        number: u32,
        stage: &str,
        column: &str,
    ) -> io::Result<()> {
        let folder = self.task(project, number);
        let directory = self.working_directory(project);
        write(
            &folder.join("request.md"),
            &format!("Add a contact page, part {number}\n"),
        )?;
        let data = json!({"schemaVersion": 1, "createdAt": "2026-12-03T09:00:00.000Z",
            "workingDirectory": directory, "projectRoot": directory, "continues": null,
            "continuesEdited": false, "splitFrom": null, "splitIndex": null,
            "splitReason": null, "after": [], "requestLanguage": "en"});
        write(&folder.join("task.json"), &format!("{data}\n"))?;
        write(&folder.join("history.jsonl"), &history(stage, column))
    }
}

pub fn name(project: u32) -> String {
    format!("project-{project:02}")
}

pub fn prefix(project: u32) -> String {
    let letter = |value: u32| char::from(b'A' + u8::try_from(value % 26).unwrap_or(0));
    format!("P{}{}", letter(project / 26), letter(project))
}

/// The session of the CLI agent that holds the claim of a project.
pub fn session(project: u32) -> String {
    format!("benchmark-session-{project}")
}

/// The home of the hooks: `tasks` tasks in each of `projects` projects. The first task of each
/// of the first five projects is claimed.
pub fn hook_home(folder: &Path, projects: u32, tasks: u32, now: SystemTime) -> io::Result<Home> {
    let home = Home::create(folder)?;
    for project in 1..=projects {
        home.add_project(project)?;
        for number in 1..=tasks {
            if number == 1 && project <= CLAIMED {
                home.add_claimed_task(project, number, now)?;
            } else {
                home.add_reviewed_task(project, number)?;
            }
        }
    }
    Ok(home)
}

/// The home of a board: every task has 3 review rounds, 10 criteria, and 50 history entries.
pub fn board_home(folder: &Path, projects: u32, tasks: u32) -> io::Result<Home> {
    let home = Home::create(folder)?;
    for project in 1..=projects {
        home.add_project(project)?;
        for number in 1..=tasks {
            home.add_reviewed_task(project, number)?;
        }
    }
    Ok(home)
}

/// A transcript of an agent with `messages` messages and about `bytes` bytes, and the tokens
/// that it reports. Half of the messages report a usage, like those of a real agent.
pub fn transcript(path: &Path, task: &Path, messages: usize, bytes: usize) -> io::Result<u64> {
    let mut file = BufWriter::new(create(path)?);
    let text = "x".repeat(bytes / messages);
    let first = format!("Task folder: {}", task.display());
    writeln!(
        file,
        "{}",
        json!({"type": "user", "message": {"role": "user", "content": first}})
    )?;
    let mut tokens = 0;
    for number in 1..messages {
        let line: Value = if number % 2 == 1 {
            tokens += 10;
            json!({"type": "assistant", "message": {"id": format!("message-{number}"),
                "role": "assistant", "content": [{"type": "text", "text": text}],
                "usage": {"input_tokens": 1, "output_tokens": 2,
                    "cache_creation_input_tokens": 3, "cache_read_input_tokens": 4}}})
        } else {
            json!({"type": "user", "message": {"role": "user",
                "content": [{"type": "tool_result", "content": text}]}})
        };
        writeln!(file, "{line}")?;
    }
    file.flush()?;
    Ok(tokens)
}

fn create(path: &Path) -> io::Result<fs::File> {
    path.parent().map_or(Ok(()), fs::create_dir_all)?;
    fs::File::create(path)
}

pub fn write(path: &Path, content: &str) -> io::Result<()> {
    create(path)?.write_all(content.as_bytes())
}

/// Bullet lines that bring `content` to `bytes` bytes, or none.
fn padding(content: usize, bytes: usize) -> String {
    const LINE: &str = "- the page keeps the layout of the site and needs no other service\n";
    LINE.repeat(bytes.saturating_sub(content) / LINE.len())
}

fn claim_of(criterion: u32) -> String {
    format!("Claim number {criterion} holds")
}

/// An intent of at least about `bytes` bytes.
fn intent(status: &str, bytes: usize) -> String {
    let criteria: String = (1..=CRITERIA)
        .map(|number| format!("{number}. [ ] {}\n", claim_of(number)))
        .collect();
    let build = |padded: &str| {
        format!(
            "# Intent: Contact page\n\nStatus: {status}\nRisk: low\nDate: 2026-12-03\n\n\
             ## Problem\nVisitors cannot reach the project.\n\n\
             ## Desired outcome\nA visitor sends a message.\n\n\
             ## Affected users and systems\n- visitors\n\n\
             ## Constraints\n- no third party\n{padded}\n\
             ## Acceptance criteria\n{criteria}\n## Out of scope\n- phone numbers\n\n\
             ## Open questions\n- None\n\n## Questions for human\nNone\n\n=== END OF INTENT ===\n"
        )
    };
    let short = build("");
    build(&padding(short.len(), bytes))
}

/// The intent that an intake agent writes.
pub fn written_intent() -> String {
    intent("draft", WRITTEN_INTENT)
}

/// A specification of at least about `bytes` bytes.
fn spec(status: &str, bytes: usize) -> String {
    let build = |padded: &str| {
        format!(
            "# Spec: Contact page\n\nStatus: {status}\n\
             Date: 2026-12-03\n\n## Summary\nA contact page with a form.\n\n\
             ## Approach\nA static page and a handler.\n{padded}\n\
             ## Affected areas\n- src/pages/contact.html (new)\n\n## Flagged concerns\n- None\n\n\
             ## Open questions carried forward\n- None\n\n## Questions for human\nNone\n\n\
             ## Out of scope\n- phone numbers\n\n=== END OF SPEC ===\n"
        )
    };
    let short = build("");
    build(&padding(short.len(), bytes))
}

fn verification() -> String {
    let entries: String = (1..=CRITERIA)
        .map(|number| {
            format!(
                "## AC-{number}: {}\n\n### Reasoning\nObservable: the test sends the form\n\
                 Rationale: the test uses the handler of the page\nFails when: the test fails\n\n\
                 ### Verification\nMethod: command\nRun: npm test -- contact\n\n",
                claim_of(number)
            )
        })
        .collect();
    format!(
        "# Verification: Contact page\n\nDate: 2026-12-03\n\n{entries}=== END OF VERIFICATION ===\n"
    )
}

fn acceptance(round: u32) -> String {
    let entries: String = (1..=CRITERIA)
        .map(|number| {
            format!(
                "## AC-{number}\nClaim: {}\nResult: PASS\nExit code: 0\nEvidence: output\n\
                 ~~~text\n2 passed\n~~~\n\n",
                claim_of(number)
            )
        })
        .collect();
    format!("# Acceptance: Contact page\n\nRound: {round}\n\n{entries}=== END OF ACCEPTANCE ===\n")
}

fn spec_check(round: u32) -> String {
    format!(
        "# Spec check: Contact page\n\nRound: {round}\nCause: implementation\nChanged: none\n\
         Reason: the specification holds\n\n## Changes\nNone\n\n=== END OF SPEC CHECK ===\n"
    )
}

const PLAN: &str = "# Plan: Contact page\n\nDate: 2026-12-03\n\n## Files that change\n\
    - `src/pages/contact.html`: new page\n\n## Order of work\n1. Write the page\n\n\
    ## Risks\n- None identified\n\n=== END OF PLAN ===\n";

const BUILD: &str = "# Build: Contact page\n\nDate: 2026-12-03\n\n## What was done\n\
    - The page is there\n\n## Verification output\n~~~text\n2 passed\n~~~\n\n\
    ## Deviations from plan\n- None\n\n## Questions for human\nNone\n\n\
    ## Rework after round 1\n- The label is added\n\n## Rework after round 3\n\
    - The label is visible\n\n=== END OF BUILD ===\n";

/// 50 entries; the last one says the stage of the files, so that nothing is written again.
fn history(stage: &str, column: &str) -> String {
    let at = |number: u32| format!("2026-12-03T10:{number:02}:00.000Z");
    let mut lines = String::new();
    for number in 1..HISTORY {
        let entry = match number % 3 {
            0 => json!({"ts": at(number), "kind": "claim", "action": "acquire",
                "session": "0".repeat(32)}),
            1 => json!({"ts": at(number), "kind": "stage", "stage": "needs-build",
                "column": "Build", "reason": null}),
            _ => json!({"ts": at(number), "kind": "run", "run": number, "role": "builder",
                "agent": "argani:builder", "mode": null, "paths": null, "scope": null,
                "criteria": null, "stage": "needs-build", "round": null, "revision": 0,
                "model": null, "startedAt": at(number - 1), "session": "0".repeat(32),
                "endedAt": at(number), "durationMs": 60000,
                "tokens": {"input": 1, "output": 2, "cacheCreation": 3, "cacheRead": 4,
                    "total": 10},
                "outcome": "ended", "invocationFailed": false}),
        };
        lines.push_str(&format!("{entry}\n"));
    }
    let last = json!({"ts": at(HISTORY), "kind": "stage", "stage": stage, "column": column,
        "reason": null});
    lines.push_str(&format!("{last}\n"));
    lines
}

/// UTC as the home writes it. The date is that of the proleptic Gregorian calendar.
pub fn timestamp(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Days are counted from 1 March of year 0, so that a leap day is the last day of a year.
    let day = days + 719_468;
    let era = day / 146_097;
    let of_era = day % 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}
