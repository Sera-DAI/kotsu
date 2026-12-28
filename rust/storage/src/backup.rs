//! Manual backup: each request publishes a new full copy and keeps the latest 5.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use chrono::NaiveDateTime;

use crate::database::Database;
use crate::migrations::copy_database;
use crate::{Error, Result};

const KEEP: usize = 5;

impl Database {
    /// Copies the database to `NAME.YYYY-MM-DD-HHMMSS.sqlite`, never over another copy.
    ///
    /// Returns the new file, or `None` for a database in memory. If it fails, earlier copies
    /// stay as they were.
    pub fn backup(&self, now: NaiveDateTime) -> Result<Option<PathBuf>> {
        let Some((path, folder)) = self.files() else {
            return Ok(None);
        };
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let moment = now.format("%Y-%m-%d-%H%M%S").to_string();
        fs::create_dir_all(folder)?;
        let mut copy = tempfile::Builder::new()
            .prefix(".backup-")
            .suffix(".tmp")
            .tempfile_in(folder)?
            .into_temp_path();
        copy_database(&self.connection, &copy)?;
        File::options().write(true).open(&copy)?.sync_all()?;

        // Same second: a number larger than that of any existing copy, so that the order of
        // the names stays the order of creation after old copies are removed.
        let used = copies(folder, &stem)?.into_iter();
        let used = used.filter(|(order, _)| order.0 == moment);
        let first = used.map(|(order, _)| order.1).max().unwrap_or(0) + 1;
        for number in first..first.saturating_add(1000) {
            let suffix = match number {
                1 => String::new(),
                _ => format!("-{number}"),
            };
            let target = folder.join(format!("{stem}.{moment}{suffix}.sqlite"));
            match copy.persist_noclobber(&target) {
                Ok(()) => {
                    remove_old(folder, &stem)?;
                    return Ok(Some(target));
                }
                Err(failed) if failed.error.kind() == std::io::ErrorKind::AlreadyExists => {
                    copy = failed.path;
                }
                Err(failed) => return Err(failed.error.into()),
            }
        }
        Err(Error::Io(std::io::ErrorKind::AlreadyExists.into()))
    }
}

/// When the copy was made and its number within that second.
type Order = (String, u32);

/// Only the copies named by this module; pre-migration ones and other files are left out.
fn copies(folder: &Path, stem: &str) -> Result<Vec<(Order, PathBuf)>> {
    let mut found = Vec::new();
    for file in fs::read_dir(folder)? {
        let path = file?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Some(order) = order(&name, stem)
            && path.is_file()
        {
            found.push((order, path));
        }
    }
    Ok(found)
}

/// Reads `STEM.YYYY-MM-DD-HHMMSS[-N].sqlite`.
fn order(name: &str, stem: &str) -> Option<Order> {
    const SHAPE: &[u8] = b"0000-00-00-000000";
    let middle = name.strip_prefix(stem)?.strip_prefix('.')?;
    let middle = middle.strip_suffix(".sqlite")?;
    let (moment, number) = middle.split_at_checked(SHAPE.len())?;
    let fits = |(sign, shape): (u8, &u8)| match shape {
        b'0' => sign.is_ascii_digit(),
        _ => sign == *shape,
    };
    if !moment.bytes().zip(SHAPE).all(fits) {
        return None;
    }
    let number = match number.strip_prefix('-') {
        Some(digits) if digits.bytes().all(|b| b.is_ascii_digit()) => digits.parse().ok()?,
        None if number.is_empty() => 1,
        _ => return None,
    };
    Some((moment.to_owned(), number))
}

/// Runs only after the new copy is in place.
fn remove_old(folder: &Path, stem: &str) -> Result<()> {
    let mut all = copies(folder, stem)?;
    all.sort_unstable_by(|a, b| b.cmp(a));
    for (_, old) in all.into_iter().skip(KEEP) {
        fs::remove_file(old)?;
    }
    Ok(())
}
