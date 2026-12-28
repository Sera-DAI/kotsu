//! Joining the data of two devices through the exchange file, with sample data.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{NaiveDate, NaiveDateTime};
use kotsu_domain::Kind;
use kotsu_domain::entry::{Entry, Installment, Scope};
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
    pc.set_clock(|| 1000);
    phone.set_clock(|| 1000);
    add(&mut pc, "old", "x");
    phone.import(&export(&pc, &folder)).unwrap();
    let raw = rusqlite::Connection::open(phone.path().unwrap()).unwrap();
    raw.execute(
        "UPDATE account SET name = 'y', changed_at = '0000000005000-0000-ffffffff'",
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
    for phone_first in [false, true] {
        changed_after_its_account_was_deleted(phone_first);
    }
}

fn changed_after_its_account_was_deleted(phone_first: bool) {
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

    if phone_first {
        phone.import(&export(&pc, &folder)).unwrap();
    }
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

/// What `file` holds, with every `from` changed into `to`.
fn altered(file: &Path, from: &str, to: &str) {
    let text = fs::read_to_string(file).unwrap();
    assert!(text.contains(from), "{from}");
    fs::write(file, text.replace(from, to)).unwrap();
}

/// A stamp at the end of the scale would leave no room for the next one: nothing else could be
/// saved here, and the other devices would refuse the files this one exports.
#[test]
fn a_stamp_too_far_in_the_future_is_refused_and_saving_still_works() {
    let folder = tempfile::tempdir().unwrap();
    let (mut pc, mut phone) = (device(&folder, "pc"), device(&folder, "phone"));
    pc.set_clock(|| 6000);
    phone.set_clock(|| 5000);
    add(&mut phone, "tea", "nubank");
    let file = export(&phone, &folder);
    altered(&file, "0000000005000-", "9999999999999-");
    assert!(pc.import(&file).is_err());
    for description in ["one", "two", "three"] {
        add(&mut pc, description, "nubank");
    }
    phone.import(&export(&pc, &folder)).unwrap();
}

/// Under the fixed limit, but the next change here would go over it, and then no device would
/// accept what this one exports.
#[test]
fn a_file_far_ahead_of_the_clock_is_refused_and_one_a_little_ahead_is_not() {
    let folder = tempfile::tempdir().unwrap();
    let (mut pc, mut phone) = (device(&folder, "pc"), device(&folder, "phone"));
    phone.set_clock(|| 5000);
    add(&mut phone, "tea", "nubank");
    let file = export(&phone, &folder);
    altered(&file, "0000000005000-0", "4102444799999-9");
    let before = pc.state().unwrap();
    assert!(pc.read_file(&file).is_err());
    assert!(pc.import(&file).is_err());
    assert_eq!(pc.state().unwrap(), before);

    // Eleven months ahead: accepted, and both sides keep understanding each other.
    pc.set_clock(|| 1_000);
    phone.set_clock(|| 28_000_000_000);
    add(&mut phone, "bread", "nubank");
    pc.import(&export(&phone, &folder)).unwrap();
    add(&mut pc, "milk", "nubank");
    phone.import(&export(&pc, &folder)).unwrap();
    pc.import(&export(&phone, &folder)).unwrap();
    assert_eq!(pc.check_code().unwrap(), phone.check_code().unwrap());
}

/// Two amounts that do not fit in a sum would stop the month, and the app, from opening.
#[test]
fn an_amount_too_large_to_add_up_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let (mut pc, mut phone) = (device(&folder, "pc"), device(&folder, "phone"));
    add(&mut phone, "tea", "nubank");
    add(&mut phone, "bread", "nubank");
    let file = export(&phone, &folder);
    altered(&file, "\"amount\":1000,", "\"amount\":9223372036854775807,");
    assert!(pc.import(&file).is_err());
    pc.month_totals(november(), Filter::default()).unwrap();
}

/// The whole content, and not only the list, reaches the other device: new rows and changed ones.
#[test]
fn categories_installments_and_series_arrive_whole() {
    let folder = tempfile::tempdir().unwrap();
    let (mut pc, mut phone) = (device(&folder, "pc"), device(&folder, "phone"));
    // Other local ids on the phone, so that a mixed-up reference shows.
    phone.create_account("other", "#111111").unwrap();
    phone.create_category("other", false).unwrap();

    let rent = add(&mut pc, "rent", "nubank");
    let monthly = pc.create_category("home", true).unwrap().id;
    let mut entry = pc.entry(rent).unwrap().unwrap().entry;
    entry.category_id = Some(monthly);
    pc.edit(rent, &entry, Scope::OnlyThis).unwrap();
    pc.make_recurring(rent).unwrap();
    pc.extend_series(Month::new(2027, 3).unwrap()).unwrap();

    let group = pc.new_group().unwrap();
    let parts: Vec<Entry> = (1..=3)
        .map(|number| Entry {
            description: "fridge".into(),
            date: NaiveDate::from_ymd_opt(2026, 9 + number, 8).unwrap(),
            installment: Some(Installment {
                group: group.clone(),
                number: number.into(),
                total: 3,
            }),
            recurrence_group: None,
            ..entry.clone()
        })
        .collect();
    pc.insert(&parts).unwrap();

    let month = |db: &Database, m: u32| {
        let month = Month::new(2027, m).unwrap();
        let page = db.month_entries(month, Filter::default(), 9, 0).unwrap();
        page.into_iter().next().unwrap()
    };
    pc.delete(month(&pc, 1).id, Scope::OnlyThis).unwrap();
    phone.import(&export(&pc, &folder)).unwrap();
    // Before the way back, which could bring a mistake here too and make both sides equal.
    let (here, there) = (pc.state().unwrap(), phone.state().unwrap());
    assert_eq!(there.entries, here.entries);
    assert_eq!(there.recurrences, here.recurrences);
    pc.import(&export(&phone, &folder)).unwrap();
    assert_eq!(phone.state().unwrap(), pc.state().unwrap());

    // Now over rows that already exist: the upcoming months, the account and the end of a series.
    let old = month(&pc, 2);
    let account_id = pc.create_account("itau", "#222222").unwrap().id;
    let new = Entry {
        amount: 2000,
        account_id,
        category_id: None,
        ..old.entry
    };
    pc.edit(old.id, &new, Scope::Upcoming).unwrap();
    phone.import(&export(&pc, &folder)).unwrap();
    assert_eq!(phone.state().unwrap(), pc.state().unwrap());
    assert_eq!(month(&phone, 3).entry.amount, 2000);

    // A single entry that was already there, with other values in every field.
    let page = pc
        .month_entries(november(), Filter::default(), 9, 0)
        .unwrap();
    let bought = page.iter().find(|x| x.entry.description == "fridge");
    let id = bought.unwrap().id;
    let corrected = Entry {
        date: NaiveDate::from_ymd_opt(2026, 11, 20).unwrap(),
        description: "sold fridge".into(),
        kind: Kind::Income,
        installment: None,
        ..bought.unwrap().entry.clone()
    };
    pc.edit(id, &corrected, Scope::OnlyThis).unwrap();
    phone.import(&export(&pc, &folder)).unwrap();
    assert_eq!(phone.state().unwrap(), pc.state().unwrap());

    pc.delete(month(&pc, 3).id, Scope::Upcoming).unwrap();
    phone.import(&export(&pc, &folder)).unwrap();
    assert_eq!(phone.state().unwrap(), pc.state().unwrap());
    assert!(phone.state().unwrap().recurrences[0].ended);
    assert_eq!(
        phone.extend_series(Month::new(2027, 9).unwrap()).unwrap(),
        0
    );
}

#[test]
fn an_entry_made_monthly_after_an_exchange_is_monthly_on_the_other_device_too() {
    let folder = tempfile::tempdir().unwrap();
    let (mut pc, mut phone) = (device(&folder, "pc"), device(&folder, "phone"));
    let id = add(&mut pc, "gym", "nubank");
    phone.import(&export(&pc, &folder)).unwrap();
    assert!(pc.make_recurring(id).unwrap());
    phone.import(&export(&pc, &folder)).unwrap();
    assert_eq!(phone.state().unwrap(), pc.state().unwrap());
    let until = Month::new(2027, 1).unwrap();
    assert_eq!(phone.extend_series(until).unwrap(), 2);
}
