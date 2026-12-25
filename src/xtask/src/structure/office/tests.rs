use super::super::test_repository::TestRepository;

const COLUMN: &str = "src/resources/js/board/column.ts";
const LITERAL: &str = "compares against a literal";

// req: FR-STR-013 AC 1
#[test]
fn keeps_types_and_constants_in_their_folders() {
    let repository = TestRepository::new();
    repository.write(
        "src/resources/js/components/task-card.ts",
        "import type { Task } from '@/types/task';\ninterface TaskCardProps {}\nconst LIMITS = [1];\nconst render = () => { const local = 1; };\n",
    );
    repository
        .reports("office: 'src/resources/js/components/task-card.ts:2' declares a type outside");
    repository.reports(
        "office: 'src/resources/js/components/task-card.ts:3' declares a module-level constant",
    );
    repository.omits("task-card.ts:4");
    repository.omits("task-card.ts:1");
}

// req: FR-STR-013 AC 2, FR-STR-013 AC 7
#[test]
fn requires_the_alias_for_imports_of_sources() {
    let repository = TestRepository::new();
    repository.write(COLUMN, "import { Task } from '../types/task';\n");
    repository.write(
        "src/tests/web/unit/column.test.ts",
        "import { column } from '../../../resources/js/board/column';\n",
    );
    repository.reports("office: 'src/resources/js/board/column.ts:1' imports from resources/js without the '@/' alias; import it as '@/types/task'");
    repository.reports("office: 'src/tests/web/unit/column.test.ts:1' imports from resources/js");
}

// req: FR-STR-013 AC 3
#[test]
fn allows_relative_imports_between_tests() {
    let repository = TestRepository::new();
    repository.write(
        "src/tests/web/unit/column.test.ts",
        "import { board } from './helpers';\n",
    );
    repository.omits("alias");
}

// req: FR-STR-013 AC 4, FR-STR-013 AC 5
#[test]
fn reports_literals_in_comparisons() {
    let repository = TestRepository::new();
    repository.write(
        COLUMN,
        "if (task.stage === 'done') {}\nif (items.length === 0) {}\nif (index === -1) {}\nif (text === '') {}\nif (count === 1) {}\nswitch (kind) { case 'a': break; }\nif (size > 3) {}\n",
    );
    for line in 1..=7 {
        repository.reports(&format!(
            "office: 'src/resources/js/board/column.ts:{line}' {LITERAL}"
        ));
    }
}

// req: FR-STR-013 AC 6
#[test]
fn allows_the_listed_comparisons() {
    let repository = TestRepository::new();
    repository.write(
        COLUMN,
        "if (typeof value === 'string') {}\nif (a === true || b !== null || c == undefined) {}\nswitch (typeof value) { case 'number': break; }\nconst map = new Map<Pick<Task, 'id'>, number>();\n",
    );
    repository.write(
        "src/resources/js/constants/stage.ts",
        "export const IS_DONE = stage === 'done';\n",
    );
    repository.write(
        "src/resources/js/vite-env.d.ts",
        "interface ImportMetaEnv {}\n",
    );
    repository.omits(LITERAL);
    repository.omits("declares a type");
}

// req: FR-STR-013
#[test]
fn requires_exports_at_the_end() {
    let repository = TestRepository::new();
    repository.write(COLUMN, "function a() {}\nexport { a };\n");
    repository.write(
        "src/resources/js/board/card.ts",
        "function b() {}\nexport default b;\n",
    );
    repository.omits("exports before");
    repository.write(COLUMN, "export function a() {}\nfunction b() {}\n");
    repository
        .reports("office: 'src/resources/js/board/column.ts:1' exports before the end of the file");
}

// req: FR-STR-007 AC 2
#[test]
fn rejects_model_files() {
    let repository = TestRepository::new();
    repository.write("src/resources/js/office-scene/model.glb", "");
    repository.reports(
        "structure: 'src/resources/js/office-scene/model.glb' is a 3D model or texture file",
    );
}

// req: FR-STR-007 AC 4, FR-TEC-011 AC 2
#[test]
fn checks_the_build_and_type_configuration() {
    let repository = TestRepository::new();
    let targets = "['chrome111', 'edge111', 'firefox128', 'safari16.4']";
    repository.write(
        "src/vite.config.ts",
        &format!("export default {{ build: {{ target: {targets} }} }};\n"),
    );
    repository.write("src/tsconfig.json", "{ \"compilerOptions\": {} }\n");
    repository.reports("office: src/vite.config.ts does not set build.emptyOutDir to true");
    repository.reports("'src/tsconfig.json' does not set strict to true");
}

// req: FR-TEC-011 AC 7, FR-TEC-011 AC 8, FR-TEC-018
#[test]
fn checks_packages_and_markup() {
    let repository = TestRepository::new();
    repository.write(
        "src/package.json",
        "{ \"engines\": { \"node\": \">=20\" }, \"dependencies\": { \"marked\": \"https://example.com/marked.tgz\" } }\n",
    );
    repository.write(
        "src/resources/views/index.html",
        "<!-- <p x-html=\"a\"> -->\n<div x-html=\"body\"></div>\n<button @click=\"task.done = true\"></button>\n<li x-bind:key=\"(a) => a\"></li>\n<script src=\"https://example.com/a.js\"></script>\n<p x-show=\"a === b\"></p>\n",
    );
    repository.reports("takes 'marked' from a URL");
    repository.reports("has no engines.node");
    repository.reports("index.html:2' uses x-html");
    repository.reports("index.html:3' has an Alpine expression");
    repository.reports("index.html:4' has an Alpine expression");
    repository.reports("index.html:5' loads a file from another origin");
    repository.omits("index.html:1'");
    repository.omits("index.html:6'");
}

// req: FR-TEC-022 AC 5, FR-TEC-022 AC 7
#[test]
fn checks_the_browser_check_script() {
    let repository = TestRepository::new();
    let script = "src/resources/static/browser-check.js";
    repository.write(
        script,
        "var key = localStorage.getItem('argani-language');\n",
    );
    repository.write(
        "src/resources/js/constants/storage.ts",
        "const KEY = 'argani-language';\n",
    );
    repository.omits("browser-check");
    repository.write(script, "const a = () => 1;\n");
    repository.reports("uses syntax that old browsers cannot run");
    repository.reports("does not read the language key of the application");
}

// req: FR-TEC-022 AC 4
#[test]
fn keeps_the_minimum_browser_versions_in_step() {
    let repository = TestRepository::new();
    let versions = "Chrome 111, Edge 111, Firefox 128, or Safari 16.4";
    repository.write(
        "src/vite.config.ts",
        "export default { build: { emptyOutDir: true, target: ['chrome111', 'edge111', 'firefox128', 'safari16.4'] } };\n",
    );
    repository.write(
        "src/resources/views/index.html",
        &format!("<p hidden>Your browser is too old. Update to {versions}.</p>\n<p hidden>Browser Anda terlalu lama. {versions}</p>\n"),
    );
    repository.omits("minimum browser");
    repository.write(
        "src/resources/views/index.html",
        "<p>Your browser is too old. Update to Chrome 100.</p>\n",
    );
    repository.reports(
        "has no message 'Your browser is too old' that names the minimum browser versions",
    );
}

// req: FR-STR-013 AC 4
#[test]
fn reports_a_literal_after_an_unclosed_angle_bracket() {
    for code in [
        "use(Math.max(a < 3, b));\n",
        "use(a < 3, b > 1);\n",
        "const ok = [index < 3, other];\n",
    ] {
        let repository = TestRepository::new();
        repository.write(COLUMN, code);
        repository.reports(&format!("office: '{COLUMN}:1' {LITERAL}"));
    }
}

// req: FR-STR-013 AC 6
#[test]
fn allows_literal_type_arguments() {
    let repository = TestRepository::new();
    repository.write(
        COLUMN,
        "pick<'id'>(task);\nconst b = a as Pick<Task, 'id'>\nuse(b);\n",
    );
    repository.omits(LITERAL);
}

// req: FR-TEC-022 AC 7
#[test]
fn reads_the_storage_key_from_a_variable() {
    let repository = TestRepository::new();
    repository.write(
        "src/resources/static/browser-check.js",
        "var KEY = 'argani-language';\nwindow.localStorage.getItem(KEY);\n",
    );
    repository.omits("language key");
}
