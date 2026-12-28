//! The SQLite database: accounts, categories, entries and monthly series.
//!
//! Every write goes through `Database::write`: either everything is saved, or nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Datelike, NaiveDate};
use kotsu_domain::Kind;
use kotsu_domain::entry::{Entry, Installment, MonthTotals, Saved, Scope};
use kotsu_domain::filter::Filter;
use kotsu_domain::month::{Month, month_uid, months_to_generate};
use kotsu_domain::stamp::stamp;
use kotsu_domain::text::{name_key, strip};
use rusqlite::types::Type;
use rusqlite::{
    Connection, OptionalExtension, Row, Transaction, TransactionBehavior, named_params, params,
};

use crate::migrations::{self, migrate, schema_version};
use crate::{Error, Result};

/// Colored tag: does not carry a balance across months.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: i64,
    pub name: String,
    pub color: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Category {
    pub id: i64,
    pub name: String,
    /// Entries in it repeat every month.
    pub recurring: bool,
}

/// A description already used, with the category and account it had the last time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Used {
    pub description: String,
    pub category_id: Option<i64>,
    pub account_id: i64,
}

pub struct Database {
    pub(crate) connection: Connection,
    path: Option<PathBuf>,
    backups: Option<PathBuf>,
    now_ms: Box<dyn Fn() -> u64 + Send>,
}

fn wall_clock() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_millis() as u64
}

impl Database {
    /// Opens the database, creating the folder and the file or migrating it as needed.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        Self::prepare(Connection::open(path)?, Some(path))
    }

    /// A database that lives only in memory, for tests.
    pub fn in_memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?, None)
    }

    fn prepare(mut connection: Connection, path: Option<&Path>) -> Result<Self> {
        connection.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = FULL;")?;
        migrate(&mut connection, path, &migrations::ALL)?;
        Ok(Self {
            connection,
            path: path.map(Path::to_owned),
            backups: path.map(|path| path.with_file_name("backups")),
            now_ms: Box::new(wall_clock),
        })
    }

    /// Swaps the clock of the stamps (milliseconds since 1970), for tests.
    pub fn set_clock(&mut self, now_ms: impl Fn() -> u64 + Send + 'static) {
        self.now_ms = Box::new(now_ms);
    }

    pub(crate) fn now_ms(&self) -> u64 {
        (self.now_ms)()
    }

    /// `None` for a database in memory.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// Where the copies go. The default is `backups/` next to the database.
    pub fn set_backups_folder(&mut self, folder: PathBuf) {
        self.backups = Some(folder);
    }

    /// The database file and its folder of copies; `None` for a database in memory.
    pub(crate) fn files(&self) -> Option<(&Path, &Path)> {
        Some((self.path.as_deref()?, self.backups.as_deref()?))
    }

    pub fn version(&self) -> Result<i64> {
        schema_version(&self.connection)
    }

    /// Identifier of this database across devices; breaks ties between stamps.
    pub fn replica(&self) -> Result<String> {
        meta(&self.connection, "replica")
    }

    /// Runs `change` in a transaction, with a new stamp for everything it touches.
    fn write<T>(&mut self, change: impl FnOnce(&Transaction, &str) -> Result<T>) -> Result<T> {
        let now = self.now_ms();
        let t = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let new = stamp(now, &meta(&t, "clock")?, &meta(&t, "replica")?)
            .ok_or_else(|| Error::Damaged("the clock is not a stamp".into()))?;
        t.execute("UPDATE meta SET value = ? WHERE key = 'clock'", [&new])?;
        let result = change(&t, &new)?;
        t.commit()?;
        Ok(result)
    }

    // --- accounts and categories -------------------------------------------------

    pub fn create_account(&mut self, name: &str, color: &str) -> Result<Account> {
        let name = strip(name).to_owned();
        self.write(|t, now| {
            t.execute(
                "INSERT INTO account (name, color, uid, changed_at)
                 VALUES (?, ?, lower(hex(randomblob(16))), ?)",
                params![name, color, now],
            )?;
            let (id, color) = (t.last_insert_rowid(), color.to_owned());
            Ok(Account { id, name, color })
        })
    }

    pub fn accounts(&self) -> Result<Vec<Account>> {
        let mut query = self
            .connection
            .prepare_cached("SELECT id, name, color FROM account ORDER BY name")?;
        let rows = query.query_map([], |row| {
            Ok(Account {
                id: row.get(0)?,
                name: row.get(1)?,
                color: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn create_category(&mut self, name: &str, recurring: bool) -> Result<Category> {
        let name = strip(name).to_owned();
        self.write(|t, now| {
            t.execute(
                "INSERT INTO category (name, recurring, uid, changed_at)
                 VALUES (?, ?, lower(hex(randomblob(16))), ?)",
                params![name, recurring, now],
            )?;
            let id = t.last_insert_rowid();
            Ok(Category {
                id,
                name,
                recurring,
            })
        })
    }

    pub fn categories(&self) -> Result<Vec<Category>> {
        let mut query = self
            .connection
            .prepare_cached("SELECT id, name, recurring FROM category ORDER BY name")?;
        let rows = query.query_map([], |row| {
            Ok(Category {
                id: row.get(0)?,
                name: row.get(1)?,
                recurring: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Marks or unmarks the category. Series already running do not change.
    pub fn set_recurring(&mut self, category_id: i64, recurring: bool) -> Result<()> {
        self.write(|t, now| {
            t.execute(
                "UPDATE category SET recurring = ?, changed_at = ? WHERE id = ?",
                params![recurring, now, category_id],
            )?;
            Ok(())
        })
    }

    /// Case-insensitive lookup, accented letters included (Itaú = ITAÚ).
    pub fn account_by_name(&self, name: &str) -> Result<Option<Account>> {
        let key = name_key(name);
        let mut all = self.accounts()?.into_iter();
        Ok(all.find(|account| name_key(&account.name) == key))
    }

    pub fn category_by_name(&self, name: &str) -> Result<Option<Category>> {
        let key = name_key(name);
        let mut all = self.categories()?.into_iter();
        Ok(all.find(|category| name_key(&category.name) == key))
    }

    // --- entries -------------------------------------------------------------------

    /// Identifier for a new purchase in installments or a new monthly series.
    pub fn new_group(&self) -> Result<String> {
        Ok(new_group(&self.connection)?)
    }

    /// Inserts several entries (e.g. all installments), all or none. Returns their ids.
    pub fn insert(&mut self, entries: &[Entry]) -> Result<Vec<i64>> {
        self.write(|t, now| {
            let mut ids = Vec::with_capacity(entries.len());
            for entry in entries {
                if let Some(group) = &entry.recurrence_group {
                    insert_series(t, group, entry, now)?;
                }
                insert_entry(t, entry, now, None)?;
                ids.push(t.last_insert_rowid());
            }
            Ok(ids)
        })
    }

    pub fn entry(&self, id: i64) -> Result<Option<Saved>> {
        let sql = format!("SELECT {ENTRY_COLUMNS} FROM entry WHERE id = ?");
        let mut query = self.connection.prepare_cached(&sql)?;
        Ok(query.query_row([id], read_entry).optional()?)
    }

    /// Makes the entry the start of a monthly series. False if it is an installment or
    /// already monthly.
    pub fn make_recurring(&mut self, id: i64) -> Result<bool> {
        let Some(Saved { entry, .. }) = self.entry(id)? else {
            return Ok(false);
        };
        if entry.installment.is_some() || entry.recurrence_group.is_some() {
            return Ok(false);
        }
        self.write(|t, now| {
            let group = new_group(t)?;
            insert_series(t, &group, &entry, now)?;
            t.execute(
                "UPDATE entry SET recurrence_group = ?, changed_at = ? WHERE id = ?",
                params![group, now, id],
            )?;
            Ok(true)
        })
    }

    /// Generates the missing months of the active series, up to `until`. Returns how
    /// many.
    ///
    /// Only moves forward: a month deleted with "only this one" never comes back, and an
    /// ended series generates nothing. The generated month has a fixed `uid` (series + month)
    /// and the series template's stamp, so two devices generate the same record and any edit
    /// or deletion wins. That is why there is no new stamp here.
    pub fn extend_series(&mut self, until: Month) -> Result<usize> {
        let limit = first_day(until);
        let pending = "FROM recurrence WHERE ended = 0 AND generated_until < ?";
        // Runs at every month change: most of the time there is nothing to write.
        let any = self
            .connection
            .prepare_cached(&format!("SELECT 1 {pending}"))?
            .exists([&limit])?;
        if !any {
            return Ok(0);
        }
        let t = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut created = 0;
        {
            let mut query = t.prepare(&format!(
                "SELECT generated_until, description, amount, kind, account_id, category_id,
                 NULL, NULL, NULL, group_id, day, changed_at {pending}"
            ))?;
            let read = |row: &Row| {
                let (day, changed_at) = (row.get::<_, u32>(10)?, row.get::<_, String>(11)?);
                Ok((read_content(row, 0)?, day, changed_at))
            };
            let series: Vec<_> = query.query_map([&limit], read)?.collect();
            for item in series {
                let (template, day, changed_at) = item?;
                let group = template.recurrence_group.clone().unwrap_or_default();
                let from = Month::of(template.date).ok_or_else(|| bad_date(&template.date))?;
                for month in months_to_generate(from, until) {
                    let uid = month_uid(&group, month);
                    // Already came from another device, or was deleted there.
                    let known = t
                        .prepare_cached(
                            "SELECT 1 FROM entry WHERE uid = ?1
                             UNION ALL SELECT 1 FROM tombstone WHERE uid = ?1",
                        )?
                        .exists([&uid])?;
                    if known {
                        continue;
                    }
                    let date = month.date(day).ok_or_else(|| bad_date(&day))?;
                    let entry = Entry {
                        date,
                        ..template.clone()
                    };
                    insert_entry(&t, &entry, &changed_at, Some(&uid))?;
                    created += 1;
                }
                t.execute(
                    "UPDATE recurrence SET generated_until = ? WHERE group_id = ?",
                    [&limit, &group],
                )?;
            }
        }
        t.commit()?;
        Ok(created)
    }

    /// Deletes the entry, or everything `scope` reaches. Returns how many were removed.
    ///
    /// Each one leaves a tombstone, so it does not come back on merge. `Upcoming` also
    /// ends the series; past months stay.
    pub fn delete(&mut self, id: i64, scope: Scope) -> Result<usize> {
        let target = self.target(id, scope)?;
        self.write(|t, now| {
            if let Target::Upcoming(group, _) = &target {
                t.execute(
                    "UPDATE recurrence SET ended = 1, changed_at = ? WHERE group_id = ?",
                    [now, group],
                )?;
            }
            let ids = target.ids(t)?;
            for id in &ids {
                t.execute(
                    "INSERT OR REPLACE INTO tombstone (uid, deleted_at)
                     SELECT uid, ? FROM entry WHERE id = ?",
                    params![now, id],
                )?;
                t.execute("DELETE FROM entry WHERE id = ?", [id])?;
            }
            Ok(ids.len())
        })
    }

    /// Changes only the description. Returns how many entries changed.
    pub fn rename(&mut self, id: i64, description: &str, scope: Scope) -> Result<usize> {
        let target = self.target(id, scope)?;
        let description = strip(description);
        self.write(|t, now| {
            if let Target::Upcoming(group, _) = &target {
                t.execute(
                    "UPDATE recurrence SET description = ?, changed_at = ? WHERE group_id = ?",
                    [description, now, group],
                )?;
            }
            let ids = target.ids(t)?;
            for id in &ids {
                t.execute(
                    "UPDATE entry SET description = ?, changed_at = ?, generated = 0
                     WHERE id = ?",
                    params![description, now, id],
                )?;
            }
            Ok(ids.len())
        })
    }

    /// Changes amount, kind, description, account and category.
    ///
    /// The date only changes when the target is a single entry; `Upcoming` also changes the
    /// template of the series. Installment number and group never change. Returns how
    /// many entries changed.
    pub fn edit(&mut self, id: i64, new: &Entry, scope: Scope) -> Result<usize> {
        const FIELDS: &str = "description = :description, amount = :amount, kind = :kind,
             account_id = :account, category_id = :category, changed_at = :now";
        let target = self.target(id, scope)?;
        let description = strip(&new.description);
        let date = matches!(target, Target::One(_)).then(|| new.date.to_string());
        self.write(|t, now| {
            if let Target::Upcoming(group, _) = &target {
                t.execute(
                    &format!("UPDATE recurrence SET {FIELDS} WHERE group_id = :group"),
                    named_params! {
                        ":description": description, ":amount": new.amount,
                        ":kind": new.kind.as_str(), ":account": new.account_id,
                        ":category": new.category_id, ":now": now, ":group": group,
                    },
                )?;
            }
            let ids = target.ids(t)?;
            for id in &ids {
                t.execute(
                    &format!(
                        "UPDATE entry SET {FIELDS}, generated = 0, date = coalesce(:date, date)
                         WHERE id = :id"
                    ),
                    named_params! {
                        ":description": description, ":amount": new.amount,
                        ":kind": new.kind.as_str(), ":account": new.account_id,
                        ":category": new.category_id, ":now": now, ":date": date, ":id": id,
                    },
                )?;
            }
            Ok(ids.len())
        })
    }

    /// A scope that does not fit the entry falls back to only that one.
    fn target(&self, id: i64, scope: Scope) -> Result<Target> {
        let Some(Saved { entry, .. }) = self.entry(id)? else {
            return Ok(Target::One(id));
        };
        Ok(match (scope, entry.installment, entry.recurrence_group) {
            (Scope::All, Some(installment), _) => Target::Purchase(installment.group),
            (Scope::Upcoming, _, Some(group)) => Target::Upcoming(group, entry.date),
            _ => Target::One(id),
        })
    }

    /// Every description used so far, the most recent first, for the suggestions.
    pub fn used_before(&self) -> Result<Vec<Used>> {
        // With max(), SQLite takes the other columns from the row that has it.
        let mut query = self.connection.prepare_cached(
            "SELECT description, category_id, account_id, max(date) AS last FROM entry
             WHERE description <> '' GROUP BY description ORDER BY last DESC, id DESC",
        )?;
        let rows = query.query_map([], |row| {
            Ok(Used {
                description: row.get(0)?,
                category_id: row.get(1)?,
                account_id: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // --- the month -------------------------------------------------------------------

    /// One page of the month, most recent first. `offset` is how many to skip.
    pub fn month_entries(
        &self,
        month: Month,
        filter: Filter,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Saved>> {
        let (first, last) = days(month);
        let mut query = self.connection.prepare_cached(&format!(
            "SELECT {ENTRY_COLUMNS} FROM entry WHERE {}
             ORDER BY date DESC, id DESC LIMIT ?5 OFFSET ?6",
            month_where(filter)
        ))?;
        let rows = query.query_map(
            params![
                first,
                last,
                filter.account_id,
                filter.category_id,
                limit,
                offset
            ],
            read_entry,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn month_totals(&self, month: Month, filter: Filter) -> Result<MonthTotals> {
        let accounts = self.totals_by_account(month, filter)?;
        let add = |sum: MonthTotals, one: MonthTotals| MonthTotals {
            income: sum.income + one.income,
            expenses: sum.expenses + one.expenses,
            count: sum.count + one.count,
        };
        Ok(accounts.into_values().fold(MonthTotals::default(), add))
    }

    /// Totals of each account that had an entry in the month, by account id.
    pub fn totals_by_account(
        &self,
        month: Month,
        filter: Filter,
    ) -> Result<BTreeMap<i64, MonthTotals>> {
        let (first, last) = days(month);
        let mut query = self.connection.prepare_cached(&format!(
            "SELECT account_id,
             coalesce(sum(CASE WHEN kind = 'income' THEN amount END), 0),
             coalesce(sum(CASE WHEN kind = 'expense' THEN amount END), 0),
             count(*)
             FROM entry WHERE {} GROUP BY account_id",
            month_where(filter)
        ))?;
        let rows = query.query_map(
            params![first, last, filter.account_id, filter.category_id],
            |row| {
                let totals = MonthTotals {
                    income: row.get(1)?,
                    expenses: row.get(2)?,
                    count: row.get(3)?,
                };
                Ok((row.get(0)?, totals))
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// The entries a change applies to.
enum Target {
    One(i64),
    Purchase(String),
    /// The series, from this date on.
    Upcoming(String, NaiveDate),
}

impl Target {
    fn ids(&self, t: &Transaction) -> Result<Vec<i64>> {
        let (filter, params): (&str, Vec<String>) = match self {
            Target::One(id) => ("id = CAST(? AS INTEGER)", vec![id.to_string()]),
            Target::Purchase(group) => ("installment_group = ?", vec![group.clone()]),
            Target::Upcoming(group, date) => (
                "recurrence_group = ? AND date >= ?",
                vec![group.clone(), date.to_string()],
            ),
        };
        let mut query = t.prepare(&format!("SELECT id FROM entry WHERE {filter}"))?;
        let rows = query.query_map(rusqlite::params_from_iter(params), |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

const ENTRY_COLUMNS: &str = "date, description, amount, kind, account_id, category_id,
     installment_group, installment_number, installment_total, recurrence_group, id";

/// The month's date range (uses the index) plus the filter. Parameters 1 to 4.
fn month_where(filter: Filter) -> String {
    let account = filter
        .account_id
        .map_or("?3 IS NULL", |_| "account_id = ?3");
    let category = filter
        .category_id
        .map_or("?4 IS NULL", |_| "category_id = ?4");
    format!("date >= ?1 AND date <= ?2 AND {account} AND {category}")
}

/// First and last possible day. Dates are compared as text, so a 31 that the month lacks is
/// still a right limit.
fn days(month: Month) -> (String, String) {
    let text = |day| format!("{:04}-{:02}-{day}", month.year(), month.month());
    (text("01"), text("31"))
}

fn first_day(month: Month) -> String {
    days(month).0
}

fn bad_date(what: &impl ToString) -> Error {
    Error::Damaged(format!("impossible date: {}", what.to_string()))
}

fn meta(connection: &Connection, key: &str) -> Result<String> {
    let mut query = connection.prepare_cached("SELECT value FROM meta WHERE key = ?")?;
    let value = query.query_row([key], |row| row.get(0)).optional()?;
    value.ok_or_else(|| Error::Damaged(format!("missing {key}")))
}

fn new_group(connection: &Connection) -> rusqlite::Result<String> {
    connection.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))
}

pub(crate) fn read_date(row: &Row, column: usize) -> rusqlite::Result<NaiveDate> {
    let text: String = row.get(column)?;
    text.parse().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
    })
}

pub(crate) fn read_kind(row: &Row, column: usize) -> rusqlite::Result<Kind> {
    let text: String = row.get(column)?;
    Kind::parse(&text).ok_or(rusqlite::Error::InvalidColumnType(column, text, Type::Text))
}

/// The columns of an installment, all empty when it is not one.
pub(crate) fn read_installment(row: &Row, column: usize) -> rusqlite::Result<Option<Installment>> {
    let Some(group) = row.get(column)? else {
        return Ok(None);
    };
    Ok(Some(Installment {
        group,
        number: row.get(column + 1)?,
        total: row.get(column + 2)?,
    }))
}

/// Ten columns in the order of `ENTRY_COLUMNS`, from `first` on.
fn read_content(row: &Row, first: usize) -> rusqlite::Result<Entry> {
    Ok(Entry {
        date: read_date(row, first)?,
        description: row.get(first + 1)?,
        amount: row.get(first + 2)?,
        kind: read_kind(row, first + 3)?,
        account_id: row.get(first + 4)?,
        category_id: row.get(first + 5)?,
        installment: read_installment(row, first + 6)?,
        recurrence_group: row.get(first + 9)?,
    })
}

fn read_entry(row: &Row) -> rusqlite::Result<Saved> {
    Ok(Saved {
        id: row.get(10)?,
        entry: read_content(row, 0)?,
    })
}

fn insert_series(t: &Transaction, group: &str, entry: &Entry, now: &str) -> Result<()> {
    let month = Month::of(entry.date).ok_or_else(|| bad_date(&entry.date))?;
    t.execute(
        "INSERT INTO recurrence (group_id, day, description, amount, kind, account_id,
         category_id, generated_until, changed_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        params![
            group,
            entry.date.day(),
            entry.description,
            entry.amount,
            entry.kind.as_str(),
            entry.account_id,
            entry.category_id,
            first_day(month),
            now,
        ],
    )?;
    Ok(())
}

/// `generated`: the fixed `uid` of a month created by a series; otherwise a new one.
fn insert_entry(
    t: &Transaction,
    entry: &Entry,
    changed_at: &str,
    generated: Option<&str>,
) -> Result<()> {
    let installment = entry.installment.as_ref();
    t.prepare_cached(
        "INSERT INTO entry (date, description, amount, kind, account_id, category_id,
         installment_group, installment_number, installment_total, recurrence_group,
         changed_at, uid, generated)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11,
                 coalesce(?12, lower(hex(randomblob(16)))), ?12 IS NOT NULL)",
    )?
    .execute(params![
        entry.date.to_string(),
        entry.description,
        entry.amount,
        entry.kind.as_str(),
        entry.account_id,
        entry.category_id,
        installment.map(|i| &i.group),
        installment.map(|i| i.number),
        installment.map(|i| i.total),
        entry.recurrence_group,
        changed_at,
        generated,
    ])?;
    Ok(())
}
