//! Opening the data: folder, copies left by a sync service, lock between computers, database.

use std::path::PathBuf;

use chrono::{Local, NaiveDate};
use kotsu_domain::entry::{Entry, generate};
use kotsu_domain::line::parse;
use kotsu_domain::month::Month;
use kotsu_storage::Database;
use kotsu_storage::folders::Folders;
use kotsu_storage::lock::{self, Lock, LockError};

use crate::ledger::Ledger;

/// The data in use. Dropping it closes the database and then lets the lock go.
pub struct Open {
    pub ledger: Ledger,
    /// Where the data is, for the opening and the title bar.
    pub source: String,
    pub sample: bool,
    pub lock: Option<Lock>,
}

/// Why it did not open.
#[derive(Debug)]
pub struct Trouble {
    pub text: String,
    /// "Open anyway" makes sense: the risk is the person's to take.
    pub can_force: bool,
}

fn trouble(text: impl ToString) -> Trouble {
    Trouble {
        text: text.to_string(),
        can_force: false,
    }
}

/// The person's data. `force` ignores the lock and the conflicted copies.
pub fn open(folders: &Folders, today: NaiveDate, force: bool) -> Result<Open, Trouble> {
    let file = folders.database();
    let copies = lock::conflicts(&file);
    if !copies.is_empty() && !force {
        let list: Vec<String> = copies
            .iter()
            .map(|c| format!("  {}", c.display()))
            .collect();
        let text = format!(
            "There are conflicted copies of the database: two computers saved at the same \
             time.\n\n{}\n\nCheck which one has the right entries, keep only that one as \
             kotsu.sqlite and move the others out of the folder.",
            list.join("\n")
        );
        return Err(Trouble {
            text,
            can_force: true,
        });
    }
    let folder = file.parent().map(PathBuf::from).unwrap_or_default();
    let since = Local::now().format("%d/%m/%Y %H:%M").to_string();
    let mut held = lock::acquire(&folder, &since, force).map_err(|error| match error {
        LockError::InUse(owner) => Trouble {
            text: format!(
                "{owner}\n\nClose it there first. Opening on both sides at the same time can \
                 lose entries."
            ),
            can_force: true,
        },
        LockError::Io(error) => trouble(format!("Could not use {}: {error}", folder.display())),
    })?;
    held.start_heartbeat();
    let took_over = held.took_over.clone();
    let mut db = Database::open(&file).map_err(trouble)?;
    db.set_backups_folder(folders.backups());
    let mut ledger = Ledger::new(db, today).map_err(trouble)?;
    if let Some(machine) = took_over {
        ledger.say(format!(
            "Kotsu on {machine} stopped responding: this computer took over."
        ));
    }
    let source = file.display().to_string();
    Ok(Open {
        ledger,
        source,
        sample: false,
        lock: Some(held),
    })
}

/// Made-up entries in memory: to try the app without touching any data.
pub fn sample(today: NaiveDate) -> Result<Open, Trouble> {
    let mut db = Database::in_memory().map_err(trouble)?;
    for (name, color) in [
        ("nubank", "#8a2be2"),
        ("itau", "#ff7a00"),
        ("inter", "#2ec4b6"),
    ] {
        db.create_account(name, color).map_err(trouble)?;
    }
    for (name, monthly) in [
        ("home", true),
        ("job", true),
        ("food", false),
        ("fun", false),
    ] {
        db.create_category(name, monthly).map_err(trouble)?;
    }
    let lines = [
        "+5200 salary #job @itau 5",
        "1450 rent #home @itau 6",
        "119,90 internet #home @inter 8",
        "289,90 headphones #fun @nubank 6x 9",
        "312,45 groceries #food @nubank 3",
        "45,90 pharmacy @nubank 11",
        "68 dinner #food @inter 14",
        "39,90 movies #fun @nubank 17",
        "154,20 groceries #food @nubank 20",
    ];
    let first = Month::of(today).and_then(|month| month.plus(-2));
    let first = first.ok_or_else(|| trouble("the date of this computer is not valid"))?;
    for months in 0..3 {
        let Some(month) = first.plus(months) else {
            continue;
        };
        for text in lines {
            let (text, day) = text.rsplit_once(' ').unwrap_or((text, "1"));
            let Some(date) = day.parse().ok().and_then(|day| month.date(day)) else {
                continue;
            };
            let line = parse(text, date).map_err(trouble)?;
            let account = db.account_by_name(line.account.as_deref().unwrap_or_default());
            let Some(account) = account.map_err(trouble)? else {
                continue;
            };
            let category = db.category_by_name(line.category.as_deref().unwrap_or_default());
            let category = category.map_err(trouble)?;
            let monthly = category.as_ref().is_some_and(|c| c.recurring);
            // Series and installments start once and go on by themselves.
            if months > 0 && (monthly || line.installments > 1) || months == 0 && date > today {
                continue;
            }
            let group = db.new_group().map_err(trouble)?;
            let new = generate(&line, account.id, category.map(|c| c.id), &group);
            let mut new: Vec<Entry> = new.map_err(trouble)?;
            if monthly {
                new[0].recurrence_group = Some(group);
            }
            db.insert(&new).map_err(trouble)?;
        }
    }
    let ledger = Ledger::new(db, today).map_err(trouble)?;
    Ok(Open {
        ledger,
        source: "sample data, nothing is stored".into(),
        sample: true,
        lock: None,
    })
}
