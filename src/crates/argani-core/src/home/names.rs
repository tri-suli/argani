//! The forms of names that the files of the Argani home use.

pub const PROJECT_NAME_PATTERN: &str = "^[a-z0-9][a-z0-9-]{0,39}$";
pub const PREFIX_PATTERN: &str = "^[A-Z]{2,6}$";
/// Names that the Windows file system reserves.
const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Lowercase letters, digits, and hyphens, starting with a letter or digit, `minimum` to
/// `maximum` characters.
pub fn is_lowercase_name(text: &str, minimum: usize, maximum: usize) -> bool {
    (minimum..=maximum).contains(&text.len())
        && !text.starts_with('-')
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub fn is_project_name(text: &str) -> bool {
    is_lowercase_name(text, 1, 40)
}

pub fn is_reserved_name(text: &str) -> bool {
    RESERVED.contains(&text)
}

pub fn is_prefix(text: &str) -> bool {
    (2..=6).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_uppercase())
}
