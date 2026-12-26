//! Kotsu's financial rules. Pure: text, dates and integer cents in, values out.
//!
//! `vectors/*.json` holds the cases shared with the Android app.

pub mod currency;
pub mod entry;
pub mod filter;
pub mod line;
pub mod merge;
pub mod month;
pub mod stamp;
pub mod state;
pub mod text;

/// Income or expense. The amount is always positive; the sign comes from here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Income,
    Expense,
}

impl Kind {
    /// The word used in the database, the exchange file and the check code.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Income => "income",
            Kind::Expense => "expense",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        [Kind::Income, Kind::Expense]
            .into_iter()
            .find(|kind| kind.as_str() == word)
    }
}
