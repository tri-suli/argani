//! The rule of every key (PRD-05 section 10.3 and PRD-04 section 10.6).

use jiff::SignedDuration;
use std::path::{Component, Path};

use argani_messages::key;
use serde_json::{Map, Value};

use super::PROJECT_SCHEMA_VERSION;
use super::checker::{Checker, joined};
use crate::home::names::{
    PREFIX_PATTERN, PROJECT_NAME_PATTERN, is_lowercase_name, is_prefix, is_project_name,
    is_reserved_name,
};
use crate::home::registry::is_within;
use crate::home::violation::Violation;

const IDENTITY_KEYS: [&str; 4] = ["schemaVersion", "name", "prefix", "paths"];
const KNOWN_KEYS: [&str; 22] = [
    "schemaVersion",
    "name",
    "prefix",
    "paths",
    "language",
    "verifyCommand",
    "diffCommand",
    "snapshotIgnore",
    "workingPaths",
    "handover",
    "checklists",
    "checklistPaths",
    "scopes",
    "reviewers",
    "projectAgents",
    "protectedPaths",
    "agentModels",
    "acLimit",
    "timeLimits",
    "approvalPoints",
    "humanActionReasons",
    "relatedProjects",
];
const REQUIRED_KEYS: [&str; 5] = ["schemaVersion", "name", "prefix", "paths", "verifyCommand"];
pub(crate) const CATALOG_SCOPES: [&str; 7] = [
    "code",
    "security",
    "compliance",
    "ux",
    "ui-design",
    "citation",
    "format",
];
const HANDOVER_STEPS: [&str; 6] = [
    "commit",
    "push",
    "merge-request",
    "merge",
    "publish",
    "custom",
];
const AGENT_ROLES: [&str; 6] = [
    "intake",
    "spec-writer",
    "builder",
    "verifier",
    "approver",
    "reviewer",
];
const MODEL_TIERS: [&str; 4] = ["haiku", "sonnet", "opus", "inherit"];
pub(super) const RISKS: [&str; 3] = ["low", "medium", "high"];
pub(super) const LIMIT_KEYS: [&str; 4] = ["low", "medium", "high", "maximum"];
pub(super) const DEFAULT_LIMITS: [&str; 4] = ["30m", "60m", "120m", "240m"];
const APPROVAL_POINTS: [&str; 3] = ["intent", "spec", "handover"];
const BUILT_IN_REASONS: [&str; 3] = ["external-device", "privileged-access", "credentials"];

struct Context<'a> {
    document: &'a Map<String, Value>,
    folder: &'a str,
    home: &'a Path,
    check_models: bool,
    /// Names that a checklist may have: the catalog and the scopes of the project.
    scopes: Vec<&'a str>,
}

/// Reports every violation and returns the configuration keys that have none.
pub(super) fn judge(
    checker: &mut Checker,
    document: &Map<String, Value>,
    folder: &str,
    home: &Path,
    check_models: bool,
) -> Map<String, Value> {
    let own_scopes = document
        .get("scopes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|scope| scope.get("name").and_then(Value::as_str));
    let context = Context {
        document,
        folder,
        home,
        check_models,
        scopes: CATALOG_SCOPES.into_iter().chain(own_scopes).collect(),
    };
    checker.known_keys("", document, &KNOWN_KEYS);
    for name in REQUIRED_KEYS {
        checker.required("", document, name);
    }
    let mut settings = Map::new();
    for name in KNOWN_KEYS {
        let Some(value) = document.get(name) else {
            continue;
        };
        let before = checker.violations.len();
        judge_key(checker, &context, name, value);
        if checker.violations.len() == before && !IDENTITY_KEYS.contains(&name) {
            settings.insert(name.to_owned(), value.clone());
        }
    }
    settings
}

fn judge_key(checker: &mut Checker, context: &Context, name: &str, value: &Value) {
    match name {
        "schemaVersion" => {
            if value.as_u64() != Some(PROJECT_SCHEMA_VERSION) {
                let allowed = PROJECT_SCHEMA_VERSION.to_string();
                checker.one_of(name, &value.to_string(), &[&allowed]);
            }
        }
        "name" => project_name(checker, context.folder, value),
        "prefix" => {
            if checker
                .string(name, value)
                .is_some_and(|text| !is_prefix(text))
            {
                checker.bad_pattern(name, PREFIX_PATTERN);
            }
        }
        "paths" => registered_paths(checker, context.home, value),
        "language" => {
            let valid = |text: &str| {
                (2..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_lowercase())
            };
            if checker.string(name, value).is_some_and(|text| !valid(text)) {
                checker.bad_pattern(name, "^[a-z]{2,40}$");
            }
        }
        "verifyCommand" | "diffCommand" => {
            checker.line(name, value);
        }
        "snapshotIgnore" => {
            checker.texts(name, value);
        }
        "workingPaths" => working_paths(checker, value),
        "handover" => handover(checker, value),
        "checklists" => checklists(checker, context, value),
        "checklistPaths" => {
            for (scope, globs) in checker.object(name, value).into_iter().flatten() {
                let at = joined(name, scope);
                if selected_scope(checker, context, &at, scope) {
                    relative_globs(checker, &at, globs);
                }
            }
        }
        "scopes" => scopes(checker, value),
        "reviewers" => reviewers(checker, context, value),
        "projectAgents" => project_agents(checker, value),
        "protectedPaths" => relative_globs(checker, name, value),
        "agentModels" => agent_models(checker, context.check_models, value),
        "acLimit" => {
            if value.as_u64().is_none_or(|limit| limit == 0) {
                checker.report(
                    name,
                    key::PROJECT_CONFIG_INVALID_PROBLEM_NOT_POSITIVE_INTEGER,
                );
            }
        }
        "timeLimits" => time_limits(checker, value),
        "approvalPoints" => {
            let points = checker.texts(name, value);
            checker.unique(name, &points);
            for point in points {
                checker.one_of(name, point, &APPROVAL_POINTS);
            }
        }
        "humanActionReasons" => human_action_reasons(checker, value),
        // `relatedProjects`, the last of the known keys.
        _ => {
            let related = checker.texts(name, value);
            checker.unique(name, &related);
            for project in related {
                if project == context.folder {
                    checker.not_allowed_here(name, project);
                } else if !is_project_name(project) {
                    checker.bad_pattern(name, PROJECT_NAME_PATTERN);
                }
            }
        }
    }
}

fn project_name(checker: &mut Checker, folder: &str, value: &Value) {
    let Some(text) = checker.string("name", value) else {
        return;
    };
    if !is_project_name(text) {
        checker.bad_pattern("name", PROJECT_NAME_PATTERN);
    } else if is_reserved_name(text) {
        checker.reserved("name", text);
    } else if text != folder {
        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_FOLDER_NAME_MISMATCH;
        checker.report_value("name", problem, "folder", folder);
    }
}

fn is_absolute(path: &Path) -> bool {
    path.is_absolute() && !path.components().any(|part| part == Component::ParentDir)
}

fn registered_paths(checker: &mut Checker, home: &Path, value: &Value) {
    let paths = checker.texts("paths", value);
    checker.unique("paths", &paths);
    if value.as_array().is_some_and(Vec::is_empty) {
        checker.empty("paths");
    }
    for text in paths {
        let path = Path::new(text);
        let problem = if !is_absolute(path) {
            key::PROJECT_CONFIG_INVALID_PROBLEM_NOT_ABSOLUTE
        } else if is_within(path, home) || is_within(home, path) {
            key::PROJECT_CONFIG_INVALID_PROBLEM_OVERLAPS_HOME
        } else {
            continue;
        };
        checker.report_value("paths", problem, "path", text);
    }
}

fn working_paths(checker: &mut Checker, value: &Value) {
    let patterns = checker.texts("workingPaths", value);
    for (index, pattern) in patterns.into_iter().enumerate() {
        let at = format!("workingPaths.{index}");
        if !is_absolute(Path::new(pattern)) {
            let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_NOT_ABSOLUTE;
            checker.report_value(&at, problem, "path", pattern);
        } else if pattern.contains("**") {
            checker.not_allowed_here(&at, "**");
        }
    }
}

fn relative_path(checker: &mut Checker, at: &str, path: &str) {
    let parts = Path::new(path).components();
    let relative = parts
        .into_iter()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    if !relative {
        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_NOT_RELATIVE;
        checker.report_value(at, problem, "path", path);
    }
}

fn relative_globs(checker: &mut Checker, at: &str, value: &Value) {
    for (index, glob) in checker.texts(at, value).into_iter().enumerate() {
        relative_path(checker, &format!("{at}.{index}"), glob);
    }
}

fn handover(checker: &mut Checker, value: &Value) {
    if let Some(text) = value.as_str() {
        checker.one_of("handover", text, &["none"]);
        return;
    }
    let Some(steps) = checker.list("handover", value) else {
        return;
    };
    if steps.is_empty() {
        checker.empty("handover");
    }
    let mut last_human: Option<(usize, &str)> = None;
    let mut misordered = None;
    for (index, step) in steps.iter().enumerate() {
        let at = format!("handover.{index}");
        let Some(step) = checker.object(&at, step) else {
            continue;
        };
        checker.known_keys(&at, step, &["step", "by", "command", "skill"]);
        let name = handover_field(checker, &at, step, "step", &HANDOVER_STEPS);
        match handover_field(checker, &at, step, "by", &["argani", "human"]) {
            Some("argani") => {
                match (step.get("command"), step.get("skill")) {
                    (Some(value), None) => {
                        checker.text(&joined(&at, "command"), value);
                    }
                    (None, Some(value)) => {
                        checker.text(&joined(&at, "skill"), value);
                    }
                    _ => {
                        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_EXACTLY_ONE;
                        checker.report_value(&at, problem, "fields", "command, skill");
                    }
                }
                if let (Some(human), Some(next)) = (last_human, name) {
                    misordered.get_or_insert((human, next));
                }
            }
            Some("human") => {
                for field in ["command", "skill"] {
                    if step.contains_key(field) {
                        checker.not_allowed_here(&joined(&at, field), field);
                    }
                }
                last_human = name.map(|name| (index + 1, name));
            }
            _ => {}
        }
    }
    if let Some(((number, step), next)) = misordered {
        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_HANDOVER_ORDER;
        checker.violations.push(
            Violation::new("handover", problem)
                .with("n", number)
                .with("step", step)
                .with("next", next),
        );
    }
}

/// A field of a handover step that has to be one of `allowed`.
fn handover_field<'a>(
    checker: &mut Checker,
    at: &str,
    step: &'a Map<String, Value>,
    field: &str,
    allowed: &[&str],
) -> Option<&'a str> {
    let value = checker.required(at, step, field)?;
    let at = joined(at, field);
    let text = checker.string(&at, value)?;
    checker.one_of(&at, text, allowed).then_some(text)
}

fn checklists(checker: &mut Checker, context: &Context, value: &Value) {
    let names = checker.texts("checklists", value);
    checker.unique("checklists", &names);
    for name in names {
        if name == "human" {
            checker.reserved("checklists", name);
        } else {
            checker.one_of("checklists", name, &context.scopes);
        }
    }
}

/// A scope that takes extra configuration: listed in `checklists` and not `compliance`.
fn selected_scope(checker: &mut Checker, context: &Context, at: &str, scope: &str) -> bool {
    if scope == "compliance" {
        checker.not_allowed_here(at, scope);
        return false;
    }
    let listed = context
        .document
        .get("checklists")
        .and_then(Value::as_array)
        .is_some_and(|list| list.iter().any(|name| name == scope));
    if !listed {
        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_MISSING_REFERENCE;
        checker.violations.push(
            Violation::new(at, problem)
                .with("value", scope)
                .with("source", "checklists"),
        );
    }
    listed
}

fn scopes(checker: &mut Checker, value: &Value) {
    let mut names = Vec::new();
    for (index, scope) in checker
        .list("scopes", value)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let at = format!("scopes.{index}");
        let Some(scope) = checker.object(&at, scope) else {
            continue;
        };
        let known = ["name", "description", "checklist", "checklistFile", "paths"];
        checker.known_keys(&at, scope, &known);
        if let Some(value) = checker.required(&at, scope, "name")
            && let Some(name) = checker.string(&joined(&at, "name"), value)
        {
            names.push(name);
            if name == "human" || CATALOG_SCOPES.contains(&name) {
                checker.reserved(&joined(&at, "name"), name);
            } else if !is_lowercase_name(name, 2, 40)
                || name.starts_with(|c: char| c.is_ascii_digit())
            {
                checker.bad_pattern(&joined(&at, "name"), "^[a-z][a-z0-9-]{1,39}$");
            }
        }
        if let Some(value) = checker.required(&at, scope, "description") {
            checker.line(&joined(&at, "description"), value);
        }
        match (scope.get("checklist"), scope.get("checklistFile")) {
            (Some(text), None) => {
                checker.text(&joined(&at, "checklist"), text);
            }
            (None, Some(file)) => {
                let at = joined(&at, "checklistFile");
                if let Some(path) = checker.text(&at, file) {
                    relative_path(checker, &at, path);
                }
            }
            _ => {
                let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_EXACTLY_ONE;
                checker.report_value(&at, problem, "fields", "checklist, checklistFile");
            }
        }
        if let Some(paths) = scope.get("paths") {
            relative_globs(checker, &joined(&at, "paths"), paths);
        }
    }
    checker.unique("scopes", &names);
}

fn reviewers(checker: &mut Checker, context: &Context, value: &Value) {
    for (scope, reviewer) in checker.object("reviewers", value).into_iter().flatten() {
        let at = joined("reviewers", scope);
        if !selected_scope(checker, context, &at, scope) {
            continue;
        }
        let Some(reviewer) = checker.object(&at, reviewer) else {
            continue;
        };
        checker.known_keys(&at, reviewer, &["agent", "required"]);
        agent_fields(checker, &at, reviewer);
    }
}

/// `agent` and `required` of a reviewer or a project agent.
fn agent_fields(checker: &mut Checker, at: &str, map: &Map<String, Value>) {
    if let Some(agent) = checker.required(at, map, "agent") {
        checker.line(&joined(at, "agent"), agent);
    }
    if let Some(required) = map.get("required") {
        checker.boolean(&joined(at, "required"), required);
    }
}

fn project_agents(checker: &mut Checker, value: &Value) {
    let list = checker.list("projectAgents", value);
    for (index, agent) in list.into_iter().flatten().enumerate() {
        let at = format!("projectAgents.{index}");
        let Some(agent) = checker.object(&at, agent) else {
            continue;
        };
        checker.known_keys(&at, agent, &["role", "paths", "agent", "required"]);
        if let Some(value) = checker.required(&at, agent, "role") {
            let at = joined(&at, "role");
            if let Some(role) = checker.string(&at, value)
                && !["builder", "verifier"].contains(&role)
            {
                checker.not_allowed_here(&at, role);
            }
        }
        if let Some(paths) = checker.required(&at, agent, "paths") {
            let at = joined(&at, "paths");
            if paths.as_array().is_some_and(Vec::is_empty) {
                checker.empty(&at);
            }
            relative_globs(checker, &at, paths);
        }
        agent_fields(checker, &at, agent);
    }
}

fn agent_models(checker: &mut Checker, check_models: bool, value: &Value) {
    let Some(models) = checker.object("agentModels", value) else {
        return;
    };
    for (role, model) in models {
        let at = joined("agentModels", role);
        let per_scope = role
            .strip_prefix("reviewer:")
            .is_some_and(|scope| !scope.is_empty());
        if !per_scope && !AGENT_ROLES.contains(&role.as_str()) {
            let only = Map::from_iter([(role.clone(), Value::Null)]);
            checker.known_keys("agentModels", &only, &AGENT_ROLES);
            continue;
        }
        let tier = |checker: &mut Checker, at: &str, value: &Value| {
            if let Some(name) = checker.string(at, value)
                && check_models
            {
                checker.one_of(at, name, &MODEL_TIERS);
            }
        };
        if model.is_string() {
            tier(checker, &at, model);
        } else if let Some(per_risk) = checker.object(&at, model) {
            if per_risk.is_empty() {
                checker.empty(&at);
            }
            checker.known_keys(&at, per_risk, &RISKS);
            for risk in RISKS {
                if let Some(value) = per_risk.get(risk) {
                    tier(checker, &joined(&at, risk), value);
                }
            }
        }
    }
}

/// Minutes of `<n>m` or `<n>h`, with `n` a positive integer.
pub(crate) fn minutes(text: &str) -> Option<u64> {
    let number = text.strip_suffix(['m', 'h'])?;
    // jiff reads more forms than the configuration allows.
    if !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let duration: SignedDuration = text.parse().ok()?;
    u64::try_from(duration.as_mins())
        .ok()
        .filter(|total| *total > 0)
}

fn time_limits(checker: &mut Checker, value: &Value) {
    let Some(limits) = checker.object("timeLimits", value) else {
        return;
    };
    checker.known_keys("timeLimits", limits, &LIMIT_KEYS);
    let mut effective = DEFAULT_LIMITS;
    for (slot, name) in effective.iter_mut().zip(LIMIT_KEYS) {
        let Some(value) = limits.get(name) else {
            continue;
        };
        let at = joined("timeLimits", name);
        let Some(text) = checker.string(&at, value) else {
            continue;
        };
        if minutes(text).is_some() {
            *slot = text;
        } else {
            checker.bad_pattern(&at, "<n>m|<n>h");
        }
    }
    let [low, medium, high, maximum] = effective;
    for (name, limit) in RISKS.into_iter().zip([low, medium, high]) {
        if minutes(limit) > minutes(maximum) {
            let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_ABOVE_LIMIT;
            checker.violations.push(
                Violation::new(joined("timeLimits", name), problem)
                    .with("value", limit)
                    .with("limit", maximum),
            );
        }
    }
}

fn human_action_reasons(checker: &mut Checker, value: &Value) {
    let mut names = Vec::new();
    let list = checker.list("humanActionReasons", value);
    for (index, reason) in list.into_iter().flatten().enumerate() {
        let at = format!("humanActionReasons.{index}");
        let Some(reason) = checker.object(&at, reason) else {
            continue;
        };
        checker.known_keys(&at, reason, &["name", "description"]);
        if let Some(value) = checker.required(&at, reason, "name") {
            let at = joined(&at, "name");
            if let Some(name) = checker.string(&at, value) {
                names.push(name);
                if BUILT_IN_REASONS.contains(&name) {
                    checker.reserved(&at, name);
                } else if !(3..=40).contains(&name.len())
                    || !name
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                {
                    checker.bad_pattern(&at, "^[a-z0-9-]{3,40}$");
                }
            }
        }
        if let Some(value) = checker.required(&at, reason, "description") {
            checker.line(&joined(&at, "description"), value);
        }
    }
    checker.unique("humanActionReasons", &names);
}
