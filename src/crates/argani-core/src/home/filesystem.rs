//! The warning for an Argani home on a file system where locks and renames may fail
//! (FR-ARC-025).

use std::io;
use std::path::Path;

use argani_messages::{Key, key};
use argani_platform::file;

use super::ArganiHome;

const MARKER: &str = "home-filesystem-warned";
/// Folder names of cloud services, compared without regard to letter case (proposed list).
const SYNCHRONISED: [&str; 6] = [
    "dropbox",
    "onedrive",
    "google drive",
    "icloud drive",
    "mobile documents",
    "nextcloud",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnreliableFilesystem {
    Network,
    CloudSynced,
}

impl UnreliableFilesystem {
    /// The catalog label that fills `{kind}` of `home-filesystem-unreliable`.
    pub fn label(self) -> Key {
        match self {
            Self::Network => key::HOME_FILESYSTEM_UNRELIABLE_KIND_NETWORK,
            Self::CloudSynced => key::HOME_FILESYSTEM_UNRELIABLE_KIND_CLOUD_SYNCED,
        }
    }
}

impl ArganiHome {
    /// `filesystem_warning` of the file system that the home is on.
    pub fn warning_of_this_filesystem(&self) -> Option<UnreliableFilesystem> {
        self.filesystem_warning(&file::is_network_file_system)
    }

    /// Called before the first lock file of a process. Returns the warning once per home.
    /// `is_network` is `argani_platform::file::is_network_file_system`.
    pub fn filesystem_warning(
        &self,
        is_network: &dyn Fn(&Path) -> io::Result<bool>,
    ) -> Option<UnreliableFilesystem> {
        let locks = self.root().join("locks");
        let marker = locks.join(MARKER);
        if marker.exists() {
            return None;
        }
        // Fails without a home, which this never creates.
        let real = self.root().canonicalize().ok()?;
        let synchronised = || {
            real.components().any(|part| {
                let part = part.as_os_str().to_string_lossy().to_lowercase();
                SYNCHRONISED.contains(&part.as_str())
            })
        };
        let found = if is_network(&real).unwrap_or(false) {
            UnreliableFilesystem::Network
        } else if synchronised() {
            UnreliableFilesystem::CloudSynced
        } else {
            return None;
        };
        // Without the marker the warning comes again, and the action goes on.
        let _ =
            file::create_directory(&locks).and_then(|()| file::write_atomic(&marker, b"", false));
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;

    use argani_messages::{Body, Language, entry};

    use super::*;
    use crate::home::testing::home;

    fn local(_: &Path) -> io::Result<bool> {
        Ok(false)
    }

    fn network(_: &Path) -> io::Result<bool> {
        Ok(true)
    }

    fn unknown(_: &Path) -> io::Result<bool> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn home_at(folder: &Path) -> ArganiHome {
        let home = ArganiHome::locate(Some(folder.join("argani").as_os_str()), None).unwrap();
        home.ensure().unwrap();
        home
    }

    #[test]
    fn warns_once_on_a_network_file_system() {
        let (_folder, home) = home();
        home.ensure().unwrap();

        let first = home.filesystem_warning(&network);

        assert_eq!(first, Some(UnreliableFilesystem::Network));
        assert!(home.root().join("locks/home-filesystem-warned").is_file());
        assert_eq!(home.filesystem_warning(&network), None);
    }

    #[test]
    fn stays_silent_on_a_local_or_unknown_file_system_and_without_a_home() {
        let (_folder, home) = home();
        assert_eq!(home.filesystem_warning(&network), None);
        assert!(!home.root().exists());
        home.ensure().unwrap();

        for probe in [local, unknown] {
            assert_eq!(home.filesystem_warning(&probe), None);
        }
        assert!(!home.root().join("locks").exists());
    }

    #[test]
    fn warns_about_a_synchronised_folder_even_when_the_probe_fails() {
        let folder = tempfile::tempdir().unwrap();
        let home = home_at(&folder.path().join("dropBOX"));

        let found = home.filesystem_warning(&unknown);

        assert_eq!(found, Some(UnreliableFilesystem::CloudSynced));
    }

    #[test]
    fn repeats_the_warning_while_the_marker_cannot_be_written() {
        let (_folder, home) = home();
        home.ensure().unwrap();
        fs::write(home.root().join("locks"), "").unwrap();

        for _ in 0..2 {
            assert_eq!(
                home.filesystem_warning(&network),
                Some(UnreliableFilesystem::Network)
            );
        }
    }

    #[test]
    fn names_each_kind_from_the_catalog() {
        for kind in [
            UnreliableFilesystem::Network,
            UnreliableFilesystem::CloudSynced,
        ] {
            let body = entry(Language::En, kind.label()).map(|entry| &entry.body);
            assert!(matches!(body, Some(Body::Text { .. })), "{kind:?}");
        }
    }
}
