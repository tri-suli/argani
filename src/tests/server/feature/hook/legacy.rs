//! The token counts of a transcript against the outputs recorded from the old implementation
//! (FR-QAS-015).

use std::fs;

use serde_json::{Value, json};

use super::Fixture;

#[test]
fn counts_the_tokens_of_a_transcript_as_before() {
    let recording = include_str!("../../fixtures/legacy-behavior/transcript-tokens.json");
    let recording: Value = serde_json::from_str(recording).unwrap();
    for case in recording["cases"].as_array().unwrap() {
        let fixture = Fixture::new();
        let transcript = fixture.root.join("transcript.jsonl");
        let lines: String = case["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| format!("{}\n", line.as_str().unwrap()))
            .collect();
        fs::write(&transcript, lines).unwrap();

        let tool = json!({"agent_transcript_path": transcript.display().to_string()});
        let input = fixture.input("s1", Some("argani:builder"), tool);
        fixture.hook("agent-stop", &input);

        // The old names of the four counts, in the order of the new ones.
        let expected = case["usage"].as_object().map(|usage| {
            let [input, output, creation, read] = [
                "input_tokens",
                "output_tokens",
                "cache_creation_input_tokens",
                "cache_read_input_tokens",
            ]
            .map(|key| usage[key].as_u64().unwrap());
            json!({"input": input, "output": output, "cacheCreation": creation,
                "cacheRead": read, "total": input + output + creation + read})
        });
        let events = fixture.named("agent-stop");
        assert_eq!(
            events[0]["tokens"],
            expected.unwrap_or_default(),
            "{}",
            case["name"]
        );
    }
}
