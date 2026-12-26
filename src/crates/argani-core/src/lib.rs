//! Product rules of Argani. This layer never depends on the command line, hook, or office modules.

pub mod actions;
pub mod board;
pub mod checker;
pub mod events;
pub mod factory;
pub mod guard;
pub mod home;
pub mod index;
pub mod input;
pub mod ledger;
pub mod runner;
pub mod snapshot;
pub mod stage;

#[cfg(test)]
mod legacy {
    mod tests;
}
