//! The counts of one event log file that the ledger keeps when the file is removed (FR-BRD-016,
//! PRD-15 10.10). Numbers only: no path, command, or text.

use std::collections::BTreeMap;

use serde_json::Value;

use super::LoggedEvent;

/// Every name of the closed list, zero when nothing counts for it.
const NAMES: [&str; 25] = [
    "lines",
    "damagedLines",
    "dropped",
    "otherEvents",
    "agentStarts",
    "agentStops",
    "agentStopsUnbound",
    "agentStopsCompleted",
    "agentStopsFailed",
    "agentStopsUnknown",
    "tokensInput",
    "tokensOutput",
    "tokensCacheCreation",
    "tokensCacheRead",
    "commandsDiff",
    "commandsAcceptance",
    "commandsEvidence",
    "commandsHandover",
    "commandsFailed",
    "commandsTimedOut",
    "commandMilliseconds",
    "writesDenied",
    "hookErrors",
    "internalErrors",
    "binaryCopyFailures",
];

/// `damaged` is the number of lines that could not be read.
pub(crate) fn counts(events: &[LoggedEvent], damaged: usize) -> BTreeMap<String, u64> {
    let mut counts: BTreeMap<String, u64> =
        NAMES.iter().map(|name| ((*name).to_owned(), 0)).collect();
    let mut add = |name: &str, amount: u64| {
        if let Some(count) = counts.get_mut(name) {
            *count = count.saturating_add(amount);
        }
    };
    add("lines", events.len() as u64);
    add("damagedLines", damaged as u64);
    for event in events {
        let field = |name: &str| event.fields.get(name).unwrap_or(&Value::Null);
        match event.event.as_str() {
            "dropped" => add("dropped", 1),
            "agent-start" => add("agentStarts", 1),
            "agent-stop" => {
                add("agentStops", 1);
                add("agentStopsUnbound", u64::from(field("run").is_null()));
                match field("status").as_str() {
                    Some("completed") => add("agentStopsCompleted", 1),
                    Some("failed") => add("agentStopsFailed", 1),
                    Some("unknown") => add("agentStopsUnknown", 1),
                    _ => {}
                }
                for (name, key) in [
                    ("tokensInput", "input"),
                    ("tokensOutput", "output"),
                    ("tokensCacheCreation", "cacheCreation"),
                    ("tokensCacheRead", "cacheRead"),
                ] {
                    add(name, field("tokens")[key].as_u64().unwrap_or(0));
                }
            }
            "command" => {
                match field("purpose").as_str() {
                    Some("diff") => add("commandsDiff", 1),
                    Some("acceptance") => add("commandsAcceptance", 1),
                    Some("evidence") => add("commandsEvidence", 1),
                    Some("handover") => add("commandsHandover", 1),
                    _ => {}
                }
                add(
                    "commandsFailed",
                    u64::from(field("exitCode") != &Value::from(0)),
                );
                add(
                    "commandsTimedOut",
                    u64::from(field("timedOut") == &Value::from(true)),
                );
                add(
                    "commandMilliseconds",
                    field("durationMs").as_u64().unwrap_or(0),
                );
            }
            "write-denied" => add("writesDenied", 1),
            "hook-error" => add("hookErrors", 1),
            "internal-error" => add("internalErrors", 1),
            "binary-copy-failed" => add("binaryCopyFailures", 1),
            _ => add("otherEvents", 1),
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{LoggedEvent, counts};

    #[test]
    fn counts_the_events_by_the_closed_list() {
        let events: Vec<LoggedEvent> = [
            json!({"event": "dropped"}),
            json!({"event": "agent-start"}),
            json!({"event": "agent-stop", "run": null, "status": "completed",
                   "tokens": {"input": 3, "output": 4, "cacheCreation": 5, "cacheRead": 6}}),
            json!({"event": "agent-stop", "run": 1, "status": "failed", "tokens": null}),
            json!({"event": "agent-stop", "run": 2, "status": "unknown"}),
            json!({"event": "agent-stop", "run": 3}),
            json!({"event": "command", "purpose": "diff", "exitCode": 0, "durationMs": 7}),
            json!({"event": "command", "purpose": "acceptance", "exitCode": 1}),
            json!({"event": "command", "purpose": "evidence", "exitCode": null, "timedOut": true}),
            json!({"event": "command", "purpose": "handover", "exitCode": 0}),
            json!({"event": "command"}),
            json!({"event": "write-denied"}),
            json!({"event": "hook-error"}),
            json!({"event": "internal-error"}),
            json!({"event": "binary-copy-failed"}),
            json!({"event": "session-start"}),
        ]
        .into_iter()
        .map(|mut line| {
            line["ts"] = json!("2026-09-01T00:00:00.000Z");
            serde_json::from_value(line).unwrap()
        })
        .collect();
        let found = counts(&events, 2);
        let expected = [
            ("lines", 16),
            ("damagedLines", 2),
            ("dropped", 1),
            ("otherEvents", 1),
            ("agentStarts", 1),
            ("agentStops", 4),
            ("agentStopsUnbound", 1),
            ("agentStopsCompleted", 1),
            ("agentStopsFailed", 1),
            ("agentStopsUnknown", 1),
            ("tokensInput", 3),
            ("tokensOutput", 4),
            ("tokensCacheCreation", 5),
            ("tokensCacheRead", 6),
            ("commandsDiff", 1),
            ("commandsAcceptance", 1),
            ("commandsEvidence", 1),
            ("commandsHandover", 1),
            ("commandsFailed", 3),
            ("commandsTimedOut", 1),
            ("commandMilliseconds", 7),
            ("writesDenied", 1),
            ("hookErrors", 1),
            ("internalErrors", 1),
            ("binaryCopyFailures", 1),
        ];
        assert_eq!(found.len(), expected.len());
        for (name, count) in expected {
            assert_eq!(found[name], count, "{name}");
        }
    }
}
