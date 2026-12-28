//! Main-screen filter. Pure: reads the text; the screen resolves the names.

use crate::line::{LineError, fail};
use crate::text::words;

/// What was typed after `/`, before becoming ids.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypedFilter {
    /// `@name`
    pub account: Option<String>,
    /// `#name`
    pub category: Option<String>,
    /// A name without prefix: account or category.
    pub either: Option<String>,
}

impl TypedFilter {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Filter already resolved into ids. Account and category combine with "and".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub account_id: Option<i64>,
    pub category_id: Option<i64>,
}

impl Filter {
    pub fn is_active(self) -> bool {
        self != Self::default()
    }
}

/// `@nubank`, `#home`, `@nubank #home` or `nubank`.
pub fn parse_filter(text: &str) -> Result<TypedFilter, LineError> {
    let mut typed = TypedFilter::default();
    let mut loose = Vec::new();
    for word in words(text) {
        let (slot, what, name) = if let Some(name) = word.strip_prefix('@') {
            (&mut typed.account, "account", name)
        } else if let Some(name) = word.strip_prefix('#') {
            (&mut typed.category, "category", name)
        } else {
            loose.push(word);
            continue;
        };
        if slot.is_some() {
            let sign = &word[..1];
            return fail(format!("only one {sign}{what} in the filter"));
        }
        if name.is_empty() {
            return fail(format!("missing the {what} name after {word}"));
        }
        *slot = Some(name.to_owned());
    }
    if !loose.is_empty() {
        if !typed.is_empty() {
            return fail("use @account and #category together, or just a name");
        }
        typed.either = Some(loose.join(" "));
    }
    Ok(typed)
}
