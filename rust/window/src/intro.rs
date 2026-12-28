//! The opening: logo, sign-in and start-up, once a day.
//! It is only scenery: Kotsu has no password, so none is asked.

use crate::app::{App, Scene};
use crate::paint::*;
use eframe::egui::{Align2, Painter, Rect, Shape, Stroke, pos2, vec2};

const MODULES: [&str; 6] = [
    "store.sqlite",
    "core.installments",
    "core.monthly",
    "exchange.merge",
    "sync.lock",
    "ui.window",
];

/// How long each scene lasts, in ticks of 50 ms.
pub fn length(scene: Scene) -> f64 {
    match scene {
        Scene::Logo => 50.0,
        Scene::Auth => 26.0,
        Scene::Boot => 54.0,
        Scene::Main => f64::INFINITY,
    }
}

pub fn draw(app: &App, p: &Painter, area: Rect) {
    let e = app.elapsed();
    let stage = Rect::from_center_size(area.center(), vec2(760.0, 460.0));
    match app.scene {
        Scene::Logo => logo(app, p, stage, e),
        Scene::Auth => auth(app, p, stage, e),
        _ => boot(app, p, stage, e),
    }
    let hint = "click or any key: next     Esc: skip all";
    p.text(
        area.center_bottom() - vec2(0.0, 26.0),
        Align2::CENTER_CENTER,
        hint,
        body(13.0),
        NEU,
    );
}

fn logo(app: &App, p: &Painter, s: Rect, e: f64) {
    for (i, c) in "KOTSU".chars().enumerate() {
        let at = pos2(s.center().x + (i as f32 - 2.0) * 128.0, s.top() + 150.0);
        let n = noise(i as u64, app.tick());
        if e >= 5.0 + i as f64 * 6.0 {
            // The whole name tears for an instant when the next letter locks.
            let hit = (e - 5.0) % 6.0 < 1.6 && e < 36.0;
            if hit {
                torn(
                    p,
                    at,
                    Align2::CENTER_CENTER,
                    &c.to_string(),
                    head(168.0),
                    YEL,
                    app.tick(),
                );
            } else {
                lit(
                    p,
                    at,
                    Align2::CENTER_CENTER,
                    &c.to_string(),
                    head(168.0),
                    YEL,
                    app.settings.glow,
                );
            }
        } else {
            let sign = ["X", "Z", "7", "#", "F", "%"][n as usize % 6];
            let color = if n & 256 == 0 { CYAN } else { RED };
            torn(
                p,
                at,
                Align2::CENTER_CENTER,
                sign,
                head(168.0),
                color,
                app.tick(),
            );
        }
    }
    let y = s.top() + 278.0;
    let line = scramble(
        "MONEY LEDGER  ::  LOCAL FIRST  ::  OFFLINE",
        (e - 26.0) / 12.0,
        app.tick(),
    );
    p.text(
        pos2(s.center().x, y),
        Align2::CENTER_CENTER,
        line,
        head(20.0),
        TXT,
    );
    let half = 330.0 * (e / 36.0).min(1.0) as f32;
    p.hline(
        s.center().x - half..=s.center().x + half,
        y + 30.0,
        Stroke::new(2.0, YEL2),
    );
    let (text, color) = if e >= 36.0 {
        ("SYS ▸ signal lock acquired", GRN)
    } else {
        ("SYS ▸ decoding header …", YEL)
    };
    p.text(
        pos2(s.center().x, y + 60.0),
        Align2::CENTER_CENTER,
        text,
        mono(14.0),
        color,
    );
}

fn auth(app: &App, p: &Painter, s: Rect, e: f64) {
    let r = Rect::from_center_size(s.center(), vec2(560.0, 300.0));
    panel(p, r, "SESSION KEY", YEL, true);
    let field = Rect::from_min_size(r.min + vec2(28.0, 48.0), vec2(504.0, 56.0));
    p.add(Shape::convex_polygon(
        cut(field, 10.0),
        BG,
        Stroke::new(1.5, YEL),
    ));
    let cursor = if (app.tick() / 6).is_multiple_of(2) {
        "█"
    } else {
        " "
    };
    let dots = "•".repeat((e / 2.0).min(12.0) as usize);
    p.text(
        field.left_center() + vec2(18.0, 0.0),
        Align2::LEFT_CENTER,
        format!("▸ {dots}{cursor}"),
        mono(20.0),
        TXT,
    );
    let facts = [
        ("LEDGER", app.source.as_str(), TXT),
        ("NETWORK", "none, this app is offline", NEU),
        ("PASSWORD", "none, the session opens by itself", NEU),
    ];
    for (i, (name, what, color)) in facts.into_iter().enumerate() {
        let y = r.top() + 146.0 + i as f32 * 38.0;
        p.text(
            pos2(r.left() + 28.0, y),
            Align2::LEFT_CENTER,
            name,
            head(14.0),
            CYAN,
        );
        p.text(
            pos2(r.left() + 140.0, y),
            Align2::LEFT_CENTER,
            what,
            body(16.0),
            color,
        );
    }
}

fn boot(app: &App, p: &Painter, s: Rect, e: f64) {
    p.text(
        s.left_top(),
        Align2::LEFT_TOP,
        format!("INITIALIZING KOTSU {}", crate::VERSION),
        head(22.0),
        CYAN,
    );
    for (i, module) in MODULES.iter().enumerate() {
        let done = ((e - 3.0 - i as f64 * 5.0) * 7.0).min(100.0);
        if done < 0.0 {
            continue;
        }
        let (y, ready) = (s.top() + 66.0 + i as f32 * 42.0, done >= 100.0);
        p.text(
            pos2(s.left(), y),
            Align2::LEFT_CENTER,
            module,
            body(16.0),
            if ready { TXT } else { YEL },
        );
        let r = Rect::from_min_size(pos2(s.left() + 200.0, y - 5.0), vec2(400.0, 10.0));
        bar(p, r, done as f32 / 100.0, if ready { YEL } else { CYAN });
        p.text(
            pos2(s.left() + 660.0, y),
            Align2::RIGHT_CENTER,
            format!("{done:.0}%"),
            mono(14.0),
            TXT,
        );
        let (state, color) = if ready { ("OK", GRN) } else { ("··", YEL) };
        p.text(
            pos2(s.right() - 30.0, y),
            Align2::CENTER_CENTER,
            state,
            head(15.0),
            color,
        );
    }
    let notes = [
        (26.0, app.summary(), NEU),
        (34.0, "your data stays on this computer".to_owned(), NEU),
        (45.0, "ALL MODULES LOADED".to_owned(), GRN),
    ];
    for (i, (from, text, color)) in notes.into_iter().enumerate() {
        if e > from {
            p.text(
                pos2(s.left(), s.top() + 346.0 + i as f32 * 32.0),
                Align2::LEFT_CENTER,
                text,
                body(16.0),
                color,
            );
        }
    }
}
