use std::path::Path;

use argani_messages::{Language, key};
use serde_json::{Value, json};

use super::*;

const HOME: &str = "/home/ana/.argani";

fn document(changes: Value) -> Value {
    let mut document = json!({
        "schemaVersion": 1, "name": "web", "prefix": "WEB",
        "paths": ["/home/ana/web"], "verifyCommand": "npm test"
    });
    for (key, value) in changes.as_object().unwrap() {
        match value {
            Value::Null => document.as_object_mut().unwrap().remove(key),
            value => document
                .as_object_mut()
                .unwrap()
                .insert(key.clone(), value.clone()),
        };
    }
    document
}

fn parsed(changes: Value) -> Result<Project, Unreadable> {
    let text = document(changes).to_string();
    parse(text.as_bytes(), "web", Path::new(HOME), true)
}

/// `key: english problem` of every violation.
fn problems(changes: Value) -> Vec<String> {
    let violations = match parsed(changes) {
        Ok(project) => project.violations,
        Err(Unreadable::Invalid(violations)) => violations,
        Err(Unreadable::Newer { found }) => panic!("schema {found}"),
    };
    violations
        .iter()
        .map(|violation| violation.text(Language::En))
        .collect()
}

#[test]
fn accepts_the_example_of_the_data_contract() {
    let example = json!({
        "workingPaths": ["/home/ana/wt/web-*"],
        "diffCommand": "git diff origin/main...HEAD",
        "handover": [
            {"step": "merge-request", "by": "argani", "skill": "git-pull-request"},
            {"step": "publish", "by": "argani", "command": "publish {title} {link} {workingDirectory}"},
            {"step": "merge", "by": "human"}
        ],
        "checklists": ["code", "security", "ux", "api-contract", "compliance"],
        "checklistPaths": {"ux": ["src/pages/**"]},
        "reviewers": {"security": {"agent": "security-auditor", "required": true}, "ux": {"agent": "argani"}},
        "projectAgents": [{"role": "builder", "paths": ["api/**"], "agent": "backend-dev", "required": false}],
        "scopes": [
            {"name": "api-contract", "description": "Checks the API.", "checklist": "- one", "paths": ["api/**"]},
            {"name": "data", "description": "Checks data.", "checklistFile": "docs/data.md"}
        ],
        "timeLimits": {"high": "3h"},
        "relatedProjects": ["api"],
        "language": "indonesian",
        "snapshotIgnore": ["dist/"],
        "protectedPaths": [".github/**"],
        "agentModels": {"builder": "opus", "reviewer:code": {"low": "haiku", "high": "inherit"}},
        "acLimit": 5,
        "approvalPoints": ["intent", "handover"],
        "humanActionReasons": [{"name": "legal-review", "description": "Needs a lawyer."}]
    });

    let project = parsed(example.clone()).unwrap();

    assert_eq!(project.violations, []);
    assert_eq!(project.name, "web");
    assert_eq!(project.prefix, "WEB");
    assert_eq!(project.paths, [Path::new("/home/ana/web")]);
    for (key, value) in example.as_object().unwrap() {
        assert_eq!(project.setting(key), Some(value), "{key}");
    }
    assert_eq!(parsed(json!({"handover": "none"})).unwrap().violations, []);
}

// req: FR-BRD-006 AC 1
#[test]
fn refuses_a_time_limit_above_the_maximum() {
    assert_eq!(
        problems(json!({"timeLimits": {"high": "300m"}})),
        ["key timeLimits.high: 300m is above the limit 240m"]
    );
    assert_eq!(
        problems(json!({"timeLimits": {"maximum": "1h"}})),
        ["key timeLimits.high: 120m is above the limit 1h"]
    );
}

#[test]
fn reports_every_violation_and_keeps_only_valid_settings() {
    let project =
        parsed(json!({"acLimit": 0, "checklists": ["human"], "language": "english"})).unwrap();

    let found: Vec<_> = project
        .violations
        .iter()
        .map(|v| v.text(Language::En))
        .collect();
    assert_eq!(
        found,
        [
            "key checklists: human is a reserved name",
            "key acLimit: must be a positive integer"
        ]
    );
    assert_eq!(project.setting("acLimit"), None);
    assert_eq!(project.setting("checklists"), None);
    assert_eq!(project.setting("language"), Some(&json!("english")));
}

#[test]
fn suggests_the_closest_key_for_an_unknown_one() {
    assert_eq!(
        problems(json!({"verifycommand": "x", "acLimits": 3})),
        [
            "key acLimits: is not a known key (did you mean acLimit?)",
            "key verifycommand: is not a known key (did you mean verifyCommand?)"
        ]
    );
    let project = parsed(json!({"prefx": "A"})).unwrap();
    assert_eq!(
        project.violations[0].text(Language::Id),
        "kunci prefx: tidak dikenal (mungkin maksudnya prefix)"
    );
}

#[test]
fn judges_every_key() {
    let long = "a".repeat(41);
    let cases: &[(Value, &[&str])] = &[
        (
            json!({"schemaVersion": 0}),
            &["key schemaVersion: value 0 is not one of the allowed values: 1"],
        ),
        (
            json!({"name": "Web"}),
            &["key name: does not match the pattern ^[a-z0-9][a-z0-9-]{0,39}$"],
        ),
        (
            json!({"name": long}),
            &["key name: does not match the pattern ^[a-z0-9][a-z0-9-]{0,39}$"],
        ),
        (
            json!({"name": "com1"}),
            &["key name: com1 is a reserved name"],
        ),
        (
            json!({"name": "api"}),
            &["key name: must match the folder name web"],
        ),
        (
            json!({"prefix": "W"}),
            &["key prefix: does not match the pattern ^[A-Z]{2,6}$"],
        ),
        (
            json!({"prefix": "web"}),
            &["key prefix: does not match the pattern ^[A-Z]{2,6}$"],
        ),
        (json!({"paths": []}), &["key paths: must not be empty"]),
        (
            json!({"paths": ["web"]}),
            &["key paths: web must be an absolute path without `..`"],
        ),
        (
            json!({"paths": ["/a/../b"]}),
            &["key paths: /a/../b must be an absolute path without `..`"],
        ),
        (
            json!({"paths": ["/a", "/a"]}),
            &["key paths: lists /a more than once"],
        ),
        (
            json!({"paths": ["/home/ana"]}),
            &["key paths: /home/ana is, is inside, or contains the argani home"],
        ),
        (
            json!({"paths": ["/home/ana/.argani/x"]}),
            &["key paths: /home/ana/.argani/x is, is inside, or contains the argani home"],
        ),
        (
            json!({"verifyCommand": null}),
            &["key verifyCommand: is required"],
        ),
        (
            json!({"verifyCommand": " "}),
            &["key verifyCommand: must not be empty"],
        ),
        (
            json!({"diffCommand": "a\nb"}),
            &["key diffCommand: must be a single line"],
        ),
        (
            json!({"diffCommand": 1}),
            &["key diffCommand: has the wrong type, expected text"],
        ),
        (json!({"language": "id"}), &[]),
        (
            json!({"language": "x"}),
            &["key language: does not match the pattern ^[a-z]{2,40}$"],
        ),
        (
            json!({"snapshotIgnore": "x"}),
            &["key snapshotIgnore: has the wrong type, expected list"],
        ),
        (
            json!({"snapshotIgnore": [""]}),
            &["key snapshotIgnore.0: must not be empty"],
        ),
        (
            json!({"snapshotIgnore": [1]}),
            &["key snapshotIgnore.0: has the wrong type, expected text"],
        ),
        (
            json!({"workingPaths": ["wt/*"]}),
            &["key workingPaths.0: wt/* must be an absolute path without `..`"],
        ),
        (
            json!({"workingPaths": ["/wt/**"]}),
            &["key workingPaths.0: ** is not allowed here"],
        ),
        (
            json!({"protectedPaths": ["/etc"]}),
            &["key protectedPaths.0: /etc must be relative to the project root without `..`"],
        ),
        (
            json!({"protectedPaths": ["a/../b"]}),
            &["key protectedPaths.0: a/../b must be relative to the project root without `..`"],
        ),
        (
            json!({"handover": "some"}),
            &["key handover: value some is not one of the allowed values: none"],
        ),
        (
            json!({"handover": []}),
            &["key handover: must not be empty"],
        ),
        (
            json!({"handover": 1}),
            &["key handover: has the wrong type, expected list"],
        ),
        (
            json!({"handover": [1]}),
            &["key handover.0: has the wrong type, expected object"],
        ),
        (
            json!({"handover": [{}]}),
            &[
                "key handover.0.step: is required",
                "key handover.0.by: is required",
            ],
        ),
        (
            json!({"handover": [{"step": "deploy", "by": "human"}]}),
            &[
                "key handover.0.step: value deploy is not one of the allowed values: commit, push, merge-request, merge, publish, custom",
            ],
        ),
        (
            json!({"handover": [{"step": "push", "by": "argani", "when": 1}]}),
            &[
                "key handover.0.when: is not a known key (did you mean step?)",
                "key handover.0: must have exactly one of command, skill",
            ],
        ),
        (
            json!({"handover": [{"step": "push", "by": "argani", "command": "a", "skill": "b"}]}),
            &["key handover.0: must have exactly one of command, skill"],
        ),
        (
            json!({"handover": [{"step": "push", "by": "human", "command": "a"}]}),
            &["key handover.0.command: command is not allowed here"],
        ),
        (
            json!({"handover": [{"step": "push", "by": "human"}, {"step": "merge", "by": "argani", "skill": "m"}]}),
            &[
                "key handover: step 1 `push` by human is followed by `merge` by argani, but human steps may only come after the last argani step; make the later steps human too, or give step 1 to argani",
            ],
        ),
        (
            json!({"checklists": ["code", "code", "other"]}),
            &[
                "key checklists: lists code more than once",
                "key checklists: value other is not one of the allowed values: code, security, compliance, ux, ui-design, citation, format",
            ],
        ),
        (
            json!({"checklistPaths": []}),
            &["key checklistPaths: has the wrong type, expected object"],
        ),
        (
            json!({"checklistPaths": {"compliance": [], "ux": ["a"]}}),
            &[
                "key checklistPaths.compliance: compliance is not allowed here",
                "key checklistPaths.ux: refers to ux, which is not in checklists",
            ],
        ),
        (
            json!({"reviewers": {"code": {"agent": "argani"}}}),
            &["key reviewers.code: refers to code, which is not in checklists"],
        ),
        (
            json!({"checklists": ["code"], "reviewers": {"code": {"required": "yes", "by": 1}}}),
            &[
                "key reviewers.code.by: is not a known key (did you mean agent?)",
                "key reviewers.code.agent: is required",
                "key reviewers.code.required: has the wrong type, expected boolean",
            ],
        ),
        (
            json!({"checklists": ["code"], "reviewers": {"code": 1}}),
            &["key reviewers.code: has the wrong type, expected object"],
        ),
        (
            json!({"scopes": [{"name": "code", "description": "d", "checklist": "c"}]}),
            &["key scopes.0.name: code is a reserved name"],
        ),
        (
            json!({"scopes": [{"name": "human", "description": "d", "checklist": "c"}]}),
            &["key scopes.0.name: human is a reserved name"],
        ),
        (
            json!({"scopes": [{"name": "A", "description": "d", "checklist": "c"}]}),
            &["key scopes.0.name: does not match the pattern ^[a-z][a-z0-9-]{1,39}$"],
        ),
        (
            json!({"scopes": [{"name": "api", "description": "a\nb"}]}),
            &[
                "key scopes.0.description: must be a single line",
                "key scopes.0: must have exactly one of checklist, checklistFile",
            ],
        ),
        (
            json!({"scopes": [{"name": "api", "description": "d", "checklistFile": "../x"}]}),
            &["key scopes.0.checklistFile: ../x must be relative to the project root without `..`"],
        ),
        (
            json!({"scopes": [{"name": "api", "description": "d", "checklist": "c"}, {"name": "api", "description": "d", "checklist": "c"}]}),
            &["key scopes: lists api more than once"],
        ),
        (
            json!({"projectAgents": [{"role": "intake", "paths": [], "agent": "a"}]}),
            &[
                "key projectAgents.0.role: intake is not allowed here",
                "key projectAgents.0.paths: must not be empty",
            ],
        ),
        (
            json!({"agentModels": {"orchestrator": "opus"}}),
            &["key agentModels.orchestrator: is not a known key (did you mean spec-writer?)"],
        ),
        (
            json!({"agentModels": {"builder": "claude-opus-5-5"}}),
            &[
                "key agentModels.builder: value claude-opus-5-5 is not one of the allowed values: haiku, sonnet, opus, inherit",
            ],
        ),
        (
            json!({"agentModels": {"builder": {"max": "opus"}}}),
            &["key agentModels.builder.max: is not a known key (did you mean low?)"],
        ),
        (
            json!({"agentModels": {"builder": {}}}),
            &["key agentModels.builder: must not be empty"],
        ),
        (
            json!({"agentModels": {"builder": 1}}),
            &["key agentModels.builder: has the wrong type, expected object"],
        ),
        (
            json!({"agentModels": {"builder": {"low": 1}}}),
            &["key agentModels.builder.low: has the wrong type, expected text"],
        ),
        (
            json!({"timeLimits": {"low": "0m"}}),
            &["key timeLimits.low: does not match the pattern <n>m|<n>h"],
        ),
        (
            json!({"timeLimits": {"low": "5d", "extra": "1h"}}),
            &[
                "key timeLimits.extra: is not a known key (did you mean low?)",
                "key timeLimits.low: does not match the pattern <n>m|<n>h",
            ],
        ),
        (
            json!({"approvalPoints": ["plan"]}),
            &[
                "key approvalPoints: value plan is not one of the allowed values: intent, spec, handover",
            ],
        ),
        (
            json!({"humanActionReasons": [{"name": "credentials", "description": "d"}]}),
            &["key humanActionReasons.0.name: credentials is a reserved name"],
        ),
        (
            json!({"humanActionReasons": [{"name": "ab", "description": ""}]}),
            &[
                "key humanActionReasons.0.name: does not match the pattern ^[a-z0-9-]{3,40}$",
                "key humanActionReasons.0.description: must not be empty",
            ],
        ),
        (
            json!({"relatedProjects": ["web", "Api"]}),
            &[
                "key relatedProjects: web is not allowed here",
                "key relatedProjects: does not match the pattern ^[a-z0-9][a-z0-9-]{0,39}$",
            ],
        ),
    ];
    for (changes, expected) in cases {
        assert_eq!(problems(changes.clone()), *expected, "{changes}");
    }
}

#[test]
fn leaves_model_names_to_init_and_the_factory() {
    let text = document(json!({"agentModels": {"builder": "claude-opus-5-5"}})).to_string();

    let project = parse(text.as_bytes(), "web", Path::new(HOME), false).unwrap();

    assert_eq!(project.violations, []);
}

#[test]
fn treats_broken_files_and_identities_as_unreadable() {
    let read = |content: &[u8]| parse(content, "web", Path::new(HOME), true);
    let texts = |content: &[u8]| match read(content) {
        Err(Unreadable::Invalid(violations)) => violations
            .iter()
            .map(|violation| violation.text(Language::En))
            .collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        texts(b"{\n x"),
        ["key (file): is not valid JSON at line 2, column 2"]
    );
    assert_eq!(
        texts(b"[]"),
        ["key (file): has the wrong type, expected object"]
    );
    let huge = vec![b' '; MAXIMUM_SIZE + 1];
    assert_eq!(
        texts(&huge),
        ["key (file): 1000001 is above the limit 1000000"]
    );
    let deep = format!("{{\"a\":{}{}}}", "[".repeat(16), "]".repeat(16));
    assert_eq!(
        texts(deep.as_bytes()),
        ["key (file): 17 is above the limit 16"]
    );
    let legacy = texts(b"{\"name\":\"web\"}");
    assert_eq!(
        legacy,
        [
            "key schemaVersion: comes from an older Argani (no schemaVersion); move /home/ana/.argani/projects/web out of the argani home and register again"
        ]
    );
    for changes in [
        json!({"name": null}),
        json!({"prefix": 1}),
        json!({"paths": "/a"}),
        json!({"paths": [1]}),
    ] {
        assert!(
            matches!(parsed(changes.clone()), Err(Unreadable::Invalid(_))),
            "{changes}"
        );
    }
    assert!(matches!(
        read(b"{\"schemaVersion\":2}"),
        Err(Unreadable::Newer { found: 2 })
    ));
}

#[test]
fn renders_nothing_for_an_entry_that_is_not_a_label() {
    let violation = Violation::new("a", key::TASK_EXISTS);

    assert_eq!(violation.text(Language::En), "key a: ");
}

#[test]
fn reports_each_value_of_the_wrong_shape_and_goes_on() {
    let handover = json!([{"step": 1, "by": "human"}]);
    let changes = [
        json!({"unknownKey": 1}),
        json!({"name": 1}),
        json!({"handover": handover}),
        json!({"scopes": [1]}),
        json!({"scopes": [{}]}),
        json!({"scopes": [{"name": 1, "description": "d", "checklist": "c"}]}),
        json!({"scopes": [{"name": "data", "description": "d", "checklistFile": 1}]}),
        json!({"reviewers": {"code": 1}, "checklists": ["code"]}),
        json!({"reviewers": 1}),
        json!({"projectAgents": [1]}),
        json!({"projectAgents": [{}]}),
        json!({"projectAgents": [{"role": 1, "paths": ["a"], "agent": "x"}]}),
        json!({"agentModels": 1}),
        json!({"agentModels": {"builder": 1}}),
        json!({"timeLimits": 1}),
        json!({"timeLimits": {"low": 1}}),
        json!({"timeLimits": {"low": "99999999999999999999m"}}),
        json!({"humanActionReasons": [1]}),
        json!({"humanActionReasons": [{}]}),
        json!({"humanActionReasons": [{"name": 1, "description": "d"}]}),
        json!({"humanActionReasons": 1}),
    ];

    for change in changes {
        assert!(!problems(change.clone()).is_empty(), "{change}");
    }
}

#[test]
fn reads_the_criteria_settings_of_a_project() {
    let project = |extra: &str| {
        let content = format!(
            r#"{{"schemaVersion":1,"name":"web","prefix":"WEB","paths":["/work/web"],
            "verifyCommand":"npm test"{extra}}}"#
        );
        let home = std::path::Path::new("/home/a/.argani");
        crate::home::parse_project(content.as_bytes(), "web", home, false).unwrap()
    };
    let plain = project("");
    assert_eq!(
        (plain.criteria_limit(), plain.human_reasons()),
        (None, Vec::new())
    );
    let own =
        project(r#","acLimit":3,"humanActionReasons":[{"name":"payment","description":"pay"}]"#);
    assert_eq!(own.criteria_limit(), Some(3));
    assert_eq!(own.human_reasons(), ["payment"]);
}

/// One violation of every kind that a file can have by itself, with its values filled in.
// req: FR-QAS-005 AC 7
#[test]
fn names_every_kind_of_problem_in_both_languages() {
    let step = |step: &str, by: &str| json!({"step": step, "by": by, "skill": "s"});
    let cases: Vec<(String, &str, &str)> = [
        (
            json!({"shipCommand": "a"}),
            "key shipCommand: is not a known key",
            "kunci shipCommand: tidak dikenal",
        ),
        (
            json!({"verifyCommand": null}),
            "key verifyCommand: is required",
            "kunci verifyCommand: wajib ada",
        ),
        (
            json!({"diffCommand": 1}),
            "key diffCommand: has the wrong type, expected text",
            "kunci diffCommand: tipenya salah, seharusnya ",
        ),
        (
            json!({"prefix": "web"}),
            "key prefix: does not match the pattern ^[A-Z]{2,6}$",
            "kunci prefix: tidak sesuai pola ^[A-Z]{2,6}$",
        ),
        (
            json!({"paths": ["web"]}),
            "key paths: web must be an absolute path without `..`",
            "kunci paths: web harus path absolut tanpa `..`",
        ),
        (
            json!({"agentModels": {"builder": "claude-opus-5-5"}}),
            "key agentModels.builder: value claude-opus-5-5 is not one of the allowed values: haiku, sonnet, opus, inherit",
            "kunci agentModels.builder: nilai claude-opus-5-5 tidak ada di daftar yang sah: haiku, sonnet, opus, inherit",
        ),
        (
            json!({"acLimit": 0}),
            "key acLimit: must be a positive integer",
            "kunci acLimit: harus bilangan bulat positif",
        ),
        (
            json!({"timeLimits": {"low": "99h"}}),
            "key timeLimits.low: 99h is above the limit ",
            "kunci timeLimits.low: 99h di atas batas ",
        ),
        (
            json!({"paths": []}),
            "key paths: must not be empty",
            "kunci paths: tidak boleh kosong",
        ),
        (
            json!({"paths": ["/a", "/a"]}),
            "key paths: lists /a more than once",
            "kunci paths: memuat /a lebih dari sekali",
        ),
        (
            json!({"name": "com1"}),
            "key name: com1 is a reserved name",
            "kunci name: com1 adalah nama yang dicadangkan",
        ),
        (
            json!({"scopes": [{"name": "api", "description": "d"}]}),
            "key scopes.0: must have exactly one of checklist, checklistFile",
            "kunci scopes.0: harus memuat tepat satu dari checklist, checklistFile",
        ),
        (
            json!({"checklistPaths": {"compliance": []}}),
            "key checklistPaths.compliance: compliance is not allowed here",
            "kunci checklistPaths.compliance: compliance tidak boleh dipakai di sini",
        ),
        (
            json!({"checklistPaths": {"ux": ["a"]}}),
            "key checklistPaths.ux: refers to ux, which is not in checklists",
            "kunci checklistPaths.ux: merujuk ux yang tidak ada di checklists",
        ),
        (
            json!({"paths": ["/home/ana"]}),
            "key paths: /home/ana is, is inside, or contains the argani home",
            "kunci paths: /home/ana sama dengan, di dalam, atau memuat argani home",
        ),
        (
            json!({"handover": [step("push", "human"), step("merge", "argani")]}),
            "key handover: step 1 `push` by human is followed by `merge` by argani, but human steps may only come after the last argani step; make the later steps human too, or give step 1 to argani",
            "kunci handover: langkah ke-1 `push` oleh human diikuti `merge` oleh argani, padahal langkah human hanya boleh sesudah langkah argani terakhir; jadikan langkah sesudahnya human juga, atau serahkan langkah ke-1 kepada argani",
        ),
        (
            json!({"name": "api"}),
            "key name: must match the folder name web",
            "kunci name: harus sama dengan nama folder web",
        ),
        (
            json!({"protectedPaths": ["/etc"]}),
            "key protectedPaths.0: /etc must be relative to the project root without `..`",
            "kunci protectedPaths.0: /etc harus path relatif terhadap akar proyek tanpa `..`",
        ),
        (
            json!({"diffCommand": "a\nb"}),
            "key diffCommand: must be a single line",
            "kunci diffCommand: harus satu baris",
        ),
    ]
    .map(|(changes, english, indonesian)| (document(changes).to_string(), english, indonesian))
    .into_iter()
    .chain([
        (
            "{\n x".to_owned(),
            "key (file): is not valid JSON at line 2, column 2",
            "kunci (file): bukan JSON yang sah di baris 2, kolom 2",
        ),
        (
            "{\"name\":\"web\"}".to_owned(),
            "key schemaVersion: comes from an older Argani (no schemaVersion); move /home/ana/.argani/projects/web out of the argani home and register again",
            "kunci schemaVersion: berasal dari Argani lama (tanpa schemaVersion); pindahkan /home/ana/.argani/projects/web keluar dari argani home lalu daftarkan ulang",
        ),
    ])
    .collect();
    let mut kinds = std::collections::BTreeSet::new();
    for (content, english, indonesian) in &cases {
        let violations = match parse(content.as_bytes(), "web", Path::new(HOME), true) {
            Ok(project) => project.violations,
            Err(Unreadable::Invalid(violations)) => violations,
            Err(Unreadable::Newer { found }) => panic!("schema {found}"),
        };
        let found = violations.iter().find(|violation| {
            let texts = [Language::En, Language::Id].map(|language| violation.text(language));
            assert!(!texts.concat().contains(['{', '}']) || texts[0].contains("pattern"));
            texts[0].starts_with(english) && texts[1].starts_with(indonesian)
        });
        let texts = violations
            .iter()
            .map(|violation| violation.text(Language::Id));
        assert!(
            found.is_some(),
            "{english}: {:?}",
            texts.collect::<Vec<_>>()
        );
        kinds.extend(found.map(|violation| violation.problem.name()));
    }
    // The other four of the 25 kinds need the registry; its tests have them.
    assert_eq!((kinds.len(), cases.len()), (21, 21));
}
