//! The database file: creating, migrating with a copy, refusing and keeping data.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;

use kotsu_domain::entry::MonthTotals;
use kotsu_domain::filter::Filter;
use kotsu_domain::month::Month;
use kotsu_storage::migrations::{ALL, migrate, schema_version};
use kotsu_storage::{Database, Error};
use rusqlite::Connection;

/// A database left by an old version, with one entry of each kind in Portuguese names.
fn old_database(path: &Path, version: usize) {
    let mut connection = Connection::open(path).unwrap();
    migrate(&mut connection, None, &ALL[..version]).unwrap();
    connection
        .execute_batch(
            "INSERT INTO conta (nome, cor) VALUES ('Itaú', '#ff7a00');
             INSERT INTO categoria (nome) VALUES ('casa');
             INSERT INTO lancamento (data, descricao, valor, tipo, conta_id, categoria_id)
                 VALUES ('2026-11-05', 'aluguel', 100000, 'despesa', 1, 1);
             INSERT INTO lancamento (data, descricao, valor, tipo, conta_id, grupo_parcela,
                                     parcela_numero, parcela_total)
                 VALUES ('2026-11-08', 'salário', 350000, 'receita', 1, 'p1', 1, 2);",
        )
        .unwrap();
}

fn files(folder: &Path) -> Vec<String> {
    let name = |file: fs::DirEntry| file.file_name().into_string().unwrap();
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|f| name(f.unwrap()))
        .collect();
    names.sort();
    names
}

#[test]
fn a_new_database_creates_the_folder_and_makes_no_copy() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("data/kotsu.sqlite");
    for _ in 0..2 {
        let db = Database::open(&path).unwrap();
        assert_eq!(db.version().unwrap(), 4);
        assert_eq!(db.path(), Some(path.as_path()));
    }
    assert_eq!(files(path.parent().unwrap()), ["kotsu.sqlite"]);
}

#[test]
fn old_databases_migrate_with_a_copy_and_lose_nothing() {
    for version in 1..=3 {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("kotsu.sqlite");
        old_database(&path, version);
        let mut db = Database::open(&path).unwrap();
        let nov = Month::new(2026, 11).unwrap();
        let totals = db.month_totals(nov, Filter::default()).unwrap();
        assert_eq!(
            totals,
            MonthTotals {
                income: 350_000,
                expenses: 100_000,
                count: 2
            }
        );
        assert_eq!(db.accounts().unwrap()[0].name, "Itaú");
        let entries = db.month_entries(nov, Filter::default(), 9, 0).unwrap();
        assert_eq!(entries[0].entry.installment.as_ref().unwrap().total, 2);
        assert_eq!(db.state().unwrap().entries[0].uid.len(), 32);
        db.create_account("new", "#fff").unwrap();

        let copy = format!("kotsu.before-v{}.sqlite", version + 1);
        assert_eq!(files(folder.path()), [copy.as_str(), "kotsu.sqlite"]);
        let copy = Connection::open(folder.path().join(copy)).unwrap();
        assert_eq!(schema_version(&copy).unwrap(), version as i64);
        let count = "SELECT count(*) FROM lancamento";
        assert_eq!(
            copy.query_row(count, [], |row| row.get::<_, i64>(0))
                .unwrap(),
            2
        );
    }
}

#[test]
fn a_failing_migration_leaves_no_trace() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kotsu.sqlite");
    drop(Database::open(&path).unwrap());
    let mut connection = Connection::open(&path).unwrap();
    let broken = "ALTER TABLE account ADD extra TEXT; SELECT * FROM missing;";
    let all = [&ALL[..], &[broken]].concat();
    assert!(migrate(&mut connection, Some(&path), &all).is_err());
    assert_eq!(schema_version(&connection).unwrap(), 4);
    assert!(connection.prepare("SELECT extra FROM account").is_err());
}

#[test]
fn a_newer_database_is_refused_and_not_touched() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kotsu.sqlite");
    drop(Database::open(&path).unwrap());
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch("PRAGMA user_version = 999")
        .unwrap();
    drop(connection);
    let before = fs::read(&path).unwrap();
    let Err(error) = Database::open(&path) else {
        panic!("it opened")
    };
    assert!(matches!(
        error,
        Error::Newer {
            found: 999,
            known: 4
        }
    ));
    assert_eq!(
        error.to_string(),
        "database at version 999, but this Kotsu only knows up to 4"
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(files(folder.path()), ["kotsu.sqlite"]);
}

#[test]
fn a_file_that_is_not_a_database_is_refused_and_not_touched() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("kotsu.sqlite");
    fs::write(
        &path,
        "not a database, but long enough to look like a file with data",
    )
    .unwrap();
    let before = fs::read(&path).unwrap();
    assert!(Database::open(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}
