//! Backup, the lock between computers and the data folder.

#![allow(clippy::unwrap_used)]

use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{Days, NaiveDateTime};
use kotsu_storage::folders::Folders;
use kotsu_storage::lock::{self, LockError, STALE_AFTER, acquire, conflicts};
use kotsu_storage::{Database, Error};

fn names(folder: &Path) -> Vec<String> {
    let files = fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = files
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

// --- backup ----------------------------------------------------------------------

#[test]
fn a_backup_that_fails_keeps_the_earlier_ones_and_leaves_nothing_behind() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kotsu.sqlite");
    let mut db = Database::open(&path).unwrap();
    db.create_account("Itaú", "#fff").unwrap();
    let now: NaiveDateTime = "2026-11-01T10:30:05".parse().unwrap();
    for _ in 0..5 {
        db.backup(now).unwrap();
    }
    let backups = folder.path().join("backups");
    let content = || {
        let read = |name: &String| fs::read(backups.join(name)).unwrap();
        let names = names(&backups);
        (names.iter().map(read).collect::<Vec<_>>(), names)
    };
    let before = content();
    let size = fs::metadata(&path).unwrap().len();
    fs::write(&path, vec![b'x'; size as usize]).unwrap();
    assert!(db.backup(now).is_err());
    assert!(content() == before);
}

#[test]
fn a_backup_never_overwrites_and_keeps_the_latest_five() {
    let folder = tempfile::tempdir().unwrap();
    let mut db = Database::open(&folder.path().join("kotsu.sqlite")).unwrap();
    let now: NaiveDateTime = "2026-11-01T10:30:05".parse().unwrap();
    let name = |copy: Option<std::path::PathBuf>| {
        copy.unwrap()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    };
    db.create_account("Itaú", "#fff").unwrap();
    assert_eq!(
        name(db.backup(now).unwrap()),
        "kotsu.2026-11-01-103005.sqlite"
    );
    let backups = folder.path().join("backups");
    let others = [
        "kotsu.2026-10-01.sqlite",
        "kotsu.before-import.sqlite",
        "notes.txt",
    ];
    for other in others {
        fs::write(backups.join(other), "x").unwrap();
    }
    for number in 2..=12 {
        let expected = format!("kotsu.2026-11-01-103005-{number}.sqlite");
        assert_eq!(name(db.backup(now).unwrap()), expected);
    }
    // By number, not by text: "-9" does not beat "-10".
    let mut expected: Vec<_> = (8..=12)
        .map(|n| format!("kotsu.2026-11-01-103005-{n}.sqlite"))
        .collect();
    expected.extend(others.map(String::from));
    expected.sort();
    assert_eq!(names(&backups), expected);

    let last = db.backup(now + Days::new(1)).unwrap().unwrap();
    assert_eq!(names(&backups).len(), 8);
    let restored = Database::open(&last).unwrap();
    assert_eq!(restored.state().unwrap(), db.state().unwrap());
    assert_eq!(Database::in_memory().unwrap().backup(now).unwrap(), None);
}

// --- lock ------------------------------------------------------------------------

fn write_lock(folder: &Path, machine: &str, pid: u32, beat: f64) {
    let text = format!(
        r#"{{"machine": "{machine}", "pid": {pid}, "since": "earlier", "beat": {beat:?}}}"#
    );
    fs::write(folder.join(lock::NAME), text).unwrap();
}

fn seconds_ago(seconds: u64) -> f64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    (now - Duration::from_secs(seconds)).as_secs_f64()
}

fn refused(folder: &Path) -> lock::InUse {
    match acquire(folder, "now", false) {
        Err(LockError::InUse(owner)) => owner,
        other => panic!("{other:?}"),
    }
}

fn this_machine(folder: &Path) -> String {
    let mine = acquire(folder, "now", false).unwrap();
    let text = fs::read_to_string(folder.join(lock::NAME)).unwrap();
    drop(mine);
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    json["machine"].as_str().unwrap().to_owned()
}

#[test]
fn a_lock_blocks_until_it_is_dropped() {
    let folder = tempfile::tempdir().unwrap();
    let mut mine = acquire(folder.path(), "10/11/2026 09:00", false).unwrap();
    mine.start_heartbeat();
    let owner = refused(folder.path());
    assert!(owner.same_machine);
    let expected = "Kotsu is already open on this computer (since 10/11/2026 09:00, \
                    last seen just now).";
    assert_eq!(owner.to_string(), expected);
    drop(mine);
    assert_eq!(names(folder.path()), [""; 0]);
}

#[test]
fn another_computer_blocks_only_while_its_heart_beats() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    write_lock(path, "NOTEBOOK", 123, seconds_ago(120));
    let message = refused(path).to_string();
    assert!(message.contains("on computer NOTEBOOK (since earlier, last seen 2 min ago)"));
    // A clock ahead, or nonsense: still someone else's, and no crash.
    write_lock(path, "NOTEBOOK", 123, 1e300);
    refused(path);

    write_lock(
        path,
        "NOTEBOOK",
        123,
        seconds_ago(STALE_AFTER.as_secs() + 1),
    );
    let mine = acquire(path, "now", false).unwrap();
    assert_eq!(mine.took_over.as_deref(), Some("NOTEBOOK"));
}

#[test]
fn a_forced_takeover_is_respected_by_the_previous_owner() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    write_lock(path, "NOTEBOOK", 123, seconds_ago(1));
    let mine = acquire(path, "now", true).unwrap();
    write_lock(path, "NOTEBOOK", 123, 1.0);
    let theirs = fs::read(path.join(lock::NAME)).unwrap();
    mine.beat();
    drop(mine);
    assert_eq!(fs::read(path.join(lock::NAME)).unwrap(), theirs);
}

#[test]
fn a_beat_refreshes_the_lock() {
    let folder = tempfile::tempdir().unwrap();
    let mine = acquire(folder.path(), "now", false).unwrap();
    let file = folder.path().join(lock::NAME);
    let before = fs::read(&file).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    mine.beat();
    assert_ne!(fs::read(&file).unwrap(), before);
    assert_eq!(names(folder.path()), [lock::NAME]);
}

#[test]
fn a_lock_left_by_a_program_that_died_here_is_discarded() {
    let folder = tempfile::tempdir().unwrap();
    let machine = this_machine(folder.path());
    // Above the largest process number of Linux and never given by Windows.
    for dead in [0, u32::MAX - 1] {
        write_lock(folder.path(), &machine, dead, seconds_ago(1));
        assert_eq!(
            acquire(folder.path(), "now", false).unwrap().took_over,
            None
        );
    }
    write_lock(folder.path(), &machine, std::process::id(), 1.0);
    assert!(
        refused(folder.path()).same_machine,
        "alive, even without a heartbeat"
    );
}

#[test]
fn old_and_unreadable_locks_still_block() {
    let folder = tempfile::tempdir().unwrap();
    let old = folder.path().join("kotsu.trava");
    fs::write(
        &old,
        r#"{"maquina": "NOTEBOOK", "pid": 1, "desde": "hoje"}"#,
    )
    .unwrap();
    let owner = refused(folder.path());
    assert_eq!((&*owner.machine, &*owner.since), ("NOTEBOOK", "hoje"));
    // Without a heartbeat, the date of the file counts.
    let past = SystemTime::now() - STALE_AFTER - Duration::from_secs(60);
    File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(past)
        .unwrap();
    drop(acquire(folder.path(), "now", false).unwrap());
    assert_eq!(names(folder.path()), [""; 0]);

    fs::write(folder.path().join(lock::NAME), "").unwrap();
    assert_eq!(refused(folder.path()).machine, "?");
}

#[test]
fn conflicts_leave_out_the_database_and_the_copies_kotsu_makes() {
    let folder = tempfile::tempdir().unwrap();
    for name in [
        "kotsu.sqlite",
        "kotsu.antes-v2.sqlite",
        "kotsu.before-v4.sqlite",
        "kotsu (1).sqlite",
        "Kotsu-DESKTOP-ABC123.sqlite",
        "other.sqlite",
        "theme.toml",
    ] {
        fs::write(folder.path().join(name), "").unwrap();
    }
    let found = conflicts(&folder.path().join("kotsu.sqlite"));
    let found: Vec<_> = found
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap())
        .collect();
    assert_eq!(found, ["Kotsu-DESKTOP-ABC123.sqlite", "kotsu (1).sqlite"]);
}

// --- folders ---------------------------------------------------------------------

fn computer(base: &Path) -> Folders {
    Folders {
        base: base.join("local"),
        fixed: None,
    }
}

#[test]
fn moving_copies_the_database_and_keeps_backups_on_this_computer() {
    let folder = tempfile::tempdir().unwrap();
    let mut here = computer(folder.path());
    let local = folder.path().join("local/kotsu");
    assert_eq!(
        (here.data(), here.backups()),
        (local.clone(), local.join("backups"))
    );
    let mut db = Database::open(&here.database()).unwrap();
    db.create_account("Nubank", "#f0f").unwrap();
    let before = db.state().unwrap();
    drop(db);

    let drive = folder.path().join("My Drive/Finanças 'x'");
    assert!(here.move_to(&drive).unwrap());
    assert_eq!(
        (here.data(), here.backups()),
        (drive.clone(), local.join("backups"))
    );
    assert_eq!(
        Database::open(&here.database()).unwrap().state().unwrap(),
        before
    );
    assert_eq!(names(&drive), ["kotsu.sqlite"]);
    assert!(local.join("kotsu.sqlite").exists());
    assert!(!here.move_to(&drive).unwrap(), "already there");

    let other = folder.path().join("other");
    here.fixed = Some(other.clone());
    assert_eq!(
        (here.data(), here.backups()),
        (other.clone(), other.join("backups"))
    );
    here.fixed = None;
    here.forget_saved().unwrap();
    here.forget_saved().unwrap();
    assert_eq!(here.data(), local);
    let refused = here.move_to(&drive).unwrap_err();
    assert!(matches!(refused, Error::TwoDatabases { .. }));
    assert_eq!(here.saved(), None);
}

#[test]
fn old_names_are_renamed_and_never_overwrite() {
    let folder = tempfile::tempdir().unwrap();
    let here = computer(folder.path());
    let old = folder.path().join("local/money-cli");
    let drive = folder.path().join("drive");
    fs::create_dir_all(old.join("backups")).unwrap();
    fs::create_dir_all(&drive).unwrap();
    let config = format!("pasta_dados = '{}'\n", drive.display());
    fs::write(old.join("local.toml"), config).unwrap();
    fs::write(old.join("backups/money.2026-11-01-103005.sqlite"), "").unwrap();
    for name in [
        "money.sqlite",
        "money.antes-v2.sqlite",
        "money (1).sqlite",
        "moneybag.sqlite",
    ] {
        fs::write(drive.join(name), "old").unwrap();
    }
    fs::write(drive.join("kotsu.sqlite"), "new").unwrap();

    assert_eq!(here.database(), drive.join("kotsu.sqlite"));
    assert_eq!(fs::read(here.database()).unwrap(), b"new");
    let expected = [
        "kotsu (1).sqlite",
        "kotsu.antes-v2.sqlite",
        "kotsu.sqlite",
        "money.sqlite",
        "moneybag.sqlite",
    ];
    assert_eq!(names(&drive), expected);
    assert!(!old.exists());
    assert_eq!(names(&here.backups()), ["kotsu.2026-11-01-103005.sqlite"]);
}

#[test]
fn an_unreadable_configuration_falls_back_to_the_default() {
    let folder = tempfile::tempdir().unwrap();
    let here = computer(folder.path());
    let local = folder.path().join("local/kotsu");
    fs::create_dir_all(&local).unwrap();
    for bad in ["not toml [[[", "data_folder = 3", "data_folder = ' '", ""] {
        fs::write(local.join("local.toml"), bad).unwrap();
        assert_eq!(here.data(), local);
    }
}
