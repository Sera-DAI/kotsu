//! Entries as the app uses them, month totals and the installments of a purchase.

use chrono::NaiveDate;

use crate::Kind;
use crate::line::{LineError, ParsedLine, fail};
use crate::month::{LAST_YEAR, installment_date};
pub use crate::state::Installment;

/// Content of an entry. `amount` is positive; the sign comes from `kind`.
///
/// Every entry has an account; the category is optional.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub date: NaiveDate,
    pub description: String,
    pub amount: i64,
    pub kind: Kind,
    pub account_id: i64,
    pub category_id: Option<i64>,
    pub installment: Option<Installment>,
    /// Endless monthly series it belongs to.
    pub recurrence_group: Option<String>,
}

/// An entry already in the database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub id: i64,
    pub entry: Entry,
}

/// What a change to an installment or to a monthly entry applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    OnlyThis,
    /// Every installment of the purchase.
    All,
    /// Monthly series: this month and the following ones.
    Upcoming,
}

/// Month totals. Never stored: the database adds them up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MonthTotals {
    pub income: i64,
    pub expenses: i64,
    /// Entries in the month (or in the filter).
    pub count: i64,
}

impl MonthTotals {
    pub fn balance(self) -> i64 {
        self.income - self.expenses
    }
}

/// Turns the line into entries: one, or one per installment in consecutive months.
///
/// The typed amount is that of each installment. `group` identifies the purchase and
/// is only used when there are installments.
pub fn generate(
    line: &ParsedLine,
    account_id: i64,
    category_id: Option<i64>,
    group: &str,
) -> Result<Vec<Entry>, LineError> {
    let single = Entry {
        date: line.date,
        description: line.description.clone(),
        amount: line.amount,
        kind: line.kind,
        account_id,
        category_id,
        installment: None,
        recurrence_group: None,
    };
    if line.installments == 1 {
        return Ok(vec![single]);
    }
    let one = |index| {
        let Some(date) = installment_date(line.date, index) else {
            return fail(format!("the installments go past the year {LAST_YEAR}"));
        };
        let installment = Some(Installment {
            group: group.to_owned(),
            number: i64::from(index) + 1,
            total: i64::from(line.installments),
        });
        Ok(Entry {
            date,
            installment,
            ..single.clone()
        })
    };
    (0..line.installments).map(one).collect()
}
