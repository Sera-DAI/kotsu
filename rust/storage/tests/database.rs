//! Entries, series and totals in a database in memory, with sample data.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use chrono::NaiveDate;
use kotsu_domain::Kind;
use kotsu_domain::entry::{Entry, Installment, MonthTotals, Scope, generate};
use kotsu_domain::filter::Filter;
use kotsu_domain::line;
use kotsu_domain::month::Month;
use kotsu_storage::Database;

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

fn month(year: i32, month: u32) -> Month {
    Month::new(year, month).unwrap()
}

fn expense(date: &str, description: &str, amount: i64, account_id: i64) -> Entry {
    Entry {
        date: day(date),
        description: description.into(),
        amount,
        kind: Kind::Expense,
        account_id,
        category_id: None,
        installment: None,
        recurrence_group: None,
    }
}

fn list(db: &Database, of: Month) -> Vec<Entry> {
    let page = db.month_entries(of, Filter::default(), 200, 0).unwrap();
    page.into_iter().map(|saved| saved.entry).collect()
}

/// An empty database with one account, and its id.
fn sample() -> (Database, i64) {
    let mut db = Database::in_memory().unwrap();
    let account = db.create_account(" Itaú ", "#ff7a00").unwrap();
    assert_eq!(account.name, "Itaú");
    (db, account.id)
}

/// The same with a monthly rent that starts on `date`.
fn with_series(date: &str) -> (Database, i64) {
    let (mut db, account) = sample();
    let category_id = Some(db.create_category("rent", true).unwrap().id);
    let recurrence_group = Some("g1".into());
    let rent = Entry {
        category_id,
        recurrence_group,
        ..expense(date, "rent", 150_000, account)
    };
    let id = db.insert(&[rent]).unwrap()[0];
    (db, id)
}

#[test]
fn names_are_found_in_any_case_and_cannot_repeat() {
    let (mut db, id) = sample();
    assert_eq!(db.account_by_name("ITAÚ").unwrap().unwrap().id, id);
    assert_eq!(db.account_by_name("itau").unwrap(), None);
    let home = db.create_category("home", false).unwrap();
    db.set_recurring(home.id, true).unwrap();
    assert!(db.category_by_name("HOME").unwrap().unwrap().recurring);
    assert!(db.create_category("Home", false).is_err());
    assert!(db.create_category("  ", false).is_err());
}

#[test]
fn a_purchase_in_installments_goes_in_whole_or_not_at_all() {
    let (mut db, account) = sample();
    let typed = line::parse("120 fridge @itaú 10x 31/01/2026", day("2026-01-01")).unwrap();
    let group = db.new_group().unwrap();
    let mut entries = generate(&typed, account, None, &group).unwrap();
    assert_eq!((entries.len(), entries[1].date), (10, day("2026-02-28")));

    entries[9].account_id = 999;
    assert!(db.insert(&entries).is_err());
    assert_eq!(list(&db, month(2026, 1)), []);

    entries[9].account_id = account;
    let ids = db.insert(&entries).unwrap();
    assert_eq!(list(&db, month(2026, 10)), entries[9..]);

    assert_eq!(
        db.rename(ids[2], " new fridge ", Scope::OnlyThis).unwrap(),
        1
    );
    assert_eq!(db.rename(ids[2], "freezer", Scope::All).unwrap(), 10);
    let new = Entry {
        amount: 1,
        ..expense("2030-01-01", "x", 1, account)
    };
    assert_eq!(db.edit(ids[0], &new, Scope::All).unwrap(), 10);
    let edited = db.entry(ids[1]).unwrap().unwrap().entry;
    assert_eq!(
        (edited.amount, edited.date),
        (1, day("2026-02-28")),
        "dates stay"
    );
    let second = Installment {
        group,
        number: 2,
        total: 10,
    };
    assert_eq!(edited.installment, Some(second));

    assert_eq!(db.delete(ids[0], Scope::OnlyThis).unwrap(), 1);
    assert_eq!(db.delete(ids[1], Scope::All).unwrap(), 9);
    assert_eq!(db.delete(ids[1], Scope::All).unwrap(), 0);
    assert_eq!(db.state().unwrap().tombstones.len(), 10);
}

#[test]
fn installments_past_the_calendar_are_refused() {
    let typed = line::parse("1 x 2x 31/12/9999", day("2026-01-01")).unwrap();
    let error = generate(&typed, 1, None, "g").unwrap_err();
    assert_eq!(error.to_string(), "the installments go past the year 9999");
}

#[test]
fn the_database_refuses_a_wrong_entry() {
    let (mut db, account) = sample();
    let good = expense("2026-11-08", "x", 100, account);
    let beyond = Installment {
        group: "g".into(),
        number: 3,
        total: 2,
    };
    for bad in [
        Entry {
            amount: 0,
            ..good.clone()
        },
        Entry {
            amount: -5,
            ..good.clone()
        },
        Entry {
            account_id: 999,
            ..good.clone()
        },
        Entry {
            category_id: Some(999),
            ..good.clone()
        },
        Entry {
            installment: Some(beyond),
            ..good.clone()
        },
    ] {
        assert!(db.insert(&[good.clone(), bad]).is_err());
        assert_eq!(list(&db, month(2026, 11)), []);
    }
}

#[test]
fn editing_a_single_entry_changes_everything() {
    let (mut db, account) = sample();
    let other = db.create_account("nubank", "#8a2be2").unwrap().id;
    let home = db.create_category("home", false).unwrap().id;
    let id = db
        .insert(&[expense("2026-11-08", "tea", 100, account)])
        .unwrap()[0];
    let new = Entry {
        kind: Kind::Income,
        category_id: Some(home),
        ..expense("2026-12-01", "market", 4500, other)
    };
    assert_eq!(db.edit(id, &new, Scope::All).unwrap(), 1);
    assert_eq!(db.entry(id).unwrap().unwrap().entry, new);
}

#[test]
fn totals_pages_and_filter() {
    let (mut db, itau) = sample();
    let nubank = db.create_account("nubank", "#8a2be2").unwrap().id;
    let home = db.create_category("home", false).unwrap().id;
    let category_id = Some(home);
    db.insert(&[
        Entry {
            kind: Kind::Income,
            ..expense("2026-11-05", "salary", 350_000, itau)
        },
        Entry {
            category_id,
            ..expense("2026-11-01", "sofa", 8_990, nubank)
        },
        expense("2026-11-30", "tea", 5_000, nubank),
        expense("2026-10-31", "october", 777, itau),
        expense("2026-12-01", "december", 777, itau),
    ])
    .unwrap();
    let nov = month(2026, 11);
    let all = db.month_totals(nov, Filter::default()).unwrap();
    assert_eq!(
        all,
        MonthTotals {
            income: 350_000,
            expenses: 13_990,
            count: 3
        }
    );
    assert_eq!(all.balance(), 336_010);
    let names: Vec<_> = list(&db, nov).into_iter().map(|e| e.description).collect();
    assert_eq!(names, ["tea", "salary", "sofa"]);
    let second = db.month_entries(nov, Filter::default(), 1, 1).unwrap();
    assert_eq!(second[0].entry.description, "salary");

    let account_id = Some(nubank);
    let by_account = Filter {
        account_id,
        ..Filter::default()
    };
    assert_eq!(db.month_totals(nov, by_account).unwrap().count, 2);
    let both = Filter {
        account_id,
        category_id,
    };
    let found = db.month_entries(nov, both, 200, 0).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].entry.description, "sofa");
    let split = db.totals_by_account(nov, Filter::default()).unwrap();
    assert_eq!(
        (split[&itau].income, split[&nubank].expenses),
        (350_000, 13_990)
    );
    assert_eq!(
        db.month_totals(month(2027, 1), both).unwrap(),
        MonthTotals::default()
    );
}

#[test]
fn a_series_only_moves_forward_and_a_deleted_month_stays_deleted() {
    let (mut db, id) = with_series("2026-10-31");
    assert_eq!(db.extend_series(month(2027, 1)).unwrap(), 3);
    assert_eq!(db.extend_series(month(2027, 1)).unwrap(), 0);
    assert_eq!(db.extend_series(month(2026, 12)).unwrap(), 0);
    assert_eq!(list(&db, month(2026, 11))[0].date, day("2026-11-30"));
    assert_eq!(list(&db, month(2026, 12))[0].date, day("2026-12-31"));

    let december = db
        .month_entries(month(2026, 12), Filter::default(), 1, 0)
        .unwrap()[0]
        .id;
    db.delete(december, Scope::OnlyThis).unwrap();
    assert_eq!(db.extend_series(month(2027, 3)).unwrap(), 2);
    assert_eq!(list(&db, month(2026, 12)), []);
    assert!(db.entry(id).unwrap().is_some());
}

#[test]
fn changing_the_upcoming_months_keeps_the_past() {
    let (mut db, _) = with_series("2026-11-04");
    db.extend_series(month(2027, 2)).unwrap();
    let id_of = |db: &Database, of| db.month_entries(of, Filter::default(), 1, 0).unwrap()[0].id;
    let december = id_of(&db, month(2026, 12));
    let account = db.accounts().unwrap()[0].id;
    let new = expense("2026-12-25", "new rent", 160_000, account);
    assert_eq!(db.edit(december, &new, Scope::Upcoming).unwrap(), 3);
    db.extend_series(month(2027, 3)).unwrap();
    assert_eq!(list(&db, month(2026, 11))[0].amount, 150_000);
    for of in [month(2026, 12), month(2027, 3)] {
        let found = &list(&db, of)[0];
        assert_eq!((found.amount, &*found.description), (160_000, "new rent"));
    }
    assert_eq!(
        list(&db, month(2026, 12))[0].date,
        day("2026-12-04"),
        "dates stay"
    );

    let january = id_of(&db, month(2027, 1));
    assert_eq!(db.delete(january, Scope::Upcoming).unwrap(), 3);
    assert_eq!(db.extend_series(month(2027, 6)).unwrap(), 0);
    assert_eq!(list(&db, month(2026, 12)).len(), 1);
    assert_eq!(list(&db, month(2027, 1)), []);
}

#[test]
fn an_entry_becomes_monthly_only_once() {
    let (mut db, account) = sample();
    let id = db
        .insert(&[expense("2026-11-05", "internet", 9_990, account)])
        .unwrap()[0];
    assert!(db.make_recurring(id).unwrap());
    assert!(!db.make_recurring(id).unwrap());
    assert!(!db.make_recurring(999).unwrap());
    assert_eq!(db.extend_series(month(2026, 12)).unwrap(), 1);
    // A generated month is left out of the check code until someone touches it.
    let code = db.check_code().unwrap();
    db.extend_series(month(2027, 5)).unwrap();
    assert_eq!(db.check_code().unwrap(), code);
}

#[test]
fn stamps_move_forward_even_with_the_clock_behind() {
    let (mut db, account) = sample();
    db.set_clock(|| 5);
    let stamp = |db: &Database| kotsu_domain::merge::highest_stamp(&db.state().unwrap()).to_owned();
    let before = stamp(&db);
    db.insert(&[expense("2026-11-05", "tea", 1, account)])
        .unwrap();
    assert!(stamp(&db) > before);
    assert!(stamp(&db).ends_with(&db.replica().unwrap()));
}

/// Criterion 11 (the limit of M2), without the screen.
#[test]
fn a_month_among_50_thousand_entries_is_fast() {
    let (mut db, account) = sample();
    let entry = |i: i64| {
        let of = month(2022, 1).plus((i % 60) as i32).unwrap();
        let date = of.date((i % 28) as u32 + 1).unwrap();
        Entry {
            date,
            ..expense("2026-01-01", "store", i + 1, account)
        }
    };
    db.insert(&(0..50_000).map(entry).collect::<Vec<_>>())
        .unwrap();
    for filter in [
        Filter::default(),
        Filter {
            account_id: Some(account),
            category_id: None,
        },
    ] {
        let start = Instant::now();
        let of = month(2024, 6);
        assert_eq!(db.month_entries(of, filter, 200, 0).unwrap().len(), 200);
        assert!(db.month_totals(of, filter).unwrap().count > 800);
        db.totals_by_account(of, filter).unwrap();
        assert!(
            start.elapsed() < Duration::from_millis(150),
            "{:?}",
            start.elapsed()
        );
    }
}

/// Two devices must generate the same record, and any edit or deletion must beat it.
#[test]
fn a_generated_month_is_the_same_on_any_device() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kotsu.sqlite");
    let mut db = Database::open(&path).unwrap();
    let account = db.create_account("itaú", "#fff").unwrap().id;
    let recurrence_group = Some("g1".into());
    let rent = Entry {
        recurrence_group,
        ..expense("2026-10-05", "rent", 1, account)
    };
    db.insert(&[rent]).unwrap();
    db.create_account("later stamp", "#fff").unwrap();
    db.extend_series(month(2026, 12)).unwrap();
    let state = db.state().unwrap();
    let (series, made) = (
        &state.recurrences[0],
        &state.entries[state.entries.len() - 1],
    );
    assert_eq!(made.uid, "g1-2026-12");
    assert!(made.generated);
    assert_eq!(made.movement.changed_at, series.movement.changed_at);

    // Touching it makes it the person's, with a new stamp.
    let id = db
        .month_entries(month(2026, 12), Filter::default(), 1, 0)
        .unwrap()[0]
        .id;
    db.rename(id, "new rent", Scope::OnlyThis).unwrap();
    let state = db.state().unwrap();
    let touched = &state.entries[state.entries.len() - 1];
    assert!(!touched.generated && touched.movement.changed_at > series.movement.changed_at);

    // A merge can bring a series generated less far: what exists or was deleted stays so.
    let november = db
        .month_entries(month(2026, 11), Filter::default(), 1, 0)
        .unwrap()[0]
        .id;
    db.delete(november, Scope::OnlyThis).unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute("UPDATE recurrence SET generated_until = '2026-10-01'", [])
        .unwrap();
    assert_eq!(db.extend_series(month(2027, 1)).unwrap(), 1);
    assert_eq!(list(&db, month(2026, 11)), []);
    assert_eq!(list(&db, month(2026, 12)).len(), 1);
}
