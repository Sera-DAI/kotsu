//! Where the user's data lives.
//!
//! The data folder is, in this order: `KOTSU_DATA`, the one saved in `local.toml` (e.g. on
//! Google Drive) or this computer's own folder.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

use kotsu_domain::text::strip;
use rusqlite::Connection;

use crate::migrations::copy_database;
use crate::{Error, Result};

pub const DATABASE: &str = "kotsu.sqlite";
const CONFIG: &str = "local.toml";
/// Names used before the product was called Kotsu. Only read to upgrade old installs.
const OLD_FOLDER: &str = "money-cli";
const OLD_PREFIX: &str = "money";

/// The places this computer uses, before looking at what is saved in them.
#[derive(Clone, Debug)]
pub struct Folders {
    /// Folder of the user's programs: `%APPDATA%` or `~/.local/share`.
    pub base: PathBuf,
    /// `KOTSU_DATA`: a data folder that wins over the saved one.
    pub fixed: Option<PathBuf>,
}

impl Folders {
    pub fn of_this_computer() -> Result<Self> {
        let var = |name| env::var_os(name).filter(|value| !value.is_empty());
        let (name, inside) = match cfg!(windows) {
            true => ("APPDATA", "AppData/Roaming"),
            false => ("XDG_DATA_HOME", ".local/share"),
        };
        let base = match var(name) {
            Some(folder) => folder.into(),
            None => env::home_dir()
                .ok_or_else(|| io::Error::other("this user has no home folder"))?
                .join(inside),
        };
        let fixed = var("KOTSU_DATA").map(PathBuf::from);
        Ok(Self { base, fixed })
    }

    /// This computer's own folder, never synced: holds `local.toml` and, when the data is in
    /// a synced folder, the backups. One left by an old version is renamed on first use.
    pub fn local(&self) -> PathBuf {
        let (folder, old) = (self.base.join("kotsu"), self.base.join(OLD_FOLDER));
        if !folder.exists() && old.is_dir() && fs::rename(&old, &folder).is_err() {
            return old;
        }
        folder
    }

    /// The folder saved in `local.toml`, or `None` (missing, unreadable or invalid).
    pub fn saved(&self) -> Option<PathBuf> {
        let text = fs::read_to_string(self.local().join(CONFIG)).ok()?;
        let config: toml::Table = text.parse().ok()?;
        let folder = config.get("data_folder").or(config.get("pasta_dados"))?;
        let folder = folder.as_str().filter(|folder| !strip(folder).is_empty())?;
        Some(folder.into())
    }

    pub fn data(&self) -> PathBuf {
        let saved = || self.saved().unwrap_or_else(|| self.local());
        self.fixed.clone().unwrap_or_else(saved)
    }

    /// The database file, after giving the current names to files of old versions.
    pub fn database(&self) -> PathBuf {
        self.database_in(&self.data())
    }

    fn database_in(&self, folder: &Path) -> PathBuf {
        upgrade_old_names(folder);
        upgrade_old_names(&self.local().join("backups"));
        folder.join(DATABASE)
    }

    /// Where the backups go: next to the database, or in this computer's own folder when the
    /// data is in a saved (synced) one.
    pub fn backups(&self) -> PathBuf {
        let data = match (&self.fixed, self.saved()) {
            (None, Some(_)) => self.local(),
            _ => self.data(),
        };
        data.join("backups")
    }

    /// Points this computer to another data folder, taking a copy of the database there if it
    /// has none. The original stays where it was. Returns whether it was copied.
    pub fn move_to(&self, folder: &Path) -> Result<bool> {
        let folder = std::path::absolute(folder)?;
        let (new, current) = (self.database_in(&folder), self.database());
        let same = match (new.canonicalize(), current.canonicalize()) {
            (Ok(new), Ok(current)) => new == current,
            _ => new == current,
        };
        let copy = !same && current.exists();
        if copy && new.exists() {
            let other = new;
            return Err(Error::TwoDatabases { current, other });
        }
        fs::create_dir_all(&folder)?;
        if copy {
            // Under another name first: a failure halfway leaves no partial database there.
            let copying = tempfile::Builder::new()
                .prefix(".database-")
                .suffix(".tmp")
                .tempfile_in(&folder)?
                .into_temp_path();
            copy_database(&Connection::open(&current)?, &copying)?;
            copying
                .persist_noclobber(&new)
                .map_err(|failed| failed.error)?;
        }
        self.save(&folder)?;
        Ok(copy)
    }

    /// Goes back to this computer's own folder.
    pub fn forget_saved(&self) -> Result<()> {
        match fs::remove_file(self.local().join(CONFIG)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn save(&self, folder: &Path) -> Result<()> {
        let Some(folder) = folder.to_str() else {
            return Err(io::Error::other("the folder name has signs that cannot be saved").into());
        };
        let target = self.local().join(CONFIG);
        fs::create_dir_all(self.local())?;
        let temporary = target.with_extension("toml.tmp");
        let value = toml::Value::from(folder);
        fs::write(&temporary, format!("data_folder = {value}\n"))?;
        Ok(fs::rename(&temporary, &target)?)
    }
}

/// Renames `money.sqlite`, its copies and backups to `kotsu.*`.
///
/// Runs on every start and does nothing once done. Never overwrites: when the new name
/// already exists, the old file stays where it is.
fn upgrade_old_names(folder: &Path) {
    for folder in [folder, &folder.join("backups")] {
        for file in fs::read_dir(folder).into_iter().flatten().flatten() {
            let (old, name) = (file.path(), file.file_name());
            let rest = name.to_str().and_then(|name| name.strip_prefix(OLD_PREFIX));
            let Some(rest) = rest.filter(|x| x.starts_with(['.', ' ', '-'])) else {
                continue;
            };
            let new = folder.join(format!("kotsu{rest}"));
            if rest.contains(".sqlite") && old.is_file() && !new.exists() {
                // It stays with the old name if it cannot be renamed now.
                let _ = fs::rename(old, new);
            }
        }
    }
}
