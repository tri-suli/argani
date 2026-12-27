use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::time::Duration;

use argani_messages::{Language, key};
use argani_platform::lock::{Lock, LockError};
use serde_json::{Map, Value, json};

use super::resolve::matches_pattern;
use super::*;
use crate::home::testing::{directory, holder, home, locks, register, tree};
use crate::home::{Error, RegistryProblem};

fn violations(error: Option<Error>) -> Vec<String> {
    match error {
        Some(Error::ConfigInvalid { violations, .. }) => violations
            .iter()
            .map(|violation| violation.text(Language::En))
            .collect(),
        other => panic!("{other:?}"),
    }
}

fn changes(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn stored(home: &ArganiHome, name: &str) -> Value {
    serde_json::from_slice(&fs::read(home.project_file(name)).unwrap()).unwrap()
}

#[test]
fn registers_the_real_path_and_leaves_the_directory_alone() -> Result<()> {
    let (folder, home) = home();
    let web = directory(folder.path(), "web");
    fs::write(web.join("main.rs"), "fn main() {}").unwrap();
    let link = folder.path().join("link-web");
    symlink(&web, &link).unwrap();
    let before = tree(&web);

    let project = register(&home, "web", "WEB", &link, json!({}))?;

    assert_eq!(project.paths, std::slice::from_ref(&web));
    assert_eq!(
        stored(&home, "web"),
        json!({"schemaVersion": 1, "name": "web", "prefix": "WEB", "paths": [web], "verifyCommand": "none"})
    );
    assert_eq!(tree(&web), before);
    assert_eq!(home.project("web")?, project);
    Ok(())
}

#[test]
fn creates_a_private_argani_home_with_the_first_project() -> Result<()> {
    let (folder, home) = home();
    let web = directory(folder.path(), "web");
    assert!(!home.root().exists());

    register(&home, "web", "WEB", &web, json!({}))?;

    let mode = fs::metadata(home.root()).map(|m| m.permissions().mode() & 0o777);
    assert_eq!(mode.ok(), Some(0o700));
    let written = fs::read_to_string(home.root().join("home.json")).unwrap();
    assert!(written.starts_with("{\"schemaVersion\":1,"), "{written}");
    assert!(home.root().join("projects").is_dir() && home.root().join("events").is_dir());
    Ok(())
}

#[test]
fn stores_the_directory_in_composed_form() -> Result<()> {
    let (folder, home) = home();
    let decomposed = directory(folder.path(), "cafe\u{301}");

    let project = register(&home, "web", "WEB", &decomposed, json!({}))?;

    assert!(project.paths[0].ends_with("caf\u{e9}"));
    assert_eq!(home.resolve(&decomposed)?.project, "web");
    Ok(())
}

#[test]
fn adds_a_directory_without_changing_another_key() -> Result<()> {
    let (folder, home) = home();
    let web = directory(folder.path(), "web");
    let old = directory(folder.path(), "web-old");
    register(&home, "web", "WEB", &web, json!({"acLimit": 3}))?;
    let mut expected = stored(&home, "web");
    expected["paths"] = json!([web, old]);

    home.add_directory(&locks(&home), &holder(), "web", &old)?;
    home.add_directory(&locks(&home), &holder(), "web", &old)?;

    assert_eq!(stored(&home, "web"), expected);
    Ok(())
}

#[test]
fn refuses_what_would_make_the_registry_inconsistent() -> Result<()> {
    let (folder, home) = home();
    let web = directory(folder.path(), "web");
    let api = directory(folder.path(), "api");
    register(&home, "web", "WEB", &web, json!({}))?;
    let before = tree(home.root().join("projects").as_path());

    let shared = register(&home, "api", "API", &web, json!({})).err();
    assert!(
        matches!(&shared, Some(Error::RegistryInconsistent { problem: RegistryProblem::ProjectsShareDirectory(names), .. }) if names == &["web"]),
        "{shared:?}"
    );
    assert_eq!(
        shared.and_then(|e| e.key()),
        Some(key::REGISTRY_INCONSISTENT)
    );
    assert_eq!(
        violations(register(&home, "web", "API", &api, json!({})).err()),
        ["key name: web is already used by project web"]
    );
    for name in ["../x", "Web"] {
        assert_eq!(
            violations(register(&home, name, "API", &api, json!({})).err()),
            ["key name: does not match the pattern ^[a-z0-9][a-z0-9-]{0,39}$"]
        );
    }
    assert_eq!(
        violations(register(&home, "nul", "API", &api, json!({})).err()),
        ["key name: nul is a reserved name"]
    );
    assert_eq!(
        violations(register(&home, "api", "API", &api, json!({"acLimit": 0})).err()),
        ["key acLimit: must be a positive integer"]
    );
    assert_eq!(tree(home.root().join("projects").as_path()), before);

    let leftover = home.project_folder("api");
    fs::create_dir_all(leftover.join("tasks")).unwrap();
    assert!(matches!(
        register(&home, "api", "API", &api, json!({})),
        Err(Error::RegistryInconsistent {
            problem: RegistryProblem::ProjectWithoutFile(_),
            ..
        })
    ));
    fs::remove_dir(leftover.join("tasks")).unwrap();
    register(&home, "api", "API", &api, json!({}))?;
    Ok(())
}

#[test]
fn refuses_a_directory_that_holds_the_argani_home() {
    let (folder, home) = home();
    home.ensure().unwrap();
    let before = tree(home.root());

    // Contains it, is it, and is inside it.
    let inside = home.root().join("projects");
    for directory in [folder.path(), home.root(), &inside] {
        let error = register(&home, "web", "WEB", directory, json!({})).err();

        let text = violations(error).join("; ");
        assert!(
            text.starts_with("key paths: ")
                && text.ends_with("is, is inside, or contains the argani home"),
            "{text}"
        );
    }
    assert!(tree(&home.root().join("projects")).is_empty());
    assert!(!home.project_folder("web").exists());
    let mut after = tree(home.root());
    // The lock of the registry stays behind.
    after.retain(|path, _| !path.starts_with(home.root().join("locks")));
    assert_eq!(after, before);
}

// req: FR-BRD-004 AC 1
#[test]
fn refuses_a_prefix_that_another_project_uses_in_any_letter_case() -> Result<()> {
    let (folder, home) = home();
    register(
        &home,
        "web",
        "WEB",
        &directory(folder.path(), "web"),
        json!({}),
    )?;
    let other = directory(folder.path(), "other");

    let found = violations(register(&home, "other", "web", &other, json!({})).err());

    assert!(
        found.contains(&"key prefix: web is already used by project web".to_owned()),
        "{found:?}"
    );
    assert!(!home.project_file("other").exists());
    Ok(())
}

// req: FR-BRD-025 AC 1
#[test]
fn lets_only_one_of_two_concurrent_registrations_take_a_prefix() {
    // A registration waits for the registry lock: without the lock this always fails.
    {
        let (folder, home) = home();
        home.ensure().unwrap();
        let held = locks(&home);
        let _registry = held.acquire(&Lock::Registry, &holder()).unwrap();
        let impatient = locks(&home).with_wait_limit(Duration::ZERO);
        let web = directory(folder.path(), "web");
        let waited = home.register_project(&impatient, &holder(), "web", "WEB", &web, Map::new());
        assert!(matches!(
            waited,
            Err(Error::Lock(LockError::Timeout { .. }))
        ));
        assert!(!home.project_file("web").exists());
    }

    for _ in 0..10 {
        let (folder, home) = home();
        home.ensure().unwrap();
        let outcomes: Vec<_> = std::thread::scope(|scope| {
            ["web", "api"]
                .map(|name| {
                    let (home, path) = (&home, directory(folder.path(), name));
                    scope.spawn(move || register(home, name, "WEB", &path, json!({})))
                })
                .map(|thread| thread.join().unwrap())
                .into_iter()
                .collect()
        });

        assert_eq!(outcomes.iter().filter(|o| o.is_ok()).count(), 1);
        let refused = outcomes.into_iter().find_map(|o| o.err());
        assert_eq!(violations(refused).len(), 1);
    }
}

#[test]
fn offers_a_prefix_from_the_letters_of_the_name() -> Result<()> {
    let (folder, home) = home();
    assert_eq!(home.prefix_candidate("tri-9sula")?.as_deref(), Some("TRI"));
    register(&home, "a", "TRI", &directory(folder.path(), "a"), json!({}))?;
    assert_eq!(home.prefix_candidate("trisula")?.as_deref(), Some("TRIS"));
    assert_eq!(home.prefix_candidate("tri")?, None);
    assert_eq!(home.prefix_candidate("a-1")?, None);
    assert_eq!(home.prefix_candidate("ab")?.as_deref(), Some("AB"));
    Ok(())
}

#[test]
fn updates_only_the_given_keys() -> Result<()> {
    let (folder, home) = home();
    let web = directory(folder.path(), "web");
    register(
        &home,
        "web",
        "WEB",
        &web,
        json!({"acLimit": 3, "language": "english"}),
    )?;
    let (locks, holder) = (locks(&home), holder());

    let project = home.update_project(
        &locks,
        &holder,
        "web",
        changes(json!({"acLimit": null, "verifyCommand": "npm test", "prefix": "WBS"})),
    )?;

    assert_eq!(project.prefix, "WBS");
    assert_eq!(
        stored(&home, "web"),
        json!({"schemaVersion": 1, "name": "web", "prefix": "WBS", "paths": [web], "verifyCommand": "npm test", "language": "english"})
    );
    for key in ["name", "paths", "schemaVersion"] {
        let refused = home.update_project(&locks, &holder, "web", changes(json!({key: "x"})));
        assert_eq!(
            violations(refused.err()),
            [format!("key {key}: {key} is not allowed here")]
        );
    }
    assert!(matches!(
        home.update_project(&locks, &holder, "api", Map::new()),
        Err(Error::ProjectNotRegistered { .. })
    ));
    assert!(matches!(
        home.add_directory(&locks, &holder, "../web", &web),
        Err(Error::ProjectNotRegistered { .. })
    ));
    Ok(())
}

#[test]
fn keeps_the_prefix_of_a_project_that_has_a_task_or_a_number() -> Result<()> {
    let (folder, home) = home();
    register(
        &home,
        "web",
        "WEB",
        &directory(folder.path(), "web"),
        json!({}),
    )?;
    let (locks, holder) = (locks(&home), holder());
    let rename = changes(json!({"prefix": "WBS"}));
    let refused = |rename: &Map<String, Value>| {
        violations(
            home.update_project(&locks, &holder, "web", rename.clone())
                .err(),
        )
    };
    let expected =
        ["key prefix: cannot be changed once the project has tasks; the prefix stays WEB"];

    fs::create_dir_all(home.project_folder("web").join("tasks/01-a")).unwrap();
    assert_eq!(refused(&rename), expected);

    fs::remove_dir_all(home.project_folder("web").join("tasks")).unwrap();
    fs::write(
        home.ledger_file(),
        "{\"kind\":\"task-number\",\"prefix\":\"WEB\",\"project\":\"web\",\"number\":1}\n",
    )
    .unwrap();
    assert_eq!(refused(&rename), expected);
    home.update_project(&locks, &holder, "web", changes(json!({"prefix": "WEB"})))?;
    Ok(())
}

#[test]
fn keeps_projects_with_broken_values_and_names_the_unreadable_ones() -> Result<()> {
    let (folder, home) = home();
    assert!(home.projects()?.is_empty());
    let web = directory(folder.path(), "web");
    register(&home, "web", "WEB", &web, json!({}))?;
    for (name, content) in [("broken", "{"), ("newer", "{\"schemaVersion\":2}")] {
        fs::create_dir_all(home.project_folder(name)).unwrap();
        fs::write(home.project_file(name), content).unwrap();
    }
    fs::create_dir_all(home.project_folder("empty")).unwrap();
    fs::create_dir_all(home.project_folder(".trash-1")).unwrap();
    fs::write(home.project_file(".trash-1"), "{}").unwrap();
    fs::write(home.root().join("projects/note"), "").unwrap();
    fs::create_dir_all(home.project_file("odd")).unwrap();

    let found: Vec<_> = home
        .projects()?
        .into_iter()
        .map(|p| (p.folder, p.project.is_ok()))
        .collect();
    assert_eq!(
        found,
        [
            ("broken", false),
            ("newer", false),
            ("odd", false),
            ("web", true)
        ]
        .map(|(name, ok)| (name.to_owned(), ok))
    );
    assert!(matches!(
        home.project("broken"),
        Err(Error::ConfigInvalid { .. })
    ));
    let newer = home.project("newer").err();
    assert!(matches!(
        &newer,
        Some(Error::HomeSchemaNewer { found: 2, .. })
    ));
    let elsewhere = directory(folder.path(), "elsewhere");
    let missing = home.resolve(&elsewhere).err();
    assert!(
        matches!(&missing, Some(Error::ProjectNotRegistered { unreadable, .. }) if unreadable.len() == 3),
        "{missing:?}"
    );
    assert_eq!(
        missing.and_then(|e| e.key()),
        Some(key::PROJECT_NOT_REGISTERED)
    );
    Ok(())
}

#[test]
fn reports_files_that_cannot_be_read_or_written() -> Result<()> {
    let (folder, home) = home();
    let web = directory(folder.path(), "web");
    register(&home, "web", "WEB", &web, json!({}))?;
    let gone = folder.path().join("gone");
    assert!(matches!(
        register(&home, "api", "API", &gone, json!({})),
        Err(Error::Io { .. })
    ));
    let (locks, holder) = (locks(&home), holder());
    assert!(matches!(
        home.add_directory(&locks, &holder, "web", &gone),
        Err(Error::Io { .. })
    ));
    let project_folder = home.project_folder("web");
    fs::set_permissions(&project_folder, fs::Permissions::from_mode(0o500)).unwrap();
    let denied = home.update_project(&locks, &holder, "web", Map::new());
    assert!(matches!(denied, Err(Error::Io { .. })));
    fs::set_permissions(&project_folder, fs::Permissions::from_mode(0o700)).unwrap();

    fs::write(home.project_file("web"), "[]").unwrap();
    assert!(matches!(
        home.update_project(&locks, &holder, "web", Map::new()),
        Err(Error::ConfigInvalid { .. })
    ));
    assert!(matches!(
        home.add_directory(&locks, &holder, "web", &web),
        Err(Error::ConfigInvalid { .. })
    ));
    fs::remove_dir_all(home.root().join("projects")).unwrap();
    fs::write(home.root().join("projects"), "").unwrap();
    assert!(matches!(home.projects(), Err(Error::Io { .. })));
    Ok(())
}

// req: FR-BRD-003 AC 1
#[test]
fn resolves_registered_and_working_paths() -> Result<()> {
    let (folder, home) = home();
    let root = folder.path().canonicalize().unwrap();
    let web = directory(folder.path(), "web");
    let working = format!("{}/wt/web-*", root.display());
    register(
        &home,
        "web",
        "WEB",
        &web,
        json!({"workingPaths": [working]}),
    )?;
    let inside = directory(folder.path(), "web/src/a");
    for name in ["wt/web-12/docs", "wt/api-1"] {
        fs::create_dir_all(root.join(name)).unwrap();
    }

    let resolved = home.resolve(&inside)?;
    assert_eq!((resolved.project.as_str(), resolved.root), ("web", web));
    let resolved = home.resolve(&root.join("wt/web-12/docs"))?;
    assert_eq!(
        (resolved.project.as_str(), resolved.root),
        ("web", root.join("wt/web-12"))
    );
    for path in [
        root.join("wt/api-1"),
        root.join("missing"),
        home.root().to_owned(),
    ] {
        assert!(matches!(
            home.resolve(&path),
            Err(Error::ProjectNotRegistered { .. })
        ));
    }
    Ok(())
}

// req: FR-BRD-003 AC 2
#[test]
fn lets_the_closest_ancestor_win() -> Result<()> {
    let (folder, home) = home();
    let outer = directory(folder.path(), "");
    let inner = directory(folder.path(), "api");
    register(&home, "web", "WEB", &outer, json!({}))?;
    register(&home, "api", "API", &inner, json!({}))?;

    assert_eq!(
        home.resolve(&directory(folder.path(), "api/src"))?.project,
        "api"
    );
    Ok(())
}

#[test]
fn never_passes_over_a_newer_project_for_one_further_up() -> Result<()> {
    let (folder, home) = home();
    let outer = directory(folder.path(), "");
    let inner = directory(folder.path(), "api");
    let copy = directory(folder.path(), "copies/one");
    let pattern = copy.with_file_name("*").display().to_string();
    register(&home, "web", "WEB", &outer, json!({}))?;
    register(
        &home,
        "api",
        "API",
        &inner,
        json!({"workingPaths": [pattern]}),
    )?;
    let mut newer = stored(&home, "api");
    newer["schemaVersion"] = json!(2);
    fs::write(home.project_file("api"), newer.to_string()).unwrap();

    for inside in [&directory(folder.path(), "api/src"), &copy] {
        let found = home.resolve(inside);
        assert!(
            matches!(&found, Err(Error::HomeSchemaNewer { file, .. }) if *file == home.project_file("api")),
            "{found:?}"
        );
    }
    assert_eq!(home.resolve(&outer)?.project, "web");

    // Its own prefix can still be read, so it is not the project of another one.
    assert_eq!(home.project_with_prefix("OPS")?, None);

    // Without a prefix that can be read, it may be the project of any unknown prefix.
    newer["prefix"] = json!(7);
    fs::write(home.project_file("api"), newer.to_string()).unwrap();
    assert!(matches!(
        home.project_with_prefix("OPS"),
        Err(Error::HomeSchemaNewer { .. })
    ));
    assert_eq!(home.project_with_prefix("WEB")?.unwrap().name, "web");
    Ok(())
}

// req: FR-BRD-003 AC 3
#[test]
fn refuses_a_directory_that_two_projects_claim() -> Result<()> {
    let (folder, home) = home();
    let shared = directory(folder.path(), "x");
    let working = shared.display().to_string();
    register(&home, "web", "WEB", &shared, json!({}))?;
    register(
        &home,
        "api",
        "API",
        &directory(folder.path(), "api"),
        json!({"workingPaths": [working]}),
    )?;

    let error = home.resolve(&shared).err();

    assert!(
        matches!(&error, Some(Error::RegistryInconsistent { problem: RegistryProblem::ProjectsShareDirectory(names), .. }) if names == &["api", "web"]),
        "{error:?}"
    );
    Ok(())
}

#[test]
fn compares_paths_with_or_without_letter_case() {
    let cases = [
        ("/wt/Web-?", "/wt/web-1", true, true),
        ("/wt/Web-?", "/wt/web-1", false, false),
        ("/wt/web-*", "/wt/web-1/sub", false, false),
        ("/wt/[a]{b}*", "/wt/[a]{b}c", false, true),
        ("/wt/web/", "/wt/web", false, true),
    ];
    for (pattern, path, ignore_case, expected) in cases {
        let found = matches_pattern(pattern, Path::new(path), ignore_case);
        assert_eq!(found, expected, "{pattern} {path} {ignore_case}");
    }
}

#[test]
fn lists_related_projects_that_are_not_registered() -> Result<()> {
    let (folder, home) = home();
    register(
        &home,
        "api",
        "API",
        &directory(folder.path(), "api"),
        json!({}),
    )?;
    let web = register(
        &home,
        "web",
        "WEB",
        &directory(folder.path(), "web"),
        json!({"relatedProjects": ["api", "shop"]}),
    )?;

    assert_eq!(home.unregistered_related(&web)?, ["shop"]);
    Ok(())
}

#[test]
fn reads_a_pattern_by_characters_and_takes_a_backslash_literally() {
    assert!(matches_pattern(
        "/wt/caf?",
        Path::new("/wt/caf\u{e9}"),
        false
    ));
    assert!(matches_pattern("/wt/a\\b", Path::new("/wt/a\\b"), false));
    assert!(!matches_pattern("/wt/a\\b", Path::new("/wt/ab"), false));
    for (pattern, path, expected) in [
        ("/wt/*\u{e9}*x", "/wt/a\u{e9}bx", true),
        ("/wt/*\u{e9}*x", "/wt/aebx", false),
        ("/wt/?", "/wt/ab", false),
        ("/wt/*", "/wt/a/b", false),
        ("/*", "/wt", true),
        ("/wt/_*", "/wt/_a", true),
        ("/wt/[a]*", "/wt/ab", false),
        ("/wt/{a,b}*", "/wt/{a,b}c", true),
    ] {
        let found = matches_pattern(pattern, Path::new(path), false);
        assert_eq!(found, expected, "{pattern} {path}");
    }
}

#[test]
fn claims_nothing_by_a_relative_path_written_by_hand() {
    let (folder, home) = home();
    let web = directory(folder.path(), "web");
    register(&home, "web", "WEB", &web, json!({})).unwrap();
    let file = home.project_file("web");
    let text = fs::read_to_string(&file).unwrap();
    let edited = text.replace(web.to_str().unwrap(), "src");
    fs::write(file, edited).unwrap();

    assert!(home.resolve(&web).is_err());
}

/// The four kinds of problems that only the registry finds, in both languages. The other 21 are in
/// the tests of the configuration.
// req: FR-QAS-005 AC 7
#[test]
fn names_the_problems_of_the_registry_in_both_languages() -> Result<()> {
    let (folder, home) = home();
    let web = directory(folder.path(), "web");
    let other = directory(folder.path(), "other");
    register(&home, "web", "WEB", &web, json!({}))?;
    fs::create_dir_all(home.project_folder("web").join("tasks/01-a")).unwrap();
    let both = |found: &[Violation]| {
        assert_eq!(found.len(), 1, "{found:?}");
        [Language::En, Language::Id].map(|language| found[0].text(language))
    };
    let refused = |error: Option<Error>| match error {
        Some(Error::ConfigInvalid { violations, .. }) => both(&violations),
        other => panic!("{other:?}"),
    };

    assert_eq!(
        refused(register(&home, "other", "WEB", &other, json!({})).err()),
        [
            "key prefix: WEB is already used by project web",
            "kunci prefix: WEB sudah dipakai proyek web"
        ]
    );
    let renamed = changes(json!({"prefix": "WBS"}));
    assert_eq!(
        refused(
            home.update_project(&locks(&home), &holder(), "web", renamed)
                .err()
        ),
        [
            "key prefix: cannot be changed once the project has tasks; the prefix stays WEB",
            "kunci prefix: tidak bisa diubah sesudah proyek punya task; awalan tetap WEB"
        ]
    );
    let file = other.join("file");
    fs::write(&file, "").unwrap();
    let shown = file.display();
    assert_eq!(
        refused(register(&home, "other", "OTH", &file, json!({})).err()),
        [
            format!("key paths: directory {shown} does not exist; run again with in <dir>"),
            format!("kunci paths: direktori {shown} tidak ada; ulangi dengan in <dir>")
        ]
    );
    let file = home.project_file("web");
    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    let shown = file.display();
    let found = home.projects()?.remove(0).project;
    let Err(Unreadable::Invalid(found)) = found else {
        panic!("{found:?}");
    };
    assert_eq!(
        both(&found),
        [
            format!("key (file): {shown} cannot be read"),
            format!("kunci (file): {shown} tidak bisa dibaca")
        ]
    );
    Ok(())
}
