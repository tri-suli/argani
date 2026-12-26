//! The slug and the title of a task, both derived from its description.

use unicode_normalization::UnicodeNormalization;

use super::error::{Error, Result};
use super::names::is_reserved_name;

const MAXIMUM_LENGTH: usize = 60;

/// Lowercase ASCII letters and digits of the description, joined by hyphens. Accents are
/// dropped from their letters; other characters outside ASCII are dropped.
pub(super) fn slug(description: &str) -> Result<String> {
    let text: String = description.nfkd().filter(char::is_ascii).collect();
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let mut slug = words.join("-");
    slug.truncate(MAXIMUM_LENGTH);
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() {
        Err(Error::SlugNotDerivable)
    } else if is_reserved_name(slug) {
        Ok(format!("{slug}-task"))
    } else {
        Ok(slug.to_owned())
    }
}

/// The description with every run of white space as one space.
pub fn title(request: &str) -> String {
    request.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use argani_messages::key;

    use super::*;

    #[test]
    fn makes_a_slug_of_ascii_words() {
        assert_eq!(
            slug("Tambah halaman kontak").unwrap(),
            "tambah-halaman-kontak"
        );
        assert_eq!(
            slug("  Caf\u{e9}: v2.0 (baru)! ").unwrap(),
            "cafe-v2-0-baru"
        );
        assert_eq!(slug("NUL").unwrap(), "nul-task");
        let long = slug(&"abcde ".repeat(20)).unwrap();
        assert_eq!(long, "abcde-".repeat(10).trim_end_matches('-'));
    }

    #[test]
    fn refuses_a_description_without_ascii_letters_or_digits() {
        let error = slug("\u{9023}\u{7d61} !").err();

        assert!(matches!(error, Some(Error::SlugNotDerivable)));
        assert_eq!(error.and_then(|e| e.key()), Some(key::SLUG_NOT_DERIVABLE));
    }

    // req: FR-BRD-009 AC 3
    #[test]
    fn tidies_the_white_space_of_a_title() {
        assert_eq!(title("Tambah  halaman\nkontak\n"), "Tambah halaman kontak");
    }
}
