//! `argani task approve`: approves the intent or the spec.

use argani_core::actions::Target;
use argani_core::checker::human_action_list;
use argani_core::factory::SessionId;
use argani_core::home::{FoundTask, TaskSnapshot};
use argani_messages::key;

use crate::cli::answer::Answer;
use crate::cli::arguments::ReviseTarget;
use crate::cli::call::Call;
use crate::cli::environment::with_environment;
use crate::cli::refusal::Refused;
use crate::cli::result::ResultKind;
use crate::cli::write::write;

pub fn run(call: &Call, task: &FoundTask, gate: ReviseTarget, session: Option<&str>) -> Answer {
    let (target, name) = match gate {
        ReviseTarget::Intent => (Target::Intent, "intent"),
        ReviseTarget::Spec => (Target::Spec, "spec"),
    };
    let refused = Refused {
        action: &call.name,
        command: &format!("argani task approve {} {name}", task.code),
    };
    let id = session.and_then(SessionId::parse);
    write(
        call,
        task,
        session,
        &refused,
        |actions| {
            with_environment(task, target == Target::Spec, |environment| {
                actions.approve(task, target, id.as_ref(), environment)
            })?
        },
        |_| {
            let mut answer = Answer::new(ResultKind::Ok);
            if target == Target::Spec {
                notice(call, task, &mut answer);
            }
            answer
        },
    )
}

/// The `human-action` criteria of the approved spec, told ahead of the Review (FR-ART-028).
fn notice(call: &Call, task: &FoundTask, answer: &mut Answer) {
    // The approval has read the folder; one that cannot be read by now keeps the history entry.
    let Ok(snapshot) = TaskSnapshot::read(&task.folder) else {
        return;
    };
    let verification = snapshot.files.get("verification.md");
    let content = verification.and_then(Option::as_deref).unwrap_or_default();
    let criteria = human_action_list(&String::from_utf8_lossy(content));
    if criteria.is_empty() {
        return;
    }
    let count = criteria.len().to_string();
    let listed: Vec<String> = criteria.into_iter().map(|(_, detail)| detail).collect();
    let code = task.code.to_string();
    let values = [
        ("task", code.as_str()),
        ("count", &count),
        ("criteria", &listed.join("; ")),
    ];
    answer.add(call.language, key::HUMAN_ACTION_NOTICE, &values);
}
