//! Kotsu's data on disk. It opens the same
//! database file as the old terminal version.

mod backup;
pub mod database;
pub mod exchange;
pub mod folders;
pub mod lock;
pub mod migrations;
mod snapshot;

use std::fmt;
use std::path::PathBuf;

use kotsu_domain::state::ExchangeError;

pub use database::{Account, Category, Database, Used};

#[derive(Debug)]
pub enum Error {
    Sqlite(rusqlite::Error),
    Io(std::io::Error),
    /// The database was written by a newer Kotsu.
    Newer {
        found: i64,
        known: i64,
    },
    /// Something in the database that Kotsu never writes.
    Damaged(String),
    /// An exchange file that cannot be used.
    Exchange(ExchangeError),
    /// Changing the data folder would leave two databases, and Kotsu does not join them.
    TwoDatabases {
        current: PathBuf,
        other: PathBuf,
    },
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Sqlite(error) => write!(f, "database error: {error}"),
            Error::Io(error) => write!(f, "file error: {error}"),
            Error::Newer { found, known } => write!(
                f,
                "database at version {found}, but this Kotsu only knows up to {known}"
            ),
            Error::Damaged(what) => write!(f, "damaged database: {what}"),
            Error::Exchange(error) => error.fmt(f),
            Error::TwoDatabases { current, other } => write!(
                f,
                "there is already a database in {} and another in {}: pick the one that \
                 counts, move the other out and try again",
                other.display(),
                current.display()
            ),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Sqlite(error)
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Io(error)
    }
}

impl From<ExchangeError> for Error {
    fn from(error: ExchangeError) -> Self {
        Error::Exchange(error)
    }
}
