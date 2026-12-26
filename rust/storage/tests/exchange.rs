//! Joining the data of two devices through the exchange file, with sample data.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{NaiveDate, NaiveDateTime};
use kotsu_domain::Kind;
use kotsu_domain::entry::{Entry, Scope};
use kotsu_domain::filter::Filter;
use kotsu_domain::month::Month;
use kotsu_storage::Database;
use tempfile::TempDir;

fn now() -> NaiveDateTime {
    "2026-11-10T09:30:05".parse().unwrap()
}

fn november() -> Month {
    Month::new(2026, 11).unwrap()
}

fn device(folder: &TempDir, name: &str) -> Database {
    Database::open(&folder.path().join(name).join("kotsu.sqlite")).unwrap()
}

fn add(db: &mut Database, description: &str, account: &str) -> i64 {
    let account_id = match db.account_by_name(account).unwrap() {
        Some(account) => account.id,
        None => db.create_account(account, "#8a2be2").unwrap().id,
    };
    let entry = Entry {
        date: NaiveDate::from_ymd_opt(2026, 11, 8).unwrap(),
        description: description.into(),
        amount: 1000,
        kind: Kind::Expense,
        account_id,
        category_id: None,
        installment: None,
        recurrence_group: None,
    };
    db.insert(&[entry]).unwrap()[0]
}

/// The file `from` exports, in the folder of the test.
fn export(from: &Database, folder: &TempDir) -> PathBuf {
    let file = folder.path().join("out/exchange.json");
    let code = from.export(&file, now()).unwrap();
    assert_eq!(code, from.check_code().unwrap());
    file
}

/// Description and account name of each entry of the month.
fn list(db: &Database) -> Vec<(String, String)> {
    let accounts = db.accounts().unwrap();
    let page = db
        .month_entries(november(), Filter::default(), 200, 0)
        .unwrap();
    let account = |id| accounts.iter().find(|a| a.id == id).unwrap().name.clone();
    let one = |entry: Entry| (entry.description, account(entry.account_id));
    let mut all: Vec<_> = page.into_iter().map(|saved| one(saved.entry)).collect();
    all.sort();
    all
}

fn names(folder: &Path) -> Vec<String> {
    let files = fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = files
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn both_sides_come_together_and_a_second_import_changes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let (mut pc, mut phone) = (device(&folder, "pc"), device(&folder, "phone"));
    add(&mut pc, "tea", "Itaú");
    let gone = add(&mut pc, "mistake", "Itaú");
    // The same account, created on both sides: entries must end up in a single one.
    add(&mut phone, "bread", "ITAÚ");
    phone.import(&export(&pc, &folder)).unwrap();
    pc.delete(gone, Scope::OnlyThis).unwrap();
    pc.import(&export(&phone, &folder)).unwrap();
    phone.import(&export(&pc, &folder)).unwrap();

    assert_eq!(list(&pc), list(&phone));
    let found: Vec<_> = list(&pc)
        .into_iter()
        .map(|(description, _)| description)
        .collect();
    assert_eq!(found, ["bread", "tea"]);
    assert_eq!(pc.accounts().unwrap().len(), 1);
    assert_eq!(pc.check_code().unwrap(), phone.check_code().unwrap());

    let before = pc.state().unwrap();
    let again = pc.import(&export(&phone, &folder)).unwrap();
    assert_eq!(again, Default::default());
    assert_eq!(pc.state().unwrap(), before);
}

#[test]
fn a_change_after_importing_beats_what_came_in() {
    let folder = tempfile::tempdir().unwrap();
    let (mut pc, mut phone) = (device(&folder, "pc"), device(&folder, "phone"));
    pc.set_clock(|| 1);
    phone.set_clock(|| 1_000_000_000);
    add(&mut phone, "tea", "nubank");
    pc.import(&export(&phone, &folder)).unwrap();
    let id = pc
        .month_entries(november(), Filter::default(), 1, 0)
        .unwrap()[0]
        .id;
    pc.rename(id, "coffee", Scope::OnlyThis).unwrap();
    phone.import(&export(&pc, &folder)).unwrap();
    assert_eq!(list(&phone)[0].0, "coffee");
}

/// Kotsu does not rename accounts yet. Python would join the two into one here.
#[test]
fn a_renamed_account_is_not_mistaken_for_a_new_one_with_its_old_name() {
    let folder = tempfile::tempdir().unwrap();
    let (mut pc, mut phone) = (device(&folder, "pc"), device(&folder, "phone"));
    add(&mut pc, "old", "x");
    phone.import(&export(&pc, &folder)).unwrap();
    let raw = rusqlite::Connection::open(phone.path().unwrap()).unwrap();
    raw.execute(
        "UPDATE account SET name = 'y', changed_at = '9' || substr(changed_at, 2)",
        [],
    )
    .unwrap();
    add(&mut phone, "new", "x");
    pc.import(&export(&phone, &folder)).unwrap();
    let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    assert_eq!(list(&pc), [pair("new", "x"), pair("old", "y")]);
    assert_eq!(pc.check_code().unwrap(), phone.check_code().unwrap());
}

#[test]
fn an_import_keeps_one_copy_first_and_a_bad_file_changes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let (mut pc, mut phone) = (device(&folder, "pc"), device(&folder, "phone"));
    let backups = folder.path().join("elsewhere");
    pc.set_backups_folder(backups.clone());
    add(&mut pc, "tea", "nubank");
    add(&mut phone, "bread", "nubank");
    let before = pc.state().unwrap();

    let file = export(&phone, &folder);
    let good = fs::read_to_string(&file).unwrap();
    for bad in [
        "",
        "[]",
        "{}",
        &good[..good.len() / 2],
        &good.replace("1000", "-1000"),
    ] {
        fs::write(&file, bad).unwrap();
        assert!(pc.import(&file).is_err(), "{bad}");
    }
    assert!(pc.import(&folder.path().join("missing.json")).is_err());
    assert_eq!(pc.state().unwrap(), before);
    assert!(!backups.exists());

    fs::write(&file, good).unwrap();
    pc.import(&file).unwrap();
    pc.import(&file).unwrap();
    assert_eq!(names(&backups), ["kotsu.before-import.sqlite"]);
    let copy = Database::open(&backups.join("kotsu.before-import.sqlite")).unwrap();
    assert_eq!(copy.state().unwrap(), before);
}

#[test]
fn the_exported_file_says_where_it_came_from_and_leaves_nothing_behind() {
    let folder = tempfile::tempdir().unwrap();
    let mut pc = device(&folder, "pc");
    add(&mut pc, "pão", "Itaú");
    export(&pc, &folder);
    let file = export(&pc, &folder);
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("pão"));
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["app"], "kotsu");
    assert_eq!(json["exported_at"], "2026-11-10T09:30:05");
    assert_eq!(json["replica"], pc.replica().unwrap());
    assert_eq!(names(file.parent().unwrap()), ["exchange.json"]);
}

/// One device deletes an account while another changes a month of a series in it.
#[test]
fn a_month_changed_after_its_account_was_deleted_stays_as_a_single_entry() {
    let folder = tempfile::tempdir().unwrap();
    let (mut pc, mut phone) = (device(&folder, "pc"), device(&folder, "phone"));
    pc.set_clock(|| 1000);
    phone.set_clock(|| 5000);
    let id = add(&mut pc, "rent", "nubank");
    pc.make_recurring(id).unwrap();
    pc.extend_series(Month::new(2027, 1).unwrap()).unwrap();
    phone.import(&export(&pc, &folder)).unwrap();
    // What the Android app does to delete an account.
    let raw = rusqlite::Connection::open(phone.path().unwrap()).unwrap();
    raw.execute_batch(
        "UPDATE meta SET value = '0000000005000-0000-ffffffff' WHERE key = 'clock';
         INSERT INTO tombstone SELECT uid, (SELECT value FROM meta WHERE key = 'clock') FROM entry;
         INSERT INTO tombstone SELECT uid, (SELECT value FROM meta WHERE key = 'clock') FROM account;
         DELETE FROM entry; DELETE FROM recurrence; DELETE FROM account;",
    )
    .unwrap();
    pc.set_clock(|| 9000);
    pc.rename(id, "last rent", Scope::OnlyThis).unwrap();

    pc.import(&export(&phone, &folder)).unwrap();
    phone.import(&export(&pc, &folder)).unwrap();
    for db in [&mut pc, &mut phone] {
        assert_eq!(list(db), [("last rent".to_owned(), "nubank".to_owned())]);
        assert_eq!(db.extend_series(Month::new(2027, 6).unwrap()).unwrap(), 0);
        let state = db.state().unwrap();
        assert_eq!((state.entries.len(), state.recurrences.len()), (1, 0));
    }
    assert_eq!(pc.check_code().unwrap(), phone.check_code().unwrap());
}
