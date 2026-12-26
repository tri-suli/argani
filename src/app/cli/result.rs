//! The `result` of a subcommand and its exit code, decided by the catalog entry it reports.

use argani_messages::{Key, Kind, Language, entry, key};
use argani_platform::lock::LockError;
use serde::Serialize;
use serde_json::{Map, Value};

/// Raised only when older readers would misread the output.
const SCHEMA_VERSION: u32 = 1;

/// A message for a person, already filled and in the language of the project.
pub struct Message {
    pub key: Key,
    pub text: String,
}

/// The machine output of a subcommand: one line of JSON without the line break.
pub fn output_line(
    result: ResultKind,
    messages: &[Message],
    data: &Map<String, Value>,
) -> serde_json::Result<String> {
    #[derive(Serialize)]
    struct MessageFields<'a> {
        key: &'a str,
        text: &'a str,
    }

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Output<'a> {
        schema_version: u32,
        result: &'a str,
        messages: Vec<MessageFields<'a>>,
        data: &'a Map<String, Value>,
    }

    serde_json::to_string(&Output {
        schema_version: SCHEMA_VERSION,
        result: result.name(),
        messages: messages
            .iter()
            .map(|message| MessageFields {
                key: message.key.name(),
                text: &message.text,
            })
            .collect(),
        data,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultKind {
    Ok,
    Rejected,
    Usage,
    EnvironmentError,
    InternalError,
}

impl ResultKind {
    /// Value of the `result` field of the output.
    pub fn name(self) -> &'static str {
        match self {
            ResultKind::Ok => "ok",
            ResultKind::Rejected => "rejected",
            ResultKind::Usage => "usage",
            ResultKind::EnvironmentError => "environment-error",
            ResultKind::InternalError => "internal-error",
        }
    }

    pub fn exit_code(self) -> u8 {
        match self {
            ResultKind::Ok => 0,
            ResultKind::Rejected => 1,
            ResultKind::Usage => 2,
            ResultKind::EnvironmentError => 3,
            ResultKind::InternalError => 4,
        }
    }
}

/// What the entry means for the action that reports it; the key alone cannot tell.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no built subcommand writes a notice yet")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The action stopped because of it.
    Cause,
    /// `project-config-invalid` for a value that is not allowed, not for an unreadable file.
    InvalidValue,
    /// The action completed: a warning after the first write, or the text of a `stop` step.
    Notice,
}

pub fn result_of(key: Key, role: Role) -> ResultKind {
    match (role, key) {
        (Role::Notice, _) => ResultKind::Ok,
        (Role::InvalidValue, _) => ResultKind::Rejected,
        (Role::Cause, key::USAGE) => ResultKind::Usage,
        (Role::Cause, key::INTERNAL_ERROR) => ResultKind::InternalError,
        // The catalog has an entry for every key, so the fallback is a broken build.
        (Role::Cause, key) => entry(Language::En, key).map_or(ResultKind::InternalError, |entry| {
            result_of_kind(entry.kind)
        }),
    }
}

fn result_of_kind(kind: Kind) -> ResultKind {
    match kind {
        Kind::Rejection | Kind::Violation => ResultKind::Rejected,
        Kind::Error => ResultKind::EnvironmentError,
        Kind::Success
        | Kind::Info
        | Kind::Warning
        | Kind::Progress
        | Kind::Summary
        | Kind::Fill
        | Kind::Label
        | Kind::NeedsHuman => ResultKind::Ok,
    }
}

/// The entry that reports a failed lock request.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no built subcommand takes a lock yet")
)]
pub fn lock_error_key(error: &LockError) -> Key {
    match error {
        LockError::Timeout { .. } => key::LOCK_TIMEOUT,
        LockError::Order { .. } => key::INTERNAL_ERROR,
        LockError::Io { .. } => key::IO_ERROR,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use argani_platform::lock::{ActionLocks, Holder, Lock};

    use super::*;

    /// Entries that never leave a subcommand.
    const HOOK_ONLY: [&str; 4] = [
        "write-denied",
        "hook-text-marker-line",
        "hook-from-skill-form",
        "hook-from-skill-form-repeated",
    ];

    #[test]
    fn writes_the_output_as_one_line_with_fixed_fields() {
        let message = Message {
            key: key::TASK_NOT_WAITING,
            text: "first\nsecond".to_owned(),
        };

        assert_eq!(
            output_line(ResultKind::Rejected, &[message], &Map::new()).unwrap(),
            r#"{"schemaVersion":1,"result":"rejected","messages":[{"key":"task-not-waiting","text":"first\nsecond"}],"data":{}}"#
        );
    }

    // req: FR-ARC-010 AC 6
    #[test]
    fn maps_every_rejection_and_error_entry() -> Result<(), serde_json::Error> {
        let catalog: BTreeMap<String, Value> = serde_json::from_str(include_str!(
            "../../crates/argani-messages/resources/messages/en.json"
        ))?;
        let mut rejections = 0;
        let mut errors = 0;
        for (name, entry) in &catalog {
            let kind: Kind = serde_json::from_value(entry["kind"].clone())?;
            if !matches!(kind, Kind::Rejection | Kind::Error) || HOOK_ONLY.contains(&name.as_str())
            {
                continue;
            }
            let expected = match name.as_str() {
                "usage" | "internal-error" => continue,
                _ if kind == Kind::Rejection => {
                    rejections += 1;
                    1
                }
                _ => {
                    errors += 1;
                    3
                }
            };
            assert_eq!(result_of_kind(kind).exit_code(), expected, "{name}");
        }
        assert!(rejections > 0 && errors > 0);

        // Every key that FR-ARC-010 names.
        let named = [
            (
                1,
                &[
                    key::LOCK_TIMEOUT,
                    key::TASK_CLOSED,
                    key::TASK_NOT_WAITING,
                    key::ANSWER_INVALID,
                    key::ACTION_NOT_ALLOWED,
                    key::REWORK_NO_REVIEW,
                    key::ARTIFACT_INVALID,
                    key::AC_LIMIT_EXCEEDED,
                    key::FIXES_ORIGIN_INVALID,
                    key::TIME_LIMIT_REASON_MISSING,
                    key::TASK_BUSY,
                    key::NO_DIFF_TASK_ACTIVE,
                    key::ACCEPTANCE_RESULT_UNRECORDED,
                    key::TASK_LINK_NOT_FOUND,
                    key::TASK_LINK_EXISTS,
                ][..],
            ),
            (2, &[key::USAGE]),
            (
                3,
                &[
                    key::IO_ERROR,
                    key::OFFICE_STOP_FAILED,
                    key::PROJECT_CONFIG_INVALID,
                    key::TASK_UNREADABLE,
                    key::LEDGER_UNWRITABLE,
                    key::TASK_DATA_INVALID,
                    key::HOOK_NOT_RUNNING,
                    key::SUBAGENT_LIMIT_REACHED,
                    key::TASK_NOT_FOUND,
                    key::PROJECT_NOT_REGISTERED,
                    key::TASK_EXISTS,
                    key::SPLIT_ORDER_CYCLE,
                    key::HOME_LEGACY_DATA,
                    key::HOME_SCHEMA_NEWER,
                ],
            ),
            (4, &[key::INTERNAL_ERROR]),
            (0, &[key::DATA_LINE_SKIPPED]),
        ];
        for (expected, keys) in named {
            for key in keys {
                let result = result_of(*key, Role::Cause);
                assert_eq!(result.exit_code(), expected, "{}", key.name());
            }
        }
        let code = |key, role| result_of(key, role).exit_code();
        assert_eq!(code(key::PROJECT_CONFIG_INVALID, Role::InvalidValue), 1);
        for key in [
            key::TASK_UNREADABLE,
            key::LEDGER_UNWRITABLE,
            key::TASK_DATA_INVALID,
        ] {
            assert_eq!(code(key, Role::Notice), 0, "{}", key.name());
        }
        Ok(())
    }

    // req: FR-ARC-007 AC 2
    #[test]
    fn reports_a_lock_order_violation_as_an_internal_error() {
        let holder = Holder {
            pid: 1,
            action: "project register".to_owned(),
            task: None,
            session: None,
            since: String::new(),
        };
        let home = tempfile::tempdir().unwrap();
        let locks = ActionLocks::new(home.path());
        let _registry = locks.acquire(&Lock::Registry, &holder).unwrap();

        let error = locks
            .acquire(
                &Lock::Project {
                    project: "web".to_owned(),
                },
                &holder,
            )
            .err()
            .unwrap();

        let result = result_of(lock_error_key(&error), Role::Cause);
        assert_eq!(result.name(), "internal-error");
        assert_eq!(result.exit_code(), 4);
    }
}
