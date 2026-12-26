//! The writes of `/argani:init`, each under the registry lock (FR-BRD-002, FR-BRD-004,
//! FR-BRD-025).

use std::fs;
use std::io;
use std::path::Path;

use argani_messages::key;
use argani_platform::PATHS_IGNORE_CASE;
use argani_platform::file;
use argani_platform::lock::{ActionLocks, Holder, Lock, LockGuard};
use serde_json::{Map, Value, json};

use super::resolve::{comparable, comparable_text, real_path};
use super::unreadable;
use crate::home::config::{self, PROJECT_SCHEMA_VERSION, Project, Unreadable};
use crate::home::error::{Error, RegistryProblem, Result, at, utf8};
use crate::home::names::{PROJECT_NAME_PATTERN, is_prefix, is_project_name};
use crate::home::violation::Violation;
use crate::home::{ArganiHome, HomeState};
use crate::ledger;

/// Keys that an update never changes (FR-BRD-002).
const FIXED_KEYS: [&str; 3] = ["schemaVersion", "name", "paths"];

impl ArganiHome {
    /// Saves `settings`, the keys of `project.json` without `schemaVersion` and `paths`, for
    /// `directory`. The registry decides what that means: new values for the project of that name
    /// when the directory already belongs to it, another directory of it when not, and a new
    /// project when the name is free (FR-BRD-002, PRD-02 FR-UXF-002 and FR-UXF-006).
    pub fn register(
        &self,
        locks: &ActionLocks,
        holder: &Holder,
        directory: &Path,
        mut settings: Map<String, Value>,
    ) -> Result<Project> {
        let name = settings.remove("name");
        let name = name.as_ref().and_then(Value::as_str).unwrap_or_default();
        // The binary decides these.
        let decided = FIXED_KEYS.iter().find(|key| settings.contains_key(**key));
        if let Some(key) = decided {
            return Err(self.not_allowed_here(name, key));
        }
        // Read before the mode is chosen, so that a damaged file gives its own reason.
        let registered_name = is_project_name(name)
            && match self.project(name) {
                Ok(_) => true,
                Err(Error::ProjectNotRegistered { .. }) => false,
                Err(error) => return Err(error),
            };
        if !registered_name {
            let prefix = settings.remove("prefix");
            let prefix = prefix.as_ref().and_then(Value::as_str).unwrap_or_default();
            return self.register_project(locks, holder, name, prefix, directory, settings);
        }
        let registered = match self.resolve(directory) {
            Ok(found) => found.project == name,
            Err(Error::ProjectNotRegistered { .. }) => false,
            Err(error) => return Err(error),
        };
        if registered {
            return self.update_project(locks, holder, name, settings);
        }
        // Adding a directory changes no other key: full answers mean a new project (FR-UXF-002).
        if ["prefix", "verifyCommand"]
            .iter()
            .all(|key| settings.contains_key(*key))
        {
            return Err(self.name_taken(name));
        }
        if let Some(key) = settings.keys().next() {
            return Err(self.not_allowed_here(name, key));
        }
        self.add_directory(locks, holder, name, directory)
    }

    /// Registers a new project for `directory`. `settings` holds the configuration keys.
    pub fn register_project(
        &self,
        locks: &ActionLocks,
        holder: &Holder,
        name: &str,
        prefix: &str,
        directory: &Path,
        settings: Map<String, Value>,
    ) -> Result<Project> {
        // The name becomes part of a path, so it is judged before anything else.
        if !is_project_name(name) {
            let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_BAD_PATTERN;
            let violation = Violation::new("name", problem).with("pattern", PROJECT_NAME_PATTERN);
            return Err(self.invalid_project(name, vec![violation]));
        }
        // A refused registration creates nothing (FR-BRD-002): judged before the home is made.
        if self.check()? != HomeState::Current {
            self.judge_new(name, prefix, directory, settings.clone())?;
        }
        self.ensure()?;
        let _registry = locks.acquire(&Lock::Registry, holder)?;
        // Judged again, now that no other writer can come between.
        let (project, content) = self.judge_new(name, prefix, directory, settings)?;
        self.store(name, project, &content)
    }

    /// The `project.json` of a new project, when the registry takes it. Writes nothing.
    fn judge_new(
        &self,
        name: &str,
        prefix: &str,
        directory: &Path,
        settings: Map<String, Value>,
    ) -> Result<(Project, String)> {
        if self.project_file(name).exists() {
            return Err(self.name_taken(name));
        }
        if self.project_folder(name).join("tasks").exists() {
            let problem = RegistryProblem::ProjectWithoutFile(name.to_owned());
            return Err(self.inconsistent(problem));
        }
        let directory = self.unclaimed_directory(name, directory)?;
        let mut document = settings;
        for (key, value) in [
            ("schemaVersion", json!(PROJECT_SCHEMA_VERSION)),
            ("name", json!(name)),
            ("prefix", json!(prefix)),
            ("paths", json!([directory])),
        ] {
            document.insert(key.to_owned(), value);
        }
        self.judge(name, document)
    }

    /// Adds `directory` to the paths of a project; no other key changes.
    pub fn add_directory(
        &self,
        locks: &ActionLocks,
        holder: &Holder,
        name: &str,
        directory: &Path,
    ) -> Result<Project> {
        self.ensure()?;
        self.project(name)?;
        let (_registry, mut document) = self.locked_document(locks, holder, name)?;
        let directory = self.unclaimed_directory(name, directory)?;
        if let Some(Value::Array(paths)) = document.get_mut("paths")
            && !paths.iter().any(|path| path == directory.as_str())
        {
            paths.push(json!(directory));
        }
        self.save(name, document)
    }

    /// Replaces the given configuration keys; `null` removes a key, so that its default applies.
    pub fn update_project(
        &self,
        locks: &ActionLocks,
        holder: &Holder,
        name: &str,
        changes: Map<String, Value>,
    ) -> Result<Project> {
        self.ensure()?;
        self.project(name)?;
        if let Some(fixed) = FIXED_KEYS.iter().find(|key| changes.contains_key(**key)) {
            return Err(self.not_allowed_here(name, fixed));
        }
        // A new prefix must not race with the creation of the first task.
        let _project = changes
            .contains_key("prefix")
            .then(|| {
                let lock = Lock::Project {
                    project: name.to_owned(),
                };
                locks.acquire(&lock, holder)
            })
            .transpose()?;
        let (_registry, mut document) = self.locked_document(locks, holder, name)?;
        if let Some(prefix) = changes.get("prefix") {
            self.keep_prefix(name, document.get("prefix"), prefix)?;
        }
        for (key, value) in changes {
            if value.is_null() {
                document.remove(&key);
            } else {
                document.insert(key, value);
            }
        }
        self.save(name, document)
    }

    /// The first free prefix made of the letters of `name` (FR-BRD-004).
    pub fn prefix_candidate(&self, name: &str) -> Result<Option<String>> {
        let letters: String = name
            .chars()
            .filter(char::is_ascii_alphabetic)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        let used: Vec<String> = self
            .projects()?
            .into_iter()
            .filter_map(|entry| entry.project.ok())
            .map(|project| project.prefix.to_ascii_uppercase())
            .collect();
        Ok((letters.len().min(3)..=letters.len().min(6))
            .map(|length| &letters[..length])
            .find(|candidate| is_prefix(candidate) && !used.iter().any(|u| u == candidate))
            .map(str::to_owned))
    }

    /// While a project cannot be read, nobody knows which directories and prefix it holds.
    fn all_readable(&self) -> Result<()> {
        let damaged = self.projects()?.into_iter().find_map(|entry| {
            let reason = entry.project.err()?;
            Some(unreadable(entry.folder, entry.file, reason))
        });
        damaged.map_or(Ok(()), Err)
    }

    fn name_taken(&self, name: &str) -> Error {
        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_USED_BY_PROJECT;
        let violation = Violation::new("name", problem)
            .with("value", name)
            .with("project", name);
        self.invalid_project(name, vec![violation])
    }

    fn not_allowed_here(&self, name: &str, key: &str) -> Error {
        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_NOT_ALLOWED_HERE;
        let violation = Violation::new(key, problem).with("value", key);
        self.invalid_project(name, vec![violation])
    }

    pub(in crate::home) fn invalid_project(&self, name: &str, violations: Vec<Violation>) -> Error {
        Error::ConfigInvalid {
            unreadable: false,
            project: name.to_owned(),
            // A name that cannot be used names no file.
            file: if is_project_name(name) {
                self.project_file(name)
            } else {
                self.projects_folder()
            },
            violations,
        }
    }

    /// The registry lock and the document of `name` as it is read under that lock.
    fn locked_document<'run>(
        &self,
        locks: &'run ActionLocks,
        holder: &Holder,
        name: &str,
    ) -> Result<(LockGuard<'run>, Map<String, Value>)> {
        locks
            .acquire(&Lock::Registry, holder)
            .map_err(Error::from)
            .and_then(|guard| self.document(name).map(|document| (guard, document)))
    }

    /// The document as it is stored, with the keys that this version does not know.
    fn document(&self, name: &str) -> Result<Map<String, Value>> {
        let path = self.project_file(name);
        fs::read(&path)
            .and_then(|content| serde_json::from_slice(&content).map_err(io::Error::from))
            .map_err(at(&path))
    }

    /// The real path of `directory` in NFC, which no other project has registered.
    fn unclaimed_directory(&self, name: &str, directory: &Path) -> Result<String> {
        let real = directory.canonicalize().map_err(at(directory))?;
        if !real.is_dir() {
            let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_MISSING_DIRECTORY;
            let violation = Violation::new("paths", problem).with("directory", real.display());
            return Err(self.invalid_project(name, vec![violation]));
        }
        self.all_readable()?;
        let text = utf8(&real)?;
        let wanted = comparable_text(&text, PATHS_IGNORE_CASE);
        let others: Vec<String> = self
            .projects()?
            .into_iter()
            .filter(|entry| entry.folder != name)
            .filter(|entry| {
                entry.project.as_ref().is_ok_and(|project| {
                    let mut paths = project.paths.iter();
                    paths.any(|path| {
                        comparable(&real_path(path), PATHS_IGNORE_CASE).as_ref() == Some(&wanted)
                    })
                })
            })
            .map(|entry| entry.folder)
            .collect();
        if !others.is_empty() {
            return Err(self.inconsistent(RegistryProblem::ProjectsShareDirectory(others)));
        }
        Ok(comparable_text(&text, false))
    }

    /// Refuses another prefix once the project has a task or a recorded number.
    fn keep_prefix(&self, name: &str, old: Option<&Value>, new: &Value) -> Result<()> {
        let Some(old) = old.filter(|old| *old != new).and_then(Value::as_str) else {
            return Ok(());
        };
        self.all_readable()?;
        let tasks = super::folder_names(&self.project_folder(name).join("tasks"))?;
        let numbered = ledger::read(self)?
            .task_numbers()
            .any(|(prefix, project, _)| project == name || prefix.eq_ignore_ascii_case(old));
        if tasks.is_empty() && !numbered {
            return Ok(());
        }
        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_IMMUTABLE_PREFIX;
        let violation = Violation::new("prefix", problem).with("value", old);
        Err(self.invalid_project(name, vec![violation]))
    }

    /// Validates the whole document and writes it. The caller holds the registry lock.
    fn save(&self, name: &str, document: Map<String, Value>) -> Result<Project> {
        let (project, content) = self.judge(name, document)?;
        self.store(name, project, &content)
    }

    fn store(&self, name: &str, project: Project, content: &str) -> Result<Project> {
        let path = self.project_file(name);
        file::create_directory(&self.project_folder(name))
            .and_then(|()| file::write_atomic(&path, content.as_bytes(), true))
            .map_err(at(&path))
            .map(|()| project)
    }

    /// The project that `document` describes and its file content. Writes nothing.
    fn judge(&self, name: &str, document: Map<String, Value>) -> Result<(Project, String)> {
        let path = self.project_file(name);
        let mut content = Value::Object(document).to_string();
        content.push('\n');
        let project =
            config::parse(content.as_bytes(), name, &self.real_root(), true).map_err(|reason| {
                match reason {
                    // What cannot be read here comes from the values that are to be saved.
                    Unreadable::Invalid(violations) => self.invalid_project(name, violations),
                    newer => unreadable(name.to_owned(), path.clone(), newer),
                }
            })?;
        self.projects().and_then(|registered| {
            let mut violations = project.violations.clone();
            let other = registered
                .into_iter()
                .filter(|entry| entry.folder != name)
                .filter_map(|entry| entry.project.ok())
                .find(|other| other.prefix.eq_ignore_ascii_case(&project.prefix));
            if let Some(other) = other {
                let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_USED_BY_PROJECT;
                violations.push(
                    Violation::new("prefix", problem)
                        .with("value", &project.prefix)
                        .with("project", other.name),
                );
            }
            if !violations.is_empty() {
                return Err(self.invalid_project(name, violations));
            }
            Ok((project, content))
        })
    }
}
