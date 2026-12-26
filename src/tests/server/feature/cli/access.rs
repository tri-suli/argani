//! What the recorder and the fakes of the platform show of a subcommand: the type of the file
//! system of the home, and the owner of the temporary folder.

use super::cli_actions::*;
use super::*;

const WARNING: &str = "home-filesystem-unreliable";

/// A task that can be approved, on a file system that answers as `kind`.
fn on_file_system(kind: &str) -> Fixture {
    let mut fixture = task_fixture();
    put(&fixture, "intent.md", &intent());
    let log = fixture.root.join("access.jsonl").display().to_string();
    fixture.environment.extend([
        ("ARGANI_TEST_FILE_SYSTEM", kind.to_owned()),
        ("ARGANI_TEST_ACCESS_LOG", log),
    ]);
    fixture
}

fn approve(fixture: &Fixture) -> Value {
    let (exit, value) = fixture.json(&["task", "approve", "WEB-12", "intent"], "");
    assert_eq!((exit, &value["result"]), (0, &json!("ok")), "{value}");
    value
}

fn warnings(value: &Value) -> usize {
    let messages = value["messages"].as_array().unwrap();
    messages.iter().filter(|m| m["key"] == WARNING).count()
}

/// The kinds of access that the recorder saw.
fn accessed(fixture: &Fixture) -> BTreeSet<String> {
    let log = fs::read_to_string(fixture.root.join("access.jsonl")).unwrap_or_default();
    log.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .map(|line| line["kind"].as_str().unwrap().to_owned())
        .collect()
}

fn marker(fixture: &Fixture) -> PathBuf {
    fixture.home().join("locks/home-filesystem-warned")
}

// req: FR-ARC-025 AC 1
#[test]
fn warns_once_of_a_home_on_a_network_file_system() {
    let fixture = on_file_system("nfs");
    assert!(!marker(&fixture).exists());

    let first = approve(&fixture);
    let (exit, second) = fixture.json(&["task", "sync", "WEB-12"], "");
    assert_eq!(exit, 0, "{second}");

    assert_eq!(
        (warnings(&first), warnings(&second)),
        (1, 0),
        "{first} {second}"
    );
    assert!(marker(&fixture).exists());
    assert!(accessed(&fixture).contains("lock-open"));
}

// req: FR-ARC-025 AC 2
#[test]
fn says_nothing_of_a_home_on_a_local_or_unknown_file_system() {
    for kind in ["ext4", "unknown", "failure"] {
        let fixture = on_file_system(kind);

        let value = approve(&fixture);

        assert_eq!(value["messages"], json!([]), "{kind}");
        assert!(!marker(&fixture).exists(), "{kind}");
        // The question was asked.
        assert!(accessed(&fixture).contains("statfs"), "{kind}");
    }
}

// req: FR-ARC-023 AC 2
#[test]
fn refuses_a_temporary_folder_of_another_account_and_writes_nothing_there() {
    let mut fixture = task_fixture();
    fixture
        .environment
        .push(("ARGANI_TEST_USER_ID", "4242".to_owned()));
    // Private, and of the account that runs the test, so not of account 4242.
    let folder = fixture.root.join("tmp/argani-4242");
    fs::create_dir(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    let report = folder.join("report.json");
    fs::write(&report, "{}").unwrap();
    let before = fixture.files();
    let file = report.display().to_string();
    let arguments = ["factory", "split", "WEB-12", "--session", SESSION];

    let (exit, value) = fixture.json(&[&arguments[..], &["--input-file", &file]].concat(), "");

    assert_eq!(exit, 3, "{value}");
    assert_eq!(fixture.files(), before);
    let left: Vec<_> = fs::read_dir(&folder).unwrap().flatten().collect();
    assert_eq!(left.len(), 1);
    assert_eq!(fs::read_to_string(&report).unwrap(), "{}");
}
