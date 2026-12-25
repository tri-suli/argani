use super::super::test_repository::TestRepository;

const OTHER_SCRIPT: &str = "is a shell script other than src/launcher/argani.sh";

// req: FR-STR-014 AC 1, FR-STR-014 AC 3, FR-TEC-001 AC 2
#[test]
fn reports_python_and_other_interpreters() {
    let repository = TestRepository::new();
    repository.write("docs/x.py", "");
    repository.write("src/xtask/run.sh", "#!/usr/bin/env bash\n");
    repository.reports("structure: 'docs/x.py' is Python source");
    repository.reports("structure: 'src/xtask/run.sh' uses the interpreter '/usr/bin/env bash'");
}

// req: FR-STR-014 AC 2, FR-STR-014 AC 4
#[test]
fn allows_python_fixtures_and_the_launcher() {
    let repository = TestRepository::new();
    repository.write("sample-projects/web-app/app.py", "");
    repository.write(
        "src/tests/server/fixtures/verify-command/valid-python-project/setup.py",
        "",
    );
    repository.write("src/launcher/argani.sh", "#!/bin/sh\n");
    repository.omits("Python");
    repository.omits("shell script");
}

// req: FR-STR-014 AC 5, FR-STR-014 AC 6, FR-STR-014 AC 8
#[test]
fn reports_every_other_shell_script() {
    let repository = TestRepository::new();
    let paths = [
        "src/scripts/build.sh",
        "sample-projects/web-app/run.sh",
        "src/tests/server/fixtures/verify-command/valid-python-project/setup.sh",
        "src/launcher/install.sh",
    ];
    for path in paths {
        repository.write(path, "#!/bin/sh\n");
    }
    for path in paths {
        repository.reports(&format!("structure: '{path}' {OTHER_SCRIPT}"));
    }
}

// req: FR-STR-014 AC 7
#[test]
fn reports_the_interpreter_inside_fixtures_too() {
    let repository = TestRepository::new();
    repository.write("sample-projects/web-app/app.py", "#!/usr/bin/env python3\n");
    repository.reports("structure: 'sample-projects/web-app/app.py' uses the interpreter");
}

// req: FR-STR-012 AC 1
#[test]
fn reports_the_retired_term_in_text_and_identifiers() {
    let repository = TestRepository::new();
    repository.write("src/app/hook/input.rs", "fn import_jobs() {}\n");
    repository.write("docs/guide.md", "One Job.\nimportJobs\n");
    repository.reports("terms: 'src/app/hook/input.rs:1' uses the term 'job'");
    repository.reports("terms: 'docs/guide.md:1' uses the term 'job'");
    repository.reports("terms: 'docs/guide.md:2' uses the term 'job'");
}

// req: FR-STR-012 AC 2
#[test]
fn allows_third_party_uses_of_the_term() {
    let repository = TestRepository::new();
    repository.write("src/Cargo.lock", "name = \"jobserver-job\"\n");
    repository.write(
        "docs/guide.md",
        "`cargo build --jobs 4` or -j8, see https://example.com/jobs\n",
    );
    repository.omits("terms:");
}

// req: FR-STR-012 AC 2
#[test]
fn removes_only_the_address_itself() {
    let repository = TestRepository::new();
    repository.write(
        "docs/guide.md",
        "See [the job](https://example.com/a).\nstart_job(\"https://a.example\")\n",
    );
    repository.reports("terms: 'docs/guide.md:1' uses the term 'job'");
    repository.reports("terms: 'docs/guide.md:2' uses the term 'job'");
}
