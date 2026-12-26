use std::ffi::OsString;
use std::time::Duration;

use super::*;
use crate::runner::{self, Invocation, Program};

fn environment(variables: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
    variables
        .iter()
        .map(|(name, value)| (name.into(), value.into()))
        .collect()
}

#[test]
fn replaces_each_secret_value_with_the_name_of_its_variable() {
    let variables = environment(&[("api_token", "abc123secretvalue")]);
    assert_eq!(
        redact(b"a abc123secretvalue b abc123secretvalue", &variables),
        "a [redacted:api_token] b [redacted:api_token]"
    );
}

// req: FR-QAS-026 AC 3
#[test]
fn leaves_the_value_of_a_variable_whose_name_is_not_secret() {
    let variables = environment(&[("HOME", "/home/ana")]);
    assert_eq!(redact(b"in /home/ana", &variables), "in /home/ana");
}

#[test]
fn leaves_a_value_shorter_than_eight_characters() {
    let variables = environment(&[("TOKEN", "éééé123"), ("SECRET", "éééé1234")]);
    assert_eq!(
        redact("éééé123 éééé1234".as_bytes(), &variables),
        "éééé123 [redacted:SECRET]"
    );
}

#[test]
fn redacts_a_value_that_holds_another_as_a_whole() {
    let variables = environment(&[
        ("A_TOKEN", "innervalue"),
        ("Z_TOKEN", "outer-innervalue-outer"),
    ]);
    assert_eq!(
        redact(b"outer-innervalue-outer innervalue", &variables),
        "[redacted:Z_TOKEN] [redacted:A_TOKEN]"
    );
}

#[test]
fn takes_the_first_name_of_equal_values_and_of_values_of_equal_length() {
    let variables = environment(&[
        ("B_TOKEN", "samevalue"),
        ("A_TOKEN", "samevalue"),
        ("D_TOKEN", "value-one"),
        ("C_TOKEN", "onesecond"),
    ]);
    assert_eq!(redact(b"samevalue", &variables), "[redacted:A_TOKEN]");
    // The two values overlap in "one": neither may leave a part behind.
    assert_eq!(redact(b"value-onesecond", &variables), "[redacted:C_TOKEN]");
}

#[test]
fn joins_a_value_with_every_range_it_overlaps() {
    let variables = environment(&[
        ("A_TOKEN", "left-side-value"),
        ("B_TOKEN", "right-side-value"),
        ("C_TOKEN", "value..right"),
    ]);
    assert_eq!(
        redact(b"<left-side-value..right-side-value>", &variables),
        "<[redacted:B_TOKEN]>"
    );
}

#[test]
fn never_redacts_a_marker_again() {
    let variables = environment(&[("TOKEN", "abc123secretvalue"), ("SECRET", "redacted")]);
    assert_eq!(
        redact(b"abc123secretvalue redacted", &variables),
        "[redacted:TOKEN] [redacted:SECRET]"
    );
}

#[test]
fn replaces_the_lines_of_a_private_key_block() {
    let text = b"before\r\n  -----BEGIN RSA PRIVATE KEY-----\r\nAAAA\r\n-----END RSA PRIVATE KEY----- x\r\nafter\n";
    assert_eq!(
        redact(text, &[]),
        "before\r\n[redacted:private-key]\r\nafter\n"
    );
    let one_line = br#"{"key":"-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"}"#;
    assert_eq!(redact(one_line, &[]), "[redacted:private-key]");
}

#[test]
fn redacts_a_private_key_block_without_an_end_to_the_end_of_the_text() {
    assert_eq!(
        redact(b"ok\n-----BEGIN PRIVATE KEY-----\nAAAA\nBBB", &[]),
        "ok\n[redacted:private-key]"
    );
}

#[test]
fn leaves_other_blocks() {
    let text =
        "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n-----BEGIN PRIVATE KEY\n";
    assert_eq!(redact(text.as_bytes(), &[]), text);
}

#[test]
fn redacts_a_secret_inside_a_key_block_and_one_that_leaves_it() {
    let variables = environment(&[("TOKEN", "KEY----- and-more")]);
    assert_eq!(
        redact(
            b"-----BEGIN PRIVATE KEY-----\n-----END PRIVATE KEY----- and-more",
            &variables
        ),
        "[redacted:private-key]"
    );
    let inside = environment(&[("TOKEN", "AAAAAAAAAAAA")]);
    assert_eq!(
        redact(
            b"-----BEGIN PRIVATE KEY-----\nAAAAAAAAAAAA\n-----END PRIVATE KEY-----",
            &inside
        ),
        "[redacted:private-key]"
    );
}

#[cfg(unix)]
#[test]
fn finds_a_value_in_text_that_is_not_utf_8() {
    use std::os::unix::ffi::OsStringExt;
    let value = b"sec\xffretvalue".to_vec();
    let variables = vec![("TOKEN".into(), OsString::from_vec(value.clone()))];
    let text = [b"\xfe ", value.as_slice()].concat();
    assert_eq!(redact(&text, &variables), "\u{fffd} [redacted:TOKEN]");
}

#[test]
fn redacts_before_any_cut_of_the_output() {
    // The value lies across the first read of the runner and across a line boundary.
    let secret = "first-half\nsecond-half";
    let variables = environment(&[("TOKEN", secret)]);
    let folder = tempfile::tempdir().unwrap();
    let printed = "x".repeat(64 * 1024 - 5) + secret;
    std::fs::write(folder.path().join("printed"), &printed).unwrap();
    let path = folder.path().join("out");
    let outcome = runner::run(
        &Invocation {
            program: Program::Shell("cat printed"),
            directory: folder.path(),
            limit: Some(Duration::from_secs(60)),
            stdout: &path,
            stderr: None,
        },
        &mut || false,
    )
    .unwrap();
    let redacted = output(&outcome.stdout, &variables).unwrap();
    assert!(redacted.ends_with("x[redacted:TOKEN]"));
    assert!(!redacted.contains("first-half"));
}

#[test]
fn reads_a_working_file_redacted() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("config");
    std::fs::write(&path, "KEY=abc123secretvalue\n").unwrap();
    let variables = environment(&[("SERVICE_TOKEN", "abc123secretvalue")]);
    let file = working_file(&path, &variables).unwrap();
    assert_eq!(file.0, "KEY=[redacted:SERVICE_TOKEN]\n");
    assert!(working_file(&folder.path().join("none"), &variables).is_none());
}

#[test]
fn redacts_keys_that_follow_another_block_on_the_same_line() {
    let joined = b"-----BEGIN PRIVATE KEY-----\nAAAA\n\
        -----END PRIVATE KEY----------BEGIN PRIVATE KEY-----\nBBBB\n\
        -----END PRIVATE KEY-----\nafter";
    assert_eq!(redact(joined, &[]), "[redacted:private-key]\nafter");
    let after_certificate = b"-----BEGIN CERTIFICATE-----\nCCCC\n\
        -----END CERTIFICATE----------BEGIN PRIVATE KEY-----\nBBBB\n\
        -----END PRIVATE KEY-----\nafter";
    assert_eq!(
        redact(after_certificate, &[]),
        "-----BEGIN CERTIFICATE-----\nCCCC\n[redacted:private-key]\nafter"
    );
    let one_line = b"-----BEGIN CERTIFICATE-----C-----END CERTIFICATE----------BEGIN PRIVATE \
        KEY-----A-----END PRIVATE KEY-----\nafter";
    assert_eq!(redact(one_line, &[]), "[redacted:private-key]\nafter");
}

#[test]
fn takes_time_in_proportion_to_the_text_and_not_to_the_square_of_its_secrets() {
    let variables = environment(&[("TOKEN", "abc123secretvalue")]);
    let text = "abc123secretvalue\n".repeat(200_000);
    let started = std::time::Instant::now();
    let redacted = redact(text.as_bytes(), &variables);
    assert_eq!(redacted, "[redacted:TOKEN]\n".repeat(200_000));
    assert!(started.elapsed() < Duration::from_secs(20));
}

#[test]
fn ends_a_key_block_without_an_end_where_the_lines_stop_being_a_key() {
    let text = b"-----BEGIN RSA PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\n\
        DEK-Info: AES-128-CBC,00\n\nAAAA+/bb==\nerror: build failed\nnext\n";
    assert_eq!(
        redact(text, &[]),
        "[redacted:private-key]\nerror: build failed\nnext\n"
    );
}

#[test]
fn keeps_a_whole_key_block_redacted_whatever_its_lines_look_like() {
    let prefixed = b"app | -----BEGIN PRIVATE KEY-----\napp | AAAA\n\
        app | -----END PRIVATE KEY-----\nnext";
    assert_eq!(redact(prefixed, &[]), "[redacted:private-key]\nnext");
    // A block without an end, then a whole one.
    let both = b"-----BEGIN PRIVATE KEY-----\nAAAA\n- stop\n-----BEGIN PRIVATE KEY-----\n\
        BBBB\n-----END PRIVATE KEY-----\nnext";
    assert_eq!(
        redact(both, &[]),
        "[redacted:private-key]\n- stop\n[redacted:private-key]\nnext"
    );
}
