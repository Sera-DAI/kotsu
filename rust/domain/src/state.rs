//! The whole content of a database as seen by the exchange between devices: records
//! refer to each other by `uid`, never by the local `id`.
//!
//! `State::from_file` reads and checks an exchange file; what it returns is always valid.

use std::collections::HashSet;
use std::fmt;

use chrono::{Datelike, NaiveDate};
use serde_json::{Map, Value, json};

use crate::Kind;
use crate::line::MAX_AMOUNT;
use crate::month::LAST_YEAR;
use crate::stamp::{LAST_IMPORTED, is_stamp};
use crate::text::{name_key, strip};

/// Format of the exchange file written by this version.
pub const FORMAT: i64 = 2;

/// An exchange file that cannot be used. The message is shown to the user as is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExchangeError(pub String);

impl fmt::Display for ExchangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExchangeError {}

type Checked<T> = Result<T, ExchangeError>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub uid: String,
    pub name: String,
    pub color: String,
    pub changed_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Category {
    pub uid: String,
    pub name: String,
    pub recurring: bool,
    pub changed_at: String,
}

/// What an entry and the template of a series have in common.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Movement {
    pub description: String,
    pub amount: i64,
    pub kind: Kind,
    pub account: String,
    pub category: Option<String>,
    pub changed_at: String,
}

/// Template of an endless monthly series.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Series {
    pub group: String,
    pub day: u32,
    pub generated_until: NaiveDate,
    pub ended: bool,
    pub movement: Movement,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installment {
    pub group: String,
    pub number: i64,
    pub total: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub uid: String,
    pub date: NaiveDate,
    pub installment: Option<Installment>,
    /// Group of the series it belongs to.
    pub recurrence: Option<String>,
    /// Month created by a series and never touched.
    pub generated: bool,
    pub movement: Movement,
}

/// Mark of a deleted entry or account, so it does not come back on merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tombstone {
    pub uid: String,
    pub deleted_at: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub accounts: Vec<Account>,
    pub categories: Vec<Category>,
    pub recurrences: Vec<Series>,
    pub entries: Vec<Entry>,
    pub tombstones: Vec<Tombstone>,
}

// --- reading and checking ------------------------------------------------------

fn error<T>(message: impl Into<String>) -> Checked<T> {
    Err(ExchangeError(message.into()))
}

fn require(condition: bool, message: impl FnOnce() -> String) -> Checked<()> {
    if condition {
        return Ok(());
    }
    error(format!("invalid exchange file: {}", message()))
}

fn get<'a>(record: &'a Value, key: &str) -> Checked<&'a Value> {
    match record.get(key) {
        Some(value) => Ok(value),
        None => error(format!("exchange file incomplete or damaged ('{key}')")),
    }
}

/// Text that is not blank.
fn filled(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !strip(text).is_empty())
}

fn stamp(record: &Value, key: &str, what: impl FnOnce() -> String) -> Checked<String> {
    let text = get(record, key)?.as_str();
    let text = text.filter(|text| is_stamp(text) && *text < LAST_IMPORTED);
    require(text.is_some(), || format!("stamp of {}", what()))?;
    Ok(text.unwrap_or_default().to_owned())
}

/// Only `YYYY-MM-DD`, with a date that exists.
fn date(value: &Value) -> Option<NaiveDate> {
    let text = value.as_str()?;
    let date = NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
    let exact = (1..=LAST_YEAR).contains(&date.year()) && date.to_string() == text;
    exact.then_some(date)
}

impl State {
    /// Checks an exchange file already read as JSON. A format 1 file is translated first.
    pub fn from_file(file: &Value) -> Checked<State> {
        let format = file.get("format").or_else(|| file.get("formato"));
        let format = format.and_then(Value::as_i64).filter(|f| *f >= 1);
        let ours = file.get("app").and_then(Value::as_str) == Some("kotsu");
        match format {
            Some(1) if ours => Self::read(&upgrade_v1(file)),
            Some(FORMAT) if ours => Self::read(file),
            Some(newer) if ours => error(format!(
                "file in format {newer}, newer than this Kotsu (format {FORMAT}): \
                 update Kotsu on this device"
            )),
            _ => error("this file is not a Kotsu export"),
        }
    }

    /// The checks run in the order of the Python version, which decides the message shown.
    fn read(file: &Value) -> Checked<State> {
        let mut lists = Vec::new();
        for section in [
            "accounts",
            "categories",
            "recurrences",
            "entries",
            "tombstones",
        ] {
            let list = get(file, section)?.as_array();
            require(list.is_some(), || format!("missing the list of {section}"))?;
            lists.push(list.map(Vec::as_slice).unwrap_or_default());
        }

        let named_accounts = read_named(lists[0], "account")?;
        let named_categories = read_named(lists[1], "category")?;
        let mut state = State::default();
        for (item, (uid, name, changed_at)) in lists[0].iter().zip(named_accounts) {
            let color = get(item, "color")?.as_str();
            require(color.is_some(), || format!("color of account {name}"))?;
            state.accounts.push(Account {
                uid,
                name,
                color: color.unwrap_or_default().to_owned(),
                changed_at,
            });
        }
        for (item, (uid, name, changed_at)) in lists[1].iter().zip(named_categories) {
            let recurring = get(item, "recurring")?.as_bool();
            require(recurring.is_some(), || format!("category {name}"))?;
            state.categories.push(Category {
                uid,
                name,
                recurring: recurring.unwrap_or_default(),
                changed_at,
            });
        }

        let accounts = state.accounts.iter().map(|a| a.uid.as_str()).collect();
        let categories = state.categories.iter().map(|c| c.uid.as_str()).collect();
        let mut series = HashSet::new();
        for item in lists[2] {
            let found = read_series(item, &mut series, &accounts, &categories)?;
            state.recurrences.push(found);
        }
        let mut uids = HashSet::new();
        for item in lists[3] {
            let found = read_entry(item, &mut uids, &series, &accounts, &categories)?;
            state.entries.push(found);
        }
        let mut uids = HashSet::new();
        for item in lists[4] {
            let uid = filled(get(item, "uid")?);
            require(uid.is_some(), || "deletion without uid".into())?;
            let uid = uid.unwrap_or_default();
            require(uids.insert(uid), || format!("duplicate deletion ({uid})"))?;
            state.tombstones.push(Tombstone {
                uid: uid.to_owned(),
                deleted_at: stamp(item, "deleted_at", || format!("deletion {uid}"))?,
            });
        }
        Ok(state)
    }

    /// The data sections of the exchange file.
    pub fn to_json(&self) -> Map<String, Value> {
        let accounts = self.accounts.iter().map(
            |a| json!({"uid": a.uid, "name": a.name, "color": a.color, "changed_at": a.changed_at}),
        );
        let categories = self.categories.iter().map(|c| {
            json!({"uid": c.uid, "name": c.name, "recurring": c.recurring,
                   "changed_at": c.changed_at})
        });
        let recurrences = self.recurrences.iter().map(|s| {
            let m = &s.movement;
            json!({"group": s.group, "day": s.day, "description": m.description,
                   "amount": m.amount, "kind": m.kind.as_str(), "account": m.account,
                   "category": m.category, "generated_until": s.generated_until.to_string(),
                   "ended": s.ended, "changed_at": m.changed_at})
        });
        let entries = self.entries.iter().map(|e| {
            let m = &e.movement;
            let installment = e
                .installment
                .as_ref()
                .map(|i| json!({"group": i.group, "number": i.number, "total": i.total}));
            json!({"uid": e.uid, "date": e.date.to_string(), "description": m.description,
                   "amount": m.amount, "kind": m.kind.as_str(), "account": m.account,
                   "category": m.category, "recurrence": e.recurrence,
                   "generated": e.generated, "changed_at": m.changed_at,
                   "installment": installment})
        });
        let tombstones = self
            .tombstones
            .iter()
            .map(|t| json!({"uid": t.uid, "deleted_at": t.deleted_at}));
        Map::from_iter([
            ("accounts".to_owned(), accounts.collect()),
            ("categories".to_owned(), categories.collect()),
            ("recurrences".to_owned(), recurrences.collect()),
            ("entries".to_owned(), entries.collect()),
            ("tombstones".to_owned(), tombstones.collect()),
        ])
    }
}

/// `uid`, name and stamp of accounts or categories, without repetition.
fn read_named(items: &[Value], label: &str) -> Checked<Vec<(String, String, String)>> {
    let (mut uids, mut names) = (HashSet::new(), HashSet::new());
    let mut found = Vec::new();
    for item in items {
        let uid = filled(get(item, "uid")?);
        require(uid.is_some(), || format!("{label} without uid"))?;
        let name = filled(get(item, "name")?);
        require(name.is_some(), || format!("{label} without name"))?;
        let (uid, name) = (uid.unwrap_or_default(), name.unwrap_or_default());
        let changed_at = stamp(item, "changed_at", || format!("{label} {name}"))?;
        let new = uids.insert(uid) && names.insert(name_key(name));
        require(new, || format!("duplicate {label} ({name})"))?;
        found.push((uid.to_owned(), name.to_owned(), changed_at));
    }
    Ok(found)
}

fn read_series<'a>(
    item: &'a Value,
    groups: &mut HashSet<&'a str>,
    accounts: &HashSet<&str>,
    categories: &HashSet<&str>,
) -> Checked<Series> {
    let group = filled(get(item, "group")?);
    require(group.is_some(), || "series without group".into())?;
    let group = group.unwrap_or_default();
    let what = format!("series {group}");
    require(groups.insert(group), || format!("duplicate {what}"))?;
    let day = get(item, "day")?
        .as_u64()
        .filter(|day| (1..=31).contains(day));
    require(day.is_some(), || format!("day of {what}"))?;
    let until = date(get(item, "generated_until")?);
    require(until.is_some(), || format!("generated_until of {what}"))?;
    let ended = get(item, "ended")?.as_bool();
    require(ended.is_some(), || format!("ended of {what}"))?;
    Ok(Series {
        group: group.to_owned(),
        day: day.unwrap_or_default() as u32,
        generated_until: until.unwrap_or_default(),
        ended: ended.unwrap_or_default(),
        movement: read_movement(item, &what, accounts, categories)?,
    })
}

fn read_entry<'a>(
    item: &'a Value,
    uids: &mut HashSet<&'a str>,
    series: &HashSet<&str>,
    accounts: &HashSet<&str>,
    categories: &HashSet<&str>,
) -> Checked<Entry> {
    let uid = filled(get(item, "uid")?);
    require(uid.is_some(), || "entry without uid".into())?;
    let uid = uid.unwrap_or_default();
    let what = format!("entry {uid}");
    require(uids.insert(uid), || format!("duplicate {what}"))?;
    let day = date(get(item, "date")?);
    require(day.is_some(), || format!("date of {what}"))?;
    let generated = get(item, "generated")?.as_bool();
    require(generated.is_some(), || format!("generated of {what}"))?;
    let recurrence = reference(get(item, "recurrence")?, series);
    require(recurrence.is_some(), || format!("unknown series in {what}"))?;
    let installment = match get(item, "installment")? {
        Value::Null => None,
        part => Some(read_installment(part, &what)?),
    };
    Ok(Entry {
        uid: uid.to_owned(),
        date: day.unwrap_or_default(),
        installment,
        recurrence: recurrence.flatten(),
        generated: generated.unwrap_or_default(),
        movement: read_movement(item, &what, accounts, categories)?,
    })
}

fn read_installment(part: &Value, what: &str) -> Checked<Installment> {
    let group = filled(get(part, "group")?);
    require(group.is_some(), || format!("installment of {what}"))?;
    let number = get(part, "number")?.as_i64();
    let total = get(part, "total")?.as_i64();
    let position = number
        .zip(total)
        .filter(|(number, total)| 1 <= *number && number <= total);
    require(position.is_some(), || format!("installment of {what}"))?;
    let (number, total) = position.unwrap_or_default();
    Ok(Installment {
        group: group.unwrap_or_default().to_owned(),
        number,
        total,
    })
}

fn read_movement(
    item: &Value,
    what: &str,
    accounts: &HashSet<&str>,
    categories: &HashSet<&str>,
) -> Checked<Movement> {
    let description = get(item, "description")?.as_str();
    require(description.is_some(), || format!("description of {what}"))?;
    let amount = get(item, "amount")?.as_i64();
    let amount = amount.filter(|amount| (1..=MAX_AMOUNT).contains(amount));
    require(amount.is_some(), || format!("amount of {what}"))?;
    let kind = get(item, "kind")?.as_str().and_then(Kind::parse);
    require(kind.is_some(), || format!("kind of {what}"))?;
    let account = get(item, "account")?.as_str();
    let account = account.filter(|uid| accounts.contains(uid));
    require(account.is_some(), || format!("unknown account in {what}"))?;
    let category = reference(get(item, "category")?, categories);
    require(category.is_some(), || format!("unknown category in {what}"))?;
    Ok(Movement {
        description: description.unwrap_or_default().to_owned(),
        amount: amount.unwrap_or_default(),
        kind: kind.unwrap_or(Kind::Expense),
        account: account.unwrap_or_default().to_owned(),
        category: category.flatten(),
        changed_at: stamp(item, "changed_at", || what.to_owned())?,
    })
}

/// An optional reference: `Some(None)` when empty, `None` when it points to nothing known.
fn reference(value: &Value, known: &HashSet<&str>) -> Option<Option<String>> {
    match value {
        Value::Null => Some(None),
        Value::String(uid) if known.contains(uid.as_str()) => Some(Some(uid.clone())),
        _ => None,
    }
}

// --- format 1 (Portuguese keys) --------------------------------------------------

const V1_SECTIONS: [(&str, &str); 5] = [
    ("contas", "accounts"),
    ("categorias", "categories"),
    ("recorrencias", "recurrences"),
    ("lancamentos", "entries"),
    ("lapides", "tombstones"),
];

const V1_FIELDS: [(&str, &str); 19] = [
    ("nome", "name"),
    ("cor", "color"),
    ("recorrente", "recurring"),
    ("alterado_em", "changed_at"),
    ("grupo", "group"),
    ("dia", "day"),
    ("descricao", "description"),
    ("valor", "amount"),
    ("tipo", "kind"),
    ("conta", "account"),
    ("categoria", "category"),
    ("gerada_ate", "generated_until"),
    ("encerrada", "ended"),
    ("data", "date"),
    ("recorrencia", "recurrence"),
    ("gerado", "generated"),
    ("parcela", "installment"),
    ("numero", "number"),
    ("excluido_em", "deleted_at"),
];

/// Translates a file written by versions with Portuguese names to format 2.
fn upgrade_v1(file: &Value) -> Value {
    let section = |(old, new): (&str, &str)| {
        let records = match file.get(old) {
            Some(Value::Array(items)) => items.iter().map(upgrade_record).collect(),
            Some(other) => other.clone(),
            None => Value::Null,
        };
        (new.to_owned(), records)
    };
    Value::Object(V1_SECTIONS.into_iter().map(section).collect())
}

fn upgrade_record(record: &Value) -> Value {
    let Value::Object(fields) = record else {
        return record.clone();
    };
    let field = |(key, value): (&String, &Value)| {
        let known = V1_FIELDS.iter().find(|(old, _)| old == key);
        let key = known.map_or(key.as_str(), |(_, new)| new);
        let value = match (key, value.as_str()) {
            ("installment", _) => upgrade_record(value),
            ("kind", Some("receita")) => "income".into(),
            ("kind", Some("despesa")) => "expense".into(),
            _ => value.clone(),
        };
        (key.to_owned(), value)
    };
    Value::Object(fields.iter().map(field).collect())
}
