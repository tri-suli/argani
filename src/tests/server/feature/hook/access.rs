//! What no hook may do, seen by the recorder of the platform: open a lock file, or ask for the
//! type of a file system.

use argani_platform::lock::Lock;

use super::*;

// req: FR-ARC-012 AC 2
// req: FR-ARC-025 AC 4
#[test]
fn opens_no_lock_file_and_asks_for_no_file_system_type_in_any_event() {
    let mut fixture = Fixture::new();
    let log = fixture.root.join("access.jsonl");
    fixture.environment.extend([
        ("ARGANI_TEST_ACCESS_LOG", log.display().to_string()),
        // A home that would be warned of, if anything asked.
        ("ARGANI_TEST_FILE_SYSTEM", "nfs".to_owned()),
    ]);
    fixture.claim("s1", &[("argani:builder", None, &["build.md"])]);
    let lock = Lock::Task {
        project: "web".to_owned(),
        number: 12,
    };
    let path = lock.path(&fixture.home()).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let held = fs::File::create(path).unwrap();
    held.lock().unwrap();
    let builder = Some("argani:builder");
    let agent = fixture.input("s1", builder, json!({}));

    for (event, input) in [
        (
            "before-write",
            fixture.write(builder, &fixture.file("build.md"), "x"),
        ),
        ("before-shell", fixture.shell(builder, "ls")),
        ("before-read", fixture.read(&fixture.file("spec.md"))),
        ("agent-start", agent.clone()),
        ("after-tool", agent.clone()),
        ("agent-stop", agent),
        (
            "session-start",
            fixture.input("s1", None, json!({"source": "startup"})),
        ),
    ] {
        fixture.hook(event, &input);
    }

    // The task was found and recorded on, with its lock held all along.
    assert!(!fixture.events().is_empty());
    assert_eq!(fs::read_to_string(log).unwrap_or_default(), "");
    assert!(!fixture.home().join("locks/home-filesystem-warned").exists());
}
