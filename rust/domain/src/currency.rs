//! Formatting of amounts in integer cents.

/// Formats cents as BRL without a sign: 123456 -> "1.234,56".
///
/// The sign never shows in the text: negatives are shown only in red by the screen.
pub fn format_cents(cents: i64) -> String {
    let cents = cents.unsigned_abs();
    let whole = (cents / 100).to_string();
    let mut text = String::with_capacity(whole.len() + whole.len() / 3 + 3);
    for (i, digit) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            text.push('.');
        }
        text.push(digit);
    }
    format!("{text},{:02}", cents % 100)
}
