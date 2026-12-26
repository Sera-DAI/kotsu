//! The main screen's state between frames: scenes, effects, keys and what they call.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use eframe::egui::{Context, Event as Input, Id, Key, Modifiers, Rect, Sense, Ui, ViewportCommand};
use kotsu_domain::month::Month;
use kotsu_storage::lock::Lock;

use crate::ledger::{Ledger, Mode, Want, month_name};
use crate::settings::Settings;
use crate::start::Open;
use crate::{intro, picker, view};

type Browse = fn(Want, String, &Context) -> Receiver<PathBuf>;

/// Effects are counted in ticks of 50 ms.
pub const TICKS_PER_SECOND: f64 = 20.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scene {
    Logo,
    Auth,
    Boot,
    Main,
}

/// What just happened on the main screen, to animate it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Opened,
    Month,
    Saved,
    Deleting,
    Still,
}

pub struct App {
    pub ledger: Ledger,
    pub source: String,
    pub sample: bool,
    pub settings: Settings,
    pub scene: Scene,
    scene_start: f64,
    now: f64,
    pub event: Event,
    event_start: f64,
    /// The highlighted suggestion.
    pub choice: usize,
    /// Requests for the next frame: scroll to the selection, focus the line, cursor at the end.
    pub reveal: bool,
    pub focus: bool,
    pub to_end: bool,
    /// Opens the system's window to choose a file; the tests answer in its place.
    pub browse: Browse,
    /// The file being chosen.
    choosing: Option<(Want, Receiver<PathBuf>)>,
    /// After `ledger`, so the database closes before the lock lets go.
    _lock: Option<Lock>,
}

impl App {
    /// The complete opening runs on the first start of the day.
    pub fn new(open: Open, mut settings: Settings, today: chrono::NaiveDate) -> Self {
        let complete = settings.motion && settings.opened != Some(today);
        if complete {
            settings.opened = Some(today);
            settings.save();
        }
        App {
            ledger: open.ledger,
            source: open.source,
            sample: open.sample,
            settings,
            scene: if complete { Scene::Logo } else { Scene::Main },
            scene_start: 0.0,
            now: 0.0,
            event: Event::Still,
            event_start: 0.0,
            choice: 0,
            reveal: false,
            focus: false,
            to_end: false,
            browse: picker::browse,
            choosing: None,
            _lock: open.lock,
        }
    }

    pub fn elapsed(&self) -> f64 {
        self.now - self.scene_start
    }

    pub fn since(&self) -> f64 {
        self.now - self.event_start
    }

    pub fn tick(&self) -> u64 {
        self.now as u64
    }

    pub fn title(&self) -> &'static str {
        match self.scene {
            Scene::Logo => "SIGNAL LOCK",
            Scene::Auth => "AUTH",
            Scene::Boot => "STARTING",
            Scene::Main => month_name(self.ledger.month),
        }
    }

    pub fn summary(&self) -> String {
        let (count, month) = (self.ledger.entries.len(), month_name(self.ledger.month));
        format!("ledger open · {count} entries in {}", month.to_lowercase())
    }

    fn go(&mut self, scene: Scene) {
        (self.scene, self.scene_start) = (scene, self.now);
        if scene == Scene::Main {
            self.start(Event::Opened);
        }
    }

    fn next_scene(&mut self) {
        self.go(match self.scene {
            Scene::Logo => Scene::Auth,
            Scene::Auth => Scene::Boot,
            _ => Scene::Main,
        });
    }

    fn start(&mut self, event: Event) {
        if self.settings.motion {
            (self.event, self.event_start) = (event, self.now);
        }
    }

    fn step(&mut self) {
        if self.elapsed() > intro::length(self.scene) {
            self.next_scene();
        }
        if self.event == Event::Deleting && self.since() > 7.0 {
            self.settle();
        }
        if self.since() > 40.0 {
            self.event = Event::Still;
        }
    }

    // --- what keys and mouse ask for -----------------------------------------------------

    pub fn change_month(&mut self, month: Month) {
        self.settle();
        self.ledger.go_to(month);
        self.start(Event::Month);
    }

    pub fn select(&mut self, row: usize) {
        self.settle();
        if self
            .ledger
            .question
            .as_ref()
            .is_some_and(|q| q.is_on_the_row())
        {
            self.ledger.cancel();
        }
        self.ledger.select(row);
    }

    /// The deletion only happens after its effect; any other action finishes it first.
    pub fn settle(&mut self) {
        if self.event == Event::Deleting {
            self.event = Event::Still;
            self.ledger.answer(0);
        }
    }

    pub fn accept(&mut self, whole: String) {
        (self.ledger.line, self.choice, self.to_end) = (whole, 0, true);
    }

    pub fn submit(&mut self) {
        self.settle();
        let saved = self.ledger.submit();
        self.after(saved);
    }

    pub fn answer(&mut self, choice: usize) {
        let on_the_row = self
            .ledger
            .question
            .as_ref()
            .is_some_and(|q| q.is_on_the_row());
        if on_the_row && choice == 0 && self.settings.motion {
            self.start(Event::Deleting);
            return;
        }
        let saved = self.ledger.answer(choice);
        self.after(saved);
    }

    fn after(&mut self, saved: bool) {
        self.reveal = true;
        // An edit opened by the answer, or a line that is still being typed.
        if self.ledger.question.is_none() && !self.ledger.line.is_empty() || saved {
            self.focus = true;
        }
        if saved {
            self.start(Event::Saved);
        }
    }

    /// Files to choose, already chosen, or dropped on the window.
    fn files(&mut self, ctx: &Context) {
        if let Some(want) = self.ledger.wanted.take()
            && self.choosing.is_none()
        {
            let name = self.ledger.export_name();
            self.choosing = Some((want, (self.browse)(want, name, ctx)));
        }
        let asking = self.ledger.question.is_some();
        let mut found = None;
        if let Some((want, answer)) = self.choosing.as_ref().filter(|_| !asking) {
            match answer.try_recv() {
                Ok(file) => found = Some((*want, file)),
                Err(TryRecvError::Empty) => {}
                Err(TryRecvError::Disconnected) => {
                    self.choosing = None;
                    self.ledger.notice.clear();
                }
            }
        }
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .next()
        });
        if let Some(file) = dropped.filter(|_| !asking) {
            found = found.or(Some((Want::Import, file)));
        }
        if let Some((want, file)) = found {
            self.choosing = None;
            self.settle();
            let now = chrono::Local::now().naive_local();
            self.ledger.use_file(want, file, now);
        }
    }

    fn intro_keys(&mut self, ctx: &Context) {
        let (skip, next) = ctx.input(|i| {
            let key = |e: &Input| {
                matches!(
                    e,
                    Input::Key {
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            };
            (i.key_pressed(Key::Escape), i.events.iter().any(key))
        });
        if skip {
            self.go(Scene::Main);
        } else if next {
            self.next_scene();
        }
    }

    /// Runs before the screen, so the text field does not take the keys of the suggestions.
    fn line_keys(&mut self, ctx: &Context) {
        let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let options = self.ledger.suggestions();
        if pressed(Key::ArrowDown) {
            self.choice = (self.choice + 1).min(options.len().saturating_sub(1));
        }
        if pressed(Key::ArrowUp) {
            self.choice = self.choice.saturating_sub(1);
        }
        if pressed(Key::Tab)
            && let Some(option) = options.get(self.choice)
        {
            self.accept(option.1.clone());
        }
        if pressed(Key::Enter) {
            let was_adding = self.ledger.mode == Mode::Add;
            self.submit();
            // After an edit or a filter, the keys go back to the list.
            let done = self.ledger.line.is_empty() && self.ledger.mode == Mode::Add;
            if !was_adding && done || self.ledger.question.is_some() {
                self.focus = false;
                ctx.memory_mut(|m| m.surrender_focus(view::line_id()));
            }
        }
    }

    fn question_keys(&mut self, ctx: &Context) {
        let Some(question) = &mut self.ledger.question else {
            return;
        };
        let count = question.choices.len();
        let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) {
            self.ledger.cancel();
            // Back to the line, when the question came from it.
            self.focus = !self.ledger.line.is_empty();
            return;
        }
        let mut picked = pressed(Key::Enter).then_some(question.chosen);
        if question.text.is_none() {
            let forward = pressed(Key::ArrowRight) || pressed(Key::Tab);
            if forward {
                question.chosen = (question.chosen + 1) % count;
            }
            if pressed(Key::ArrowLeft) {
                question.chosen = (question.chosen + count - 1) % count;
            }
            let row = if count > 4 { 4 } else { 0 };
            if pressed(Key::ArrowDown) {
                question.chosen = (question.chosen + row).min(count - 1);
            }
            if pressed(Key::ArrowUp) {
                question.chosen = question.chosen.checked_sub(row).unwrap_or(question.chosen);
            }
            // By letter, as typed: it works on any keyboard layout.
            let typed = ctx.input(|i| {
                let text = |e: &Input| match e {
                    Input::Text(text) => text.to_lowercase().chars().next(),
                    _ => None,
                };
                i.events.iter().find_map(text)
            });
            let by_letter = question.choices.iter().position(|c| Some(c.key) == typed);
            picked = by_letter.or(picked);
        }
        if let Some(choice) = picked {
            self.answer(choice);
        }
    }

    fn main_keys(&mut self, ctx: &Context) {
        let pressed = |key| ctx.input(|i| i.key_pressed(key));
        let typed: String = ctx.input(|i| {
            let text = |e: &Input| match e {
                Input::Text(text) => Some(text.to_lowercase()),
                _ => None,
            };
            i.events.iter().filter_map(text).collect()
        });
        // The toolkit already took the focus off the line when Esc gets here.
        if pressed(Key::Escape) {
            self.settle();
            self.ledger.escape();
        }
        for (key, months) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
            if pressed(key) {
                self.settle();
                self.ledger.step(months);
                self.start(Event::Month);
            }
        }
        let (row, last) = (
            self.ledger.selected,
            self.ledger.entries.len().saturating_sub(1),
        );
        let rows = [
            (Key::ArrowDown, row + 1),
            (Key::ArrowUp, row.saturating_sub(1)),
            (Key::PageDown, row + 10),
            (Key::PageUp, row.saturating_sub(10)),
            (Key::Home, 0),
            (Key::End, last),
        ];
        for (key, row) in rows {
            if pressed(key) {
                self.select(row);
                self.reveal = true;
            }
        }
        if pressed(Key::Delete) {
            self.settle();
            self.ledger.ask_delete();
        }
        // One letter per frame: what it opens must not take the next one.
        if let Some(letter) = typed.chars().next() {
            self.letter(letter, ctx);
        }
    }

    pub fn letter(&mut self, letter: char, ctx: &Context) {
        self.settle();
        match letter {
            'l' => {
                self.ledger.open_line(Mode::Add, self.ledger.line.clone());
                self.focus = true;
            }
            '/' => {
                self.ledger.start_filter();
                self.focus = true;
            }
            'c' => self.focus = self.ledger.copy(),
            'e' => {
                self.ledger.ask_edit();
                self.focus = self.ledger.question.is_none() && !self.ledger.line.is_empty();
            }
            'd' => self.ledger.ask_delete(),
            'r' => self.ledger.ask_rename(),
            'm' => self.ledger.ask_monthly(),
            'b' => self.ledger.backup(chrono::Local::now().naive_local()),
            'v' => self.ledger.verify(),
            'x' => self.ledger.ask_exchange(),
            'g' => {
                self.settings.glow = !self.settings.glow;
                self.settings.save();
            }
            't' => {
                self.settings.motion = !self.settings.motion;
                self.settings.save();
                self.event = Event::Still;
                let state = if self.settings.motion { "on" } else { "off" };
                self.ledger.say(format!("motion {state}"));
            }
            'i' if self.settings.motion => self.go(Scene::Logo),
            'i' => self.ledger.say("motion is off: press t first"),
            'q' => ctx.send_viewport_cmd(ViewportCommand::Close),
            _ => {}
        }
        self.reveal |= self.ledger.question.is_some();
    }

    /// One frame, in the area below the title bar. `now` is in ticks.
    pub fn frame(&mut self, ui: &mut Ui, area: Rect, now: f64) {
        let ctx = ui.ctx().clone();
        self.now = now;
        self.step();
        if self.scene == Scene::Main {
            self.files(&ctx);
            if self.event != Event::Deleting && self.ledger.question.is_some() {
                self.question_keys(&ctx);
            } else if ctx.memory(|m| m.has_focus(view::line_id())) {
                self.line_keys(&ctx);
            } else {
                self.main_keys(&ctx);
            }
            view::draw(self, ui, area);
        } else {
            self.intro_keys(&ctx);
            intro::draw(self, ui.painter(), area);
            if ui
                .interact(area, Id::unique("intro"), Sense::click())
                .clicked()
            {
                self.next_scene();
            }
        }
        // At rest nothing moves and nothing is redrawn.
        if self.scene != Scene::Main || self.event != Event::Still {
            ctx.request_repaint();
        }
    }
}
