//! Kotsu, the window app. The rules are in `kotsu-domain` and the data in
//! `kotsu-storage`; `ledger` is what the window does, and the rest draws it.
#![cfg_attr(windows, windows_subsystem = "windows")]
// Positions on the screen are decimal numbers. Amounts never are: see `ledger`.
#![allow(clippy::float_arithmetic)]

mod app;
mod intro;
mod ledger;
mod paint;
mod picker;
mod settings;
mod start;
#[cfg(test)]
mod tests;
mod view;

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use app::{App, TICKS_PER_SECOND};
use chrono::{Local, NaiveDate};
use eframe::egui::{
    self, Align2, CursorIcon, FontData, FontDefinitions, FontFamily, Id, Rect, ResizeDirection,
    Sense, Stroke, Ui, ViewportCommand, pos2, vec2,
};
use kotsu_storage::folders::Folders;
use paint::*;
use settings::Settings;
use start::{Open, Trouble};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const BAR: f32 = 42.0;
const SMALLEST: egui::Vec2 = vec2(900.0, 680.0);

enum Stage {
    Open(Box<App>),
    Trouble(Trouble),
}

pub struct Window {
    /// `None` for the sample data.
    folders: Option<Folders>,
    stage: Stage,
}

fn today() -> NaiveDate {
    Local::now().date_naive()
}

impl Window {
    fn new(folders: Option<Folders>, today: NaiveDate) -> Self {
        let mut window = Window {
            folders,
            stage: Stage::Trouble(Trouble {
                text: String::new(),
                can_force: false,
            }),
        };
        window.open(today, false);
        window
    }

    fn open(&mut self, today: NaiveDate, force: bool) {
        let opened: Result<Open, Trouble> = match &self.folders {
            Some(folders) => start::open(folders, today, force),
            None => start::sample(today),
        };
        let own = self.folders.as_ref().map(Folders::local);
        self.stage = match opened {
            Ok(open) => {
                let settings = Settings::read(own.as_deref());
                Stage::Open(Box::new(App::new(open, settings, today)))
            }
            Err(trouble) => Stage::Trouble(trouble),
        };
    }

    fn frame(&mut self, ui: &mut Ui, today: NaiveDate) {
        let ctx = ui.ctx().clone();
        let now = ctx.input(|i| i.time) * TICKS_PER_SECOND;
        let area = ctx.content_rect();
        // A window smaller than the layout needs (tiled, or high Windows scaling) shrinks
        // everything in proportion instead of cutting it.
        let zoom = ctx.zoom_factor();
        let fit = (area.size() * zoom / SMALLEST).min_elem().clamp(0.4, 1.0);
        if (fit - zoom).abs() > 0.005 {
            ctx.set_zoom_factor(fit);
        }
        ui.painter().rect_filled(area, 0.0, BG);
        let (bar, rest) = area.split_top_bottom_at_y(area.top() + BAR);
        let (title, status) = match &mut self.stage {
            Stage::Open(app) => {
                app.ledger.set_today(today);
                app.frame(ui, rest, now);
                (
                    app.title(),
                    if app.sample { "SAMPLE DATA" } else { "LOCAL" },
                )
            }
            Stage::Trouble(trouble) => {
                match view::trouble(ui, rest, &trouble.text, trouble.can_force) {
                    Some(true) => self.open(today, true),
                    Some(false) => ctx.send_viewport_cmd(ViewportCommand::Close),
                    None => {}
                }
                ("NOT OPEN", "OFFLINE")
            }
        };
        title_bar(ui, bar, title, status);
        outline(ui.painter(), area, YEL2.gamma_multiply(0.6));
        resize_edges(ui, area);
        // The day may turn with the window open and nobody touching it.
        ctx.request_repaint_after(Duration::from_secs(60));
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.frame(ui, today());
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // A deletion still in its effect was already confirmed.
        if let Stage::Open(app) = &mut self.stage {
            app.settle();
        }
    }
}

/// The window has no system frame: this one moves, maximizes and closes it.
fn title_bar(ui: &Ui, r: Rect, title: &str, status: &str) {
    let ctx = ui.ctx();
    let drag = ui.interact(r, Id::unique("title"), Sense::click_and_drag());
    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if drag.double_clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if drag.drag_started_by(egui::PointerButton::Primary) {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let p = ui.painter();
    let left = Align2::LEFT_CENTER;
    let y = r.center().y;
    let name = p.text(pos2(18.0, y), left, "KOTSU", head(19.0), YEL);
    let net = p.text(pos2(name.right() + 2.0, y), left, "//NET", head(19.0), YEL2);
    p.text(pos2(net.right() + 18.0, y), left, title, head(15.0), TXT);
    p.hline(r.x_range(), r.bottom(), Stroke::new(1.0, YEL2));

    for (i, name) in ["close", "maximize", "minimize"].into_iter().enumerate() {
        let b = Rect::from_min_size(
            pos2(r.right() - 46.0 * (i + 1) as f32, r.top()),
            vec2(46.0, BAR - 1.0),
        );
        let hit = ui.interact(b, Id::unique(name), Sense::click());
        let c = b.center();
        if hit.hovered() {
            p.rect_filled(b, 0.0, if i == 0 { RED } else { DIM });
        }
        let line = Stroke::new(1.3, TXT);
        match i {
            0 => {
                p.line_segment([c - vec2(5.0, 5.0), c + vec2(5.0, 5.0)], line);
                p.line_segment([c - vec2(5.0, -5.0), c + vec2(5.0, -5.0)], line);
            }
            1 => outline(p, Rect::from_center_size(c, vec2(11.0, 11.0)), TXT),
            _ => {
                p.hline(c.x - 5.5..=c.x + 5.5, c.y, line);
            }
        }
        if hit.clicked() {
            ctx.send_viewport_cmd(match i {
                0 => ViewportCommand::Close,
                1 => ViewportCommand::Maximized(!maximized),
                _ => ViewportCommand::Minimized(true),
            });
        }
    }
    let at = pos2(r.right() - 156.0, y);
    let text = p.text(at, Align2::RIGHT_CENTER, status, head(12.0), GRN);
    p.circle_filled(pos2(text.left() - 11.0, y), 3.5, GRN);
}

/// The window has no system frame, so its edges resize it here.
fn resize_edges(ui: &Ui, r: Rect) {
    if ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(at) = ui.ctx().pointer_latest_pos() else {
        return;
    };
    let (w, e) = (at.x < r.left() + 5.0, at.x > r.right() - 5.0);
    let (n, s) = (at.y < r.top() + 5.0, at.y > r.bottom() - 5.0);
    use {CursorIcon as C, ResizeDirection as D};
    let (direction, cursor) = match (n, s, w, e) {
        (true, _, true, _) => (D::NorthWest, C::ResizeNwSe),
        (true, _, _, true) => (D::NorthEast, C::ResizeNeSw),
        (_, true, true, _) => (D::SouthWest, C::ResizeNeSw),
        (_, true, _, true) => (D::SouthEast, C::ResizeNwSe),
        (true, ..) => (D::North, C::ResizeVertical),
        (_, true, ..) => (D::South, C::ResizeVertical),
        (_, _, true, _) => (D::West, C::ResizeHorizontal),
        (.., true) => (D::East, C::ResizeHorizontal),
        _ => return,
    };
    ui.ctx().set_cursor_icon(cursor);
    if ui.ctx().input(|i| i.pointer.primary_pressed()) {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::BeginResize(direction));
    }
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let files: [(&str, &'static [u8]); 2] = [
        ("medium", include_bytes!("../assets/ChakraPetch-Medium.ttf")),
        ("bold", include_bytes!("../assets/ChakraPetch-Bold.ttf")),
    ];
    for (name, bytes) in files {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
    }
    let normal = fonts.families.entry(FontFamily::Proportional).or_default();
    normal.insert(0, "medium".into());
    let mut bold = normal.clone();
    bold.insert(0, "bold".into());
    fonts.families.insert(FontFamily::Name("head".into()), bold);
    fonts
}

const USAGE: &str = "usage: kotsu [--data FOLDER] [--sample] [--version]";

/// What was asked on the command line.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    data: Option<PathBuf>,
    sample: bool,
    version: bool,
}

/// `None` if it cannot be understood. `--data` without a folder is not ignored: that would open
/// the real data instead of the folder the person meant.
fn read_args(mut args: impl Iterator<Item = OsString>) -> Option<Asked> {
    let mut asked = Asked::default();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--data") => {
                let folder = args.next()?;
                if folder.is_empty() || folder.to_string_lossy().starts_with("--") {
                    return None;
                }
                asked.data = Some(folder.into());
            }
            Some("--sample") => asked.sample = true,
            Some("--version") => asked.version = true,
            _ => return None,
        }
    }
    Some(asked)
}

fn main() -> eframe::Result {
    let Some(asked) = read_args(std::env::args_os().skip(1)) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    if asked.version {
        println!("kotsu {VERSION}");
        return Ok(());
    }
    let Asked { data, sample, .. } = asked;
    let folders = match (sample, Folders::of_this_computer()) {
        (true, _) => None,
        (false, Ok(mut folders)) => {
            folders.fixed = data.or(folders.fixed);
            Some(folders)
        }
        (false, Err(error)) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    };
    let window = Window::new(folders, today());
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/kotsu.png"));
    let viewport = egui::ViewportBuilder::default()
        .with_icon(icon.unwrap_or_default())
        .with_title("Kotsu")
        .with_app_id("kotsu")
        .with_decorations(false)
        .with_inner_size([1180.0, 760.0])
        .with_min_inner_size([640.0, 480.0]);
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let start = move |cc: &eframe::CreationContext<'_>| {
        cc.egui_ctx.set_fonts(fonts());
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        Ok(Box::new(window) as Box<dyn eframe::App>)
    };
    eframe::run_native("kotsu", options, Box::new(start))
}
