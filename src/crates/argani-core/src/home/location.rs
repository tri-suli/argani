//! Where the Argani home is, whether it can be used, and how it is created (FR-BRD-001, FR-BRD-024).

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use argani_messages::key;
use argani_platform::{clock, file};
use serde_json::Value;

use super::error::{Error, Result, at};

/// The layout version of the Argani home that this binary writes and reads.
pub const SCHEMA_VERSION: u64 = 1;
const HOME_FILE: &str = "home.json";
const DEFAULT_FOLDER: &str = ".argani";
const DATA_FOLDERS: [&str; 2] = ["projects", "events"];

/// What an Argani home that can be used looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeState {
    /// Nothing is there yet.
    Absent,
    /// A folder without `home.json` and without data of an older version.
    Unversioned,
    Current,
}

#[derive(Clone, Debug)]
pub struct ArganiHome {
    root: PathBuf,
}

impl ArganiHome {
    /// `variable` is `$ARGANI_HOME` and `user_home` the home folder of the user. Reads no file.
    pub fn locate(variable: Option<&OsStr>, user_home: Option<&Path>) -> Result<Self> {
        let value = variable.filter(|value| !value.is_empty()).map(Path::new);
        let root = match value {
            Some(path) => match (path.strip_prefix("~"), user_home) {
                (Ok(rest), Some(home)) => Some(home.join(rest)),
                _ => Some(path.to_owned()),
            },
            None => user_home.map(|home| home.join(DEFAULT_FOLDER)),
        };
        let valid = |root: &PathBuf| {
            root.is_absolute() && !root.components().any(|part| part == Component::ParentDir)
        };
        match root.filter(valid) {
            // Collecting the components drops `.` and trailing separators.
            Some(root) => Ok(Self {
                root: root.components().collect(),
            }),
            None => Err(Error::ArganiHomeInvalid {
                value: value.map_or_else(|| "~/.argani".into(), |path| path.display().to_string()),
            }),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether the home can be used. Writes nothing.
    pub fn check(&self) -> Result<HomeState> {
        match fs::metadata(&self.root) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => {
                return Err(Error::ArganiHomeNotDirectory {
                    home: self.root.clone(),
                });
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(HomeState::Absent),
            Err(error) => return Err(at(&self.root)(error)),
        }
        // Looked at before `home.json`: a creator writes that file first, so data that is seen
        // here without it afterwards is old data.
        let has_data = self.has_data();
        let path = self.root.join(HOME_FILE);
        match fs::read(&path) {
            Ok(content) => self.read_home_file(&path, &content),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if has_data? {
                    Err(Error::HomeLegacyData {
                        home: self.root.clone(),
                    })
                } else {
                    Ok(HomeState::Unversioned)
                }
            }
            Err(_) => Err(self.invalid(key::HOME_FILE_INVALID_PROBLEM_NOT_OBJECT)),
        }
    }

    /// Whether `projects/` or `events/` holds anything. A folder that cannot be listed is
    /// not taken for an empty one.
    fn has_data(&self) -> Result<bool> {
        for folder in DATA_FOLDERS {
            let path = self.root.join(folder);
            match fs::read_dir(&path).map(|mut entries| entries.next().is_some()) {
                Ok(true) => return Ok(true),
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(at(&path)(error));
                }
                _ => {}
            }
        }
        Ok(false)
    }

    fn read_home_file(&self, path: &Path, content: &[u8]) -> Result<HomeState> {
        let Ok(Value::Object(document)) = serde_json::from_slice(content) else {
            return Err(self.invalid(key::HOME_FILE_INVALID_PROBLEM_NOT_OBJECT));
        };
        match document.get("schemaVersion").and_then(Value::as_u64) {
            Some(SCHEMA_VERSION) => Ok(HomeState::Current),
            Some(found) if found > SCHEMA_VERSION => Err(Error::HomeSchemaNewer {
                file: path.to_owned(),
                found,
            }),
            _ => Err(self.invalid(key::HOME_FILE_INVALID_PROBLEM_SCHEMA_VERSION)),
        }
    }

    fn invalid(&self, problem: argani_messages::Key) -> Error {
        Error::HomeFileInvalid {
            home: self.root.clone(),
            problem,
        }
    }

    /// Restricted for hooks: the home is there but Argani must not write its data (FR-BRD-001).
    pub fn is_restricted(&self) -> bool {
        !matches!(self.check(), Ok(HomeState::Absent | HomeState::Current))
    }

    /// Called by every action that writes: creates what is missing.
    pub fn ensure(&self) -> Result<()> {
        let state = self.check()?;
        file::create_directory(&self.root).map_err(at(&self.root))?;
        if state != HomeState::Current {
            let path = self.root.join(HOME_FILE);
            let content = format!(
                "{{\"schemaVersion\":{SCHEMA_VERSION},\"createdAt\":\"{}\"}}\n",
                clock::rfc3339(clock::now())
            );
            file::write_atomic(&path, content.as_bytes(), true).map_err(at(&path))?;
        }
        for folder in DATA_FOLDERS {
            let path = self.root.join(folder);
            file::create_directory(&path).map_err(at(&path))?;
        }
        Ok(())
    }

    /// For `bin/` and `office.json`, which never add `home.json` to a folder that exists, so that
    /// old data stays recognisable.
    pub fn ensure_before_runtime_files(&self) -> Result<()> {
        if self.check().is_ok_and(|state| state == HomeState::Absent) {
            self.ensure()?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use serde_json::json;

    use super::*;
    use crate::home::testing::{directory, home, register, tree};

    fn located(variable: &str) -> Result<ArganiHome> {
        ArganiHome::locate(Some(OsStr::new(variable)), Some(Path::new("/home/ana")))
    }

    #[test]
    fn takes_the_variable_and_falls_back_to_the_user_folder() {
        assert_eq!(located("/tmp/h").unwrap().root(), Path::new("/tmp/h"));
        assert_eq!(
            located("~/data").unwrap().root(),
            Path::new("/home/ana/data")
        );
        assert_eq!(located("~").unwrap().root(), Path::new("/home/ana"));
        assert_eq!(located("").unwrap().root(), Path::new("/home/ana/.argani"));
        let fallback = ArganiHome::locate(None, Some(Path::new("/home/ana"))).unwrap();
        assert_eq!(fallback.root(), Path::new("/home/ana/.argani"));
    }

    #[test]
    fn refuses_a_relative_path_or_one_with_parent_segments() {
        for value in ["relative/h", "/a/../b", "~ana/h"] {
            let error = located(value).err();

            assert!(
                matches!(&error, Some(Error::ArganiHomeInvalid { value: found }) if found == value),
                "{value}: {error:?}"
            );
            assert_eq!(error.and_then(|e| e.key()), Some(key::ARGANI_HOME_INVALID));
        }
        assert!(matches!(
            ArganiHome::locate(None, None),
            Err(Error::ArganiHomeInvalid { .. })
        ));
    }

    #[test]
    fn creates_the_home_privately_and_only_when_asked() {
        let (folder, home) = home();

        assert_eq!(home.check().unwrap(), HomeState::Absent);
        assert!(!home.is_restricted());
        assert!(!home.root().exists());

        home.ensure().unwrap();

        let root = home.root();
        let mode = fs::metadata(root).map(|m| m.permissions().mode() & 0o777);
        assert_eq!(mode.ok(), Some(0o700));
        assert!(root.join("projects").is_dir() && root.join("events").is_dir());
        let written = fs::read_to_string(root.join("home.json")).unwrap_or_default();
        assert!(
            written.starts_with("{\"schemaVersion\":1,\"createdAt\":\""),
            "{written}"
        );
        assert_eq!(home.check().unwrap(), HomeState::Current);
        assert!(!home.is_restricted());

        let before = tree(folder.path());
        home.ensure().unwrap();
        home.ensure_before_runtime_files().unwrap();
        assert_eq!(tree(folder.path()), before);
    }

    #[test]
    fn keeps_the_mode_of_an_existing_folder_and_adds_the_layout() {
        let (_folder, home) = home();
        fs::create_dir_all(home.root().join("bin")).unwrap();
        fs::set_permissions(home.root(), fs::Permissions::from_mode(0o750)).unwrap();

        assert_eq!(home.check().unwrap(), HomeState::Unversioned);
        assert!(home.is_restricted());
        home.ensure_before_runtime_files().unwrap();
        assert!(!home.root().join("home.json").exists());

        home.ensure().unwrap();
        assert_eq!(home.check().unwrap(), HomeState::Current);
        let mode = fs::metadata(home.root()).map(|m| m.permissions().mode() & 0o777);
        assert_eq!(mode.ok(), Some(0o750));
    }

    #[test]
    fn creates_the_home_for_runtime_files_that_come_first() {
        let (_folder, home) = home();

        home.ensure_before_runtime_files().unwrap();

        assert_eq!(home.check().unwrap(), HomeState::Current);
    }

    #[test]
    fn stops_on_data_of_the_old_implementation_without_touching_it() {
        for data in ["projects/web/tasks/a/answers.md", "events/2026-01-01.jsonl"] {
            let (folder, home) = home();
            let file = home.root().join(data);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, "old").unwrap();
            let before = tree(folder.path());

            for outcome in [home.check().map(drop), home.ensure()] {
                assert!(
                    matches!(&outcome, Err(Error::HomeLegacyData { .. })),
                    "{data}"
                );
                assert_eq!(
                    outcome.err().and_then(|e| e.key()),
                    Some(key::HOME_LEGACY_DATA)
                );
            }
            assert!(home.is_restricted());
            assert_eq!(tree(folder.path()), before);
        }
    }

    // req: FR-BRD-024 AC 2
    #[test]
    fn registers_nothing_in_a_home_that_holds_only_old_events() {
        let (folder, home) = home();
        let events = home.root().join("events");
        fs::create_dir_all(&events).unwrap();
        fs::write(events.join("2026-01-01.jsonl"), "old").unwrap();
        let web = directory(folder.path(), "web");
        let before = tree(folder.path());

        let error = register(&home, "web", "WEB", &web, json!({})).err();

        assert_eq!(error.and_then(|e| e.key()), Some(key::HOME_LEGACY_DATA));
        assert_eq!(tree(folder.path()), before);
    }

    // req: FR-BRD-024 AC 3
    #[test]
    fn makes_a_new_home_beside_a_renamed_old_one() {
        let (folder, home) = home();
        let answers = home.root().join("projects/web/tasks/a/answers.md");
        fs::create_dir_all(answers.parent().unwrap()).unwrap();
        fs::write(&answers, "old").unwrap();
        let renamed = folder.path().join("argani-old");
        fs::rename(home.root(), &renamed).unwrap();
        let web = directory(folder.path(), "web");
        let before = tree(&renamed);

        register(&home, "web", "WEB", &web, json!({})).unwrap();

        assert_eq!(home.check().unwrap(), HomeState::Current);
        assert_eq!(tree(&renamed), before);
    }

    #[test]
    fn never_replaces_a_home_file_that_is_invalid_or_newer() {
        let cases = [
            ("{", key::HOME_FILE_INVALID_PROBLEM_NOT_OBJECT),
            ("[1]", key::HOME_FILE_INVALID_PROBLEM_NOT_OBJECT),
            ("{}", key::HOME_FILE_INVALID_PROBLEM_SCHEMA_VERSION),
            (
                "{\"schemaVersion\":0}",
                key::HOME_FILE_INVALID_PROBLEM_SCHEMA_VERSION,
            ),
            (
                "{\"schemaVersion\":\"1\"}",
                key::HOME_FILE_INVALID_PROBLEM_SCHEMA_VERSION,
            ),
        ];
        for (content, expected) in cases {
            let (_folder, home) = home();
            fs::create_dir_all(home.root()).unwrap();
            let file = home.root().join("home.json");
            fs::write(&file, content).unwrap();

            let error = home.ensure().err();

            assert!(
                matches!(&error, Some(Error::HomeFileInvalid { problem, .. }) if *problem == expected),
                "{content}: {error:?}"
            );
            assert!(home.is_restricted());
            assert_eq!(fs::read_to_string(&file).ok().as_deref(), Some(content));
        }

        let (_folder, home) = home();
        fs::create_dir_all(home.root()).unwrap();
        fs::write(home.root().join("home.json"), "{\"schemaVersion\":2}").unwrap();
        let error = home.ensure().err();
        assert!(matches!(
            &error,
            Some(Error::HomeSchemaNewer { found: 2, .. })
        ));
        assert_eq!(error.and_then(|e| e.key()), Some(key::HOME_SCHEMA_NEWER));
        assert!(home.is_restricted());
    }

    #[test]
    fn reports_a_home_that_is_not_a_folder_or_cannot_be_read() {
        let (_folder, home) = home();
        fs::write(home.root(), "").unwrap();
        let error = home.check().err();
        assert!(matches!(&error, Some(Error::ArganiHomeNotDirectory { .. })));
        assert_eq!(
            error.and_then(|e| e.key()),
            Some(key::ARGANI_HOME_NOT_DIRECTORY)
        );

        let below = ArganiHome {
            root: home.root().join("inside"),
        };
        assert!(matches!(below.check(), Err(Error::Io { .. })));
        assert!(below.is_restricted());

        fs::remove_file(home.root()).unwrap();
        fs::create_dir_all(home.root().join("home.json")).unwrap();
        assert!(matches!(home.check(), Err(Error::HomeFileInvalid { .. })));
    }

    #[test]
    fn reports_a_home_that_cannot_be_completed() {
        for blocked in ["projects", "events"] {
            let (_folder, home) = home();
            fs::create_dir_all(home.root()).unwrap();
            fs::write(home.root().join(blocked), "").unwrap();

            assert!(matches!(home.ensure(), Err(Error::Io { .. })), "{blocked}");
        }
        let (_folder, home) = home();
        fs::create_dir_all(home.root()).unwrap();
        fs::set_permissions(home.root(), fs::Permissions::from_mode(0o500)).unwrap();
        assert!(matches!(home.ensure(), Err(Error::Io { .. })));
        fs::set_permissions(home.root(), fs::Permissions::from_mode(0o700)).unwrap();
    }
}
