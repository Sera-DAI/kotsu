//! What this computer remembers about the window, in `window.toml`. It holds no financial data
//! and never goes to a synced folder. A problem with the file never stops the app.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::NaiveDate;

const FILE: &str = "window.toml";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub motion: bool,
    pub glow: bool,
    /// Day of the last complete opening.
    pub opened: Option<NaiveDate>,
    folder: Option<PathBuf>,
}

impl Settings {
    /// Without a folder, nothing is remembered.
    pub fn read(folder: Option<&Path>) -> Self {
        let text = folder.and_then(|folder| fs::read_to_string(folder.join(FILE)).ok());
        let table: toml::Table = text.and_then(|text| text.parse().ok()).unwrap_or_default();
        let on = |key| {
            table
                .get(key)
                .and_then(toml::Value::as_bool)
                .unwrap_or(true)
        };
        let opened = table.get("opened").and_then(toml::Value::as_str);
        Settings {
            motion: on("motion"),
            glow: on("glow"),
            opened: opened.and_then(|day| day.parse().ok()),
            folder: folder.map(Path::to_owned),
        }
    }

    pub fn save(&self) {
        let Some(folder) = &self.folder else { return };
        let opened = self.opened.map(|day| format!("opened = \"{day}\"\n"));
        let text = format!(
            "motion = {}\nglow = {}\n{}",
            self.motion,
            self.glow,
            opened.unwrap_or_default()
        );
        let temporary = folder.join("window.toml.tmp");
        // Not being able to remember a preference is not worth a message.
        let _ = fs::create_dir_all(folder)
            .and_then(|()| fs::write(&temporary, text))
            .and_then(|()| fs::rename(&temporary, folder.join(FILE)));
    }
}
