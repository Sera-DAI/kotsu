//! The whole content of the database as the exchange between devices sees it.

use kotsu_domain::merge;
use kotsu_domain::state::{Account, Category, Entry, Movement, Series, State, Tombstone};
use rusqlite::Row;

use crate::database::{Database, read_date, read_installment, read_kind};
use crate::{Error, Result};

impl Database {
    /// Check code of this database's data: the same on every device with the same data.
    pub fn check_code(&self) -> Result<String> {
        Ok(merge::check_code(&self.state()?))
    }

    /// Everything in the database, with `uid` instead of local ids, each section in order.
    pub fn state(&self) -> Result<State> {
        Ok(State {
            accounts: self.all(
                "SELECT uid, name, color, changed_at FROM account ORDER BY uid",
                |row| {
                    Ok(Account {
                        uid: row.get(0)?,
                        name: row.get(1)?,
                        color: row.get(2)?,
                        changed_at: row.get(3)?,
                    })
                },
            )?,
            categories: self.all(
                "SELECT uid, name, recurring, changed_at FROM category ORDER BY uid",
                |row| {
                    Ok(Category {
                        uid: row.get(0)?,
                        name: row.get(1)?,
                        recurring: row.get(2)?,
                        changed_at: row.get(3)?,
                    })
                },
            )?,
            recurrences: self.all(
                "SELECT x.description, x.amount, x.kind, account.uid, category.uid, x.changed_at,
                 x.group_id, x.day, x.generated_until, x.ended FROM recurrence x
                 JOIN account ON account.id = x.account_id
                 LEFT JOIN category ON category.id = x.category_id ORDER BY x.group_id",
                |row| {
                    Ok(Series {
                        movement: movement(row)?,
                        group: row.get(6)?,
                        day: row.get(7)?,
                        generated_until: read_date(row, 8)?,
                        ended: row.get(9)?,
                    })
                },
            )?,
            entries: self.all(
                "SELECT x.description, x.amount, x.kind, account.uid, category.uid, x.changed_at,
                 x.uid, x.date, x.recurrence_group, x.generated, x.installment_group,
                 x.installment_number, x.installment_total FROM entry x
                 JOIN account ON account.id = x.account_id
                 LEFT JOIN category ON category.id = x.category_id ORDER BY x.uid",
                |row| {
                    Ok(Entry {
                        movement: movement(row)?,
                        uid: row.get(6)?,
                        date: read_date(row, 7)?,
                        recurrence: row.get(8)?,
                        generated: row.get(9)?,
                        installment: read_installment(row, 10)?,
                    })
                },
            )?,
            tombstones: self.all(
                "SELECT uid, deleted_at FROM tombstone ORDER BY uid",
                |row| {
                    Ok(Tombstone {
                        uid: row.get(0)?,
                        deleted_at: row.get(1)?,
                    })
                },
            )?,
        })
    }

    fn all<T>(&self, sql: &str, read: fn(&Row) -> rusqlite::Result<T>) -> Result<Vec<T>> {
        let mut query = self.connection.prepare(sql)?;
        let rows = query.query_map([], read)?;
        rows.map(|row| row.map_err(Error::from)).collect()
    }
}

/// The first six columns of entries and series.
fn movement(row: &Row) -> rusqlite::Result<Movement> {
    Ok(Movement {
        description: row.get(0)?,
        amount: row.get(1)?,
        kind: read_kind(row, 2)?,
        account: row.get(3)?,
        category: row.get(4)?,
        changed_at: row.get(5)?,
    })
}
