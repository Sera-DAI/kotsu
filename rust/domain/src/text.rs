//! Text rules that must match Python's: blank signs and names that count as the same.

use caseless::Caseless;

/// Python also treats the four separators U+001C to U+001F as blanks.
fn is_blank(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

pub fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(is_blank).filter(|word| !word.is_empty())
}

pub fn strip(text: &str) -> &str {
    text.trim_matches(is_blank)
}

/// How two account or category names are compared (Itaú = ITAÚ).
pub fn name_key(name: &str) -> String {
    strip(name).chars().default_case_fold().collect()
}
