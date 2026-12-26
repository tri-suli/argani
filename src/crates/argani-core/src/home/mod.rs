//! The files of the Argani home: its layout, the project registry, tasks, and the task read model.

mod config;
mod error;
mod location;
mod names;
mod number;
mod registry;
#[cfg(test)]
mod testing;
mod violation;

pub use config::{
    MAXIMUM_SIZE, PROJECT_SCHEMA_VERSION, Project, Unreadable, parse as parse_project,
};
pub use error::{Error, RegistryProblem, Result};
pub use location::{ArganiHome, HomeState, SCHEMA_VERSION};
pub use registry::{ProjectFile, Resolution};
pub use violation::Violation;
