//! Exchange file between devices: export, import (merge) and compare.
//!
//! Each device has its own database. One exports a JSON file with everything it has and the
//! other imports it: `kotsu_domain::merge` decides record by record.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::Path;

use chrono::NaiveDateTime;
use kotsu_domain::merge::{Summary, check_code, highest_stamp, merge, summarize};
use kotsu_domain::state::{ExchangeError, FORMAT, Movement, State};
use kotsu_domain::text::name_key;
use rusqlite::{Transaction, TransactionBehavior, params};
use serde_json::Value;

use crate::Result;
use crate::database::Database;
use crate::migrations::copy_database;

/// How far ahead of this computer's clock a file may be. Kotsu here continues from the latest
/// stamp it has seen, so one far ahead would pass to everything saved afterwards.
const AHEAD: u64 = 366 * 24 * 60 * 60 * 1000;

fn read_file(source: &Path) -> Result<State> {
    let name = source.display();
    let text = fs::read_to_string(source)
        .map_err(|error| ExchangeError(format!("could not read {name}: {error}")))?;
    let file: Value = serde_json::from_str(&text)
        .map_err(|_| ExchangeError(format!("{name} is not a Kotsu export")))?;
    Ok(State::from_file(&file)?)
}

impl Database {
    /// Reads and checks an exchange file, without importing it.
    pub fn read_file(&self, source: &Path) -> Result<State> {
        let state = read_file(source)?;
        let limit = format!("{:013}-9999-ffffffff", self.now_ms().saturating_add(AHEAD));
        if *highest_stamp(&state) > *limit {
            let text = "the file has changes dated more than a year from now: check the date and \
                        time of this computer and of the other device. A date that was wrong \
                        when something was saved also causes this";
            return Err(ExchangeError(text.into()).into());
        }
        Ok(state)
    }

    /// Writes the exchange file, whole or not at all. Returns the check code.
    pub fn export(&self, target: &Path, now: NaiveDateTime) -> Result<String> {
        let state = self.state()?;
        let code = check_code(&state);
        let mut file = state.to_json();
        let mut put = |key: &str, value: Value| file.insert(key.to_owned(), value);
        put("app", "kotsu".into());
        put("format", FORMAT.into());
        put("replica", self.replica()?.into());
        let moment = now.format("%Y-%m-%dT%H:%M:%S").to_string();
        put("exported_at", moment.into());
        put("check_code", code.clone().into());

        let target = std::path::absolute(target)?;
        let folder = target.parent().unwrap_or(&target);
        fs::create_dir_all(folder)?;
        let mut out = tempfile::Builder::new()
            .prefix(".exchange-")
            .suffix(".tmp")
            .tempfile_in(folder)?;
        out.write_all(Value::Object(file).to_string().as_bytes())?;
        out.as_file().sync_all()?;
        out.persist(&target).map_err(|failed| failed.error)?;
        Ok(code)
    }

    /// Merges another device's file into this database, all or nothing.
    ///
    /// Before changing anything, keeps a copy of the database with the other backups (just
    /// one, replaced on every import that changes something).
    pub fn import(&mut self, source: &Path) -> Result<Summary> {
        let remote = self.read_file(source)?;
        let local = self.state()?;
        let new = merge(&local, &remote);
        if new != local
            && let Some((path, folder)) = self.files()
        {
            fs::create_dir_all(folder)?;
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let copy = folder.join(format!("{stem}.before-import.sqlite"));
            copy_database(&self.connection, &copy)?;
        }
        let t = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if new != local {
            apply(&t, &new)?;
        }
        // The next stamp here goes past everything the file brought.
        t.execute(
            "UPDATE meta SET value = max(value, ?) WHERE key = 'clock'",
            [highest_stamp(&remote)],
        )?;
        t.commit()?;
        Ok(summarize(&local, &new))
    }
}

/// Makes the database equal to the `new` state, keeping the local ids.
fn apply(t: &Transaction, new: &State) -> Result<()> {
    let named = new.accounts.iter().map(|a| (&*a.uid, &*a.name));
    let accounts = match_ids(t, "account", named)?;
    for a in &new.accounts {
        t.execute(
            "UPDATE account SET uid = ?, name = ?, color = ?, changed_at = ? WHERE id = ?",
            params![a.uid, a.name, a.color, a.changed_at, accounts[&*a.uid]],
        )?;
    }
    let named = new.categories.iter().map(|c| (&*c.uid, &*c.name));
    let categories = match_ids(t, "category", named)?;
    for c in &new.categories {
        t.execute(
            "UPDATE category SET uid = ?, name = ?, recurring = ?, changed_at = ? WHERE id = ?",
            params![
                c.uid,
                c.name,
                c.recurring,
                c.changed_at,
                categories[&*c.uid]
            ],
        )?;
    }
    let ids = |m: &Movement| {
        let category = m.category.as_deref().map(|uid| categories[uid]);
        (accounts[&*m.account], category)
    };

    for s in &new.recurrences {
        let (m, (account, category)) = (&s.movement, ids(&s.movement));
        t.execute(
            "INSERT INTO recurrence (group_id, day, description, amount, kind, account_id,
             category_id, generated_until, ended, changed_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (group_id) DO UPDATE SET day = excluded.day,
             description = excluded.description, amount = excluded.amount,
             kind = excluded.kind, account_id = excluded.account_id,
             category_id = excluded.category_id, generated_until = excluded.generated_until,
             ended = excluded.ended, changed_at = excluded.changed_at",
            params![
                s.group,
                s.day,
                m.description,
                m.amount,
                m.kind.as_str(),
                account,
                category,
                s.generated_until.to_string(),
                s.ended,
                m.changed_at,
            ],
        )?;
    }

    keep_only(t, "entry", "uid", new.entries.iter().map(|e| &*e.uid))?;
    for e in &new.entries {
        let (m, (account, category)) = (&e.movement, ids(&e.movement));
        let installment = e.installment.as_ref();
        t.prepare_cached(
            "INSERT INTO entry (uid, date, description, amount, kind, account_id, category_id,
             installment_group, installment_number, installment_total, recurrence_group,
             generated, changed_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (uid) DO UPDATE SET date = excluded.date,
             description = excluded.description, amount = excluded.amount,
             kind = excluded.kind, account_id = excluded.account_id,
             category_id = excluded.category_id,
             installment_group = excluded.installment_group,
             installment_number = excluded.installment_number,
             installment_total = excluded.installment_total,
             recurrence_group = excluded.recurrence_group,
             generated = excluded.generated, changed_at = excluded.changed_at",
        )?
        .execute(params![
            e.uid,
            e.date.to_string(),
            m.description,
            m.amount,
            m.kind.as_str(),
            account,
            category,
            installment.map(|i| &i.group),
            installment.map(|i| i.number),
            installment.map(|i| i.total),
            e.recurrence,
            e.generated,
            m.changed_at,
        ])?;
    }
    for x in &new.tombstones {
        t.execute(
            "INSERT OR REPLACE INTO tombstone (uid, deleted_at) VALUES (?, ?)",
            [&x.uid, &x.deleted_at],
        )?;
    }

    // A deleted account leaves with its series; its entries already left above.
    let series = new.recurrences.iter().map(|s| &*s.group);
    keep_only(t, "recurrence", "group_id", series)?;
    keep_only(t, "account", "uid", new.accounts.iter().map(|a| &*a.uid))?;
    keep_only(t, "category", "uid", new.categories.iter().map(|c| &*c.uid))
}

/// Local id of each merged account or category, creating the rows that are missing.
///
/// The one that exists here with the same name, and whose `uid` the merge dropped, is the same
/// one: the entries here keep pointing to it. All of them end with a provisional name, so that two that
/// swapped names do not clash while the final ones are written.
fn match_ids<'a>(
    t: &Transaction,
    table: &str,
    items: impl Iterator<Item = (&'a str, &'a str)> + Clone,
) -> Result<HashMap<&'a str, i64>> {
    let kept: HashSet<&str> = items.clone().map(|(uid, _)| uid).collect();
    let (mut by_uid, mut by_name) = (HashMap::new(), HashMap::new());
    let mut query = t.prepare(&format!("SELECT id, uid, name FROM {table}"))?;
    let rows = query.query_map([], |row| {
        Ok((row.get(0)?, row.get::<_, String>(1)?, row.get(2)?))
    })?;
    for row in rows {
        let (id, uid, name): (i64, String, String) = row?;
        if !kept.contains(uid.as_str()) {
            by_name.insert(name_key(&name), id);
        }
        by_uid.insert(uid, id);
    }
    let provisional = "'\u{1}' || id";
    t.execute(
        &format!("UPDATE {table} SET name = {provisional}, uid = {provisional}"),
        [],
    )?;
    let mut ids = HashMap::new();
    for (uid, name) in items {
        let known = by_uid.get(uid).or_else(|| by_name.get(&name_key(name)));
        let id = match known {
            Some(id) => *id,
            None => {
                let sql = match table {
                    "account" => "INSERT INTO account (name, uid, color) VALUES (?1, ?1, '')",
                    _ => "INSERT INTO category (name, uid) VALUES (?1, ?1)",
                };
                t.execute(sql, [format!("\u{1}new {uid}")])?;
                t.last_insert_rowid()
            }
        };
        ids.insert(uid, id);
    }
    Ok(ids)
}

/// Deletes the rows whose `key` is not in `kept`.
fn keep_only<'a>(
    t: &Transaction,
    table: &str,
    key: &str,
    kept: impl Iterator<Item = &'a str>,
) -> Result<()> {
    let kept: HashSet<&str> = kept.collect();
    let mut query = t.prepare(&format!("SELECT {key} FROM {table}"))?;
    let rows = query.query_map([], |row| row.get(0))?;
    let all: Vec<String> = rows.collect::<rusqlite::Result<_>>()?;
    for gone in all.iter().filter(|value| !kept.contains(value.as_str())) {
        t.execute(&format!("DELETE FROM {table} WHERE {key} = ?"), [gone])?;
    }
    Ok(())
}
