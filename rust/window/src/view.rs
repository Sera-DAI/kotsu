//! Main screen of the window: side panel, balance, month curve, entries and the quick line.

use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Id, Painter, Rect, Sense, Shape, Stroke, TextEdit,
    Ui, pos2, vec2,
};
use kotsu_domain::currency::format_cents as money;
use kotsu_domain::entry::Saved;

use crate::app::{App, Event};
use crate::ledger::{Mode, Piece, Spent, Tone, month_name, note, signed};
use crate::paint::*;

const ROW: f32 = 38.0;
const LEFT: Align2 = Align2::LEFT_CENTER;
const RIGHT: Align2 = Align2::RIGHT_CENTER;

pub fn line_id() -> Id {
    Id::unique("quick line")
}

pub fn draw(app: &mut App, ui: &mut Ui, area: Rect) {
    let area = area.shrink2(vec2(16.0, 14.0));
    let (side, rest) = area.split_left_right_at_x(area.left() + 232.0);
    let main = rest.with_min_x(rest.left() + 14.0);
    let (main, foot) = main.split_top_bottom_at_y(main.bottom() - 84.0);
    let (top, table) = main.split_top_bottom_at_y(main.top() + 206.0);
    side_panel(app, ui, side);
    let wide = (top.width() * 0.42).clamp(300.0, 400.0);
    let (left, right) = top.split_left_right_at_x(top.left() + wide);
    balance(app, ui.painter(), left);
    curve(app, ui, right.with_min_x(right.left() + 14.0));
    entries(
        app,
        ui,
        table
            .with_min_y(table.top() + 14.0)
            .with_max_y(table.bottom() - 14.0),
    );
    quick_line(app, ui, foot);
    question(app, ui, area);
}

pub fn color_of(tone: &Tone) -> Color32 {
    match tone {
        Tone::Plain => TXT,
        Tone::Muted => NEU,
        Tone::Income => GRN,
        Tone::Expense | Tone::Bad => RED2,
        Tone::Account(color) => account_text(color),
    }
}

fn account_color(color: &str) -> Color32 {
    Color32::from_hex(color).unwrap_or(CYAN)
}

/// The account's color as text: dark ones, such as purple, get lighter to be read.
fn account_text(color: &str) -> Color32 {
    let color = account_color(color);
    let light = 0.3 * color.r() as f32 + 0.59 * color.g() as f32 + 0.11 * color.b() as f32;
    color.lerp_to_gamma(Color32::WHITE, ((130.0 - light) / 160.0).max(0.0))
}

/// Pieces of text one after the other, cut at `right`.
fn pieces(p: &Painter, at: egui::Pos2, right: f32, list: &[Piece], font: &FontId) {
    let p = p.with_clip_rect(p.clip_rect().with_max_x(right));
    let mut x = at.x;
    for (text, tone) in list {
        let end = p.text(pos2(x, at.y), LEFT, text, font.clone(), color_of(tone));
        x = end.right();
    }
}

/// How much of the opening effect is done, `order` steps after the start.
fn opened(app: &App, order: f64) -> f64 {
    if app.event == Event::Opened {
        (app.since() - 1.5 * order) / 8.0
    } else {
        1.0
    }
}

fn click(ui: &Ui, r: Rect, name: impl std::hash::Hash + std::fmt::Debug) -> egui::Response {
    ui.interact(r, Id::unique(name), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}

fn side_panel(app: &mut App, ui: &Ui, r: Rect) {
    let p = ui.painter();
    panel(p, r, "MONTHS", YEL, false);
    let (x, right) = (r.left() + 18.0, r.right() - 18.0);
    let mut go = None;
    for (i, months) in [-1, 1].into_iter().enumerate() {
        let c = pos2(right - 34.0 + i as f32 * 28.0, r.top() + 21.5);
        let hit = click(ui, Rect::from_center_size(c, vec2(26.0, 24.0)), ("step", i));
        let color = if hit.hovered() { YEL } else { NEU };
        let (tip, base) = (c.x + months as f32 * 4.0, c.x - months as f32 * 4.0);
        let line = vec![pos2(base, c.y - 5.5), pos2(tip, c.y), pos2(base, c.y + 5.5)];
        p.line(line, Stroke::new(1.8, color));
        if hit.clicked() {
            go = app.ledger.month.plus(months);
        }
    }
    let mut y = r.top() + 40.0;
    for (i, (month, balance)) in app.ledger.listed.iter().enumerate() {
        let row = Rect::from_min_max(pos2(r.left() + 8.0, y), pos2(r.right() - 8.0, y + 38.0));
        let hit = click(ui, row, ("month", i));
        let on = *month == app.ledger.month;
        if on || hit.hovered() {
            let fill = if on { PANEL } else { DIM };
            p.add(Shape::convex_polygon(cut(row, 7.0), fill, Stroke::NONE));
        }
        let name = &month_name(*month)[..3];
        p.text(
            pos2(x, y + 19.0),
            LEFT,
            name,
            head(16.0),
            if on { YEL } else { TXT },
        );
        let year = month.year().to_string();
        p.text(pos2(x + 40.0, y + 20.0), LEFT, year, body(12.0), NEU);
        let color = balance_color(*balance);
        p.text(
            pos2(right, y + 19.0),
            RIGHT,
            money(*balance),
            mono(13.0),
            color,
        );
        if hit.clicked() && !on {
            go = Some(*month);
        }
        y += 40.0;
    }
    let spent = app.ledger.totals.expenses.max(1) as f32;
    let grown = opened(app, 0.0).clamp(0.0, 1.0) as f32;
    // Both lists share the height that is left, half each unless one needs less.
    let free = ((r.bottom() - 8.0 - y - 2.0 * 48.0) / 34.0).max(2.0) as usize;
    let (a, b) = (app.ledger.by_account.len(), app.ledger.by_category.len());
    let accounts = a.min((free / 2).max(free.saturating_sub(b)));
    let groups = [
        ("ACCOUNTS", CYAN, &app.ledger.by_account, accounts),
        (
            "SPENDING",
            RED2,
            &app.ledger.by_category,
            b.min(free - accounts),
        ),
    ];
    for (title, color, list, rows) in groups {
        y += 14.0;
        p.hline(x..=right, y, Stroke::new(1.0, DIM));
        y += 20.0;
        p.rect_filled(
            Rect::from_min_size(pos2(x, y - 6.5), vec2(3.0, 13.0)),
            0.0,
            color,
        );
        p.text(pos2(x + 10.0, y), LEFT, title, head(13.0), color);
        if list.len() > rows {
            let more = format!("+{} more", list.len() - rows);
            p.text(pos2(right, y), RIGHT, more, body(12.0), NEU);
        }
        y += 14.0;
        for Spent {
            name,
            color: own,
            cents,
            empty,
        } in list.iter().take(rows)
        {
            let color = own.as_deref().map_or(color, account_color);
            let short = p.with_clip_rect(p.clip_rect().with_max_x(right - 84.0));
            short.text(
                pos2(x, y + 11.0),
                LEFT,
                name,
                body(14.0),
                if *empty { NEU } else { TXT },
            );
            let (text, tone) = if *empty {
                ("zeroed".into(), NEU)
            } else {
                (money(*cents), TXT)
            };
            p.text(pos2(right, y + 11.0), RIGHT, text, mono(12.5), tone);
            let track = Rect::from_min_max(pos2(x, y + 23.0), pos2(right, y + 27.0));
            if *cents > 0 {
                bar(p, track, *cents as f32 / spent * grown, color);
            } else {
                p.rect_filled(track, 0.0, DIM);
            }
            y += 34.0;
        }
    }
    if let Some(month) = go {
        app.change_month(month);
    }
}

fn balance_color(cents: i64) -> Color32 {
    if cents < 0 { RED2 } else { GRN }
}

fn balance(app: &App, p: &Painter, r: Rect) {
    let totals = app.ledger.totals;
    let (income, spent, left) = (totals.income, totals.expenses, totals.balance());
    let (title, color) = if left < 0 {
        ("BALANCE BELOW ZERO", RED)
    } else {
        ("BALANCE", YEL)
    };
    panel(p, r, title, color, true);
    let text = scramble(&money(left), opened(app, 0.0), app.tick());
    let at = pos2(r.left() + 18.0, r.top() + 84.0);
    // The size that fits: a balance can have many digits.
    let wide = p.layout_no_wrap(money(left), head(66.0), color).size().x;
    let size = 66.0 * ((r.width() - 36.0) / wide).min(1.0);
    lit(p, at, LEFT, &text, head(size), color, app.settings.glow);
    let whole = (income + spent).max(1) as f32;
    let track = Rect::from_min_max(
        pos2(r.left() + 18.0, r.top() + 134.0),
        pos2(r.right() - 18.0, r.top() + 140.0),
    );
    bar(p, track, 1.0, RED2);
    let part = Rect::from_min_size(
        track.min,
        vec2(track.width() * income as f32 / whole, track.height()),
    );
    p.rect_filled(part, 0.0, GRN);
    let y = r.top() + 162.0;
    p.text(pos2(r.left() + 18.0, y), LEFT, "INCOME", head(12.0), NEU);
    p.text(
        pos2(r.left() + 18.0, y + 20.0),
        LEFT,
        money(income),
        mono(17.0),
        GRN,
    );
    p.text(
        pos2(r.right() - 18.0, y),
        RIGHT,
        "EXPENSES",
        head(12.0),
        NEU,
    );
    p.text(
        pos2(r.right() - 18.0, y + 20.0),
        RIGHT,
        money(spent),
        mono(17.0),
        RED2,
    );
}

/// The balance day by day: the picture a terminal cannot draw well.
fn curve(app: &App, ui: &Ui, r: Rect) {
    let p = ui.painter();
    panel(p, r, "BALANCE BY DAY", CYAN, false);
    let line = &app.ledger.by_day;
    let days = line.len() - 1;
    let (low, high) = (
        line.iter().fold(0, |a, b| a.min(*b)),
        line.iter().fold(1, |a, b| a.max(*b)),
    );
    let g = Rect::from_min_max(r.min + vec2(18.0, 48.0), r.max - vec2(18.0, 32.0));
    let x = |d: f32| g.left() + g.width() * d / days as f32;
    let y = |c: i64| g.bottom() - g.height() * (c - low) as f32 / (high - low) as f32;
    let grown = opened(app, 0.0).clamp(0.0, 1.0) as f32 * days as f32;
    for i in 0..5 {
        p.hline(
            g.x_range(),
            g.top() + g.height() * i as f32 / 4.0,
            Stroke::new(1.0, DIM.gamma_multiply(0.7)),
        );
    }
    p.hline(g.x_range(), y(0), Stroke::new(1.0, NEU.gamma_multiply(0.6)));
    for d in 1..=days {
        if d as f32 > grown {
            break;
        }
        let (now, before) = (line[d], line[d - 1]);
        let color = if now < 0 { RED } else { CYAN };
        let step = Rect::from_two_pos(pos2(x(d as f32 - 1.0), y(0)), pos2(x(d as f32), y(now)));
        p.rect_filled(step, 0.0, color.gamma_multiply(0.13));
        p.hline(
            x(d as f32 - 1.0)..=x(d as f32),
            y(now),
            Stroke::new(2.0, color),
        );
        p.vline(
            x(d as f32 - 1.0),
            egui::Rangef::new(y(now).min(y(before)), y(now).max(y(before))),
            Stroke::new(2.0, color),
        );
    }
    for d in [1, 5, 10, 15, 20, 25, days] {
        p.text(
            pos2(x(d as f32 - 0.5), r.bottom() - 17.0),
            Align2::CENTER_CENTER,
            d.to_string(),
            mono(11.0),
            NEU,
        );
    }
    if let Some(at) = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|at| g.expand(6.0).contains(*at))
    {
        let d = (((at.x - g.left()) / g.width() * days as f32) as usize + 1).clamp(1, days);
        let middle = x(d as f32 - 0.5);
        p.vline(middle, g.y_range(), Stroke::new(1.0, YEL2));
        p.circle_filled(pos2(middle, y(line[d])), 4.0, YEL);
        let color = if line[d] < 0 { RED2 } else { TXT };
        p.text(
            pos2(r.right() - 18.0, r.top() + 21.5),
            RIGHT,
            format!("day {d}   {}", money(line[d])),
            mono(13.0),
            color,
        );
    }
}

fn entries(app: &mut App, ui: &mut Ui, r: Rect) {
    let p = ui.painter().clone();
    panel(&p, r, "ENTRIES", YEL, true);
    let ledger = &app.ledger;
    if ledger.filter.is_active() {
        let mut label = vec![("only ".to_owned(), Tone::Muted)];
        label.extend(ledger.filter_label(ledger.filter));
        label.push(("   Esc removes".to_owned(), Tone::Muted));
        pieces(
            &p,
            pos2(r.left() + 110.0, r.top() + 21.5),
            r.right() - 180.0,
            &label,
            &body(13.0),
        );
    }
    let total = ledger.entries.len();
    let count = format!("{total} in {}", month_name(ledger.month).to_lowercase());
    p.text(
        pos2(r.right() - 18.0, r.top() + 21.5),
        RIGHT,
        count,
        body(13.0),
        NEU,
    );
    let inside = Rect::from_min_max(r.min + vec2(8.0, 38.0), r.max - vec2(8.0, 12.0));
    if total == 0 {
        let text = match ledger.filter.is_active() {
            true => "nothing this month with that filter: Esc removes it",
            false => "no entries this month: type one below",
        };
        p.text(
            inside.center(),
            Align2::CENTER_CENTER,
            text,
            body(15.0),
            NEU,
        );
    }
    let month = ledger.month;
    let builder = egui::UiBuilder::new().max_rect(inside);
    ui.scope_builder(builder, |ui| {
        let area = egui::ScrollArea::vertical()
            .id_salt(month)
            .auto_shrink(false);
        area.min_scrolled_height(0.0).show_viewport(ui, |ui, seen| {
            ui.set_height(total as f32 * ROW);
            let (top, width) = (ui.max_rect().min, ui.available_width());
            let place = |i: usize| {
                Rect::from_min_size(top + vec2(0.0, i as f32 * ROW), vec2(width, ROW - 2.0))
            };
            if std::mem::take(&mut app.reveal) {
                let still = egui::style::ScrollAnimation::none();
                ui.scroll_to_rect_animation(place(app.ledger.selected), None, still);
            }
            // Only the rows in sight, however many the month has.
            let first = (seen.top() / ROW).max(0.0) as usize;
            let last = ((seen.bottom() / ROW).max(0.0) as usize + 1).min(total);
            for i in first..last {
                // The row of an entry deleted just now may be gone.
                if let Some(saved) = app.ledger.entries.get(i).cloned() {
                    row(app, ui, i, &saved, place(i));
                }
            }
        });
    });
}

fn row(app: &mut App, ui: &mut Ui, i: usize, saved: &Saved, r: Rect) {
    let e = &saved.entry;
    let hit = ui.interact(r, Id::unique(("row", saved.id)), Sense::click());
    let on = i == app.ledger.selected;
    let hover = ui.rect_contains_pointer(r);
    if hit.clicked() {
        app.select(i);
    }
    let done = match app.event {
        Event::Opened => opened(app, i.min(20) as f64),
        Event::Month => 0.85 + app.since() * 0.04,
        Event::Saved if on => app.since() / 10.0,
        Event::Deleting if on => 1.0 - app.since() / 7.0,
        _ => 1.0,
    };
    let p = ui.painter().clone();
    if on || hover {
        p.add(Shape::convex_polygon(
            cut(r, 7.0),
            if on { PANEL } else { DIM },
            Stroke::NONE,
        ));
    }
    if on {
        p.rect_filled(
            Rect::from_min_size(r.left_top() + vec2(0.0, 8.0), vec2(3.0, 20.0)),
            0.0,
            YEL,
        );
    }
    let fresh = on && app.event == Event::Saved && app.since() < 14.0;
    let text = |s: &str| scramble(s, done, app.tick());
    let (y, w) = (r.center().y, r.width());
    let at = |x: f32| pos2(r.left() + x, y);
    p.text(
        at(14.0),
        LEFT,
        text(&e.date.format("%d").to_string()),
        mono(13.0),
        NEU,
    );
    let clip = p.with_clip_rect(p.clip_rect().intersect(Rect::from_min_max(
        r.min,
        pos2(r.left() + w - 372.0, r.bottom()),
    )));
    clip.text(
        at(48.0),
        LEFT,
        text(&e.description),
        body(16.0),
        if fresh { YEL } else { TXT },
    );
    let category = app.ledger.category_name(e.category_id);
    if !category.is_empty() {
        let tag = p.layout_no_wrap(text(&shorter(category, 11)), body(13.0), CYAN);
        let around = Rect::from_center_size(
            at(w - 360.0 + 8.0 + tag.size().x / 2.0),
            tag.size() + vec2(16.0, 5.0),
        );
        p.add(Shape::convex_polygon(
            cut(around, 5.0),
            CYAN.gamma_multiply(0.08),
            Stroke::new(1.0, CYAN.gamma_multiply(0.35)),
        ));
        p.galley(around.min + vec2(8.0, 2.5), tag, CYAN);
    }
    if let Some(account) = app.ledger.account(e.account_id) {
        let name = text(&shorter(&account.name, 9));
        p.text(
            at(w - 262.0),
            LEFT,
            name,
            body(14.0),
            account_text(&account.color),
        );
    }
    let asking = app
        .ledger
        .question
        .as_ref()
        .is_some_and(|q| q.is_on_the_row());
    if on && asking && app.event != Event::Deleting {
        let area = Rect::from_min_max(pos2(r.right() - 262.0, r.top()), r.max);
        p.rect_filled(area.shrink2(vec2(0.0, 2.0)), 0.0, PANEL);
        p.text(
            area.left_center() + vec2(8.0, 0.0),
            LEFT,
            "delete this entry?",
            body(14.0),
            TXT,
        );
        let yes = Rect::from_center_size(pos2(r.right() - 88.0, y), vec2(54.0, 24.0));
        let no = Rect::from_center_size(pos2(r.right() - 30.0, y), vec2(48.0, 24.0));
        for (b, name, color) in [(yes, "Yes", RED2), (no, "No", TXT)] {
            let hit = click(ui, b, name);
            let fill = color.gamma_multiply(if hit.hovered() { 0.3 } else { 0.1 });
            p.add(Shape::convex_polygon(
                cut(b, 6.0),
                fill,
                Stroke::new(1.0, color),
            ));
            p.text(b.center(), Align2::CENTER_CENTER, name, head(13.0), color);
            if hit.clicked() {
                app.answer(usize::from(name == "No"));
            }
        }
        return;
    }
    p.text(at(w - 188.0), LEFT, note(e), body(12.0), NEU);
    let color = balance_color(signed(e));
    p.text(
        at(w - 38.0),
        RIGHT,
        text(&money(e.amount)),
        mono(15.0),
        color,
    );
    if hover || on {
        let b = Rect::from_center_size(at(w - 18.0), vec2(24.0, 24.0));
        let hit = click(ui, b, ("bin", saved.id)).on_hover_text("Delete (d)");
        let line = Stroke::new(1.5, if hit.hovered() { RED2 } else { NEU });
        let c = b.center();
        p.hline(c.x - 6.0..=c.x + 6.0, c.y - 4.5, line);
        p.hline(c.x - 2.0..=c.x + 2.0, c.y - 7.0, line);
        let bin = [
            vec2(-4.5, -4.5),
            vec2(-3.5, 6.5),
            vec2(3.5, 6.5),
            vec2(4.5, -4.5),
        ];
        p.line(bin.map(|v| c + v).to_vec(), line);
        if hit.clicked() {
            app.select(i);
            app.ledger.ask_delete();
        }
    }
}

fn shorter(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    text.chars().take(most - 1).chain(['…']).collect()
}

fn quick_line(app: &mut App, ui: &mut Ui, r: Rect) {
    let id = line_id();
    let typing = ui.memory(|m| m.has_focus(id));
    let p = ui.painter().clone();
    let color = if typing { YEL } else { YEL2 };
    let field = r.with_max_y(r.top() + 50.0);
    let line = Stroke::new(if typing { 2.0 } else { 1.0 }, color);
    p.add(Shape::convex_polygon(cut(field, 10.0), CARD, line));
    let (sign, button_name) = match app.ledger.mode {
        Mode::Add => ("▸", "SAVE"),
        Mode::Edit { .. } => ("✎", "SAVE"),
        Mode::Filter => ("/", "FILTER"),
    };
    p.text(
        field.left_center() + vec2(18.0, -2.0),
        LEFT,
        sign,
        mono(20.0),
        YEL,
    );

    let button = Rect::from_min_max(
        pos2(field.right() - 98.0, field.top() + 9.0),
        field.max - vec2(12.0, 9.0),
    );
    let (preview, ready) = app.ledger.preview();
    let save = click(ui, button, "save");
    let fill = match (ready, save.hovered()) {
        (true, true) => TXT,
        (true, false) => YEL,
        _ => DIM,
    };
    p.add(Shape::convex_polygon(cut(button, 7.0), fill, Stroke::NONE));
    let color = if ready { BG } else { NEU };
    p.text(
        button.center(),
        Align2::CENTER_CENTER,
        button_name,
        head(14.0),
        color,
    );

    let edit = Rect::from_min_max(
        field.min + vec2(40.0, 11.0),
        pos2(button.left() - 12.0, field.bottom() - 11.0),
    );
    let before = app.ledger.line.clone();
    let asking = app.ledger.question.is_some();
    let builder = egui::UiBuilder::new().max_rect(edit);
    ui.scope_builder(builder, |ui| {
        let hint = egui::RichText::new("89,90 groceries #food @nubank")
            .color(NEU.gamma_multiply(0.6))
            .font(body(18.0));
        let out = TextEdit::singleline(&mut app.ledger.line)
            .id(id)
            .font(body(18.0))
            .text_color(TXT)
            .hint_text(hint)
            .frame(egui::Frame::NONE)
            .desired_width(edit.width())
            .interactive(!asking)
            .lock_focus(true)
            .show(ui);
        // Accepting a suggestion or opening the line puts the cursor at the end.
        if std::mem::take(&mut app.to_end) {
            let mut state = out.state;
            let end = egui::text::CCursor::new(app.ledger.line.chars().count());
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(end)));
            state.store(ui.ctx(), id);
            ui.ctx().request_repaint();
        }
    });
    if app.ledger.line != before {
        app.choice = 0;
        app.ledger.notice.clear();
    }

    let at = pos2(r.left() + 18.0, r.top() + 67.0);
    let busy = typing || !app.ledger.line.is_empty() || app.ledger.mode != Mode::Add;
    if !app.ledger.notice.is_empty() {
        pieces(&p, at, r.right() - 12.0, &app.ledger.notice, &body(14.0));
    } else if busy {
        pieces(&p, at, r.right() - 100.0, &preview, &body(14.0));
        if ready {
            let what = if app.ledger.mode == Mode::Filter {
                "Enter filters"
            } else {
                "Enter saves"
            };
            p.text(pos2(r.right() - 12.0, at.y), RIGHT, what, body(13.0), NEU);
        }
    } else {
        keys(app, ui, at, r.right());
    }

    // Suggestions open upwards, over the list.
    let options = if typing && !asking {
        app.ledger.suggestions()
    } else {
        vec![]
    };
    if !options.is_empty() {
        let top = field.top() - 10.0 - options.len() as f32 * 34.0 - 8.0;
        let menu = Rect::from_min_max(
            pos2(field.left() + 28.0, top),
            pos2((field.left() + 460.0).min(button.left()), field.top() - 6.0),
        );
        // Its own area on top, so a click here does not reach the list below.
        let area = egui::Area::new(Id::unique("menu"))
            .order(egui::Order::Foreground)
            .fade_in(false);
        area.fixed_pos(menu.min).show(ui.ctx(), |ui| {
            let (_, p) = ui.allocate_painter(menu.size(), Sense::click());
            let line = Stroke::new(1.0, YEL2);
            p.add(Shape::convex_polygon(
                cut(menu.shrink(1.0), 9.0),
                RAISED,
                line,
            ));
            for (i, (shown, whole)) in options.into_iter().enumerate() {
                let line = Rect::from_min_size(
                    menu.min + vec2(5.0, 5.0 + i as f32 * 34.0),
                    vec2(menu.width() - 10.0, 34.0),
                );
                let hit = click(ui, line, ("option", i));
                let on = i == app.choice || hit.hovered();
                if on {
                    p.add(Shape::convex_polygon(cut(line, 6.0), PANEL, Stroke::NONE));
                }
                let color = if on { CYAN } else { NEU };
                let short = p.with_clip_rect(line.with_max_x(line.right() - 44.0));
                short.text(
                    line.left_center() + vec2(14.0, 0.0),
                    LEFT,
                    shown,
                    body(15.0),
                    color,
                );
                if i == app.choice {
                    let at = line.right_center() - vec2(12.0, 0.0);
                    p.text(at, RIGHT, "Tab", head(12.0), YEL);
                }
                if hit.clicked() {
                    app.accept(whole);
                    ui.memory_mut(|m| m.request_focus(id));
                }
            }
        });
    }
    if save.clicked() && !asking {
        app.submit();
    }
    if std::mem::take(&mut app.focus) {
        ui.memory_mut(|m| m.request_focus(id));
        app.to_end = true;
        ui.ctx().request_repaint();
    }
}

/// The keys, which can also be clicked.
fn keys(app: &mut App, ui: &Ui, at: egui::Pos2, right: f32) {
    const KEYS: [(&str, &str); 15] = [
        ("←→", "month"),
        ("l", "log"),
        ("e", "edit"),
        ("c", "copy"),
        ("d", "delete"),
        ("r", "rename"),
        ("m", "every month"),
        ("/", "filter"),
        ("x", "devices"),
        ("b", "backup"),
        ("v", "verify"),
        ("t", "motion"),
        ("g", "glow"),
        ("i", "intro"),
        ("q", "quit"),
    ];
    let p = ui.painter();
    let mut x = at.x;
    for (key, what) in KEYS {
        let width = |text: &str, font| p.layout_no_wrap(text.into(), font, NEU).size().x;
        let next = x + width(key, mono(12.0)) + width(what, body(13.0)) + 17.0;
        if next > right {
            break;
        }
        let area = Rect::from_min_max(pos2(x - 5.0, at.y - 11.0), pos2(next - 7.0, at.y + 11.0));
        let hit = (key.len() == 1).then(|| click(ui, area, ("key", key)));
        let color = if hit.as_ref().is_some_and(|h| h.hovered()) {
            TXT
        } else {
            NEU
        };
        let k = p.text(pos2(x, at.y), LEFT, key, mono(12.0), YEL);
        p.text(pos2(k.right() + 5.0, at.y), LEFT, what, body(13.0), color);
        x = next;
        if hit.is_some_and(|h| h.clicked()) {
            app.letter(key.chars().next().unwrap_or(' '), ui.ctx());
        }
    }
}

/// A question in the middle of the window, over everything else.
fn question(app: &mut App, ui: &Ui, area: Rect) {
    let Some(asked) = app.ledger.question.as_mut().filter(|q| !q.is_on_the_row()) else {
        return;
    };
    let mut picked = None;
    let cover = egui::Area::new(Id::unique("question"))
        .order(egui::Order::Foreground)
        .fade_in(false);
    cover.fixed_pos(area.min).show(ui.ctx(), |ui| {
        let (_, p) = ui.allocate_painter(area.size(), Sense::click());
        p.rect_filled(area, 0.0, Color32::from_black_alpha(170));
        let colors = asked.choices.iter().any(|choice| choice.color.is_some());
        let width = 560.0;
        let body_text = p.layout(asked.body.clone(), body(15.0), NEU, width - 56.0);
        let mut height = 124.0;
        if !asked.body.is_empty() {
            height += body_text.size().y + 14.0;
        }
        if asked.text.is_some() || colors {
            height += 52.0;
        }
        let r = Rect::from_center_size(area.center(), vec2(width, height));
        p.add(Shape::convex_polygon(
            cut(r, 14.0),
            RAISED,
            Stroke::new(1.5, YEL),
        ));
        let mut y = r.top() + 34.0;
        let title = p.layout(asked.title.clone(), head(18.0), TXT, width - 56.0);
        p.galley(pos2(r.left() + 28.0, y - 11.0), title, TXT);
        y += 30.0;
        if !asked.body.is_empty() {
            let tall = body_text.size().y;
            p.galley(pos2(r.left() + 28.0, y - 6.0), body_text, NEU);
            y += tall + 14.0;
        }
        if let Some(text) = &mut asked.text {
            let field = Rect::from_min_size(pos2(r.left() + 28.0, y), vec2(width - 56.0, 40.0));
            p.add(Shape::convex_polygon(
                cut(field, 8.0),
                BG,
                Stroke::new(1.0, YEL),
            ));
            let builder = egui::UiBuilder::new().max_rect(field.shrink2(vec2(14.0, 8.0)));
            ui.scope_builder(builder, |ui| {
                let edit = TextEdit::singleline(text)
                    .id(Id::unique("answer"))
                    .font(body(17.0))
                    .text_color(TXT)
                    .frame(egui::Frame::NONE)
                    .desired_width(field.width() - 28.0);
                ui.add(edit).request_focus();
            });
            y += 52.0;
        }
        let count = asked.choices.len() as f32;
        let per_row = if colors { 4.0 } else { count };
        let wide = (width - 56.0 - (per_row - 1.0) * 10.0) / per_row;
        for (i, choice) in asked.choices.iter().enumerate() {
            let (column, line) = (i as f32 % per_row, (i as f32 / per_row).floor());
            let at = pos2(r.left() + 28.0 + column * (wide + 10.0), y + line * 48.0);
            let b = Rect::from_min_size(at, vec2(wide, 38.0));
            let hit = click(ui, b, ("answer", i));
            let on = i == asked.chosen;
            let color = choice.color.as_deref().map_or(YEL, account_color);
            let strength = if on || hit.hovered() { 0.3 } else { 0.08 };
            let line = Stroke::new(if on { 2.0 } else { 1.0 }, color);
            p.add(Shape::convex_polygon(
                cut(b, 7.0),
                color.gamma_multiply(strength),
                line,
            ));
            let label = match choice.key {
                '\n' => format!("{}  (Enter)", choice.label),
                '\u{1b}' => format!("{}  (Esc)", choice.label),
                key => format!("{}  ({key})", choice.label),
            };
            let color = if on { TXT } else { NEU };
            p.text(b.center(), Align2::CENTER_CENTER, label, head(14.0), color);
            if hit.clicked() {
                picked = Some(i);
            }
        }
    });
    if let Some(i) = picked {
        app.answer(i);
    }
}

/// Why the data could not be opened, with what can be done about it.
pub fn trouble(ui: &Ui, area: Rect, text: &str, can_force: bool) -> Option<bool> {
    let p = ui.painter();
    let r = Rect::from_center_size(area.center(), vec2(640.0, 340.0));
    panel(p, r, "KOTSU DID NOT OPEN", RED2, true);
    let text = p.layout(text.to_owned(), body(16.0), TXT, r.width() - 56.0);
    p.galley(r.min + vec2(28.0, 52.0), text, TXT);
    let mut answer = None;
    for (i, name) in ["Close", "Open anyway"].into_iter().enumerate() {
        if i == 1 && !can_force {
            break;
        }
        let at = pos2(r.right() - 28.0 - 170.0 * (i + 1) as f32, r.bottom() - 62.0);
        let b = Rect::from_min_size(at, vec2(160.0, 38.0));
        let hit = click(ui, b, name);
        let color = if i == 0 { YEL } else { RED2 };
        let fill = color.gamma_multiply(if hit.hovered() { 0.3 } else { 0.1 });
        p.add(Shape::convex_polygon(
            cut(b, 7.0),
            fill,
            Stroke::new(1.0, color),
        ));
        p.text(b.center(), Align2::CENTER_CENTER, name, head(14.0), color);
        if hit.clicked() {
            answer = Some(i == 1);
        }
    }
    answer
}
