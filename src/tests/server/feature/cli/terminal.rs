//! How a call behaves at a terminal and at a pipe.

use std::fs;
use std::time::{Duration, Instant};

use super::*;

// req: FR-TEC-007 AC 18
#[test]
fn stops_waiting_for_a_pipe_that_is_not_closed() {
    let fixture = Fixture::new();
    let before = data(&fixture);
    let start = ["factory", "start", "--from-skill"];
    // The fastest of three, so that a busy machine does not decide.
    let fastest = |call: &dyn Fn() -> Duration| (0..3).map(|_| call()).min().unwrap_or_default();
    // The master of a new pseudo-terminal is a terminal; reading it would not end.
    #[cfg(target_os = "linux")]
    {
        let terminal = fastest(&|| {
            let terminal = fs::File::open("/dev/ptmx").unwrap();
            let started = Instant::now();
            let output = fixture.command(&start).stdin(terminal).output().unwrap();
            assert_eq!(line(&output).0, 2);
            started.elapsed()
        });
        // Below the time that a pipe is waited for.
        assert!(terminal < Duration::from_secs(2), "{terminal:?}");
    }
    let pipe = fastest(&|| {
        let mut child = fixture.command(&start).spawn().unwrap();
        let open = child.stdin.take();
        let started = Instant::now();
        let output = child.wait_with_output().unwrap();
        drop(open);
        assert_eq!(line(&output).0, 2);
        let waited = started.elapsed();
        // It waits for the pipe.
        assert!(waited > Duration::from_millis(1500), "{waited:?}");
        waited
    });
    assert!(pipe <= Duration::from_secs(4), "{pipe:?}");
    assert_eq!(data(&fixture), before);
}

// req: FR-TEC-007 AC 15
#[test]
fn parses_the_three_forms_of_office_that_a_person_types() {
    let fixture = Fixture::new();
    for arguments in [
        &["office", "--port", "2300"][..],
        &["office", "stop"],
        &["office", "serve", "--port", "2300"],
    ] {
        let output = fixture.call(arguments, b"");
        assert_ne!(code(&output), 2, "{arguments:?}");
    }
}
