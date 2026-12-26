//! The files of the Argani home: its layout, the project registry, tasks, and the task read model.

mod error;
mod location;
#[cfg(test)]
mod testing;

pub use error::{Error, Result};
pub use location::{ArganiHome, HomeState, SCHEMA_VERSION};
