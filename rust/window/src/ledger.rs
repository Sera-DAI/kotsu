//! What the window shows and does, without drawing: the month on screen, the quick line, the
//! questions and every change to the database.

#![deny(clippy::float_arithmetic)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use chrono::{Datelike, NaiveDate, NaiveDateTime};
use kotsu_domain::Kind;
use kotsu_domain::currency::format_cents;
use kotsu_domain::entry::{Entry, MonthTotals, Saved, Scope, generate};
use kotsu_domain::filter::{Filter, parse_filter};
use kotsu_domain::line::{ParsedLine, build, parse};
use kotsu_domain::merge::{Summary, compare, describe, merge, summarize};
use kotsu_domain::month::{Month, installment_date};
use kotsu_domain::state::{self, State};
use kotsu_domain::text::{name_key, strip};
use kotsu_storage::exchange::read_file;
use kotsu_storage::{Account, Category, Database, Used};

pub const HINT: &str = "e.g. 89,90 groceries #food @nubank   +3500 salary @itau   120 fridge 10x";
const FILTER_HINT: &str = "filter: @account   #category   @account #category   or just the name";
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
/// Monthly entries are only generated up to today + 24 months.
const MONTHS_AHEAD: i32 = 24;
/// Months listed in the side panel.
const LISTED: i32 = 4;
/// Colors offered for a new account.
const ACCOUNT_COLORS: [(&str, &str); 8] = [
    ("#8a2be2", "purple"),
    ("#ff7a00", "orange"),
    ("#1f8fff", "blue"),
    ("#e8c547", "yellow"),
    ("#2ec4b6", "cyan"),
    ("#ff5fa2", "pink"),
    ("#9bd34a", "lime green"),
    ("#c0c0c0", "silver"),
];

/// Something went wrong; the text is shown to the person.
type Outcome<T> = Result<T, String>;

pub fn month_name(month: Month) -> &'static str {
    MONTHS[month.month() as usize - 1]
}

fn short_date(date: NaiveDate) -> String {
    date.format("%d/%m/%Y").to_string()
}

/// How a piece of text is colored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Muted,
    Income,
    Expense,
    Bad,
    /// `#rrggbb`, chosen by the person.
    Account(String),
}

pub type Piece = (String, Tone);

fn piece(text: impl Into<String>, tone: Tone) -> Piece {
    (text.into(), tone)
}

/// What Enter does with the quick line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Add,
    Filter,
    Edit { id: i64, scope: Scope },
}

#[derive(Clone, Debug)]
pub struct Choice {
    /// The letter that picks it.
    pub key: char,
    pub label: String,
    pub color: Option<String>,
}

/// A question that waits for an answer; nothing else happens meanwhile.
#[derive(Clone, Debug)]
pub struct Question {
    pub title: String,
    pub body: String,
    pub choices: Vec<Choice>,
    /// The one Enter picks.
    pub chosen: usize,
    /// A text to fill in, when the question asks for one.
    pub text: Option<String>,
    about: About,
}

/// A file the person has to choose before going on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Export,
    Import,
    Compare,
}

#[derive(Clone, Debug)]
enum About {
    Exchange,
    /// Import this file.
    Join(PathBuf),
    /// Something to read, whose first choice may be exporting.
    Report {
        export: bool,
    },
    AccountColor(String),
    Category(String),
    Repeat(String),
    Delete(i64),
    Scope(Action, i64, [Scope; 2]),
    Description(i64, Scope),
    Monthly {
        id: i64,
        category: Category,
    },
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Delete,
    Edit,
    Rename,
}

impl Question {
    fn new(title: String, body: &str, choices: &[(char, &str)], about: About) -> Self {
        let choice = |&(key, label): &(char, &str)| Choice {
            key,
            label: label.to_owned(),
            color: None,
        };
        Question {
            title,
            body: body.to_owned(),
            choices: choices.iter().map(choice).collect(),
            chosen: 0,
            text: None,
            about,
        }
    }

    fn yes_or_no(title: String, body: &str, about: About) -> Self {
        Self::new(title, body, &[('y', "Yes"), ('n', "No")], about)
    }

    /// Deleting a single entry is asked on its own row.
    pub fn is_on_the_row(&self) -> bool {
        matches!(self.about, About::Delete(_))
    }
}

/// Expenses of an account or category in the month.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spent {
    pub name: String,
    pub color: Option<String>,
    pub cents: i64,
    /// Accounts without any entry in the month are shown as zeroed.
    pub empty: bool,
}

pub struct Ledger {
    db: Database,
    today: NaiveDate,
    /// The month on screen and everything about it, with the filter applied.
    pub month: Month,
    pub entries: Vec<Saved>,
    pub totals: MonthTotals,
    pub by_account: Vec<Spent>,
    pub by_category: Vec<Spent>,
    /// Balance at the end of each day; the first position is zero.
    pub by_day: Vec<i64>,
    /// Months of the side panel, each with its balance.
    pub listed: Vec<(Month, i64)>,
    pub filter: Filter,
    filter_text: String,
    pub selected: usize,
    pub mode: Mode,
    pub line: String,
    /// What just happened, under the line.
    pub notice: Vec<Piece>,
    pub question: Option<Question>,
    /// A file to be chosen, for the screen to ask.
    pub wanted: Option<Want>,
    accounts: Vec<Account>,
    categories: Vec<Category>,
    used: Vec<Used>,
}

impl Ledger {
    pub fn new(db: Database, today: NaiveDate) -> Outcome<Self> {
        let month = Month::of(today).ok_or("the date of this computer is not valid")?;
        let mut ledger = Ledger {
            db,
            today,
            month,
            entries: vec![],
            totals: MonthTotals::default(),
            by_account: vec![],
            by_category: vec![],
            by_day: vec![0],
            listed: vec![],
            filter: Filter::default(),
            filter_text: String::new(),
            selected: 0,
            mode: Mode::Add,
            line: String::new(),
            notice: vec![],
            question: None,
            wanted: None,
            accounts: vec![],
            categories: vec![],
            used: vec![],
        };
        ledger.load(None)?;
        Ok(ledger)
    }

    /// The day can change while the window is open.
    pub fn set_today(&mut self, today: NaiveDate) {
        self.today = today;
    }

    // --- reading ---------------------------------------------------------------------

    /// Reads everything on screen again. The selection follows entry `keep`; if it left the
    /// month or the filter, it stays on the neighbor.
    fn load(&mut self, keep: Option<i64>) -> Outcome<()> {
        self.read(keep)
            .map_err(|error| format!("could not read the data: {error}"))
    }

    fn read(&mut self, keep: Option<i64>) -> kotsu_storage::Result<()> {
        let first = self.first_listed();
        let listed: Vec<Month> = (0..LISTED).filter_map(|i| first.plus(i)).collect();
        let ahead = Month::of(self.today).and_then(|today| today.plus(MONTHS_AHEAD));
        if let Some(until) = listed.last().copied().min(ahead) {
            self.db.extend_series(until)?;
        }
        self.accounts = self.db.accounts()?;
        self.categories = self.db.categories()?;
        self.used = self.db.used_before()?;
        // The whole month: the curve and the sums need every entry of it.
        self.entries = self
            .db
            .month_entries(self.month, self.filter, i64::MAX, 0)?;
        self.totals = self.db.month_totals(self.month, self.filter)?;
        self.listed = listed
            .into_iter()
            .map(|month| Ok((month, self.db.month_totals(month, self.filter)?.balance())))
            .collect::<kotsu_storage::Result<_>>()?;
        self.sum_up();
        let kept = self.entries.iter().position(|e| Some(e.id) == keep);
        let last = self.entries.len().saturating_sub(1);
        self.selected = kept.unwrap_or(self.selected).min(last);
        Ok(())
    }

    /// The panel only moves when the month on screen leaves it.
    fn first_listed(&self) -> Month {
        let from = |months| self.month.plus(months).unwrap_or(self.month);
        match (self.listed.first(), self.listed.last()) {
            (Some((first, _)), _) if self.month < *first => self.month,
            (Some(_), Some((last, _))) if self.month > *last => from(1 - LISTED),
            (Some((first, _)), _) => *first,
            // At first: two months back and the next one.
            _ => from(2 - LISTED),
        }
    }

    fn sum_up(&mut self) {
        let days = (28..=31).rfind(|day| {
            let (year, month) = (self.month.year(), self.month.month());
            NaiveDate::from_ymd_opt(year, month, *day).is_some()
        });
        let mut by_day = vec![0; days.unwrap_or(28) as usize + 1];
        let (mut accounts, mut categories) = (HashMap::new(), HashMap::new());
        for Saved { entry, .. } in &self.entries {
            by_day[entry.date.day() as usize] += signed(entry);
            let spent = match entry.kind {
                Kind::Expense => entry.amount,
                Kind::Income => 0,
            };
            *accounts.entry(entry.account_id).or_insert(0) += spent;
            *categories.entry(entry.category_id).or_insert(0) += spent;
        }
        let mut sum = 0;
        for day in &mut by_day {
            sum += *day;
            *day = sum;
        }
        self.by_day = by_day;

        let shown = self.filter.account_id;
        let shown = |a: &&Account| shown.is_none_or(|id| id == a.id);
        let one = |a: &Account| Spent {
            name: a.name.clone(),
            color: Some(a.color.clone()),
            cents: accounts.get(&a.id).copied().unwrap_or(0),
            empty: !accounts.contains_key(&a.id),
        };
        self.by_account = self.accounts.iter().filter(shown).map(one).collect();
        self.by_account.sort_by_key(|s| (s.empty, -s.cents));
        let one = |(id, cents): (Option<i64>, i64)| Spent {
            name: id.map_or("no category", |_| self.category_name(id)).into(),
            color: None,
            cents,
            empty: false,
        };
        let mut by_category: Vec<_> = categories.into_iter().map(one).collect();
        by_category.retain(|s| s.cents > 0);
        by_category.sort_by(|a, b| b.cents.cmp(&a.cents).then_with(|| a.name.cmp(&b.name)));
        self.by_category = by_category;
    }

    pub fn account(&self, id: i64) -> Option<&Account> {
        self.accounts.iter().find(|account| account.id == id)
    }

    pub fn category_name(&self, id: Option<i64>) -> &str {
        let found = self.categories.iter().find(|c| Some(c.id) == id);
        found.map_or("", |category| &category.name)
    }

    pub fn current(&self) -> Option<&Saved> {
        self.entries.get(self.selected)
    }

    fn account_named(&self, name: &str) -> Option<&Account> {
        let key = name_key(name);
        self.accounts.iter().find(|a| name_key(&a.name) == key)
    }

    fn category_named(&self, name: &str) -> Option<&Category> {
        let key = name_key(name);
        self.categories.iter().find(|c| name_key(&c.name) == key)
    }

    // --- moving ----------------------------------------------------------------------

    pub fn go_to(&mut self, month: Month) {
        let before = std::mem::replace(&mut self.month, month);
        self.selected = 0;
        self.notice.clear();
        // The entry being edited is no longer on screen.
        if let Mode::Edit { .. } = self.mode {
            self.open_line(Mode::Add, String::new());
        }
        let done = self.load(None);
        if done.is_err() {
            self.month = before;
        }
        self.tell(done);
    }

    pub fn step(&mut self, months: i32) {
        if let Some(month) = self.month.plus(months) {
            self.go_to(month);
        }
    }

    pub fn select(&mut self, row: usize) {
        self.selected = row.min(self.entries.len().saturating_sub(1));
    }

    /// Shows an error, if it is one.
    fn tell<T>(&mut self, result: Outcome<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(text) => {
                self.notice = vec![piece(text, Tone::Bad)];
                None
            }
        }
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.notice = vec![piece(text, Tone::Muted)];
    }

    // --- the quick line --------------------------------------------------------------

    pub fn open_line(&mut self, mode: Mode, text: String) {
        (self.mode, self.line) = (mode, text);
        self.notice.clear();
    }

    /// Esc: leaves the line; with the line already empty, removes the filter.
    pub fn escape(&mut self) {
        let busy = !self.line.is_empty() || self.mode != Mode::Add;
        self.open_line(Mode::Add, String::new());
        if !busy && self.filter.is_active() {
            self.set_filter(Filter::default(), "");
        }
    }

    pub fn start_filter(&mut self) {
        self.open_line(Mode::Filter, self.filter_text.clone());
    }

    /// The selected entry in the line, without date or installments, as a new one.
    pub fn copy(&mut self) -> bool {
        let Some(saved) = self.current() else {
            return false;
        };
        let text = self.line_of(&saved.entry, false);
        self.open_line(Mode::Add, text);
        true
    }

    fn line_of(&self, entry: &Entry, with_date: bool) -> String {
        let account = self.account(entry.account_id).map_or("", |a| &a.name);
        let category = entry
            .category_id
            .map(|_| self.category_name(entry.category_id));
        let date = with_date.then_some(entry.date);
        build(
            entry.amount,
            entry.kind,
            &entry.description,
            account,
            category,
            date,
        )
    }

    /// Enter. Whether an entry was added.
    pub fn submit(&mut self) -> bool {
        let result = match self.mode {
            Mode::Filter => self.apply_filter().map(|()| false),
            Mode::Add => self.save_new(),
            Mode::Edit { id, scope } => self.save_edit(id, scope).map(|()| false),
        };
        self.tell(result).unwrap_or(false)
    }

    fn read_line(&self) -> Outcome<ParsedLine> {
        let line = parse(&self.line, self.today).map_err(|error| error.to_string())?;
        if let Mode::Edit { id, scope } = self.mode {
            if line.installments > 1 {
                return Err("the number of installments does not change when editing".into());
            }
            if line.has_date && self.reaches_many(id, scope) {
                let why = "the date only changes on a single entry: edit with 'only this'";
                return Err(why.into());
            }
        }
        Ok(line)
    }

    /// A scope larger than one entry: every installment or the upcoming months.
    fn reaches_many(&self, id: i64, scope: Scope) -> bool {
        let found = self.entries.iter().find(|saved| saved.id == id);
        found.is_some_and(|Saved { entry, .. }| match scope {
            Scope::OnlyThis => false,
            Scope::All => entry.installment.is_some(),
            Scope::Upcoming => entry.recurrence_group.is_some(),
        })
    }

    /// The line's account (required) and category. A new name is asked about first:
    /// `None` means that the question is open, and its answer submits the line again.
    fn resolve_names(&mut self, line: &ParsedLine) -> Outcome<Option<(i64, Option<Category>)>> {
        let name = line
            .account
            .as_deref()
            .ok_or("give the account with @name")?;
        let Some(account) = self.account_named(name).map(|account| account.id) else {
            self.question = Some(self.ask_color(name));
            return Ok(None);
        };
        let Some(name) = &line.category else {
            return Ok(Some((account, None)));
        };
        if let Some(category) = self.category_named(name) {
            return Ok(Some((account, Some(category.clone()))));
        }
        let title = format!("Create the category {name}?");
        self.question = Some(Question::yes_or_no(
            title,
            "",
            About::Category(name.clone()),
        ));
        Ok(None)
    }

    fn ask_color(&self, name: &str) -> Question {
        let is_free = |(color, _): &(&str, &str)| self.accounts.iter().all(|a| a.color != *color);
        let next = self.accounts.len() % ACCOUNT_COLORS.len();
        let choice = |(key, (color, label)): (char, &(&str, &str))| Choice {
            key,
            label: (*label).to_owned(),
            color: Some((*color).to_owned()),
        };
        let mut question = Question::new(
            format!("New account {name}: pick its color"),
            "",
            &[],
            About::AccountColor(name.to_owned()),
        );
        question.choices = ('1'..).zip(&ACCOUNT_COLORS).map(choice).collect();
        question.chosen = ACCOUNT_COLORS.iter().position(is_free).unwrap_or(next);
        question
    }

    fn save_new(&mut self) -> Outcome<bool> {
        let line = self.read_line()?;
        let Some((account_id, category)) = self.resolve_names(&line)? else {
            return Ok(false);
        };
        let monthly = category.as_ref().is_some_and(|c| c.recurring);
        if let Some(category) = category
            .as_ref()
            .filter(|_| monthly && line.installments > 1)
        {
            let (name, times) = (&category.name, line.installments);
            return Err(format!(
                "#{name} already repeats every month: remove the {times}x"
            ));
        }
        let group = self.db.new_group().map_err(not_saved)?;
        let category_id = category.map(|c| c.id);
        let mut new =
            generate(&line, account_id, category_id, &group).map_err(|e| e.to_string())?;
        if monthly {
            new[0].recurrence_group = Some(group);
        }
        let ids = self.db.insert(&new).map_err(not_saved)?;
        let notice = self.saved_text("saved: ", &line, account_id);
        self.line.clear();
        self.load(ids.first().copied())?;
        self.notice = notice;
        Ok(true)
    }

    fn save_edit(&mut self, id: i64, scope: Scope) -> Outcome<()> {
        let line = self.read_line()?;
        let Some((account_id, category)) = self.resolve_names(&line)? else {
            return Ok(());
        };
        let new = Entry {
            date: line.date,
            description: line.description.clone(),
            amount: line.amount,
            kind: line.kind,
            account_id,
            category_id: category.map(|c| c.id),
            installment: None,
            recurrence_group: None,
        };
        let mut notice = self.saved_text("edited: ", &line, account_id);
        let count = self.db.edit(id, &new, scope).map_err(not_saved)?;
        if count == 0 {
            return Err("this entry is no longer here: Esc leaves the edit".into());
        }
        if count > 1 {
            notice.push(piece(format!("   ({count} entries)"), Tone::Muted));
        }
        self.open_line(Mode::Add, String::new());
        self.load(Some(id))?;
        self.notice = notice;
        Ok(())
    }

    /// What Enter would do with the line, or why it cannot. The second value: it can.
    pub fn preview(&self) -> (Vec<Piece>, bool) {
        let muted = |text: &str| vec![piece(text, Tone::Muted)];
        let bad = |text: String| (vec![piece(text, Tone::Bad)], false);
        let empty = strip(&self.line).is_empty();
        if self.mode == Mode::Filter {
            return match self.resolve_filter() {
                _ if empty && self.filter.is_active() => (muted("Enter removes the filter"), true),
                _ if empty => (muted(FILTER_HINT), false),
                Ok(filter) => {
                    let mut pieces = muted("show only ");
                    pieces.extend(self.filter_label(filter));
                    (pieces, true)
                }
                Err(text) => bad(text),
            };
        }
        if empty {
            return (muted(HINT), false);
        }
        let line = match self.read_line() {
            Ok(line) => line,
            Err(text) => return bad(text),
        };
        let tone = tone_of(line.kind);
        let label = match self.mode {
            Mode::Edit { .. } => format!("edit: {}   ", line.kind.as_str()),
            _ => format!("{}   ", line.kind.as_str()),
        };
        let mut pieces = vec![piece(label, Tone::Muted), piece(amount(&line), tone)];
        if !line.description.is_empty() {
            pieces.push(piece(format!("   {}", line.description), Tone::Plain));
        }
        if let Some(name) = &line.category {
            let text = match self.category_named(name) {
                Some(category) => format!("   #{}", category.name),
                None => format!("   #{name} (new)"),
            };
            pieces.push(piece(text, Tone::Plain));
        }
        pieces.push(match &line.account {
            None => piece("   missing @account", Tone::Bad),
            Some(name) => match self.account_named(name) {
                Some(a) => piece(format!("   @{}", a.name), Tone::Account(a.color.clone())),
                None => piece(format!("   @{name} (new)"), Tone::Plain),
            },
        });
        pieces.push(piece(format!("   {}", self.period(&line)), Tone::Muted));
        (pieces, line.account.is_some())
    }

    fn period(&self, line: &ParsedLine) -> String {
        if let Mode::Edit { id, scope } = self.mode
            && self.reaches_many(id, scope)
        {
            return match scope {
                Scope::Upcoming => "this month and the upcoming ones, dates kept".into(),
                _ => "every installment, dates kept".into(),
            };
        }
        if line.installments > 1 {
            let short = |date: NaiveDate| {
                let name = Month::of(date).map_or("", month_name);
                format!("{}/{}", &name[..name.len().min(3)], date.year())
            };
            let last = installment_date(line.date, line.installments - 1);
            return match last {
                Some(last) => format!("{} to {}", short(line.date), short(last)),
                None => String::new(),
            };
        }
        let category = line
            .category
            .as_deref()
            .and_then(|c| self.category_named(c));
        let monthly = self.mode == Mode::Add && category.is_some_and(|c| c.recurring);
        let date = short_date(line.date);
        if monthly {
            format!("{date}, and every month")
        } else {
            date
        }
    }

    fn saved_text(&self, what: &str, line: &ParsedLine, account_id: i64) -> Vec<Piece> {
        let description = match line.description.as_str() {
            "" => "(no description)",
            text => text,
        };
        let account = self.account(account_id);
        let (name, color) = account.map_or(("", ""), |a| (&a.name, &a.color));
        vec![
            piece(what, Tone::Muted),
            piece(amount(line), tone_of(line.kind)),
            piece(format!("   {description}"), Tone::Plain),
            piece(format!("   @{name}"), Tone::Account(color.into())),
            piece(format!("   {}", self.period(line)), Tone::Muted),
        ]
    }

    /// Ways to go on with the line: what is shown and the whole line it becomes. A suggested
    /// account only counts after it is accepted.
    pub fn suggestions(&self) -> Vec<(String, String)> {
        let (before, word) = match self.line.rsplit_once(' ') {
            Some((before, word)) => (format!("{before} "), word),
            None => (String::new(), self.line.as_str()),
        };
        let matches = |name: &str, typed: &str| name_key(name).starts_with(&name_key(typed));
        let names: Vec<&str> = match word.chars().next() {
            Some('@') => self.accounts.iter().map(|a| a.name.as_str()).collect(),
            Some('#') => self.categories.iter().map(|c| c.name.as_str()).collect(),
            _ => vec![],
        };
        if !names.is_empty() {
            let (sign, typed) = word.split_at(1);
            let found = names.into_iter().filter(|name| matches(name, typed));
            // A complete name needs no suggestion.
            let found = found.filter(|name| name_key(name) != name_key(typed));
            let found =
                found.map(|name| (format!("{sign}{name}"), format!("{before}{sign}{name} ")));
            return found.take(4).collect();
        }
        let Some((amount, what)) = self.line.split_once(' ') else {
            return vec![];
        };
        if self.mode != Mode::Add || strip(what).is_empty() || what.contains(['@', '#']) {
            return vec![];
        }
        let found = self
            .used
            .iter()
            .filter(|used| matches(&used.description, strip(what)));
        let whole = |used: &Used| {
            let mut text = used.description.clone();
            if used.category_id.is_some() {
                text = format!("{text} #{}", self.category_name(used.category_id));
            }
            let account = self.account(used.account_id).map_or("", |a| &a.name);
            let shown = format!("{text} @{account}");
            (shown.clone(), format!("{amount} {shown}"))
        };
        found.map(whole).take(4).collect()
    }

    // --- filter -------------------------------------------------------------

    fn resolve_filter(&self) -> Outcome<Filter> {
        let typed = parse_filter(&self.line).map_err(|error| error.to_string())?;
        let account = |name: &str| self.account_named(name).map(|a| a.id);
        let category = |name: &str| self.category_named(name).map(|c| c.id);
        if let Some(name) = &typed.either {
            let (account_id, category_id) = (account(name), category(name));
            return match (account_id, category_id) {
                (Some(_), Some(_)) => Err(format!(
                    "there is an account and a category {name}: use @{name} or #{name}"
                )),
                (None, None) => Err(format!("there is no account or category {name}")),
                _ => Ok(Filter {
                    account_id,
                    category_id,
                }),
            };
        }
        let mut filter = Filter::default();
        if let Some(name) = &typed.account {
            let id = account(name).ok_or_else(|| format!("there is no account {name}"))?;
            filter.account_id = Some(id);
        }
        if let Some(name) = &typed.category {
            let id = category(name).ok_or_else(|| format!("there is no category {name}"))?;
            filter.category_id = Some(id);
        }
        Ok(filter)
    }

    fn apply_filter(&mut self) -> Outcome<()> {
        let filter = self.resolve_filter()?;
        let text = strip(&self.line).to_owned();
        self.open_line(Mode::Add, String::new());
        self.set_filter(filter, &text);
        Ok(())
    }

    fn set_filter(&mut self, filter: Filter, text: &str) {
        (self.filter, self.filter_text, self.selected) = (filter, text.to_owned(), 0);
        let done = self.load(None);
        self.tell(done);
    }

    pub fn filter_label(&self, filter: Filter) -> Vec<Piece> {
        let account = filter.account_id.and_then(|id| self.account(id));
        let account =
            account.map(|a| piece(format!("@{} ", a.name), Tone::Account(a.color.clone())));
        let category = filter.category_id.map(|_| {
            let name = self.category_name(filter.category_id);
            piece(format!("#{name}"), Tone::Plain)
        });
        account.into_iter().chain(category).collect()
    }

    // --- the selected entry ------------------------------------------------------------

    pub fn ask_delete(&mut self) {
        let Some(id) = self.current().map(|saved| saved.id) else {
            return;
        };
        if !self.ask_scope(Action::Delete) {
            let title = "delete this entry?".to_owned();
            self.question = Some(Question::yes_or_no(title, "", About::Delete(id)));
        }
    }

    pub fn ask_edit(&mut self) {
        let Some(id) = self.current().map(|saved| saved.id) else {
            return;
        };
        if !self.ask_scope(Action::Edit) {
            self.start_edit(id, Scope::OnlyThis);
        }
    }

    pub fn ask_rename(&mut self) {
        let Some(id) = self.current().map(|saved| saved.id) else {
            return;
        };
        if !self.ask_scope(Action::Rename) {
            self.start_rename(id, Scope::OnlyThis);
        }
    }

    /// "Only this one or all?" for installments, "only this month or the upcoming
    /// ones?" for monthly entries. False for a plain entry: there is nothing to ask.
    fn ask_scope(&mut self, action: Action) -> bool {
        let Some(Saved { id, entry }) = self.current() else {
            return false;
        };
        let name = match action {
            Action::Delete => "Delete",
            Action::Edit => "Edit",
            Action::Rename => "Rename",
        };
        let question = if let Some(i) = &entry.installment {
            let (number, total) = (i.number, i.total);
            Question::new(
                format!("{name} installment {number}/{total}: only this one or all?"),
                "",
                &[('a', "All"), ('o', "Only this")],
                About::Scope(action, *id, [Scope::All, Scope::OnlyThis]),
            )
        } else if entry.recurrence_group.is_some() {
            Question::new(
                format!("{name} an entry that repeats every month"),
                "Only this month, or this and the upcoming ones?",
                &[('o', "Only this month"), ('u', "This and upcoming")],
                About::Scope(action, *id, [Scope::OnlyThis, Scope::Upcoming]),
            )
        } else {
            return false;
        };
        self.question = Some(question);
        true
    }

    fn start_edit(&mut self, id: i64, scope: Scope) {
        let with_date = !self.reaches_many(id, scope);
        let found = self.entries.iter().find(|saved| saved.id == id);
        if let Some(text) = found.map(|saved| self.line_of(&saved.entry, with_date)) {
            self.open_line(Mode::Edit { id, scope }, text);
        }
    }

    fn start_rename(&mut self, id: i64, scope: Scope) {
        let found = self.entries.iter().find(|saved| saved.id == id);
        let Some(description) = found.map(|saved| saved.entry.description.clone()) else {
            return;
        };
        let choices = [('\n', "Save"), ('\u{1b}', "Cancel")];
        let about = About::Description(id, scope);
        let mut question = Question::new("New description".into(), "", &choices, about);
        question.text = Some(description);
        self.question = Some(question);
    }

    /// Turns "every month" on or off for the category of the selected entry.
    pub fn ask_monthly(&mut self) {
        let Some(Saved { id, entry }) = self.current().cloned() else {
            return;
        };
        let found = self
            .categories
            .iter()
            .find(|c| Some(c.id) == entry.category_id);
        let Some(category) = found.cloned() else {
            self.say("This entry has no category (#name).");
            return;
        };
        let name = &category.name;
        let (title, body) = match (category.recurring, &entry.installment) {
            (true, _) => (
                format!("Stop marking #{name} as every month?"),
                "New entries do not repeat. The ones already repeating go on until you delete \
                 them (d).",
            ),
            (false, None) => (
                format!("Repeat the entries of #{name} every month?"),
                "This entry becomes the start of the repetition.",
            ),
            (false, _) => (format!("Repeat the entries of #{name} every month?"), ""),
        };
        self.question = Some(Question::yes_or_no(
            title,
            body,
            About::Monthly { id, category },
        ));
    }

    // --- answers -----------------------------------------------------------------------

    pub fn cancel(&mut self) {
        let Some(question) = self.question.take() else {
            return;
        };
        match question.about {
            About::AccountColor(_) | About::Category(_) => {
                self.say("cancelled: nothing was saved");
            }
            // The question about repeating: Esc means no, as in "No".
            About::Repeat(name) => {
                self.create_category(&name, false);
            }
            _ => {}
        }
    }

    /// Whether the answer ended up adding an entry.
    pub fn answer(&mut self, choice: usize) -> bool {
        let Some(question) = self.question.take() else {
            return false;
        };
        let yes = choice == 0;
        match question.about {
            About::AccountColor(name) => {
                let color = ACCOUNT_COLORS[choice.min(ACCOUNT_COLORS.len() - 1)].0;
                let made = self.db.create_account(&name, color).map_err(not_saved);
                return self.tell(made).is_some() && self.go_on();
            }
            About::Category(name) if yes => {
                let title = format!("Repeat the entries of {name} every month?");
                let body = "Rent, internet, salary...";
                self.question = Some(Question::yes_or_no(title, body, About::Repeat(name)));
            }
            About::Category(_) => self.say("cancelled: nothing was saved"),
            About::Repeat(name) => return self.create_category(&name, yes),
            About::Delete(id) if yes => self.delete(id, Scope::OnlyThis),
            About::Scope(action, id, scopes) => {
                let scope = scopes[choice.min(1)];
                match action {
                    Action::Delete => self.delete(id, scope),
                    Action::Edit => self.start_edit(id, scope),
                    Action::Rename => self.start_rename(id, scope),
                }
            }
            About::Exchange => {
                let wants = [Want::Export, Want::Import, Want::Compare];
                self.want(wants[choice.min(2)]);
            }
            About::Join(file) if yes => self.join(&file),
            About::Report { export: true } if yes => self.want(Want::Export),
            About::Description(id, scope) if yes => {
                let text = question.text.unwrap_or_default();
                if !strip(&text).is_empty() {
                    let done = self.db.rename(id, &text, scope).map_err(not_saved);
                    let done = done.and_then(|_| self.load(Some(id)));
                    self.tell(done);
                }
            }
            About::Monthly { id, category } if yes => {
                let done = self.set_monthly(id, &category);
                self.tell(done);
            }
            _ => {}
        }
        false
    }

    /// The names of the line are read again and the line submitted once more.
    fn go_on(&mut self) -> bool {
        let done = self.load(self.current().map(|saved| saved.id));
        self.tell(done).is_some() && self.submit()
    }

    fn create_category(&mut self, name: &str, monthly: bool) -> bool {
        let made = self.db.create_category(name, monthly).map_err(not_saved);
        self.tell(made).is_some() && self.go_on()
    }

    fn delete(&mut self, id: i64, scope: Scope) {
        let found = self.entries.iter().find(|saved| saved.id == id);
        let name = found.map(|saved| saved.entry.description.clone());
        let done = self.db.delete(id, scope).map_err(not_saved);
        let done = done.and_then(|count| self.load(None).map(|()| count));
        if let Some(count) = self.tell(done) {
            let name = name.filter(|name| !name.is_empty());
            let name = name.unwrap_or_else(|| "the entry".into());
            self.say(match count {
                1 => format!("deleted: {name}"),
                _ => format!("deleted: {name} ({count} entries)"),
            });
        }
    }

    fn set_monthly(&mut self, id: i64, category: &Category) -> Outcome<()> {
        let on = !category.recurring;
        self.db.set_recurring(category.id, on).map_err(not_saved)?;
        if on {
            self.db.make_recurring(id).map_err(not_saved)?;
        }
        self.load(Some(id))?;
        let name = &category.name;
        self.say(match on {
            true => format!("#{name} now repeats every month."),
            false => format!("#{name} no longer repeats for new entries."),
        });
        Ok(())
    }

    // --- the data as a whole -------------------------------------------------------------

    pub fn backup(&mut self, now: NaiveDateTime) {
        let done = self.db.backup(now);
        let done = done.map_err(|error| format!("could not make the backup: {error}"));
        if let Some(made) = self.tell(done) {
            self.say(match made {
                Some(file) => format!("Backup saved to {}", file.display()),
                None => "Sample data: there is no file to copy.".into(),
            });
        }
    }

    // --- exchange between devices -----------------------------------------------

    pub fn ask_exchange(&mut self) {
        self.question = Some(Question::new(
            "Data between devices".into(),
            "Export here and import the file on the other device. Importing joins the data: \
             what only exists here stays, and the latest change of each entry counts.",
            &[('e', "Export"), ('i', "Import"), ('c', "Compare")],
            About::Exchange,
        ));
    }

    fn want(&mut self, want: Want) {
        // A file of made-up entries could end up among the real ones.
        if want == Want::Export && self.db.path().is_none() {
            self.say("This is sample data: there is nothing to export.");
            return;
        }
        self.wanted = Some(want);
        self.say("choose the file in the window that opens");
    }

    /// Suggested name for the exported file.
    pub fn export_name(&self) -> String {
        format!("kotsu-{}.json", self.today)
    }

    /// The person chose the file.
    pub fn use_file(&mut self, want: Want, file: PathBuf, now: NaiveDateTime) {
        self.notice.clear();
        let done = match want {
            Want::Export => self.export(file, now),
            Want::Import => self.ask_join(file),
            Want::Compare => self.compare_with(&file),
        };
        self.tell(done);
    }

    fn export(&mut self, mut file: PathBuf, now: NaiveDateTime) -> Outcome<()> {
        // Some systems do not add it, and then the file would not show when importing.
        if file.extension().is_none() {
            file.set_extension("json");
        }
        let done = self.db.export(&file, now);
        let code = done.map_err(|error| format!("could not write the file: {error}"))?;
        let body = format!(
            "{}\n\nTake this file to the other device and import it there.\nCheck code: {code}",
            file.display()
        );
        self.report("Data exported", &body, false);
        Ok(())
    }

    /// Says what importing would do before doing it.
    fn ask_join(&mut self, file: PathBuf) -> Outcome<()> {
        let there = read_file(&file).map_err(not_imported)?;
        let here = self.db.state().map_err(not_imported)?;
        let after = merge(&here, &there);
        if after == here {
            // Still imported: the next change here has to come after all of the file's.
            self.db.import(&file).map_err(not_imported)?;
            let title = "Nothing to import";
            self.report_exchange(
                title,
                "This device already has everything the file brings.",
                &there,
            )?;
            return Ok(());
        }
        let body = format!(
            "{}\n\n{}\nA copy of the data is kept before anything changes.",
            file.display(),
            changes(
                &summarize(&here, &after),
                "to add",
                "to change",
                "to remove"
            )
        );
        let choices = [('i', "Import"), ('n', "Cancel")];
        let title = "Import this file?".to_owned();
        self.question = Some(Question::new(title, &body, &choices, About::Join(file)));
        Ok(())
    }

    fn join(&mut self, file: &Path) {
        let done = self.import(file);
        self.tell(done);
    }

    fn import(&mut self, file: &Path) -> Outcome<()> {
        // Read before, in case the file is on a drive that is removed right after.
        let there = read_file(file).map_err(not_imported)?;
        let summary = self.db.import(file).map_err(not_imported)?;
        // An open edit may be of an entry that changed or is gone.
        self.open_line(Mode::Add, String::new());
        let filter = self.filter;
        let accounts = self.db.accounts().map_err(|error| error.to_string())?;
        if filter
            .account_id
            .is_some_and(|id| accounts.iter().all(|a| a.id != id))
        {
            (self.filter, self.filter_text) = (Filter::default(), String::new());
        }
        self.load(self.current().map(|saved| saved.id))?;
        let body = changes(&summary, "added", "changed", "removed");
        self.report_exchange("Data imported", &body, &there)
    }

    /// Adds whether the other device now lacks something.
    fn report_exchange(&mut self, title: &str, body: &str, there: &State) -> Outcome<()> {
        let here = self.db.state().map_err(|error| error.to_string())?;
        let found = compare(&here, there);
        let code = &found.code_here;
        if found.is_equal() {
            let body = format!("{body}\n\nBoth devices have the same data.\nCheck code: {code}");
            self.report(title, &body, false);
        } else {
            let body = format!(
                "{body}\n\nThe other device does not have everything that is here yet: export \
                 from here and import there."
            );
            self.report(title, &body, true);
        }
        Ok(())
    }

    fn compare_with(&mut self, file: &Path) -> Outcome<()> {
        let there = read_file(file).map_err(|error| error.to_string())?;
        let here = self.db.state().map_err(|error| error.to_string())?;
        let found = compare(&here, &there);
        if found.is_equal() {
            let body = format!("Both have the same data.\nCheck code: {}", found.code_here);
            self.report("Equal", &body, false);
            return Ok(());
        }
        let list = |title: &str, side: &State, entries: &[&state::Entry]| {
            let lines = entries.iter().map(|entry| describe(entry, side)).collect();
            section(title, lines)
        };
        let both = found.different.iter();
        let both = both.map(|(a, b)| {
            format!(
                "{}\n      in the file: {}",
                describe(a, &here),
                describe(b, &there)
            )
        });
        let body = [
            list("Only here", &here, &found.only_here),
            list("Only in the file", &there, &found.only_there),
            section("Different", both.collect()),
        ];
        let mut body = body.concat();
        if body.is_empty() {
            body = "The entries are the same. The difference is in accounts, categories, monthly \
                    series or deletions not exchanged yet."
                .into();
        }
        self.report("The data is different", body.trim_end(), false);
        Ok(())
    }

    fn report(&mut self, title: &str, body: &str, export: bool) {
        let choices: &[(char, &str)] = match export {
            true => &[('e', "Export"), ('c', "Close")],
            false => &[('c', "Close")],
        };
        self.notice.clear();
        let about = About::Report { export };
        self.question = Some(Question::new(title.into(), body, choices, about));
    }

    /// The same code on two devices means the same data.
    pub fn verify(&mut self) {
        let code = self.db.check_code().map_err(|error| error.to_string());
        if let Some(code) = self.tell(code) {
            self.say(format!("Check code: {code}"));
        }
    }
}

fn not_saved(error: kotsu_storage::Error) -> String {
    format!("nothing was saved: {error}")
}

fn not_imported(error: kotsu_storage::Error) -> String {
    format!("nothing was imported: {error}")
}

fn changes(summary: &Summary, added: &str, changed: &str, removed: &str) -> String {
    let counts = [
        (summary.added, added),
        (summary.changed, changed),
        (summary.removed, removed),
    ];
    let counts = counts.map(|(count, what)| format!("{count} {what}"));
    format!("Entries: {}.", counts.join(", "))
}

/// Some lines under a title; the rest is only counted. Nothing without lines.
fn section(title: &str, lines: Vec<String>) -> String {
    const SHOWN: usize = 5;
    if lines.is_empty() {
        return String::new();
    }
    let mut text = format!("{title} ({}):\n", lines.len());
    for line in lines.iter().take(SHOWN) {
        text += &format!("   {line}\n");
    }
    if lines.len() > SHOWN {
        text += &format!("   … and {} more\n", lines.len() - SHOWN);
    }
    text + "\n"
}

pub fn signed(entry: &Entry) -> i64 {
    match entry.kind {
        Kind::Income => entry.amount,
        Kind::Expense => -entry.amount,
    }
}

fn tone_of(kind: Kind) -> Tone {
    match kind {
        Kind::Income => Tone::Income,
        Kind::Expense => Tone::Expense,
    }
}

fn amount(line: &ParsedLine) -> String {
    let one = format_cents(line.amount);
    match line.installments {
        1 => one,
        times => format!("{times}x of {one} = {}", format_cents(line.total())),
    }
}

/// What an entry carries besides its description: `2/10`, or the sign of the monthly ones.
pub fn note(entry: &Entry) -> String {
    match &entry.installment {
        Some(i) => format!("{}/{}", i.number, i.total),
        None if entry.recurrence_group.is_some() => "every month".into(),
        None => String::new(),
    }
}
