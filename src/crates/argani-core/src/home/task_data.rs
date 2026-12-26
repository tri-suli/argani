//! `task.json`: the data of one task and its continuation link (FR-BRD-009, FR-BRD-010). The
//! caller holds the task lock for every change and records it in the history.

use std::fs;
use std::io;
use std::path::Path;

use argani_platform::file;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::error::{Error, Result, at};
use super::task::TaskCode;

pub const TASK_SCHEMA_VERSION: u64 = 1;
pub(super) const TASK_FILE: &str = "task.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LinkKind {
    Fix,
    FollowUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DetectedBy {
    Human,
    Intake,
}

/// The link to the task that this one fixes or follows up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub code: String,
    pub kind: LinkKind,
    /// Unknown only for a link restored from the ledger.
    pub detected_by: Option<DetectedBy>,
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SplitReason {
    AcLimit,
    SeparateDeliverables,
    IndependentAreas,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskData {
    pub schema_version: u64,
    pub created_at: String,
    pub working_directory: String,
    pub project_root: String,
    pub continues: Option<Link>,
    pub continues_edited: bool,
    pub split_from: Option<String>,
    pub split_index: Option<u32>,
    pub split_reason: Option<SplitReason>,
    pub after: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_language: Option<String>,
    /// Fields of a newer version, kept when the file is written again.
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

impl TaskData {
    pub fn read(folder: &Path, task: &TaskCode) -> Result<Self> {
        let path = folder.join(TASK_FILE);
        let invalid = || Error::TaskDataInvalid {
            task: task.clone(),
            file: path.clone(),
        };
        let content = fs::read(&path).map_err(|_| invalid())?;
        let value: Value = serde_json::from_slice(&content).map_err(|_| invalid())?;
        let version = value.get("schemaVersion").and_then(Value::as_u64);
        if let Some(found) = version.filter(|found| *found > TASK_SCHEMA_VERSION) {
            return Err(Error::HomeSchemaNewer { file: path, found });
        }
        serde_json::from_value(value).map_err(|_| invalid())
    }

    /// Replaces the file as a whole and makes it durable.
    pub fn write(&self, folder: &Path) -> Result<()> {
        let path = folder.join(TASK_FILE);
        self.save(folder).map_err(at(&path))
    }

    pub(super) fn save(&self, folder: &Path) -> io::Result<()> {
        serde_json::to_vec(self)
            .map_err(io::Error::from)
            .and_then(|mut content| {
                content.push(b'\n');
                file::write_atomic(&folder.join(TASK_FILE), &content, true)
            })
    }

    /// Keeps the first reported language; `true` when it was set now.
    pub fn set_request_language(&mut self, tag: &str) -> bool {
        let unset = self.request_language.is_none();
        if unset {
            self.request_language = Some(tag.to_owned());
        }
        unset
    }

    /// Records a link that `intake` recognised, after `ArganiHome::check_origin`. A report
    /// without a reason is refused. Nothing changes, and `false`, when the task already has a
    /// link or a person has corrected it.
    pub fn record_detected_link(
        &mut self,
        origin: &TaskCode,
        kind: LinkKind,
        reason: &str,
    ) -> Result<bool> {
        if reason.trim().is_empty() {
            return Err(Error::TaskLinkRejected {
                origin: origin.to_string(),
            });
        }
        let free = self.continues.is_none() && !self.continues_edited;
        if free {
            self.continues = Some(Link {
                code: origin.to_string(),
                kind,
                detected_by: Some(DetectedBy::Intake),
                reason: Some(reason.to_owned()),
            });
        }
        Ok(free)
    }

    /// `/argani:task link --to`.
    pub fn add_link(&mut self, origin: &TaskCode, kind: LinkKind) -> Result<()> {
        if let Some(link) = &self.continues {
            return Err(Error::TaskLinkExists {
                origin: link.code.clone(),
            });
        }
        self.continues = Some(Link {
            code: origin.to_string(),
            kind,
            detected_by: Some(DetectedBy::Human),
            reason: None,
        });
        self.continues_edited = true;
        Ok(())
    }

    /// `/argani:task link --type`; `false` when the link already has that kind.
    pub fn change_link(&mut self, kind: LinkKind) -> Result<bool> {
        let link = self.continues.as_mut().ok_or(Error::TaskLinkNotFound)?;
        let changed = link.kind != kind;
        if changed {
            link.kind = kind;
            self.continues_edited = true;
        }
        Ok(changed)
    }

    /// `/argani:task link --remove`. The origin folder is not needed.
    pub fn remove_link(&mut self, origin: &TaskCode) -> Result<()> {
        let linked = self
            .continues
            .as_ref()
            .is_some_and(|link| link.code.eq_ignore_ascii_case(&origin.to_string()));
        if !linked {
            return Err(Error::TaskLinkNotFound);
        }
        self.continues = None;
        self.continues_edited = true;
        Ok(())
    }
}
