//! Numbered migrations, in `migrations/`.
//!
//! Never edit a published one: add the next number to the folder and to `ALL`.

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::backup::{Backup, StepResult};
use rusqlite::{Connection, TransactionBehavior};

use crate::{Error, Result};

/// The SQL of each version, in order: the first takes the database to version 1.
pub const ALL: [&str; 4] = [
    include_str!("../migrations/0001_initial.sql"),
    include_str!("../migrations/0002_recurrence.sql"),
    include_str!("../migrations/0003_merge.sql"),
    include_str!("../migrations/0004_english_names.sql"),
];

/// How long a copy waits for another program to let go of the database.
const PATIENCE: Duration = Duration::from_secs(5);

pub fn schema_version(connection: &Connection) -> Result<i64> {
    Ok(connection.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

/// Consistent copy of the open database (SQLite backup API).
pub fn copy_database(source: &Connection, target: &Path) -> Result<()> {
    let mut target = Connection::open(target)?;
    let copy = Backup::new(source, &mut target)?;
    // One step copies everything; it only repeats if another program is writing.
    let start = Instant::now();
    loop {
        match copy.step(-1)? {
            StepResult::Done => return Ok(()),
            _ if start.elapsed() > PATIENCE => {
                return Err(Error::Io(std::io::ErrorKind::TimedOut.into()));
            }
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Applies the pending migrations, each in its own transaction.
///
/// A database that already has data is first copied to `NAME.before-vN.sqlite`, next to it.
pub fn migrate(connection: &mut Connection, path: Option<&Path>, all: &[&str]) -> Result<()> {
    let current = schema_version(connection)?;
    let known = all.len() as i64;
    if current > known {
        let found = current;
        return Err(Error::Newer { found, known });
    }
    if let (Some(path), true) = (path, 0 < current && current < known) {
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let name = format!("{stem}.before-v{}.sqlite", current + 1);
        copy_database(connection, &path.with_file_name(name))?;
    }
    for (version, sql) in (1..)
        .zip(all)
        .skip_while(|(version, _)| *version <= current)
    {
        let change = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        change.execute_batch(sql)?;
        change.execute_batch(&format!("PRAGMA user_version = {version}"))?;
        change.commit()?;
    }
    Ok(())
}
