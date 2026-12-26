//! `argani task approve`: approves the intent or the spec.

use argani_core::actions::Target;
use argani_core::factory::SessionId;
use argani_core::home::FoundTask;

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
            with_environment(task, |environment| {
                actions.approve(task, target, id.as_ref(), environment)
            })
        },
        |_| Answer::new(ResultKind::Ok),
    )
}
