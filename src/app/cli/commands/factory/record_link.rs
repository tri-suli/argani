//! `argani factory record-link`: records a follow-up link.

use argani_core::actions::LinkReport;
use argani_core::factory::SessionId;
use argani_core::home::{FoundTask, LinkKind, TaskCode};
use argani_messages::{key, label};
use serde_json::json;

use crate::cli::agent_input::{self, LinkReport as Reported};
use crate::cli::answer::Answer;
use crate::cli::call::Call;
use crate::cli::refusal::Refused;
use crate::cli::report::one_line;
use crate::cli::result::{ResultKind, Role};
use crate::cli::write::write;

pub fn run(call: &Call, task: &FoundTask, session: &str, input: &str) -> Answer {
    let Some(report) = agent_input::link(input) else {
        return call.usage();
    };
    let kind = match report.kind.as_str() {
        "fix" => Some(LinkKind::Fix),
        "follow-up" => Some(LinkKind::FollowUp),
        _ => None,
    };
    let reason = report.reason.trim();
    let (Some(origin), Some(kind), false) =
        (TaskCode::parse(&report.code), kind, reason.is_empty())
    else {
        return rejected(call, task, &report);
    };
    let refused = Refused {
        action: &call.name,
        command: &format!("argani factory record-link {}", task.code),
    };
    let id = SessionId::parse(session);
    write(
        call,
        task,
        Some(session),
        &refused,
        |actions| actions.record_detected_link(task, id.as_ref(), &origin, kind, reason),
        |outcome| match outcome {
            LinkReport::Recorded => recorded(call, task, &origin, kind, reason),
            // A link that a person has set or removed stays.
            LinkReport::Kept => answered(false),
            LinkReport::Rejected(_) => rejected(call, task, &report),
        },
    )
}

fn answered(recorded: bool) -> Answer {
    let mut answer = Answer::new(ResultKind::Ok);
    answer.data.insert("recorded".to_owned(), json!(recorded));
    answer
}

fn recorded(
    call: &Call,
    task: &FoundTask,
    origin: &TaskCode,
    kind: LinkKind,
    reason: &str,
) -> Answer {
    let language = call.language;
    let (name, other) = match kind {
        LinkKind::Fix => (key::TASK_LINK_DETECTED_KIND_FIX, "follow-up"),
        LinkKind::FollowUp => (key::TASK_LINK_DETECTED_KIND_FOLLOW_UP, "fix"),
    };
    let kind = label(language, name, &[]).unwrap_or_default();
    let mut answer = answered(true);
    let values = [
        ("task", &*task.code.to_string()),
        ("kind", &kind),
        ("origin", &origin.to_string()),
        ("reason", &one_line(reason)),
        ("otherKind", other),
    ];
    answer.add(language, key::TASK_LINK_DETECTED, &values);
    answer
}

/// The warning `task-link-rejected`; the task runs on.
fn rejected(call: &Call, task: &FoundTask, report: &Reported) -> Answer {
    let code = task.code.to_string();
    // The catalog has no words for what is wrong, so the reported origin stands for it.
    let origin = one_line(&report.code);
    let values = [("task", code.as_str()), ("problem", &origin)];
    let mut answer = Answer::report(
        call.language,
        key::TASK_LINK_REJECTED,
        Role::Notice,
        &values,
    );
    answer.data.insert("recorded".to_owned(), json!(false));
    answer
}
