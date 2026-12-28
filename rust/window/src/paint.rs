//! Palette and drawing pieces: cut corners, light around the text, torn signs.

use eframe::egui::{
    Align2, Color32, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2,
};

pub const YEL: Color32 = Color32::from_rgb(252, 238, 10);
pub const YEL2: Color32 = Color32::from_rgb(168, 159, 0);
pub const CYAN: Color32 = Color32::from_rgb(2, 215, 242);
pub const RED: Color32 = Color32::from_rgb(255, 0, 60);
pub const RED2: Color32 = Color32::from_rgb(255, 92, 112);
pub const GRN: Color32 = Color32::from_rgb(0, 255, 159);
pub const TXT: Color32 = Color32::from_rgb(240, 240, 230);
pub const NEU: Color32 = Color32::from_rgb(150, 150, 130);
pub const DIM: Color32 = Color32::from_rgb(44, 43, 30);
pub const BG: Color32 = Color32::from_rgb(11, 11, 15);
pub const CARD: Color32 = Color32::from_rgb(18, 18, 23);
/// Menus and questions, over the rest.
pub const RAISED: Color32 = Color32::from_rgb(26, 26, 32);
pub const PANEL: Color32 = Color32::from_rgb(43, 42, 5);

pub fn head(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("head".into()))
}

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

/// Amounts: every digit has the same width, so columns line up.
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Repeatable noise: the same place and moment always give the same value.
pub fn noise(a: u64, b: u64) -> u64 {
    let mut x = a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    x ^= x >> 32;
    x = x.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    x ^ (x >> 29)
}

/// Decoding text: a share `done` (0 to 1) of the signs is already the real one.
pub fn scramble(text: &str, done: f64, tick: u64) -> String {
    const SIGNS: &[u8] = b"#%&$@01XZ7F";
    let sign = |(i, c): (usize, char)| {
        let n = noise(i as u64 + text.len() as u64 * 97, tick);
        let hidden = c != ' ' && (n % 1000) as f64 / 1000.0 >= done;
        if hidden {
            SIGNS[(n / 1000) as usize % SIGNS.len()] as char
        } else {
            c
        }
    };
    text.chars().enumerate().map(sign).collect()
}

/// A rectangle with the top left and bottom right corners cut.
pub fn cut(r: Rect, c: f32) -> Vec<Pos2> {
    vec![
        pos2(r.left() + c, r.top()),
        r.right_top(),
        pos2(r.right(), r.bottom() - c),
        pos2(r.right() - c, r.bottom()),
        r.left_bottom(),
        pos2(r.left(), r.top() + c),
    ]
}

pub fn panel(p: &Painter, r: Rect, title: &str, color: Color32, strong: bool) {
    let line = Stroke::new(
        if strong { 1.5 } else { 1.0 },
        color.gamma_multiply(if strong { 0.9 } else { 0.4 }),
    );
    p.add(Shape::convex_polygon(cut(r, 12.0), CARD, line));
    p.rect_filled(
        Rect::from_min_size(pos2(r.left() + 18.0, r.top() + 15.0), vec2(3.0, 13.0)),
        0.0,
        color,
    );
    p.text(
        pos2(r.left() + 28.0, r.top() + 21.5),
        Align2::LEFT_CENTER,
        title,
        head(13.0),
        color,
    );
}

/// Text with a soft light behind it.
pub fn lit(
    p: &Painter,
    at: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    glow: bool,
) -> Rect {
    if glow {
        let halo = color.gamma_multiply(0.035);
        for ring in [1.5_f32, 3.0, 5.0] {
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                p.text(
                    at + vec2(a.cos(), a.sin()) * ring,
                    align,
                    text,
                    font.clone(),
                    halo,
                );
            }
        }
    }
    p.text(at, align, text, font, color)
}

/// The same text torn in slices with split colors, like a bad signal.
pub fn torn(
    p: &Painter,
    at: Pos2,
    align: Align2,
    text: &str,
    font: FontId,
    color: Color32,
    tick: u64,
) {
    let size = p.layout_no_wrap(text.into(), font.clone(), color).size();
    let area = align.anchor_size(at, size);
    let slices = 7;
    for i in 0..slices {
        let h = area.height() / slices as f32;
        let slice = Rect::from_min_size(pos2(0.0, area.top() + i as f32 * h), vec2(9999.0, h));
        let n = noise(i, tick);
        let shift = if n.is_multiple_of(3) {
            (n / 3 % 37) as f32 - 18.0
        } else {
            0.0
        };
        let p = p.with_clip_rect(slice.intersect(p.clip_rect()));
        p.text(
            at + vec2(shift - 4.0, 0.0),
            align,
            text,
            font.clone(),
            CYAN.gamma_multiply(0.7),
        );
        p.text(
            at + vec2(shift + 4.0, 0.0),
            align,
            text,
            font.clone(),
            RED.gamma_multiply(0.7),
        );
        p.text(at + vec2(shift, 0.0), align, text, font.clone(), color);
    }
}

pub fn bar(p: &Painter, r: Rect, share: f32, color: Color32) {
    p.rect_filled(r, 0.0, DIM);
    let w = (r.width() * share.clamp(0.0, 1.0)).max(2.0);
    p.rect_filled(Rect::from_min_size(r.min, vec2(w, r.height())), 0.0, color);
}

pub fn outline(p: &Painter, r: Rect, color: Color32) {
    p.rect_stroke(r, 0.0, Stroke::new(1.0, color), StrokeKind::Inside);
}
