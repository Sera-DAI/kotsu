//! Quick-line parser. Pure: takes text and today's date.
//!
//! The amount comes first; the rest is free-form:
//!
//! ```text
//! 89,90 groceries #food @nubank     expense (no sign or with -)
//! +3500 salary @itau                income
//! 120 fridge #home @nubank 10x      10 installments of 120,00, one per month
//! ... yesterday | 15/10 | 15/10/25  date (default: today)
//! ```

use std::fmt;

use chrono::{Datelike, NaiveDate};

use crate::Kind;
use crate::currency::format_cents;
use crate::month::Month;
use crate::text::words;

pub const MAX_INSTALLMENTS: u32 = 120;

/// Largest amount accepted, typed or imported: 10 billion reais. Millions of them still add up
/// inside the database's integer. The paused Android app does not have this limit yet.
pub const MAX_AMOUNT: i64 = 1_000_000_000_000;

/// A line that cannot be saved. The message is shown to the user as is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineError(String);

impl fmt::Display for LineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LineError {}

pub(crate) fn fail<T>(message: impl Into<String>) -> Result<T, LineError> {
    Err(LineError(message.into()))
}

/// What the line says, before account and category names are resolved into ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedLine {
    /// Cents, positive; per installment when there are installments.
    pub amount: i64,
    pub kind: Kind,
    pub description: String,
    pub date: NaiveDate,
    pub category: Option<String>,
    pub account: Option<String>,
    pub installments: u32,
    /// The date was written in the line (otherwise it is today).
    pub has_date: bool,
}

impl ParsedLine {
    pub fn total(&self) -> i64 {
        self.amount * i64::from(self.installments)
    }
}

/// Reads a quick line.
pub fn parse(line: &str, today: NaiveDate) -> Result<ParsedLine, LineError> {
    let mut parts = words(line);
    let Some(first) = parts.next() else {
        return fail("type the amount first, e.g. 89,90 groceries @nubank");
    };
    let (kind, amount) = read_amount(first)?;
    let mut description = Vec::new();
    let (mut category, mut account, mut date, mut installments) = (None, None, None, None);

    for part in parts {
        if let Some(name) = part.strip_prefix('#') {
            if category.is_some() {
                return fail("only one #category per entry");
            }
            if name.is_empty() {
                return fail("missing the category name after #");
            }
            category = Some(name.to_owned());
        } else if let Some(name) = part.strip_prefix('@') {
            if account.is_some() {
                return fail("only one @account per entry");
            }
            if name.is_empty() {
                return fail("missing the account name after @");
            }
            account = Some(name.to_owned());
        } else if let Some(count) = part.strip_suffix(['x', 'X']).filter(|c| is_digits(c)) {
            if installments.is_some() {
                return fail("only one installment count (e.g. 10x)");
            }
            match count.parse() {
                Ok(n) if (2..=MAX_INSTALLMENTS).contains(&n) => installments = Some(n),
                _ => return fail(format!("installments go from 2x to {MAX_INSTALLMENTS}x")),
            }
        } else if let Some(read) = read_date(part, today)? {
            if date.is_some() {
                return fail("only one date per entry");
            }
            date = Some(read);
        } else {
            description.push(part);
        }
    }

    Ok(ParsedLine {
        amount,
        kind,
        description: description.join(" "),
        date: date.unwrap_or(today),
        category,
        account,
        installments: installments.unwrap_or(1),
        has_date: date.is_some(),
    })
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn read_amount(text: &str) -> Result<(Kind, i64), LineError> {
    let (kind, number) = match text.strip_prefix('+') {
        Some(rest) => (Kind::Income, rest),
        None => (Kind::Expense, text.strip_prefix('-').unwrap_or(text)),
    };
    match cents(number) {
        Some(0) => fail("the amount must be greater than zero"),
        Some(amount) => Ok((kind, amount)),
        None => fail(format!("unreadable amount: {text} (use 89,90 or 1.234,56)")),
    }
}

/// "89,90" "89.90" "89" "1.234,56" "1234,5" -> cents. Unreadable or too large -> `None`.
///
/// A comma is always the decimal separator and a dot the thousands separator. Without a
/// comma, a dot followed by 1 or 2 digits at the end is decimal (89.90); in groups of 3 it
/// separates thousands (1.234).
fn cents(number: &str) -> Option<i64> {
    let (whole, fraction) = match (number.split_once(','), number.split_once('.')) {
        (Some(parts), _) => parts,
        (None, Some((whole, end))) if is_digits(whole) && is_digits(end) && end.len() <= 2 => {
            (whole, end)
        }
        _ => (number, ""),
    };
    let mut groups = whole.split('.');
    let first = groups.next()?;
    let rest: Vec<&str> = groups.collect();
    let grouped = rest.is_empty() || first.len() <= 3 && rest.iter().all(|g| g.len() == 3);
    if !grouped || !is_digits(first) || !rest.iter().all(|g| is_digits(g)) {
        return None;
    }
    let fraction = match fraction.len() {
        0 => 0,
        _ if !is_digits(fraction) => return None,
        1 => fraction.parse::<i64>().ok()? * 10,
        2 => fraction.parse().ok()?,
        _ => return None,
    };
    let whole: i64 = whole.replace('.', "").parse().ok()?;
    let amount = whole.checked_mul(100)?.checked_add(fraction)?;
    (amount <= MAX_AMOUNT).then_some(amount)
}

/// "today", "yesterday", "dd/mm", "dd/mm/yy", "dd/mm/yyyy". Not a date -> `Ok(None)`.
/// The Portuguese words still work for existing habits.
fn read_date(text: &str, today: NaiveDate) -> Result<Option<NaiveDate>, LineError> {
    match text.to_lowercase().as_str() {
        "today" | "hoje" => return Ok(Some(today)),
        "yesterday" | "ontem" => return Ok(today.pred_opt()),
        _ => {}
    }
    let parts: Vec<&str> = text.split('/').collect();
    let (day, month, year) = match parts[..] {
        [day, month] => (day, month, None),
        [day, month, year] if matches!(year.len(), 2 | 4) => (day, month, Some(year)),
        _ => return Ok(None),
    };
    if !parts.iter().all(|p| is_digits(p)) || day.len() > 2 || month.len() > 2 {
        return Ok(None);
    }
    let read = || {
        let year = match year {
            None => today.year(),
            Some(y) if y.len() == 2 => 2000 + y.parse::<i32>().ok()?,
            Some(y) => y.parse().ok()?,
        };
        let month = Month::new(year, month.parse().ok()?)?;
        NaiveDate::from_ymd_opt(month.year(), month.month(), day.parse().ok()?)
    };
    match read() {
        Some(date) => Ok(Some(date)),
        None => fail(format!("impossible date: {text}")),
    }
}

/// The reverse of `parse`: the line that copy and edit show.
///
/// Without `date`, the line carries no date (it becomes today when saved). Never carries
/// installments.
pub fn build(
    amount: i64,
    kind: Kind,
    description: &str,
    account: &str,
    category: Option<&str>,
    date: Option<NaiveDate>,
) -> String {
    let sign = if kind == Kind::Income { "+" } else { "" };
    let mut parts = vec![format!("{sign}{}", format_cents(amount))];
    if !description.is_empty() {
        parts.push(description.to_owned());
    }
    if let Some(category) = category {
        parts.push(format!("#{category}"));
    }
    parts.push(format!("@{account}"));
    if let Some(d) = date {
        parts.push(format!("{:02}/{:02}/{:04}", d.day(), d.month(), d.year()));
    }
    parts.join(" ")
}
