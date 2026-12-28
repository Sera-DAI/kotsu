//! Usage lock: avoids opening the same database on two computers at once.
//!
//! While Kotsu is open there is a `kotsu.lock` next to the database saying who is using it.
//! With the folder on Google Drive it is a warning between computers, not a guarantee: Drive
//! takes a few seconds to propagate it.
//!
//! The lock has a heartbeat, refreshed every minute. A computer that shut down with Kotsu
//! open stops beating, and after `STALE_AFTER` the other one takes over by itself. The file
//! is the same as the Python version's, so each one sees the other.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};
use sysinfo::{Pid, ProcessesToUpdate, System};

pub const NAME: &str = "kotsu.lock";
/// Name and keys of the versions before the change to English.
const LEGACY_NAME: &str = "kotsu.trava";
const BEAT_EVERY: Duration = Duration::from_secs(60);
/// A lock silent for this long is abandoned.
pub const STALE_AFTER: Duration = Duration::from_secs(5 * 60);

/// Another Kotsu (or another computer) has the database open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InUse {
    pub machine: String,
    pub since: String,
    pub same_machine: bool,
    pub silent_for: Option<Duration>,
}

impl fmt::Display for InUse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Kotsu is already open ")?;
        match self.same_machine {
            true => f.write_str("on this computer")?,
            false => write!(f, "on computer {}", self.machine)?,
        }
        write!(f, " (since {}", self.since)?;
        if let Some(silent) = self.silent_for {
            write!(f, ", last seen {}", ago(silent))?;
        }
        f.write_str(").")
    }
}

#[derive(Debug)]
pub enum LockError {
    InUse(InUse),
    Io(io::Error),
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LockError::InUse(owner) => owner.fmt(f),
            LockError::Io(error) => write!(f, "file error: {error}"),
        }
    }
}

impl std::error::Error for LockError {}

impl From<io::Error> for LockError {
    fn from(error: io::Error) -> Self {
        LockError::Io(error)
    }
}

/// The lock held by this program. Dropping it lets the database go.
#[derive(Debug)]
pub struct Lock {
    path: PathBuf,
    since: String,
    /// Computer whose abandoned lock was taken over, if any.
    pub took_over: Option<String>,
    heartbeat: Option<Sender<()>>,
}

/// Creates the lock in `folder`. `since` is the moment shown to whoever finds it taken.
///
/// Abandoned locks are taken over: on the same machine when the program that left it is no
/// longer running, on another one when its heartbeat stopped. `force` takes over any lock.
pub fn acquire(folder: &Path, since: &str, force: bool) -> Result<Lock, LockError> {
    let path = folder.join(NAME);
    let legacy = folder.join(LEGACY_NAME);
    fs::create_dir_all(folder)?;
    let mut took_over = None;
    for candidate in [&path, &legacy] {
        let Some(owner) = Owner::read(candidate).filter(|_| !force) else {
            continue;
        };
        if !owner.is_gone(candidate) {
            return Err(LockError::InUse(owner.in_use(candidate)));
        }
        if !owner.is_same_machine() {
            took_over = Some(owner.machine);
        }
    }
    for old in [&path, &legacy] {
        remove(old)?;
    }
    match File::create_new(&path) {
        Ok(mut file) => file.write_all(content(since).as_bytes())?,
        // Two Kotsu at the same moment: the later one loses.
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let owner = Owner::read(&path).unwrap_or_else(Owner::unknown);
            return Err(LockError::InUse(owner.in_use(&path)));
        }
        Err(error) => return Err(error.into()),
    }
    Ok(Lock {
        path,
        since: since.to_owned(),
        took_over,
        heartbeat: None,
    })
}

impl Lock {
    /// Refreshes the lock every minute, in the background, until it is dropped.
    pub fn start_heartbeat(&mut self) {
        let (stop, stopped) = channel();
        let (path, since) = (self.path.clone(), self.since.clone());
        std::thread::spawn(move || {
            while stopped.recv_timeout(BEAT_EVERY) == Err(RecvTimeoutError::Timeout) {
                beat(&path, &since);
            }
        });
        self.heartbeat = Some(stop);
    }

    pub fn beat(&self) {
        beat(&self.path, &self.since);
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        self.heartbeat = None;
        // Someone may have forced a takeover: that lock is theirs.
        if Owner::read(&self.path).is_some_and(|owner| owner.is_me()) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Refreshes the heartbeat, unless someone forced a takeover. A failure (Drive busy or
/// offline) is left for the next beat.
fn beat(path: &Path, since: &str) {
    if Owner::read(path).is_some_and(|owner| !owner.is_me()) {
        return;
    }
    let temporary = path.with_extension("lock.tmp");
    let _ = fs::write(&temporary, content(since)).and_then(|()| fs::rename(&temporary, path));
}

/// Copies of the database that Drive makes when it sees two edits (`kotsu (1).sqlite`).
///
/// Leaves out the database itself and the copies made before a migration.
pub fn conflicts(database: &Path) -> Vec<PathBuf> {
    let lower = |path: &Path, stem: bool| {
        let name = if stem {
            path.file_stem()
        } else {
            path.file_name()
        };
        name.unwrap_or_default().to_string_lossy().to_lowercase()
    };
    let stem = lower(database, true);
    let is_copy = |path: &PathBuf| {
        let name = lower(path, false);
        let middle = name
            .strip_prefix(&stem)
            .and_then(|x| x.strip_suffix(".sqlite"));
        let Some(middle) = middle.filter(|middle| !middle.is_empty()) else {
            return false;
        };
        let version = middle
            .strip_prefix(".before-v")
            .or_else(|| middle.strip_prefix(".antes-v"));
        let migration =
            version.is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()));
        !migration && path.is_file()
    };
    let Some(Ok(files)) = database.parent().map(fs::read_dir) else {
        return Vec::new();
    };
    let files = files.filter_map(|file| Some(file.ok()?.path()));
    let mut found: Vec<PathBuf> = files.filter(is_copy).collect();
    found.sort();
    found
}

// --- the file --------------------------------------------------------------------

struct Owner {
    machine: String,
    since: String,
    pid: u32,
    beat: Option<f64>,
}

impl Owner {
    /// A lock that exists but cannot be read (still syncing).
    fn unknown() -> Self {
        Owner {
            machine: "?".into(),
            since: "?".into(),
            pid: 0,
            beat: None,
        }
    }

    /// `None` when there is no lock.
    fn read(path: &Path) -> Option<Self> {
        let data = fs::read_to_string(path).ok();
        let Some(data) = data.and_then(|text| serde_json::from_str(&text).ok()) else {
            return path.exists().then(Self::unknown);
        };
        let Value::Object(fields) = data else {
            return None;
        };
        if fields.is_empty() {
            return None;
        }
        let text = |key, old| {
            let value = fields.get(key).or_else(|| fields.get(old));
            value.and_then(Value::as_str).unwrap_or("?").to_owned()
        };
        Some(Owner {
            machine: text("machine", "maquina"),
            since: text("since", "desde"),
            pid: pid(&fields),
            beat: fields.get("beat").and_then(Value::as_f64),
        })
    }

    fn is_same_machine(&self) -> bool {
        self.machine == machine()
    }

    fn is_me(&self) -> bool {
        self.is_same_machine() && self.pid == std::process::id()
    }

    fn is_gone(&self, path: &Path) -> bool {
        if self.is_same_machine() {
            return !is_running(self.pid);
        }
        self.silent_for(path)
            .is_some_and(|time| time >= STALE_AFTER)
    }

    /// Time since the last sign of life. A lock without heartbeat uses the file's date.
    fn silent_for(&self, path: &Path) -> Option<Duration> {
        let last = match self.beat {
            Some(beat) if beat <= 0.0 => Duration::ZERO,
            // Beyond what a clock can show: as if it were now.
            Some(beat) => Duration::try_from_secs_f64(beat).unwrap_or(Duration::MAX),
            None => {
                let changed = fs::metadata(path).and_then(|file| file.modified()).ok()?;
                changed.duration_since(UNIX_EPOCH).ok()?
            }
        };
        Some(now().saturating_sub(last))
    }

    fn in_use(self, path: &Path) -> InUse {
        InUse {
            same_machine: self.is_same_machine(),
            silent_for: self.silent_for(path),
            machine: self.machine,
            since: self.since,
        }
    }
}

fn pid(fields: &Map<String, Value>) -> u32 {
    let pid = fields.get("pid").and_then(Value::as_u64);
    pid.and_then(|pid| pid.try_into().ok()).unwrap_or(0)
}

fn content(since: &str) -> String {
    json!({"machine": machine(), "pid": std::process::id(), "since": since, "beat": now().as_secs_f64()})
        .to_string()
}

/// Time since 1970.
fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

fn machine() -> String {
    gethostname::gethostname().to_string_lossy().into_owned()
}

fn is_running(pid: u32) -> bool {
    let pid = Pid::from_u32(pid);
    let mut system = System::new();
    system.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    pid.as_u32() != 0 && system.process(pid).is_some()
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn ago(time: Duration) -> String {
    let minutes = time.as_secs() / 60;
    match minutes {
        0 => "just now".into(),
        1..60 => format!("{minutes} min ago"),
        _ if minutes / 60 < 48 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 60 / 24),
    }
}
