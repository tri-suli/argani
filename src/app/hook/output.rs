//! The decision in the form of Claude Code (PRD-07 section 10.4.3), with the text of a refusal.

use std::path::Path;

use argani_core::events::{EventTask, record_denial};
use argani_core::guard::{Decision, Denial, Rule, Target, TaskPath, locate, project_info};
use argani_messages::{Key, Language, cause_action, key, refusal};
use serde_json::json;

use super::{Context, Input};

const MARKER: &str = "ARGANI_TEXT";
/// The catalog has no text for a permission; this names who gave it.
const ALLOWED_BY: &str = "argani";

/// The task of a path as a tool or a command writes it.
fn task_of(context: &Context, cwd: &Path, path: &str) -> Option<TaskPath> {
    let home = context.home.as_ref()?;
    let root = home.root().display().to_string();
    let user = context.user_home.as_ref()?.display().to_string();
    let path = path
        .replacen("${ARGANI_HOME}", &root, 1)
        .replacen("$ARGANI_HOME", &root, 1);
    let path = ["~", "${HOME}", "$HOME", "\"${HOME}\"", "\"$HOME\""]
        .iter()
        .find_map(|user_home| path.strip_prefix(user_home))
        .map_or_else(|| path.clone(), |rest| format!("{user}{rest}"));
    match locate(home, cwd, &path) {
        Target::Home { task, .. } => task,
        _ => None,
    }
}

/// The text of a `write-denied` refusal in the language of the project.
fn write_denied(language: Language, denial: &Denial) -> Option<String> {
    let mut list = String::new();
    let fill = match &denial.rule {
        Rule::BinaryOnly => key::WRITE_DENIED_BINARY_ONLY,
        Rule::HumanNotes => key::WRITE_DENIED_HUMAN_NOTES,
        Rule::TaskCancelled => key::WRITE_DENIED_TASK_CANCELLED,
        Rule::NoAgentRun => key::WRITE_DENIED_NO_AGENT_RUN,
        Rule::ClaimSchemaNewer => key::WRITE_DENIED_CLAIM_SCHEMA_NEWER,
        Rule::ClaimNotHeld => key::WRITE_DENIED_CLAIM_NOT_HELD,
        Rule::AgentNotRunning => key::WRITE_DENIED_AGENT_NOT_RUNNING,
        Rule::NotYourOutput(outputs) if outputs.is_empty() => {
            key::WRITE_DENIED_NOT_YOUR_OUTPUT_EMPTY
        }
        Rule::NotYourOutput(outputs) => {
            list = outputs.join(", ");
            key::WRITE_DENIED_NOT_YOUR_OUTPUT
        }
        Rule::VerdictLine => key::WRITE_DENIED_VERDICT_LINE,
        Rule::StatusChanged => key::WRITE_DENIED_STATUS_CHANGED,
        Rule::ContentUnknown => key::WRITE_DENIED_CONTENT_UNKNOWN,
        Rule::ShellTouchesHome => key::WRITE_DENIED_SHELL_TOUCHES_HOME,
        Rule::GuardError => key::WRITE_DENIED_GUARD_ERROR,
        Rule::TextMarkerLine | Rule::FromSkillForm => return None,
    };
    let (rule, allowed) = cause_action(language, fill, &[("list", &list)])?;
    let values = [
        ("path", denial.path.as_str()),
        ("rule", &rule),
        ("allowed", &allowed),
    ];
    let (cause, action) = cause_action(language, key::WRITE_DENIED, &values)?;
    Some(format!("{cause}\n{action}"))
}

fn text(language: Language, denial: &Denial) -> Option<String> {
    let marked = |language, key: Key| refusal(language, key, &[("marker", MARKER)]);
    match denial.rule {
        // Written for the model, always in English.
        Rule::FromSkillForm => marked(Language::En, key::HOOK_FROM_SKILL_FORM),
        // Written for the human, whose language the hook does not know.
        Rule::TextMarkerLine => {
            let indonesian = marked(Language::Id, key::HOOK_TEXT_MARKER_LINE)?;
            let english = marked(Language::En, key::HOOK_TEXT_MARKER_LINE)?;
            Some(format!("{indonesian}\n{english}"))
        }
        _ => write_denied(language, denial),
    }
}

fn answer(permission: &str, reason: &str) -> String {
    json!({"hookSpecificOutput": {"hookEventName": "PreToolUse",
        "permissionDecision": permission, "permissionDecisionReason": reason}})
    .to_string()
}

/// The line for a decision that refuses nothing; `none` has no line.
pub fn reply_to_read(decision: &Decision) -> Option<String> {
    matches!(decision, Decision::Allow).then(|| answer("allow", ALLOWED_BY))
}

/// The line for the decision of a guard, after recording a refusal (FR-HOK-009).
pub fn reply(context: &Context, input: &Input, tool: &str, decision: Decision) -> Option<String> {
    let denial = match decision {
        Decision::Deny(denial) => denial,
        other => return reply_to_read(&other),
    };
    let cwd = Path::new(input.cwd().unwrap_or("/"));
    let task = task_of(context, cwd, &denial.path);
    let language = context
        .home
        .as_ref()
        .zip(task.as_ref())
        // A home that must not be written is answered in English.
        .filter(|_| denial.logged)
        .map_or(Language::En, |(home, task)| {
            project_info(home, &task.project).language
        });
    let line = text(language, &denial).map(|text| answer("deny", &text));
    let caller = (
        input.instance().and_then(|_| input.agent()),
        input.instance(),
    );
    context.record(input.session(), |home| {
        let task = task.as_ref().map(EventTask::from);
        record_denial(
            home,
            context.now,
            input.session(),
            task.as_ref(),
            &denial,
            tool,
            caller,
        )
    });
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    // req: FR-HOK-009 AC 3
    #[test]
    fn has_a_complete_text_for_every_rule_in_both_languages() {
        let rules = [
            Rule::BinaryOnly,
            Rule::HumanNotes,
            Rule::TaskCancelled,
            Rule::NoAgentRun,
            Rule::ClaimSchemaNewer,
            Rule::ClaimNotHeld,
            Rule::AgentNotRunning,
            Rule::NotYourOutput(vec!["a.md".to_owned(), "b.md".to_owned()]),
            Rule::NotYourOutput(Vec::new()),
            Rule::VerdictLine,
            Rule::StatusChanged,
            Rule::ContentUnknown,
            Rule::ShellTouchesHome,
            Rule::GuardError,
            Rule::TextMarkerLine,
            Rule::FromSkillForm,
        ];
        for rule in rules {
            let denial = Denial {
                rule,
                path: "/h/x".to_owned(),
                logged: true,
            };
            for language in [Language::En, Language::Id] {
                let found = text(language, &denial).unwrap_or_default();
                assert!(!found.is_empty(), "{:?}", denial.rule);
                assert!(!found.contains('{'), "{found}");
            }
        }
    }
}
