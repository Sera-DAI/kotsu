//! The window driven by keys and mouse, without opening one: each call is one frame. Sample
//! data only, in memory or in a temporary folder.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;

use eframe::egui::{Context, Event as Input, Key, Modifiers, PointerButton, RawInput, Rect};
use eframe::egui::{pos2, vec2};
use kotsu_domain::entry::Saved;
use kotsu_domain::month::Month;
use kotsu_storage::folders::Folders;
use kotsu_storage::lock;

use crate::app::{App, Event, Scene};
use crate::ledger::{Mode, Tone};
use crate::{NaiveDate, Stage, Window, fonts};

struct Screen {
    ctx: Context,
    window: Window,
    time: f64,
    today: NaiveDate,
}

impl Screen {
    /// On December 25th, 2026, without effects.
    fn open(folders: Option<Folders>) -> Self {
        let today = NaiveDate::from_ymd_opt(2026, 12, 25).unwrap();
        let ctx = Context::default();
        ctx.set_fonts(fonts());
        let window = Window::new(folders, today);
        let mut screen = Screen {
            ctx,
            window,
            time: 0.0,
            today,
        };
        if let Stage::Open(app) = &mut screen.window.stage {
            app.settings.motion = false;
            app.scene = Scene::Main;
        }
        screen.frame(vec![]);
        screen.frame(vec![]);
        screen
    }

    fn sample() -> Self {
        Self::open(None)
    }

    fn app(&mut self) -> &mut App {
        match &mut self.window.stage {
            Stage::Open(app) => app,
            Stage::Trouble(trouble) => panic!("{}", trouble.text),
        }
    }

    fn frame(&mut self, events: Vec<Input>) {
        self.time += 0.05;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1180.0, 760.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (window, today) = (&mut self.window, self.today);
        let mut output = self.ctx.run_ui(input, |ui| window.frame(ui, today));
        output.textures_delta.clear(); // nothing is painted here
    }

    fn key(&mut self, key: Key) {
        let event = |pressed| Input::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let mut events = vec![event(true)];
        // The system also sends the letter as text.
        let text = match key {
            Key::Slash => "/".to_owned(),
            _ if key.name().len() == 1 => key.name().to_lowercase(),
            _ => String::new(),
        };
        if !text.is_empty() {
            events.push(Input::Text(text));
        }
        events.push(event(false));
        self.frame(events);
        self.frame(vec![]);
    }

    fn text(&mut self, text: &str) {
        self.frame(vec![Input::Text(text.into())]);
        self.frame(vec![]);
    }

    /// Types a line in the quick line and presses Enter.
    fn log(&mut self, line: &str) {
        self.key(Key::L);
        self.text(line);
        self.key(Key::Enter);
    }

    fn click(&mut self, x: f32, y: f32) {
        let pos = pos2(x, y);
        self.frame(vec![Input::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Input::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.frame(vec![]);
    }

    fn current(&mut self) -> Saved {
        self.app().ledger.current().unwrap().clone()
    }

    fn count(&mut self) -> usize {
        self.app().ledger.entries.len()
    }

    fn notice(&mut self) -> String {
        self.app()
            .ledger
            .notice
            .iter()
            .map(|(text, _)| text.as_str())
            .collect()
    }

    /// Selects the first entry with this description.
    fn pick(&mut self, description: &str) {
        let entries = &self.app().ledger.entries;
        let row = entries
            .iter()
            .position(|e| e.entry.description == description)
            .unwrap();
        self.app().select(row);
    }
}

#[test]
fn an_entry_is_typed_completed_and_saved_with_the_keyboard() {
    let mut s = Screen::sample();
    let before = s.count();
    s.key(Key::L);
    assert_eq!(
        s.app().ledger.line,
        "",
        "the l that opens the line is not typed in it"
    );
    s.text("45,90 gro");
    s.key(Key::Tab);
    assert_eq!(s.app().ledger.line, "45,90 groceries #food @nubank");
    s.text("!");
    assert_eq!(
        s.app().ledger.line,
        "45,90 groceries #food @nubank!",
        "the cursor is at the end"
    );
    s.key(Key::Backspace);
    s.key(Key::Enter);
    assert_eq!((s.count(), s.app().ledger.line.as_str()), (before + 1, ""));
    let saved = s.current().entry;
    assert_eq!((saved.amount, saved.date), (4590, s.today));
    assert_eq!(
        s.notice(),
        "saved: 45,90   groceries   @nubank   25/12/2026"
    );
    // The line stays open for the next one.
    s.text("7 tea @it");
    s.key(Key::Tab);
    s.key(Key::Enter);
    assert_eq!(s.count(), before + 2);
}

#[test]
fn letters_typed_in_the_line_are_not_shortcuts() {
    let mut s = Screen::sample();
    s.key(Key::L);
    for key in [Key::D, Key::M, Key::G, Key::Slash] {
        s.key(key);
    }
    assert_eq!(s.app().ledger.line, "dmg/");
    assert!(s.app().ledger.question.is_none() && s.app().settings.glow);
    s.key(Key::Escape);
    s.key(Key::ArrowLeft);
    let month = s.app().ledger.month;
    assert_eq!((s.app().ledger.line.as_str(), month.month()), ("", 11));
}

#[test]
fn a_line_that_cannot_be_saved_says_why_and_stays() {
    let mut s = Screen::sample();
    let before = s.count();
    for (line, why) in [("45 tea", "give the account"), ("tea @itau", "amount")] {
        s.key(Key::L);
        s.text(line);
        s.key(Key::Enter);
        assert!(s.notice().contains(why), "{}", s.notice());
        assert_eq!(s.app().ledger.line, line);
        assert_eq!(s.count(), before);
        s.key(Key::Escape);
    }
    s.log("50 internet #home @inter 3x");
    assert!(
        s.notice()
            .contains("already repeats every month: remove the 3x")
    );
    assert_eq!(s.count(), before);
}

#[test]
fn a_new_account_and_a_new_category_are_asked_about() {
    let mut s = Screen::sample();
    let before = s.count();
    s.log("30 book #study @wallet");
    // Colors already used are not suggested: blue is the first free one.
    assert_eq!(s.app().ledger.question.as_ref().unwrap().chosen, 2);
    s.key(Key::ArrowRight);
    s.key(Key::Enter);
    s.key(Key::Y); // create the category
    s.key(Key::Y); // every month
    assert!(s.app().ledger.question.is_none());
    assert_eq!(s.count(), before + 1);
    let saved = s.current().entry;
    assert!(saved.recurrence_group.is_some());
    let account = s.app().ledger.account(saved.account_id).unwrap().clone();
    assert_eq!(
        (account.name.as_str(), account.color.as_str()),
        ("wallet", "#e8c547")
    );
    s.key(Key::Escape);
    s.key(Key::ArrowRight);
    s.pick("book");

    // Giving up on the way saves nothing and keeps the line.
    s.log("30 pen @nowhere");
    s.key(Key::Escape);
    assert_eq!(s.app().ledger.line, "30 pen @nowhere");
    assert!(s.notice().contains("nothing was saved"));
}

#[test]
fn deleting_asks_first() {
    let mut s = Screen::sample();
    let before = s.count();
    s.pick("pharmacy");
    s.key(Key::D);
    s.key(Key::N);
    assert_eq!(s.count(), before);
    s.key(Key::D);
    s.key(Key::Y);
    assert_eq!(s.count(), before - 1);
    assert_eq!(s.notice(), "deleted: pharmacy");
}

#[test]
fn a_deletion_in_its_effect_happens_even_if_something_else_comes_first() {
    let mut s = Screen::sample();
    s.app().settings.motion = true;
    let before = s.count();
    s.pick("pharmacy");
    s.key(Key::D);
    s.key(Key::Y);
    assert_eq!((s.count(), s.app().event), (before, Event::Deleting));
    s.key(Key::ArrowDown);
    assert_eq!(s.count(), before - 1);
    s.pick("movies");
    s.key(Key::D);
    s.key(Key::Y);
    for _ in 0..10 {
        s.frame(vec![]);
    }
    assert_eq!(s.count(), before - 2);
}

#[test]
fn installments_ask_only_this_one_or_all() {
    let mut s = Screen::sample();
    s.pick("headphones");
    assert_eq!(s.current().entry.installment.unwrap().number, 3);
    s.key(Key::E);
    s.key(Key::Enter); // all is the default
    assert_eq!(
        s.app().ledger.line,
        "289,90 headphones #fun @nubank",
        "no date for many"
    );
    s.text(" 10/12");
    s.key(Key::Enter);
    assert!(
        s.notice()
            .contains("the date only changes on a single entry")
    );
    for _ in 0..6 {
        s.key(Key::Backspace);
    }
    s.key(Key::Enter);
    assert!(s.notice().ends_with("(6 entries)"), "{}", s.notice());
    s.key(Key::D);
    s.key(Key::O);
    s.key(Key::ArrowLeft);
    s.pick("headphones");
    s.key(Key::D);
    s.key(Key::A);
    assert_eq!(s.notice(), "deleted: headphones (5 entries)");
}

#[test]
fn a_monthly_entry_changes_from_this_month_on() {
    let mut s = Screen::sample();
    s.pick("rent");
    s.key(Key::R);
    s.key(Key::U);
    s.text(" new");
    s.key(Key::Enter);
    assert_eq!(s.current().entry.description, "rent new");
    s.key(Key::ArrowRight);
    s.pick("rent new");
    s.key(Key::ArrowLeft);
    s.key(Key::ArrowLeft);
    s.pick("rent");
}

#[test]
fn copy_edit_and_every_month() {
    let mut s = Screen::sample();
    let before = s.count();
    s.pick("pharmacy");
    s.key(Key::C);
    assert_eq!(s.app().ledger.line, "45,90 pharmacy @nubank");
    s.key(Key::Enter);
    assert_eq!((s.count(), s.current().entry.date), (before + 1, s.today));
    s.key(Key::Escape);

    s.key(Key::E);
    assert_eq!(s.app().ledger.line, "45,90 pharmacy @nubank 25/12/2026");
    s.text("!");
    s.key(Key::Backspace);
    s.text(" #food");
    s.key(Key::Enter);
    assert_eq!(s.app().ledger.mode, Mode::Add);
    assert!(s.notice().starts_with("edited: 45,90   pharmacy"));
    // The keys belong to the list again.
    s.key(Key::M);
    s.key(Key::Y);
    assert!(s.current().entry.recurrence_group.is_some());
    s.key(Key::ArrowRight);
    s.pick("pharmacy");
}

#[test]
fn the_filter_applies_to_everything_and_esc_removes_it() {
    let mut s = Screen::sample();
    let all = s.count();
    s.key(Key::Slash);
    s.text("nowhere");
    s.key(Key::Enter);
    assert!(
        s.notice()
            .contains("there is no account or category nowhere")
    );
    s.key(Key::Escape);
    s.key(Key::Slash);
    s.text("NUBANK");
    s.key(Key::Enter);
    let ledger = &s.app().ledger;
    assert!(ledger.entries.len() < all && ledger.by_account.len() == 1);
    assert_eq!(*ledger.by_day.last().unwrap(), -ledger.totals.expenses);
    s.key(Key::Escape);
    assert_eq!(s.count(), all);
}

#[test]
fn the_sums_on_screen_agree() {
    let mut s = Screen::sample();
    for _ in 0..3 {
        let ledger = &s.app().ledger;
        assert_eq!(*ledger.by_day.last().unwrap(), ledger.totals.balance());
        for list in [&ledger.by_account, &ledger.by_category] {
            assert_eq!(
                list.iter().map(|x| x.cents).sum::<i64>(),
                ledger.totals.expenses
            );
        }
        let shown = ledger
            .listed
            .iter()
            .find(|(month, _)| *month == ledger.month)
            .unwrap();
        assert_eq!(shown.1, ledger.totals.balance());
        s.key(Key::ArrowLeft);
    }
    assert_eq!(s.app().ledger.by_day.len(), 31, "September");
}

#[test]
fn the_mouse_does_it_all_too() {
    let mut s = Screen::sample();
    s.click(120.0, 116.0); // October: two months back, first in the side panel
    assert_eq!(s.app().ledger.month, Month::new(2026, 10).unwrap());
    s.click(120.0, 196.0);
    let before = s.count();
    s.click(600.0, 367.0); // second row
    assert_eq!(s.app().ledger.selected, 1);
    s.click(1138.0, 329.0); // bin of the first row, then "Yes"
    assert!(s.app().ledger.question.is_some());
    s.click(1068.0, 329.0);
    assert_eq!(s.count(), before - 1);
    s.click(600.0, 688.0); // the quick line
    s.text("10 tea @inter");
    s.click(1108.0, 688.0); // SAVE
    assert_eq!(s.current().entry.description, "tea");
}

#[test]
fn the_complete_opening_runs_once_a_day() {
    let folder = tempfile::tempdir().unwrap();
    let folders = Folders {
        base: folder.path().into(),
        fixed: None,
    };
    let day = |d| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
    let scene = |day| match &Window::new(Some(folders.clone()), day).stage {
        Stage::Open(app) => app.scene,
        Stage::Trouble(trouble) => panic!("{}", trouble.text),
    };
    assert_eq!(scene(day(25)), Scene::Logo);
    assert_eq!(scene(day(25)), Scene::Main);
    assert_eq!(scene(day(26)), Scene::Logo);

    let mut s = Screen::sample();
    s.app().settings.motion = true;
    s.key(Key::I);
    for _ in 0..200 {
        s.frame(vec![]);
    }
    assert_eq!((s.app().scene, s.app().event), (Scene::Main, Event::Still));
}

#[test]
fn entries_stay_on_disk_and_the_lock_is_let_go() {
    let folder = tempfile::tempdir().unwrap();
    let folders = Folders {
        base: folder.path().into(),
        fixed: None,
    };
    let mut s = Screen::open(Some(folders.clone()));
    s.log("10 tea @itau");
    s.key(Key::Enter);
    assert_eq!(s.count(), 1);
    s.key(Key::Escape);
    s.key(Key::B);
    assert!(s.notice().starts_with("Backup saved to"));

    // A second one says who has it and opens only if told to.
    let second = Window::new(Some(folders.clone()), s.today);
    let Stage::Trouble(trouble) = &second.stage else {
        panic!("it opened")
    };
    assert!(trouble.can_force && trouble.text.contains("already open on this computer"));
    drop(second);
    drop(s);
    assert!(!folders.data().join(lock::NAME).exists());
    let mut s = Screen::open(Some(folders.clone()));
    assert_eq!(s.current().entry.description, "tea");
    drop(s);

    fs::write(folders.data().join("kotsu (1).sqlite"), "").unwrap();
    let window = Window::new(Some(folders), NaiveDate::default());
    let Stage::Trouble(trouble) = &window.stage else {
        panic!("it opened")
    };
    assert!(trouble.text.contains("kotsu (1).sqlite"));
}

#[test]
fn a_file_that_is_not_a_database_is_explained_and_not_touched() {
    let folder = tempfile::tempdir().unwrap();
    let folders = Folders {
        base: folder.path().into(),
        fixed: Some(folder.path().into()),
    };
    let file = folder.path().join("kotsu.sqlite");
    let content = "not a database, but long enough to look like a file with data".repeat(9);
    fs::write(&file, &content).unwrap();
    let mut s = Screen::open(Some(folders));
    s.frame(vec![]);
    let Stage::Trouble(trouble) = &s.window.stage else {
        panic!("it opened")
    };
    assert!(!trouble.can_force);
    assert_eq!(fs::read_to_string(&file).unwrap(), content);
    assert!(!folder.path().join(lock::NAME).exists());
}

#[test]
fn a_month_with_thousands_of_entries_draws_only_what_is_seen() {
    let folder = tempfile::tempdir().unwrap();
    let folders = Folders {
        base: folder.path().into(),
        fixed: None,
    };
    let mut s = Screen::open(Some(folders.clone()));
    s.log("10 tea @itau");
    s.key(Key::Enter);
    let entry = s.current().entry;
    drop(s);
    let mut db = kotsu_storage::Database::open(&folders.database()).unwrap();
    db.insert(&vec![entry; 5000]).unwrap();
    drop(db);
    let mut s = Screen::open(Some(folders));
    s.key(Key::End);
    assert_eq!(s.app().ledger.selected, 5000);
    let start = std::time::Instant::now();
    for _ in 0..10 {
        s.frame(vec![]);
    }
    assert!(start.elapsed().as_millis() < 1000, "{:?}", start.elapsed());
}

#[test]
fn the_preview_shows_what_enter_would_do() {
    let mut s = Screen::sample();
    s.key(Key::L);
    s.text("120 fridge #home2 @itau 10x 31/12");
    let (pieces, ready) = s.app().ledger.preview();
    let text: String = pieces.iter().map(|(text, _)| text.as_str()).collect();
    assert!(ready);
    assert_eq!(
        text,
        "expense   10x of 120,00 = 1.200,00   fridge   #home2 (new)   @itau   Dec/2026 to Sep/2027"
    );
    assert_eq!(pieces[4].1, Tone::Account("#ff7a00".into()));
}

#[test]
fn with_the_data_in_a_synced_folder_backups_stay_on_this_computer() {
    let folder = tempfile::tempdir().unwrap();
    let folders = Folders {
        base: folder.path().join("local"),
        fixed: None,
    };
    let drive = folder.path().join("drive");
    folders.move_to(&drive).unwrap();
    let mut s = Screen::open(Some(folders.clone()));
    s.key(Key::B);
    assert!(drive.join("kotsu.sqlite").exists() && !drive.join("backups").exists());
    assert_eq!(
        fs::read_dir(folders.local().join("backups"))
            .unwrap()
            .count(),
        1
    );
}

/// Two computers with one entry each, and the folder of the exchanged files.
fn two_computers() -> (tempfile::TempDir, Screen, Screen) {
    let folder = tempfile::tempdir().unwrap();
    let computer = |name: &str, line: &str| {
        let folders = Folders {
            base: folder.path().join(name),
            fixed: None,
        };
        let mut s = Screen::open(Some(folders));
        s.log(line);
        s.key(Key::Enter); // color of the new account
        s.key(Key::Escape);
        s
    };
    let pc = computer("pc", "10 tea @itau");
    let laptop = computer("laptop", "20 bread @nubank");
    (folder, pc, laptop)
}

impl Screen {
    /// `x`, the letter of the choice, and the file "chosen" in the system's window.
    fn exchange(&mut self, choice: Key, file: &std::path::Path) {
        thread_local!(static FILE: std::cell::RefCell<PathBuf> = Default::default());
        FILE.set(file.to_owned());
        self.app().browse = |_, _, _| {
            let (send, receive) = std::sync::mpsc::channel();
            send.send(FILE.with_borrow(Clone::clone)).unwrap();
            receive
        };
        self.key(Key::X);
        self.key(choice);
        self.frame(vec![]);
    }

    fn asked(&mut self) -> (String, String) {
        let question = self.app().ledger.question.as_ref();
        let question = question.expect("no question on screen");
        (question.title.clone(), question.body.clone())
    }
}

#[test]
fn data_goes_from_one_computer_to_the_other_and_back() {
    let (folder, mut pc, mut laptop) = two_computers();
    let file = folder.path().join("data.json");
    pc.exchange(Key::E, &folder.path().join("data")); // the ending is added
    assert_eq!(pc.asked().0, "Data exported");
    assert!(file.exists());
    pc.key(Key::Enter);

    laptop.exchange(Key::I, &file);
    assert!(
        laptop
            .asked()
            .1
            .contains("Entries: 1 to add, 0 to change, 0 to remove.")
    );
    assert_eq!(laptop.count(), 1, "nothing before the answer");
    laptop.key(Key::N);
    assert_eq!(laptop.count(), 1);
    laptop.exchange(Key::I, &file);
    laptop.key(Key::I);
    let (title, body) = laptop.asked();
    assert_eq!((title.as_str(), laptop.count()), ("Data imported", 2));
    assert!(body.contains("1 added") && body.contains("export from here"));
    laptop.key(Key::Escape);

    laptop.exchange(Key::I, &file);
    assert_eq!(laptop.asked().0, "Nothing to import");
    laptop.key(Key::Escape);
    laptop.exchange(Key::C, &file);
    let (title, body) = laptop.asked();
    assert_eq!(title, "The data is different");
    assert!(
        body.contains("Only here (1):\n   25/12/2026 -20,00 bread @nubank"),
        "{body}"
    );
    laptop.key(Key::Enter);

    laptop.exchange(Key::E, &file);
    laptop.key(Key::Enter);
    pc.exchange(Key::I, &file);
    pc.key(Key::Enter);
    assert!(pc.asked().1.contains("Both devices have the same data."));
    assert_eq!(pc.count(), 2);
    pc.key(Key::Enter);
    pc.exchange(Key::C, &file);
    assert_eq!(pc.asked().0, "Equal");
}

#[test]
fn a_wrong_file_and_giving_up_change_nothing() {
    let (folder, mut pc, _) = two_computers();
    let file = folder.path().join("other.json");
    fs::write(&file, "[1, 2]").unwrap();
    pc.exchange(Key::I, &file);
    assert!(
        pc.notice().starts_with("nothing was imported:"),
        "{}",
        pc.notice()
    );
    assert!(pc.app().ledger.question.is_none());
    // Closing the system's window without choosing.
    pc.app().browse = |_, _, _| std::sync::mpsc::channel().1;
    pc.key(Key::X);
    pc.key(Key::I);
    pc.frame(vec![]);
    assert_eq!((pc.notice().as_str(), pc.count()), ("", 1));

    let mut sample = Screen::sample();
    let target = folder.path().join("sample.json");
    sample.exchange(Key::E, &target);
    assert!(!target.exists() && sample.notice().contains("sample data"));
}

#[test]
fn an_import_that_removes_the_filtered_account_shows_everything_again() {
    let (folder, mut pc, _) = two_computers();
    pc.log("5 gum @other");
    pc.key(Key::Enter);
    pc.key(Key::Escape);
    let file = folder.path().join("data.json");
    pc.exchange(Key::E, &file);
    pc.key(Key::Enter);
    pc.key(Key::Slash);
    pc.text("itau");
    pc.key(Key::Enter);
    assert_eq!(pc.count(), 1);
    // What the phone writes after deleting the account.
    let text = fs::read_to_string(&file).unwrap();
    let state = kotsu_storage::Database::in_memory()
        .unwrap()
        .read_file(&file)
        .unwrap();
    let itau = state
        .accounts
        .iter()
        .find(|a| a.name == "itau")
        .unwrap()
        .uid
        .clone();
    let now = chrono::Utc::now().timestamp_millis() + 60_000;
    let mark = format!(r#""tombstones":[{{"uid":"{itau}","deleted_at":"{now}-0000-ffffffff"}}"#);
    fs::write(&file, text.replace(r#""tombstones":["#, &mark)).unwrap();
    pc.exchange(Key::I, &file);
    assert!(pc.asked().1.contains("1 to remove"), "{}", pc.asked().1);
    pc.key(Key::Enter);
    assert!(!pc.app().ledger.filter.is_active());
    assert_eq!(pc.current().entry.description, "gum");
}

#[test]
fn the_keys_at_the_bottom_can_be_clicked() {
    let mut s = Screen::sample();
    s.click(365.0, 726.0); // log
    s.text("1");
    assert_eq!(s.app().ledger.line, "1");
}

#[test]
fn a_command_line_that_is_not_understood_opens_nothing() {
    let read = |args: &[&str]| crate::read_args(args.iter().map(Into::into));
    assert_eq!(read(&[]), Some(crate::Asked::default()));
    let asked = read(&["--data", "folder"]).unwrap();
    assert_eq!((asked.data, asked.sample), (Some("folder".into()), false));
    assert!(read(&["--sample"]).unwrap().sample);
    assert!(read(&["--version"]).unwrap().version);
    let wrong: [&[&str]; 5] = [
        &["--data"],
        &["--data", ""],
        &["--data", "--sample"],
        &["--export", "x.json"],
        &["folder"],
    ];
    for args in wrong {
        assert_eq!(read(args), None, "{args:?}");
    }
}
