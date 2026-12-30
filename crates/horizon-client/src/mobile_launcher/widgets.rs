//! Shared North Star visual tokens, geometric icons, and formatting helpers.

use super::ButtonId;
use crate::launcher_backend::{
    Account, Head, Profile, ProfileState, Progress, Setup, Stage, VANILLA,
    i18n::{tr, trf},
};
use crate::level_loading::{Ink, north_star};
use crate::menu_style;
use crate::ui_theme::{self, Face, Shape, Ui, color};

pub(super) mod palette {
    use super::color;

    // Colors match the six swatches in the approved standalone previews.
    pub const THEMES: [(&str, u32); 6] = [
        ("Meridian Violet", 0xbb9aff),
        ("Emerald Green", 0x1ed760),
        ("Glacier Blue", 0x6fc5ff),
        ("Cherry Blossom", 0xff90bd),
        ("Sunset Gold", 0xffbd60),
        ("Redstone", 0xff7369),
    ];
    pub const DEFAULT_THEME: usize = 0;
    thread_local! { static ACCENT: std::cell::Cell<u32> = const {std::cell::Cell::new(THEMES[DEFAULT_THEME].1)}; }
    pub fn set_theme(index: usize) {
        ACCENT.set(THEMES[index].1);
    }
    pub(super) fn shade(white: u32, weight: u32) -> u32 {
        let rgb = ACCENT.get();
        let component =
            |shift: u32| (((rgb >> shift & 255) * weight + white * (100 - weight)) / 100) << shift;
        color::hex(component(16) | component(8) | component(0), 255)
    }

    pub fn bg_outer() -> u32 {
        color::hex(0x0a0a0c, 255)
    }
    pub fn rail() -> u32 {
        color::hex(0x0e0e11, 248)
    }
    pub fn card() -> u32 {
        color::hex(0x141416, 244)
    }
    pub fn card_solid() -> u32 {
        color::hex(0x141416, 255)
    }
    /// The phone's page fill; popups, sheets and desktop panels keep `card_solid()`.
    pub fn page() -> u32 {
        color::hex(0x121212, 255)
    }
    /// Inactive filter pills and chip buttons (hover `0x333333`).
    pub fn pill() -> u32 {
        color::hex(0x2a2a2a, 255)
    }
    /// The PC's round buttons, search field, menus and hovered rows (their hover: `pill()`).
    pub fn raised() -> u32 {
        color::hex(0x1f1f1f, 255)
    }
    /// Desktop sidebar active row and quick cards (hover `pill()`).
    pub fn row_active() -> u32 {
        color::hex(0x232323, 255)
    }
    /// Settings value text and its chevron (the chevron at 45% alpha).
    pub fn value() -> u32 {
        color::hex(0xb3b3b3, 255)
    }
    /// Dock inactive label/icon and small captions under covers.
    pub fn dim() -> u32 {
        color::hex(0xa7a7a7, 255)
    }
    /// `a` at weight `t` over `b`, opaque. Channels are blended as stored, so any packing works.
    pub fn mix(a: u32, b: u32, t: f32) -> u32 {
        let ch = |s: u32| {
            let (x, y) = ((a >> s & 255) as f32, (b >> s & 255) as f32);
            ((x * t + y * (1.0 - t)).round() as u32) << s
        };
        255 << 24 | ch(16) | ch(8) | ch(0)
    }
    pub fn surface() -> u32 {
        color::hex(0x19191c, 255)
    }
    pub fn surface_hover() -> u32 {
        color::hex(0x242428, 255)
    }
    pub fn border() -> u32 {
        color::hex(0x2e2e33, 220)
    }
    pub fn border_subtle() -> u32 {
        color::hex(0x222226, 190)
    }
    pub fn accent_fill() -> u32 {
        shade(0, 49)
    }
    pub fn accent() -> u32 {
        color::hex(ACCENT.get(), 255)
    }
    pub fn accent_star() -> u32 {
        shade(255, 72)
    }
    pub fn text() -> u32 {
        color::hex(0xfafafa, 255)
    }
    pub fn body() -> u32 {
        color::hex(0xe4e4e7, 255)
    }
    pub fn muted() -> u32 {
        color::hex(0xaaa8b1, 255)
    }
    pub fn logo_gray() -> u32 {
        color::hex(0x71717a, 255)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tone {
    Primary,
    Secondary,
    Ghost,
    Danger,
    Banner,
    /// Borderless `pill()` chip (phone Detail "Add content"): SemiBold 13, white.
    Chip,
    /// A question's answer: solid red, white SemiBold label.
    Delete,
    /// A question's answer that deletes nothing: `Primary` with the same label size.
    Answer,
    /// The answer under it: the label alone.
    Plain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RailIcon {
    Home,
    Mods,
    Skins,
    Search,
}

#[derive(Clone, Copy)]
pub(super) struct HitRect {
    pub id: ButtonId,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl HitRect {
    pub fn contains(&self, (cx, cy): (f32, f32)) -> bool {
        cx >= self.x && cx < self.x + self.w && cy >= self.y && cy < self.y + self.h
    }
}

pub(super) enum Canvas<'r, 'a> {
    Draw(&'r mut Ui<'a>),
    Hit(&'r Ui<'a>),
}

impl<'a> Canvas<'_, 'a> {
    pub fn ro(&self) -> &Ui<'a> {
        match self {
            Self::Draw(ui) => ui,
            Self::Hit(ui) => ui,
        }
    }

    pub fn paint(&mut self) -> Option<&mut Ui<'a>> {
        match self {
            Self::Draw(ui) => Some(ui),
            Self::Hit(_) => None,
        }
    }
}

pub(super) fn clip_list_paint(
    ui: &mut Canvas<'_, '_>,
    first_vertex: Option<usize>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    if let (Some(start), Some(p)) = (first_vertex, ui.paint()) {
        let g = |v: f32| (v * p.density).round() / p.batch.scale;
        p.batch.clip_since(start, g(x), g(y), g(x + w), g(y + h));
    }
}

/// Clip a scroll viewport's paint and hit rectangles to the same bounds.
pub(super) fn clip_list(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    first_vertex: Option<usize>,
    first_hit: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    clip_list_paint(ui, first_vertex, x, y, w, h);
    let cut: Vec<_> = hits
        .drain(first_hit..)
        .filter_map(|mut hit| {
            let right = (hit.x + hit.w).min(x + w);
            let bottom = (hit.y + hit.h).min(y + h);
            hit.x = hit.x.max(x);
            hit.y = hit.y.max(y);
            hit.w = right - hit.x;
            hit.h = bottom - hit.y;
            (hit.w > 0.0 && hit.h > 0.0).then_some(hit)
        })
        .collect();
    hits.extend(cut);
}

pub(super) fn draw_backdrop(p: &mut Ui, w: f32, h: f32) {
    p.rounded(0.0, 0.0, w, h, 0.0, palette::bg_outer());
    let span = w.max(h);
    radial_glow(
        p,
        w * 0.14,
        -h * 0.08,
        span * 0.56,
        palette::accent_fill(),
        0.10,
    );
    radial_glow(p, w * 0.88, h * 1.08, span * 0.48, palette::accent(), 0.08);
}

/// Large glows use vertex colors. Rasterizing each radius into the shared glyph atlas can
/// exhaust it mid-frame and replace texture regions that preceding text and glows still use.
fn radial_glow(p: &mut Ui, cx: f32, cy: f32, radius: f32, ink: u32, alpha: f32) {
    if p.fine.get() && radius * p.density <= 640.0 {
        return super::fine::glow(p, cx, cy, radius, color::with_alpha(ink, alpha));
    }
    const SIDES: usize = 32;
    let scale = p.density / p.batch.scale;
    let rings = [(0.0, alpha), (0.4, alpha * 0.38), (1.0, 0.0)];
    let ray = |i: usize| (std::f32::consts::TAU * i as f32 / SIDES as f32).sin_cos();
    for i in 0..SIDES {
        let (sin0, cos0) = ray(i);
        let (sin1, cos1) = ray(i + 1);
        let at = |r: f32, sin: f32, cos: f32| {
            [
                (cx + radius * r * cos) * scale,
                (cy + radius * r * sin) * scale,
            ]
        };
        for ring in rings.windows(2) {
            let (inner, a) = ring[0];
            let (outer, b) = ring[1];
            let inside = color::with_alpha(ink, a);
            let outside = color::with_alpha(ink, b);
            let start = p.batch.vertices.len();
            p.batch.fill_quad(
                p.atlas,
                [
                    at(inner, sin0, cos0),
                    at(outer, sin0, cos0),
                    at(outer, sin1, cos1),
                    at(inner, sin1, cos1),
                ],
                inside,
            );
            for (v, ink) in p.batch.vertices[start..]
                .iter_mut()
                .zip([inside, outside, outside, inside, outside, inside])
            {
                v.color = ink;
            }
        }
    }
}

pub(super) fn draw_plate(ui: &mut Canvas<'_, '_>, x: f32, y: f32, w: f32, h: f32, border_col: u32) {
    if let Some(p) = ui.paint() {
        p.rounded(x, y, w, h, 16.0, palette::card_solid());
        p.border(x, y, w, h, 16.0, border_col);
    }
}

/// The widest a question gets; its words fill 48 dp less.
pub(super) const QUESTION_W: f32 = 328.0;

/// A question, or what went wrong, with its two answers: a box as wide as its words, everything
/// centred, the answers under each other. A window too short for that sets them side by side.
pub(super) fn draw_question(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    (x, y, w, avail_h): (f32, f32, f32, f32),
    title: &str,
    body: &str,
    (yes, tone, yes_label): (ButtonId, Tone, &str),
    (no, no_label): (ButtonId, &str),
) {
    let max_w = w.min(QUESTION_W) - 48.0;
    let title = truncate_to_fit(ui.ro(), Face::SemiBold, 20.0, title, max_w);
    let mut lines = wrap_lines(ui.ro(), Face::Regular, 14.0, body, max_w);
    lines.truncate(((avail_h - 113.0) / 20.0).clamp(0.0, 5.0) as usize);
    // A path or an address can be one word longer than the box.
    for line in &mut lines {
        *line = truncate_to_fit(ui.ro(), Face::Regular, 14.0, line, max_w);
    }
    let text_h = 33.0 + lines.len() as f32 * 20.0;
    let stacked = avail_h >= text_h + 174.0;
    let answer = |label| ui.ro().measure(Face::SemiBold, 15.0, label) + 56.0;
    let answers = if stacked { answer(yes_label) } else { answer(yes_label).max(answer(no_label)) * 2.0 + 12.0 };
    let inner_w = lines.iter().map(|line| ui.ro().measure(Face::Regular, 14.0, line))
        .fold(ui.ro().measure(Face::SemiBold, 20.0, &title).max(answers), f32::max)
        .min(max_w).ceil();
    let answer_w = answers.clamp(98.0, inner_w.max(98.0));
    let card_w = inner_w + 48.0;
    let card_h = (text_h + if stacked { 174.0 } else { 80.0 }).min(avail_h);
    let x = x + ((w - card_w) * 0.5).round();
    let top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
    let pad = if stacked { 22.0 } else { 12.0 };
    if let Some(p) = ui.paint() {
        p.rounded(x, top, card_w, card_h, 8.0, color::hex(0x292929, 255));
        let mut centred = |face, size, line_h, y, ink, text: &str| {
            let tw = p.measure(face, size, text);
            p.text_line(face, size, line_h, x + (card_w - tw) * 0.5, y, ink, text);
        };
        centred(Face::SemiBold, 20.0, 28.0, top + pad, palette::text(), &title);
        for (i, line) in lines.iter().enumerate() {
            centred(Face::Regular, 14.0, 20.0, top + pad + 33.0 + i as f32 * 20.0, palette::body(), line);
        }
    }
    let (no_at, yes_at) = if stacked {
        let (bx, by) = (x + (card_w - answer_w) * 0.5, top + pad + text_h);
        ((bx, by + 80.0, answer_w), (bx, by + 24.0, answer_w))
    } else {
        let (half, by) = ((inner_w - 12.0) * 0.5, top + card_h - 58.0);
        ((x + 24.0, by, half), (x + 36.0 + half, by, half))
    };
    draw_button(ui, hits, no, no_at.0, no_at.1, no_at.2, 48.0, Tone::Plain, no_label);
    draw_button(ui, hits, yes, yes_at.0, yes_at.1, yes_at.2, 48.0, tone, yes_label);
}

/// `Meridian Logo/03 North Star.svg` rendered via GPU quads.
pub(super) fn draw_meridian_north_star(p: &mut Ui, x: f32, y: f32, size: f32) {
    let k = p.density / p.batch.scale;
    let mut quads = Vec::new();
    north_star(|corners, ink| {
        let color = match ink {
            Ink::White => palette::text(),
            Ink::Accent => palette::accent(),
            Ink::Gray => palette::logo_gray(),
            Ink::Star => palette::accent_star(),
        };
        if p.fine.get() {
            quads.push((corners, color));
            return;
        }
        let corners = corners.map(|[sx, sy]| [(x + sx * size) * k, (y + sy * size) * k]);
        p.batch.fill_quad(p.atlas, corners, color);
    });
    if !quads.is_empty() {
        super::fine::quads(p, x, y, size, quads);
    }
}

/// Pixel-art construction of `Meridian Logo/03 North Star - Pixelated.svg` (`PIXEL_LOGO`),
/// mapped from viewBox `(2.5, 2.0, 28.0, 28.0)` into `(x, y, size)` via GPU quads.
pub(super) fn draw_meridian_north_star_pixel(p: &mut Ui, x: f32, y: f32, size: f32) {
    let k = p.density / p.batch.scale;
    let (vx, vy, vw) = (2.5_f32, 2.0_f32, 28.0_f32);
    let rect = |p: &mut Ui, rx: f32, ry: f32, rw: f32, rh: f32, col: u32| {
        let x0 = (x + (rx - vx) / vw * size) * k;
        let y0 = (y + (ry - vy) / vw * size) * k;
        let x1 = (x + (rx + rw - vx) / vw * size) * k;
        let y1 = (y + (ry + rh - vy) / vw * size) * k;
        p.batch
            .fill_quad(p.atlas, [[x0, y0], [x1, y0], [x1, y1], [x0, y1]], col);
    };

    let gray_hi = color::hex(0x8c8a96, 255);
    let gray = palette::logo_gray();
    let gray_lo = color::hex(0x5e5c68, 255);
    let white = palette::text();
    let white_lo = color::hex(0xdcd8eb, 255);
    let star_dark = palette::shade(0, 78);
    let star_mid = palette::accent();
    let star_hi = palette::accent_star();
    let star_core = palette::shade(255, 22);
    let orbit_deep = palette::shade(0, 62);
    let orbit_dim = palette::shade(0, 70);
    let orbit_mid = palette::shade(0, 83);
    let orbit_shade = palette::shade(0, 88);
    let orbit = palette::accent();
    let orbit_hi = palette::accent_star();

    // Left pillar
    for (rx, ry, rw, rh, col) in [
        (9.0, 8.0, 1.0, 12.0, gray_hi),
        (9.0, 20.0, 1.0, 1.0, gray),
        (10.0, 9.0, 1.0, 13.0, gray),
        (11.0, 10.0, 1.0, 13.0, gray),
        (12.0, 11.0, 1.0, 13.0, gray_lo),
    ] {
        rect(p, rx, ry, rw, rh, col);
    }

    // Right pillar
    for (rx, ry, rw, rh, col) in [
        (20.0, 11.0, 1.0, 13.0, white),
        (21.0, 10.0, 1.0, 13.0, white),
        (22.0, 9.0, 1.0, 13.0, white),
        (23.0, 8.0, 1.0, 1.0, white),
        (23.0, 9.0, 1.0, 12.0, white_lo),
    ] {
        rect(p, rx, ry, rw, rh, col);
    }

    // North star
    for (rx, ry, rw, rh, col) in [
        (15.0, 12.0, 1.0, 1.0, star_dark),
        (17.0, 12.0, 1.0, 1.0, star_dark),
        (15.0, 14.0, 1.0, 1.0, star_dark),
        (17.0, 14.0, 1.0, 1.0, star_dark),
        (16.0, 11.0, 1.0, 1.0, star_mid),
        (16.0, 15.0, 1.0, 1.0, star_mid),
        (14.0, 13.0, 1.0, 1.0, star_mid),
        (18.0, 13.0, 1.0, 1.0, star_mid),
        (16.0, 12.0, 1.0, 1.0, star_hi),
        (16.0, 14.0, 1.0, 1.0, star_hi),
        (15.0, 13.0, 1.0, 1.0, star_hi),
        (17.0, 13.0, 1.0, 1.0, star_hi),
        (16.0, 13.0, 1.0, 1.0, star_core),
    ] {
        rect(p, rx, ry, rw, rh, col);
    }

    // Orbit ring
    for (rx, ry, rw, rh, col) in [
        (15.0, 10.0, 1.0, 1.0, orbit_deep),
        (15.0, 9.0, 1.0, 1.0, orbit_mid),
        (16.0, 8.0, 1.0, 1.0, orbit),
        (17.0, 6.0, 1.0, 2.0, orbit),
        (18.0, 5.0, 1.0, 1.0, orbit),
        (19.0, 4.0, 1.0, 1.0, orbit),
        (20.0, 3.0, 2.0, 1.0, orbit_hi),
        (20.0, 4.0, 2.0, 1.0, orbit),
        (21.0, 5.0, 1.0, 5.0, orbit),
        (22.0, 5.0, 1.0, 2.0, orbit_hi),
        (22.0, 7.0, 1.0, 3.0, orbit),
        (21.0, 10.0, 1.0, 2.0, orbit),
        (20.0, 12.0, 2.0, 1.0, orbit),
        (20.0, 13.0, 1.0, 1.0, orbit),
        (19.0, 14.0, 2.0, 1.0, orbit),
        (19.0, 15.0, 1.0, 1.0, orbit),
        (18.0, 16.0, 2.0, 1.0, orbit),
        (18.0, 17.0, 1.0, 1.0, orbit),
        (17.0, 18.0, 2.0, 1.0, orbit),
        (17.0, 19.0, 1.0, 1.0, orbit),
        (16.0, 20.0, 2.0, 1.0, orbit),
        (16.0, 21.0, 1.0, 1.0, orbit),
        (15.0, 22.0, 2.0, 1.0, orbit),
        (15.0, 23.0, 1.0, 1.0, orbit),
        (14.0, 24.0, 2.0, 1.0, orbit),
        (13.0, 25.0, 2.0, 1.0, orbit),
        (12.0, 26.0, 2.0, 1.0, orbit),
        (10.0, 27.0, 3.0, 1.0, orbit),
        (10.0, 28.0, 2.0, 1.0, orbit_shade),
        (9.0, 24.0, 1.0, 3.0, orbit),
        (10.0, 23.0, 1.0, 1.0, orbit_shade),
        (10.0, 22.0, 1.0, 1.0, orbit_dim),
    ] {
        rect(p, rx, ry, rw, rh, col);
    }
}

/// Framed Meridian North Star logo tile anchored at the top-left of the launcher rail.
/// The North Star logo in a `size` square, on its own (no plate behind it).
pub(super) fn draw_north_star_badge(p: &mut Ui, x: f32, y: f32, size: f32) {
    let pad = (size * 0.08).round();
    if ui_theme::pixel_font() {
        draw_meridian_north_star_pixel(p, x + pad, y + pad, size - pad * 2.0);
    } else {
        draw_meridian_north_star(p, x + pad, y + pad, size - pad * 2.0);
    }
}

/// The rail icons' line, `t` thick from `a` to `b` (UI units), with round ends and joins.
fn stroke(p: &mut Ui, a: [f32; 2], b: [f32; 2], t: f32, col: u32) {
    if p.fine.get() {
        return p.mask(&[Shape { points: vec![a, b], closed: false, width: t }], col);
    }
    let k = p.density / p.batch.scale;
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy).max(f32::EPSILON);
    let (nx, ny) = (-dy / len * t * 0.5, dx / len * t * 0.5);
    p.batch.fill_quad(
        p.atlas,
        [
            [(a[0] + nx) * k, (a[1] + ny) * k],
            [(b[0] + nx) * k, (b[1] + ny) * k],
            [(b[0] - nx) * k, (b[1] - ny) * k],
            [(a[0] - nx) * k, (a[1] - ny) * k],
        ],
        col,
    );
    for [x, y] in [a, b] {
        p.rounded(x - t * 0.5, y - t * 0.5, t, t, t * 0.5, col);
    }
}

/// An outline on the icons' 18-unit grid, centred on `(cx, cy)`: one stroke weight for all.
fn icon_path(p: &mut Ui, cx: f32, cy: f32, sz: f32, col: u32, points: &[[f32; 2]], closed: bool) {
    let s = sz / 18.0;
    let at = |[x, y]: [f32; 2]| [cx + (x - 9.0) * s, cy + (y - 9.0) * s];
    if p.fine.get() {
        return p.mask(&[Shape { points: points.iter().map(|&q| at(q)).collect(), closed, width: 1.7 * s }], col);
    }
    let ends = closed.then(|| [points[points.len() - 1], points[0]]);
    for pair in points.windows(2).map(|w| [w[0], w[1]]).chain(ends) {
        stroke(p, at(pair[0]), at(pair[1]), 1.7 * s, col);
    }
}

/// Tabler Icons' 24-unit outlines (3.24.0, MIT, Paweł Kuna; `THIRD_PARTY_NOTICES.md`), drawn as
/// the rail's strokes are (`icon_path`, an 18-unit grid): each SVG path's pieces, curves and arcs
/// as short lines ([`svg_path`]).
pub(super) fn tabler(p: &mut Ui, cx: f32, cy: f32, size: f32, paths: &[&str], col: u32) {
    if p.fine.get() {
        let s = size / 24.0;
        let shapes: Vec<Shape> = paths.iter().flat_map(|d| outline(d, 3)).map(|(points, closed)| Shape {
            points: points.iter().map(|[x, y]| [cx + (x - 12.0) * s, cy + (y - 12.0) * s]).collect(),
            closed,
            width: 2.0 * s,
        }).collect();
        return p.mask(&shapes, col);
    }
    for d in paths {
        for (points, closed) in svg_path(d) {
            let points: Vec<[f32; 2]> = points.iter().map(|[x, y]| [x * 0.75, y * 0.75]).collect();
            icon_path(p, cx, cy, size, col, &points, closed);
        }
    }
}

/// Search magnifier, or the close mark while search is expanded.
pub(super) fn draw_icon_search(p: &mut Ui, cx: f32, cy: f32, size: f32, ink: u32, close: bool) {
    use super::contour_icons::{Icon, draw};
    if draw(p, if close { Icon::Close } else { Icon::Search }, cx, cy, size, ink) { return; }
    if close {
        icon_path(p, cx, cy, size, ink, &[[5.0, 5.0], [13.0, 13.0]], false);
        icon_path(p, cx, cy, size, ink, &[[13.0, 5.0], [5.0, 13.0]], false);
    } else {
        tabler(
            p,
            cx,
            cy,
            size,
            &["M3 10a7 7 0 1 0 14 0a7 7 0 1 0 -14 0", "M15 15l5 5"],
            ink,
        );
    }
}

/// Tabler's `ban`, for an unequipped cape.
pub(super) fn draw_icon_ban(p: &mut Ui, cx: f32, cy: f32, size: f32, ink: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Ban, cx, cy, size, ink) { return; }
    tabler(
        p,
        cx,
        cy,
        size,
        &["M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0", "M5.7 5.7l12.6 12.6"],
        ink,
    );
}

/// Two sheets, with the front sheet drawn as a complete outline.
pub(super) fn draw_icon_copy(p: &mut Ui, cx: f32, cy: f32, size: f32, ink: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Copy, cx, cy, size, ink) { return; }
    tabler(
        p,
        cx,
        cy,
        size,
        &[
            "M8 8h10a2 2 0 0 1 2 2v10a2 2 0 0 1 -2 2H8a2 2 0 0 1 -2 -2V10a2 2 0 0 1 2 -2",
            "M4 16H3a1 1 0 0 1 -1 -1V4a2 2 0 0 1 2 -2h10a2 2 0 0 1 2 2v2",
        ],
        ink,
    );
}

/// Tabler's `home`.
pub(super) fn draw_icon_home(p: &mut Ui, cx: f32, cy: f32, sz: f32, col: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Home, cx, cy, sz, col) { return; }
    let paths = [
        "M5 12l-2 0l9 -9l9 9l-2 0",
        "M5 12v7a2 2 0 0 0 2 2h10a2 2 0 0 0 2 -2v-7",
        "M9 21v-6a2 2 0 0 1 2 -2h2a2 2 0 0 1 2 2v6",
    ];
    tabler(p, cx, cy, sz, &paths, col);
}

/// Tabler's `puzzle`.
#[allow(dead_code)]
pub(super) fn draw_icon_mods(p: &mut Ui, cx: f32, cy: f32, sz: f32, col: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Mod, cx, cy, sz, col) { return; }
    let piece = "M4 7h3a1 1 0 0 0 1 -1v-1a2 2 0 0 1 4 0v1a1 1 0 0 0 1 1h3a1 1 0 0 1 1 1v3a1 1 0 0 0 1 1h1a2 2 0 0 1 0 4h-1a1 1 0 0 0 -1 1v3a1 1 0 0 1 -1 1h-3a1 1 0 0 1 -1 -1v-1a2 2 0 0 0 -4 0v1a1 1 0 0 1 -1 1h-3a1 1 0 0 1 -1 -1v-3a1 1 0 0 1 1 -1h1a2 2 0 0 0 0 -4h-1a1 1 0 0 1 -1 -1v-3a1 1 0 0 1 1 -1";
    tabler(p, cx, cy, sz, &[piece], col);
}

/// Tabler's `stack-2`.
pub(super) fn draw_icon_profiles(p: &mut Ui, cx: f32, cy: f32, sz: f32, col: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Profiles, cx, cy, sz, col) { return; }
    let paths = [
        "M12 4l-8 4l8 4l8 -4l-8 -4",
        "M4 12l8 4l8 -4",
        "M4 16l8 4l8 -4",
    ];
    tabler(p, cx, cy, sz, &paths, col);
}

/// Tabler's `shirt`.
pub(super) fn draw_icon_skins(p: &mut Ui, cx: f32, cy: f32, sz: f32, col: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Skins, cx, cy, sz, col) { return; }
    let shirt = "M15 4l6 2v5h-3v8a1 1 0 0 1 -1 1h-10a1 1 0 0 1 -1 -1v-8h-3v-5l6 -2a3 3 0 0 0 6 0";
    tabler(p, cx, cy, sz, &[shirt], col);
}

/// Tabler's `settings`.
pub(super) fn draw_icon_settings(p: &mut Ui, cx: f32, cy: f32, sz: f32, col: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Settings, cx, cy, sz, col) { return; }
    let paths = [
        "M10.325 4.317c.426 -1.756 2.924 -1.756 3.35 0a1.724 1.724 0 0 0 2.573 1.066c1.543 -.94 3.31 .826 2.37 2.37a1.724 1.724 0 0 0 1.065 2.572c1.756 .426 1.756 2.924 0 3.35a1.724 1.724 0 0 0 -1.066 2.573c.94 1.543 -.826 3.31 -2.37 2.37a1.724 1.724 0 0 0 -2.572 1.065c-.426 1.756 -2.924 1.756 -3.35 0a1.724 1.724 0 0 0 -2.573 -1.066c-1.543 .94 -3.31 -.826 -2.37 -2.37a1.724 1.724 0 0 0 -1.065 -2.572c-1.756 -.426 -1.756 -2.924 0 -3.35a1.724 1.724 0 0 0 1.066 -2.573c-.94 -1.543 .826 -3.31 2.37 -2.37c1 .608 2.296 .07 2.572 -1.065z",
        "M9 12a3 3 0 1 0 6 0a3 3 0 0 0 -6 0",
    ];
    tabler(p, cx, cy, sz, &paths, col);
}

/// An SVG path's pieces as points, each with whether it closes: the commands Tabler's outlines
/// use (M L H V C A Z, absolute or relative, a command's letter repeated or left out), curves and
/// arcs cut into short lines.
pub(super) fn svg_path(d: &str) -> Vec<(Vec<[f32; 2]>, bool)> {
    outline(d, 1)
}

/// [`svg_path`] with its curves and arcs cut into `detail` times as many lines.
pub(super) fn outline(d: &str, detail: usize) -> Vec<(Vec<[f32; 2]>, bool)> {
    // Its letters and numbers, in order ("-.94" and ".826" are numbers; "1.5.5" is two).
    let mut tokens: Vec<Result<char, f32>> = Vec::new();
    let mut chars = d.char_indices().peekable();
    while let Some(&(i, c)) = chars.peek() {
        if c.is_ascii_alphabetic() {
            tokens.push(Ok(c));
            chars.next();
        } else if c == '-' || c == '.' || c.is_ascii_digit() {
            let mut end = i + c.len_utf8();
            let mut dot = c == '.';
            chars.next();
            while let Some(&(j, n)) = chars.peek() {
                if n.is_ascii_digit() || (n == '.' && !dot) {
                    dot |= n == '.';
                    end = j + 1;
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(Err(d[i..end].parse().unwrap_or(0.0)));
        } else {
            chars.next();
        }
    }
    let mut pieces: Vec<(Vec<[f32; 2]>, bool)> = Vec::new();
    let (mut at, mut start) = ([0.0f32, 0.0], [0.0f32, 0.0]);
    let mut command = 'M';
    let mut i = 0;
    let take = |i: &mut usize, n: usize| -> Option<Vec<f32>> {
        let v: Vec<f32> = tokens
            .get(*i..*i + n)?
            .iter()
            .map(|t| t.err())
            .collect::<Option<_>>()?;
        *i += n;
        Some(v)
    };
    while i < tokens.len() {
        if let Ok(c) = tokens[i] {
            command = c;
            i += 1;
        }
        let rel = command.is_ascii_lowercase();
        let base = if rel { at } else { [0.0, 0.0] };
        let line = |pieces: &mut Vec<(Vec<[f32; 2]>, bool)>, to: [f32; 2]| {
            if let Some((points, _)) = pieces.last_mut() {
                points.push(to);
            }
        };
        match command.to_ascii_uppercase() {
            'M' => {
                let Some(v) = take(&mut i, 2) else { break };
                at = [base[0] + v[0], base[1] + v[1]];
                start = at;
                pieces.push((vec![at], false));
                // Numbers after a move are lines.
                command = if rel { 'l' } else { 'L' };
            }
            'L' => {
                let Some(v) = take(&mut i, 2) else { break };
                at = [base[0] + v[0], base[1] + v[1]];
                line(&mut pieces, at);
            }
            'H' => {
                let Some(v) = take(&mut i, 1) else { break };
                at[0] = base[0] + v[0];
                line(&mut pieces, at);
            }
            'V' => {
                let Some(v) = take(&mut i, 1) else { break };
                at[1] = base[1] + v[0];
                line(&mut pieces, at);
            }
            'C' => {
                let Some(v) = take(&mut i, 6) else { break };
                let p0 = at;
                let [p1, p2, p3] = [0, 2, 4].map(|k| [base[0] + v[k], base[1] + v[k + 1]]);
                for step in 1..=6 * detail {
                    let t = step as f32 / (6 * detail) as f32;
                    let u = 1.0 - t;
                    let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                    let q =
                        [0, 1].map(|k| w[0] * p0[k] + w[1] * p1[k] + w[2] * p2[k] + w[3] * p3[k]);
                    line(&mut pieces, q);
                }
                at = p3;
            }
            'A' => {
                let Some(v) = take(&mut i, 7) else { break };
                let to = [base[0] + v[5], base[1] + v[6]];
                for q in arc_points(at, to, v[0], v[1], v[2], v[3] != 0.0, v[4] != 0.0, detail) {
                    line(&mut pieces, q);
                }
                at = to;
            }
            'Z' => {
                if let Some((_, closed)) = pieces.last_mut() {
                    *closed = true;
                }
                at = start;
                // Only a letter may follow.
                if matches!(tokens.get(i), Some(Err(_))) {
                    break;
                }
            }
            // A command these outlines don't use: stop rather than draw it wrong.
            _ => break,
        }
    }
    pieces
}

/// SVG's elliptical arc from `from` to `to` as points after `from` (its endpoint form turned into
/// a centre and angles, SVG 1.1 F.6.5), a point every 22.5 degrees or less.
fn arc_points(
    from: [f32; 2],
    to: [f32; 2],
    rx: f32,
    ry: f32,
    degrees: f32,
    large: bool,
    sweep: bool,
    detail: usize,
) -> Vec<[f32; 2]> {
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx == 0.0 || ry == 0.0 || from == to {
        return vec![to];
    }
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (hx, hy) = ((from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0);
    let (x1, y1) = (cos * hx + sin * hy, -sin * hx + cos * hy);
    let grow = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if grow > 1.0 {
        rx *= grow.sqrt();
        ry *= grow.sqrt();
    }
    let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1;
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let k = (num / den).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
    let (cx1, cy1) = (k * rx * y1 / ry, -k * ry * x1 / rx);
    let (cx, cy) = (
        cos * cx1 - sin * cy1 + (from[0] + to[0]) / 2.0,
        sin * cx1 + cos * cy1 + (from[1] + to[1]) / 2.0,
    );
    let angle = |ux: f32, uy: f32| uy.atan2(ux);
    let start = angle((x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut delta = angle((-x1 - cx1) / rx, (-y1 - cy1) / ry) - start;
    let tau = std::f32::consts::TAU;
    if sweep && delta < 0.0 {
        delta += tau;
    } else if !sweep && delta > 0.0 {
        delta -= tau;
    }
    let steps = (delta.abs() / (tau / 16.0)).ceil().max(1.0) as usize * detail;
    (1..=steps)
        .map(|n| {
            let (s, c) = (start + delta * n as f32 / steps as f32).sin_cos();
            [
                cx + rx * c * cos - ry * s * sin,
                cy + rx * c * sin + ry * s * cos,
            ]
        })
        .collect()
}

/// Android drawer gear: squared teeth, a clear centre, and no extra plate.
pub(super) fn draw_phone_drawer_gear(p: &mut Ui, cx: f32, cy: f32, ink: u32) {
    if super::contour_icons::draw(p, super::contour_icons::Icon::Settings, cx, cy, 29.0, ink) {
        return;
    }
    let teeth = "M9.03 4.84 L10.39 4.42 L10.46 1.71 L13.54 1.71 L13.61 4.42 L14.97 4.84 L16.22 5.50 L18.19 3.64 L20.36 5.81 L18.50 7.78 L19.16 9.03 L19.58 10.39 L22.29 10.46 L22.29 13.54 L19.58 13.61 L19.16 14.97 L18.50 16.22 L20.36 18.19 L18.19 20.36 L16.22 18.50 L14.97 19.16 L13.61 19.58 L13.54 22.29 L10.46 22.29 L10.39 19.58 L9.03 19.16 L7.78 18.50 L5.81 20.36 L3.64 18.19 L5.50 16.22 L4.84 14.97 L4.42 13.61 L1.71 13.54 L1.71 10.46 L4.42 10.39 L4.84 9.03 L5.50 7.78 L3.64 5.81 L5.81 3.64 L7.78 5.50 Z";
    let hub = "M8.6 12 a3.4 3.4 0 1 0 6.8 0 a3.4 3.4 0 1 0 -6.8 0";
    tabler(p, cx, cy, 29.0, &[teeth, hub], ink);
}

/// Android Game Logs uses the same bare prompt in the drawer and mini-player.
pub(super) fn draw_phone_terminal(p: &mut Ui, cx: f32, cy: f32, size: f32, ink: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::TerminalBare, cx, cy, size, ink) {
        return;
    }
    let prompt = "M2.7 5.2 L9.6 11.4 L2.7 17.6 M12.55 19.05 H21.3";
    tabler(p, cx, cy, size, &[prompt], ink);
}

pub(super) fn draw_icon_play(p: &mut Ui, cx: f32, cy: f32, sz: f32, col: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Play, cx, cy, if p.fine.get() { sz } else { sz * 1.13 }, col) { return; }
    let k = p.density / p.batch.scale;
    let left = cx - sz * 0.40;
    let right = cx + sz * 0.52;
    let half_h = sz * 0.52;
    p.batch.fill_quad(
        p.atlas,
        [
            [left * k, (cy - half_h) * k],
            [right * k, cy * k],
            [left * k, (cy + half_h) * k],
            [left * k, (cy - half_h) * k],
        ],
        col,
    );
}

pub(super) fn draw_icon_box(p: &mut Ui, cx: f32, cy: f32, sz: f32, col: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Pack, cx, cy, sz, col) { return; }
    let s = sz / 24.0;
    let x = cx - sz * 0.5;
    let y = cy - sz * 0.5;
    // Lid
    p.border(x + 2.0 * s, y + 3.5 * s, 20.0 * s, 4.8 * s, 2.0, col);
    // Body
    p.border(x + 3.5 * s, y + 8.0 * s, 17.0 * s, 12.5 * s, 2.4, col);
    // Handle slot
    p.rounded(x + 9.0 * s, y + 12.0 * s, 6.0 * s, 2.2 * s, 1.0, col);
}

pub(super) fn draw_icon_chevron(p: &mut Ui, cx: f32, cy: f32, sz: f32, col: u32, up: bool) {
    use super::contour_icons::{Icon, draw};
    if draw(p, if up { Icon::ChevronUp } else { Icon::ChevronDown }, cx, cy, sz, col) { return; }
    let half_w = sz * 0.55;
    let half_h = sz * 0.30;
    let pts = if up {
        [
            [cx - half_w, cy + half_h],
            [cx, cy - half_h],
            [cx + half_w, cy + half_h],
        ]
    } else {
        [
            [cx - half_w, cy - half_h],
            [cx, cy + half_h],
            [cx + half_w, cy - half_h],
        ]
    };
    let t = (sz * 0.20).clamp(1.3, 1.8);
    stroke(p, pts[0], pts[1], t, col);
    stroke(p, pts[1], pts[2], t, col);
}

/// Sort glyph used in both portrait Library and album content controls.
pub(super) const PHONE_SORT_GLYPH: &[&str] = &["M5 12h14 M9 8l3 -3l3 3 M9 16l3 3l3 -3"];

/// Route back: a stem and head, distinct from an item/slot chevron.
pub(super) fn draw_icon_back_arrow(p: &mut Ui, cx: f32, cy: f32, ink: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Back, cx, cy, 24.0, ink) { return; }
    let tip = [cx - 8.0, cy];
    stroke(p, tip, [cx + 8.0, cy], 1.8, ink);
    stroke(p, tip, [cx - 1.0, cy - 7.0], 1.8, ink);
    stroke(p, tip, [cx - 1.0, cy + 7.0], 1.8, ink);
}

pub(super) fn draw_icon_chevron_x(p: &mut Ui, cx: f32, cy: f32, sz: f32, col: u32, left: bool) {
    use super::contour_icons::{Icon, draw};
    if draw(p, if left { Icon::ChevronLeft } else { Icon::ChevronRight }, cx, cy, sz, col) { return; }
    let half_w = sz * 0.30;
    let half_h = sz * 0.55;
    let tip = if left { cx - half_w } else { cx + half_w };
    let tail = if left { cx + half_w } else { cx - half_w };
    let pts = [[tail, cy - half_h], [tip, cy], [tail, cy + half_h]];
    let t = (sz * 0.20).clamp(1.3, 1.8);
    stroke(p, pts[0], pts[1], t, col);
    stroke(p, pts[1], pts[2], t, col);
}

/// Crisp 4-point concave diamond star centred at `(cx, cy)` using 4 kite quads.
pub(super) fn draw_icon_star_diamond(p: &mut Ui, cx: f32, cy: f32, size: f32, col: u32) {
    let k = p.density / p.batch.scale;
    let r = size * 0.5;
    let w = r * 0.28;
    let c = [cx * k, cy * k];
    let pt = |dx: f32, dy: f32| [(cx + dx) * k, (cy + dy) * k];
    let arms = [
        [c, pt(-w, -w), pt(0.0, -r), pt(w, -w)],
        [c, pt(w, -w), pt(r, 0.0), pt(w, w)],
        [c, pt(w, w), pt(0.0, r), pt(-w, w)],
        [c, pt(-w, w), pt(-r, 0.0), pt(-w, -w)],
    ];
    for quad in arms {
        p.batch.fill_quad(p.atlas, quad, col);
    }
}

// Avatar geometry in framebuffer pixels: each scanline owns exactly one pixel row.
#[cfg(any(target_os = "android", test))]
fn avatar_pixel_runs(width: i32, height: i32, mut draw: impl FnMut(i32, i32, i32, usize)) {
    if width <= 0 || height <= 0 {
        return;
    }
    let w = width as f64;
    let h = height as f64;
    for row in 0..height {
        let unit_y = (2.0 * (f64::from(row) + 0.5) / h) - 1.0;
        let half = w * 0.5 * (1.0 - unit_y * unit_y).max(0.0).sqrt();
        let a = ((w * 0.5 - half - 0.5).ceil() as i32).clamp(0, width);
        let b = ((w * 0.5 + half - 0.5).floor() as i32 + 1).clamp(0, width);
        for col in 0..8 {
            // Split at the first pixel whose center belongs to the next texel.
            let left = a.max((col * width + 3) / 8);
            let right = b.min(((col + 1) * width + 3) / 8);
            if left < right {
                let texel_row = ((2 * row + 1) * 4 / height).min(7);
                draw(left, right, row, (8 * texel_row + col) as usize);
            }
        }
    }
}

#[cfg(test)]
#[test]
fn android_avatar_has_no_unpainted_or_double_painted_pixels_inside_circle() {
    for &(width,height) in &[(1,1),(90,90),(121,122),(314,315),(315,315),(336,335),(487,488)] {
        let mut coverage = vec![None; (width * height) as usize];
        avatar_pixel_runs(width, height, |a,b,y,texel| {
            for x in a..b {
                assert!(coverage[(y*width+x) as usize].replace(texel).is_none());
            }
        });
        for y in 0..height {
            for x in 0..width {
                let a = (2 * x + 1 - width) as i64;
                let b = (2 * y + 1 - height) as i64;
                let w = i64::from(width);
                let h = i64::from(height);
                let inside = a*a*h*h + b*b*w*w <= w*w*h*h;
                let expected = inside.then_some((((2*y+1)*4/height)*8 + (2*x+1)*4/width) as usize);
                assert_eq!(coverage[(y*width+x) as usize], expected, "{width}x{height} at {x},{y}");
            }
        }
    }
}

pub(super) fn draw_avatar(p: &mut Ui, x: f32, y: f32, d: f32, head: Option<&Head>, name: &str) {
    let r = d * 0.5;
    let Some(rgba) = head else {
        p.rounded(x, y, d, d, r, palette::surface_hover());
        let initial = name.chars().next().unwrap_or('?').to_uppercase().to_string();
        let tw = p.measure(Face::SemiBold, r, &initial);
        p.text_line(Face::SemiBold, r, d, x + r - tw * 0.5, y, palette::text(), &initial);
        return;
    };
    if p.fine.get() {
        return super::fine::head(p, x, y, d, rgba, r);
    }
    #[cfg(target_os = "android")]
    {
        let x0 = (x * p.density).round() as i32;
        let y0 = (y * p.density).round() as i32;
        let w = ((x + d) * p.density).round() as i32 - x0;
        let h = ((y + d) * p.density).round() as i32 - y0;
        let scale = p.batch.scale;
        avatar_pixel_runs(w, h, |left, right, row, texel| {
            let i = 4 * texel;
            if rgba[i + 3] == 0 {
                return;
            }
            let rgb = (u32::from(rgba[i]) << 16) | (u32::from(rgba[i + 1]) << 8) | u32::from(rgba[i + 2]);
            let (a, b) = ((x0 + left) as f32 / scale, (x0 + right) as f32 / scale);
            let (t, z) = ((y0 + row) as f32 / scale, (y0 + row + 1) as f32 / scale);
            p.batch.fill_quad(p.atlas, [[a, t], [b, t], [b, z], [a, z]], color::hex(rgb, rgba[i + 3]));
        });
    }
    #[cfg(not(target_os = "android"))]
    {
        // Clip the 8×8 face at the circular frame, keeping the texels sharp at fractional DPI.
        let lines = (d * p.density).ceil().max(1.0) as usize;
        let dy = d / lines as f32;
        for line in 0..lines {
            let py = (line as f32 + 0.5) * dy - r;
            let half = (r * r - py * py).max(0.0).sqrt();
            for col in 0..8 {
                let left = (d * col as f32 / 8.0).max(r - half);
                let right = (d * (col + 1) as f32 / 8.0).min(r + half);
                if right <= left { continue; }
                let i = (line * 8 / lines * 8 + col) * 4;
                let rgb = (u32::from(rgba[i]) << 16) | (u32::from(rgba[i + 1]) << 8) | u32::from(rgba[i + 2]);
                p.rounded(x + left, y + line as f32 * dy, right - left, dy, 0.0, color::hex(rgb, rgba[i + 3]));
            }
        }
    }
}

pub(super) fn draw_player_head(
    p: &mut Ui,
    x: f32,
    y: f32,
    size: f32,
    head: Option<&Head>,
    name: &str,
) {
    if let Some(rgba) = head {
        let step = size / 8.0;
        let texel = |row: usize, col: usize| {
            let i = (row * 8 + col) * 4;
            let rgb =
                (u32::from(rgba[i]) << 16) | (u32::from(rgba[i + 1]) << 8) | u32::from(rgba[i + 2]);
            color::hex(rgb, rgba[i + 3])
        };
        // Rounded like the cells around it: each corner texel is a rounded square two texels
        // wide from its corner, the texels drawn over it leaving only its own rounded corner.
        let radius = step.min(size * 0.2);
        if p.fine.get() {
            return super::fine::head(p, x, y, size, rgba, radius);
        }
        for (row, col) in [(0, 0), (0, 7), (7, 0), (7, 7)] {
            p.rounded(
                x + if col == 0 { 0.0 } else { size - 2.0 * step },
                y + if row == 0 { 0.0 } else { size - 2.0 * step },
                2.0 * step,
                2.0 * step,
                radius,
                texel(row, col),
            );
        }
        for row in 0..8 {
            for col in 0..8 {
                if matches!((row, col), (0 | 7, 0 | 7)) {
                    continue;
                }
                // Rounded up to cover the seams, but never past the head's own edge.
                let (tx, ty) = (x + col as f32 * step, y + row as f32 * step);
                p.rounded(
                    tx,
                    ty,
                    step.ceil().min(x + size - tx),
                    step.ceil().min(y + size - ty),
                    0.0,
                    texel(row, col),
                );
            }
        }
        p.border(x, y, size, size, radius, palette::border());
    } else {
        p.rounded(x, y, size, size, 6.0, palette::surface_hover());
        p.border(x, y, size, size, 6.0, palette::accent_star());
        let initial: String = name
            .chars()
            .next()
            .map_or('?', |c| c.to_ascii_uppercase())
            .to_string();
        let iw = p.measure(Face::SemiBold, size * 0.52, &initial);
        p.text_line(
            Face::SemiBold,
            size * 0.52,
            size,
            x + ((size - iw) * 0.5).round(),
            y,
            palette::text(),
            &initial,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_input_box(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    value: &str,
    masked: bool,
    focused: bool,
) {
    draw_input_box_styled(
        ui, hits, id, x, y, w, h, label, value, masked, focused, false,
    );
}

/// A field with a `pill()` fill and no border (a focus ring still shows while typing).
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_input_pill(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    value: &str,
    focused: bool,
) {
    draw_input_box_styled(ui, hits, id, x, y, w, h, label, value, false, focused, true);
}

#[allow(clippy::too_many_arguments)]
fn draw_input_box_styled(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    value: &str,
    masked: bool,
    focused: bool,
    flat: bool,
) {
    let hit = HitRect { id, x, y, w, h };
    if let Some(p) = ui.paint() {
        let hovered = hit.contains(p.cursor);
        let fill = match (flat, hovered && !focused) {
            (true, true) => color::hex(0x333333, 255),
            (true, false) => palette::pill(),
            (false, true) => palette::surface_hover(),
            (false, false) => palette::surface(),
        };
        let bdr = if focused {
            palette::accent_star()
        } else if hovered {
            color::with_alpha(palette::accent_star(), 0.55)
        } else {
            palette::border()
        };
        p.rounded(x, y, w, h, if flat { h * 0.5 } else { 9.0 }, fill);
        if !flat || focused {
            p.border(x, y, w, h, if flat { h * 0.5 } else { 9.0 }, bdr);
        }
        let mut tx = x + 12.0;
        if !label.is_empty() {
            p.text_line(
                Face::Medium,
                ui_theme::small(),
                h,
                tx,
                y,
                palette::muted(),
                label,
            );
            tx += p.measure(Face::Medium, ui_theme::small(), label) + 14.0;
        }
        let shown = if masked {
            "*".repeat(value.chars().count())
        } else {
            value.to_owned()
        };
        let room = (x + w - 12.0 - tx).max(20.0);
        let size = ui_theme::sizes().ui;
        let fit = if focused {
            // Typing: the end, where the caret is, stays in sight.
            let mut tail: Vec<char> = format!("{shown}|").chars().collect();
            while tail.len() > 1
                && p.measure(Face::Regular, size, &tail.iter().collect::<String>()) > room
            {
                tail.remove(0);
            }
            tail.into_iter().collect()
        } else {
            truncate_to_fit(p, Face::Regular, size, &shown, room)
        };
        p.text_line(Face::Regular, size, h, tx, y, palette::text(), &fit);
    }
    hits.push(hit);
}

/// The player model's six parts and their outer layers, in skin pixels with y up and the figure
/// facing +z: where each sits in the skin (u, v), its size (w, h, d), its centre, and how far
/// the outer layer stands off it (hat, jacket, sleeves, trousers).
fn player_cuboids(slim: bool) -> Vec<((usize, usize), (usize, usize, usize), [f32; 3], f32)> {
    let arm = if slim { 3 } else { 4 };
    let half_arm = arm as f32 / 2.0;
    let parts = [
        ((0, 0), (32, 0), (8, 8, 8), [0.0, 28.0, 0.0], 0.5),
        ((16, 16), (16, 32), (8, 12, 4), [0.0, 18.0, 0.0], 0.25),
        (
            (40, 16),
            (40, 32),
            (arm, 12, 4),
            [-4.0 - half_arm, 18.0, 0.0],
            0.25,
        ),
        (
            (32, 48),
            (48, 48),
            (arm, 12, 4),
            [4.0 + half_arm, 18.0, 0.0],
            0.25,
        ),
        ((0, 16), (0, 32), (4, 12, 4), [-2.0, 6.0, 0.0], 0.25),
        ((16, 48), (0, 48), (4, 12, 4), [2.0, 6.0, 0.0], 0.25),
    ];
    parts
        .into_iter()
        .flat_map(|(base, outer, size, centre, grow)| {
            [(base, size, centre, 0.0), (outer, size, centre, grow)]
        })
        .collect()
}

/// A skin on the player model turned `yaw` about its height and tilted `pitch` toward the
/// viewer from above: one quad per visible skin pixel, as (corners in skin pixels about the
/// figure's middle with y down, depth toward the viewer, colour), in drawing order.
/// Dragging below the figure exposes the soles and undersides of all six parts.
pub(super) fn skin_quads(
    skin: &[u8],
    slim: bool,
    yaw: f32,
    pitch: f32,
    cape: Option<&crate::launcher_backend::CapeArt>,
) -> Vec<([[f32; 2]; 4], f32, u32)> {
    let mut quads = Vec::new();
    let mut near_cape = 0;
    if skin.len() < 64 * 64 * 4 {
        return quads;
    }
    let (sin_y, cos_y) = yaw.sin_cos();
    let (sin_p, cos_p) = pitch.sin_cos();
    // Into the view: screen x, screen y (down), depth (toward the viewer).
    let turn = |[x, y, z]: [f32; 3]| {
        let xr = x * cos_y + z * sin_y;
        let zr = -x * sin_y + z * cos_y;
        [xr, -(y * cos_p - zr * sin_p), y * sin_p + zr * cos_p]
    };
    let add =
        |a: [f32; 3], b: [f32; 3], t: f32| [a[0] + b[0] * t, a[1] + b[1] * t, a[2] + b[2] * t];
    if let Some(cape) =
        cape.filter(|cape| (cape.width, cape.height) == (10, 16) && cape.edge_rgba.len() == 208)
    {
        // Rest a one-texel-deep cape against the shoulders and tilt the hem away from the legs.
        let (sin_c, cos_c) = 17.0_f32.to_radians().sin_cos();
        let hinge = |[x, y, z]: [f32; 3]| [x, y * cos_c - z * sin_c, y * sin_c + z * cos_c];
        let project = |local| turn(add(hinge(local), [0.0, 7.5, -2.8], 1.0));
        let down = [0.0, -16.0, 0.0];
        let left = [-10.0, 0.0, 0.0];
        let edge = &cape.edge_rgba[..];
        // Match each physical face to its strip in the Minecraft cape atlas.
        let faces = [
            (
                &cape.rgba[..],
                10,
                [5.0, 0.0, -0.5],
                left,
                down,
                [0.0, 0.0, -1.0],
            ),
            (
                &cape.inner_rgba[..],
                10,
                [-5.0, 0.0, 0.5],
                [10.0, 0.0, 0.0],
                down,
                [0.0, 0.0, 1.0],
            ),
            (
                &edge[..64],
                1,
                [5.0, 0.0, 0.5],
                [0.0, 0.0, -1.0],
                down,
                [1.0, 0.0, 0.0],
            ),
            (
                &edge[64..128],
                1,
                [-5.0, 0.0, -0.5],
                [0.0, 0.0, 1.0],
                down,
                [-1.0, 0.0, 0.0],
            ),
            (
                &edge[128..168],
                10,
                [5.0, 0.0, -0.5],
                left,
                [0.0, 0.0, 1.0],
                [0.0, 1.0, 0.0],
            ),
            (
                &edge[168..],
                10,
                [5.0, -16.0, 0.5],
                left,
                [0.0, 0.0, -1.0],
                [0.0, -1.0, 0.0],
            ),
        ];
        for (pixels, width, origin, cols, rows, normal) in faces {
            let n = turn(hinge(normal));
            if n[2] <= 1e-3 {
                continue;
            }
            let height = pixels.len() / (4 * width);
            let shade = 0.5 + 0.5 * (0.6 * -n[1] + 0.8 * n[2]).clamp(0.0, 1.0);
            let dx = 1.0 / width as f32;
            let dy = 1.0 / height as f32;
            let corner = |col, row| project(add(add(origin, cols, col), rows, row));
            for (index, rgba) in pixels.chunks_exact(4).enumerate() {
                if rgba[3] == 0 {
                    continue;
                }
                let col = (index % width) as f32 * dx;
                let row = (index / width) as f32 * dy;
                let corners = [
                    corner(col, row),
                    corner(col + dx, row),
                    corner(col + dx, row + dy),
                    corner(col, row + dy),
                ];
                let depth = corners.iter().map(|p| p[2]).sum::<f32>() / 4.0;
                let lit = |c: u8| (f32::from(c) * shade).round() as u32;
                let rgb = (lit(rgba[0]) << 16) | (lit(rgba[1]) << 8) | lit(rgba[2]);
                quads.push((
                    corners.map(|p| [p[0], p[1]]),
                    depth,
                    color::hex(rgb, rgba[3]),
                ));
            }
        }
        // Seen from behind, the cape hangs in front of the whole figure.
        if turn(hinge([0.0, 0.0, -1.0]))[2] > 0.0 {
            near_cape = quads.len();
        }
    }
    // The parts are boxes side by side: draw the farther row first, in a row the farther side
    // first, and each part's own skin before the layer around it. Ordering single pixels by
    // depth let a part show through the edges of the layer over it.
    let mut parts = player_cuboids(slim);
    parts.sort_by(|a, b| {
        (a.2[1] * sin_p).total_cmp(&(b.2[1] * sin_p))
            .then((b.2[0] * sin_y).total_cmp(&(a.2[0] * sin_y)))
            .then(a.3.total_cmp(&b.3))
    });
    for ((u, v), (w, h, d), c, grow) in parts {
        let (hx, hy, hz) = (
            w as f32 / 2.0 + grow,
            h as f32 / 2.0 + grow,
            d as f32 / 2.0 + grow,
        );
        // About the figure's middle (it is 32 pixels tall).
        let (x0, x1, y0, y1, z0, z1) = (
            c[0] - hx,
            c[0] + hx,
            c[1] - 16.0 - hy,
            c[1] - 16.0 + hy,
            -hz,
            hz,
        );
        let (sx, sy, sz) = (x1 - x0, y1 - y0, z1 - z0);
        // Each face: where it sits in the skin, its size there, its top-left corner, the
        // directions of its pixel columns and rows, and its normal.
        let faces = [
            (
                (u + d, v + d),
                (w, h),
                [x0, y1, z1],
                [sx, 0.0, 0.0],
                [0.0, -sy, 0.0],
                [0.0, 0.0, 1.0],
            ),
            (
                (u + 2 * d + w, v + d),
                (w, h),
                [x1, y1, z0],
                [-sx, 0.0, 0.0],
                [0.0, -sy, 0.0],
                [0.0, 0.0, -1.0],
            ),
            (
                (u, v + d),
                (d, h),
                [x0, y1, z0],
                [0.0, 0.0, sz],
                [0.0, -sy, 0.0],
                [-1.0, 0.0, 0.0],
            ),
            (
                (u + d + w, v + d),
                (d, h),
                [x1, y1, z1],
                [0.0, 0.0, -sz],
                [0.0, -sy, 0.0],
                [1.0, 0.0, 0.0],
            ),
            (
                (u + d, v),
                (w, d),
                [x0, y1, z0],
                [sx, 0.0, 0.0],
                [0.0, 0.0, sz],
                [0.0, 1.0, 0.0],
            ),
            // Bottom strip, immediately right of the top in the 64x64 skin.
            // UV rows run from the front edge toward the back (opposite the top).
            (
                (u + d + w, v),
                (w, d),
                [x0, y0, z1],
                [sx, 0.0, 0.0],
                [0.0, 0.0, -sz],
                [0.0, -1.0, 0.0],
            ),
        ];
        for ((tu, tv), (tw, th), origin, cols, rows, normal) in faces {
            let n = turn(normal);
            if n[2] <= 1e-3 {
                continue;
            }
            // Lit from the viewer's upper side, so the faces stay apart as it turns.
            let shade = 0.5 + 0.5 * (0.6 * -n[1] + 0.8 * n[2]).clamp(0.0, 1.0);
            for j in 0..th {
                for i in 0..tw {
                    let at = ((tv + j) * 64 + tu + i) * 4;
                    let a = skin[at + 3];
                    if a == 0 {
                        continue;
                    }
                    let lit = |c: u8| (f32::from(c) * shade).round() as u32;
                    let rgb = (lit(skin[at]) << 16) | (lit(skin[at + 1]) << 8) | lit(skin[at + 2]);
                    let (fi, fj) = (i as f32 / tw as f32, j as f32 / th as f32);
                    let (di, dj) = (1.0 / tw as f32, 1.0 / th as f32);
                    let corner = |a: f32, b: f32| turn(add(add(origin, cols, a), rows, b));
                    let c = [
                        corner(fi, fj),
                        corner(fi + di, fj),
                        corner(fi + di, fj + dj),
                        corner(fi, fj + dj),
                    ];
                    let depth = c.iter().map(|p| p[2]).sum::<f32>() / 4.0;
                    quads.push((c.map(|p| [p[0], p[1]]), depth, color::hex(rgb, a)));
                }
            }
        }
    }
    quads.rotate_left(near_cape);
    quads
}

/// Soft ambient radial glow behind the 3D skin turntable, drawn as 12 smoothly stepped concentric discs.
pub(super) fn draw_turntable_glow(p: &mut Ui, cx: f32, cy: f32, radius: f32) {
    radial_glow(p, cx, cy, radius, palette::accent(), 0.18);
}

/// The skin on the player model ([`skin_quads`]), its middle at (`cx`, `cy`), `texel` pixels
/// to a skin pixel.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_skin_3d(
    p: &mut Ui,
    cx: f32,
    cy: f32,
    texel: f32,
    skin: &[u8],
    slim: bool,
    yaw: f32,
    pitch: f32,
    cape: Option<&crate::launcher_backend::CapeArt>,
) {
    if p.fine.get() {
        return super::fine::figure(p, cx, cy, texel, skin, slim, yaw, pitch, cape);
    }
    let k = p.density / p.batch.scale;
    for (corners, _, col) in skin_quads(skin, slim, yaw, pitch, cape) {
        let at = corners.map(|[x, y]| [(cx + x * texel) * k, (cy + y * texel) * k]);
        p.batch.fill_quad(p.atlas, at, col);
    }
}

/// A flat 64x64 RGBA skin whose six body parts are filled and outer layers are empty, for an
/// empty skin slot's silhouette.
pub(super) fn blank_skin() -> &'static [u8; 64 * 64 * 4] {
    static SKIN: std::sync::OnceLock<[u8; 64 * 64 * 4]> = std::sync::OnceLock::new();
    SKIN.get_or_init(|| {
        let mut rgba = [0u8; 64 * 64 * 4];
        for (u0, v0, w, h) in [(0, 0, 32, 16), (0, 16, 56, 16), (16, 48, 32, 16)] {
            for y in v0..v0 + h {
                for x in u0..u0 + w {
                    rgba[(y * 64 + x) * 4..][..4].copy_from_slice(&[113, 113, 122, 88]);
                }
            }
        }
        rgba
    })
}

/// Tabler's `pencil`.
pub(super) fn draw_icon_pencil(p: &mut Ui, cx: f32, cy: f32, size: f32, col: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Edit, cx, cy, size, col) { return; }
    let paths = [
        "M4 20h4l10.5 -10.5a2.828 2.828 0 1 0 -4 -4l-10.5 10.5v4",
        "M13.5 6.5l4 4",
    ];
    tabler(p, cx, cy, size, &paths, col);
}

/// Tabler's `trash`.
pub(super) fn draw_icon_trash(p: &mut Ui, cx: f32, cy: f32, size: f32, col: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Delete, cx, cy, size, col) { return; }
    let paths = [
        "M4 7l16 0",
        "M10 11l0 6",
        "M14 11l0 6",
        "M5 7l1 12a2 2 0 0 0 2 2h8a2 2 0 0 0 2 -2l1 -12",
        "M9 7v-3a1 1 0 0 1 1 -1h4a1 1 0 0 1 1 1v3",
    ];
    tabler(p, cx, cy, size, &paths, col);
}

/// Tabler's `check`.
pub(super) fn draw_icon_check(p: &mut Ui, cx: f32, cy: f32, sz: f32, col: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Check, cx, cy, sz, col) { return; }
    icon_path(
        p,
        cx,
        cy,
        sz,
        col,
        &[[3.75, 9.0], [7.5, 12.75], [15.0, 5.25]],
        false,
    );
}

pub(super) fn draw_icon_trash_button(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    x: f32,
    y: f32,
    sz: f32,
) {
    let hit = HitRect {
        id,
        x,
        y,
        w: sz,
        h: sz,
    };
    if let Some(p) = ui.paint() {
        let hovered = hit.contains(p.cursor);
        let inset = (sz - 28.0).max(0.0) * 0.5;
        let (x, y, sz) = (x + inset, y + inset, sz - inset * 2.0);
        let danger = color::hex(menu_style::get().settings.danger, 255);
        let (fill, border, ink) = if hovered {
            (danger, danger, palette::text())
        } else {
            (
                color::with_alpha(danger, 0.12),
                color::with_alpha(danger, 0.55),
                danger,
            )
        };
        let radius = 8.0;
        p.rounded(x, y, sz, sz, radius, fill);
        p.border(x, y, sz, sz, radius, border);
        draw_icon_trash(p, x + sz * 0.5, y + sz * 0.5, (sz * 0.50).min(15.0), ink);
    }
    hits.push(hit);
}

/// The shown modded profile's tab: one cell with its name, then its pencil (rename) and bin
/// (delete), each its own tap.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_tab_with_tools(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    name_id: ButtonId,
    rename_id: ButtonId,
    delete_id: ButtonId,
    x: f32,
    y: f32,
    name_w: f32,
    tool_w: f32,
    h: f32,
    label: &str,
) {
    let w = name_w + 2.0 * tool_w;
    if let Some(p) = ui.paint() {
        p.rounded(x, y, w, h, 10.0, color::with_alpha(palette::accent(), 0.22));
        p.border(x, y, w, h, 10.0, palette::accent_star());
        let room = (name_w - 16.0).max(16.0);
        let size = p.fit(Face::Medium, ui_theme::sizes().ui, label, room);
        let label = truncate_to_fit(p, Face::Medium, size, label, room);
        let tw = p.measure(Face::Medium, size, &label);
        p.text_line(
            Face::Medium,
            size,
            h,
            x + ((name_w - tw) * 0.5).round(),
            y,
            palette::text(),
            &label,
        );
        // A hairline between the name and its tools.
        p.rounded(
            x + name_w,
            y + h * 0.25,
            1.0,
            h * 0.5,
            0.0,
            color::with_alpha(palette::accent_star(), 0.45),
        );
        let icon = (h * 0.46).min(18.0);
        draw_icon_pencil(
            p,
            x + name_w + tool_w * 0.5,
            y + h * 0.5,
            icon,
            palette::body(),
        );
        let danger = color::hex(menu_style::get().settings.danger, 255);
        draw_icon_trash(p, x + name_w + tool_w * 1.5, y + h * 0.5, icon, danger);
    }
    hits.push(HitRect {
        id: name_id,
        x,
        y,
        w: name_w,
        h,
    });
    hits.push(HitRect {
        id: rename_id,
        x: x + name_w,
        y,
        w: tool_w,
        h,
    });
    hits.push(HitRect {
        id: delete_id,
        x: x + name_w + tool_w,
        y,
        w: tool_w,
        h,
    });
}

/// The PC's buttons: filled, outlined or bare, with a bold label.
fn draw_pc_button(p: &mut Ui, hit: &HitRect, tone: Tone, label: &str) {
    let over = hit.contains(p.cursor);
    let danger = color::hex(menu_style::get().settings.danger, 255);
    let white = |alpha| color::hex(0xffffff, alpha);
    let (plate, line, ink) = match tone {
        Tone::Primary | Tone::Answer => (if over { palette::accent_star() } else { palette::accent() }, 0, palette::bg_outer()),
        Tone::Delete => (color::hex(if over { 0xb01524 } else { 0xd71d2f }, 255), 0, palette::text()),
        Tone::Danger => (0, if over { danger } else { color::with_alpha(danger, 0.55) }, danger),
        Tone::Chip => (white(if over { 51 } else { 26 }), 0, palette::text()),
        Tone::Ghost => (0, 0, if over { palette::text() } else { palette::muted() }),
        Tone::Plain => (if over { white(20) } else { 0 }, 0, palette::text()),
        Tone::Secondary => (0, if over { palette::text() } else { color::hex(0x7f7f7f, 255) }, palette::text()),
        // The chosen one of several.
        Tone::Banner => (color::with_alpha(palette::accent(), if over { 0.34 } else { 0.18 }), palette::accent_star(), palette::text()),
    };
    if plate != 0 {
        p.rounded(hit.x, hit.y, hit.w, hit.h, hit.h * 0.5, plate);
    }
    if line != 0 {
        p.border(hit.x, hit.y, hit.w, hit.h, hit.h * 0.5, line);
    }
    pc_label(p, hit, 0.0, label, ink);
}

/// A button's label in the middle, `before` dp for its icon in front of it. Returns the icon's middle.
pub(super) fn pc_label(p: &mut Ui, hit: &HitRect, before: f32, label: &str, ink: u32) -> f32 {
    let room = hit.w - before - 24.0;
    let size = p.fit(Face::SemiBold, if hit.h >= 40.0 { 16.0 } else { 14.0 }, label, room);
    let label = truncate_to_fit(p, Face::SemiBold, size, label, room);
    let left = hit.x + ((hit.w - before - p.measure(Face::SemiBold, size, &label)) * 0.5).round();
    p.text_line(Face::SemiBold, size, hit.h, left + before, hit.y, ink, &label);
    left + 8.0
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_button(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    tone: Tone,
    label: &str,
) {
    let hit = HitRect { id, x, y, w, h };
    if let Some(p) = ui.paint() && p.fine.get() {
        draw_pc_button(p, &hit, tone, label);
        hits.push(hit);
        return;
    }
    if let Some(p) = ui.paint() {
        let hovered = hit.contains(p.cursor);
        let danger = color::hex(menu_style::get().settings.danger, 255);
        let (plate, border, ink) = match (tone, hovered) {
            (Tone::Primary | Tone::Answer, false) => (
                palette::accent(),
                Some(color::with_alpha(palette::accent_star(), 0.72)),
                palette::bg_outer(),
            ),
            (Tone::Primary | Tone::Answer, true) => (
                palette::accent_star(),
                Some(palette::accent_star()),
                palette::bg_outer(),
            ),
            (Tone::Banner, false) => (
                color::with_alpha(palette::accent(), 0.18),
                Some(color::with_alpha(palette::accent_star(), 0.70)),
                palette::text(),
            ),
            (Tone::Banner, true) => (
                color::with_alpha(palette::accent(), 0.34),
                Some(palette::text()),
                palette::text(),
            ),
            (Tone::Secondary, false) => {
                (palette::surface(), Some(palette::border()), palette::body())
            }
            (Tone::Secondary, true) => (
                palette::surface_hover(),
                Some(color::with_alpha(palette::accent_star(), 0.50)),
                palette::text(),
            ),
            (Tone::Chip, false) => (palette::pill(), None, palette::text()),
            (Tone::Chip, true) => (color::hex(0x333333, 255), None, palette::text()),
            (Tone::Ghost, false) => (0x0000_0000, None, palette::muted()),
            (Tone::Ghost, true) => (palette::surface(), Some(palette::border()), palette::text()),
            (Tone::Danger, false) => (
                color::with_alpha(danger, 0.12),
                Some(color::with_alpha(danger, 0.55)),
                danger,
            ),
            (Tone::Danger, true) => (danger, Some(danger), palette::text()),
            (Tone::Delete, false) => (color::hex(0xd71d2f, 255), None, palette::text()),
            (Tone::Delete, true) => (color::hex(0xb01524, 255), None, palette::text()),
            (Tone::Plain, false) => (0x0000_0000, None, palette::text()),
            (Tone::Plain, true) => (color::hex(0xffffff, 20), None, palette::text()),
        };
        let radius = h * 0.5;
        if plate >> 24 != 0 {
            p.rounded(x, y, w, h, radius, plate);
        }
        if let Some(b) = border {
            p.border(x, y, w, h, radius, b);
        }
        let room = (w - 16.0).max(16.0);
        let (face, size) = if tone == Tone::Chip {
            (Face::SemiBold, 13.0)
        } else if matches!(tone, Tone::Delete | Tone::Answer | Tone::Plain) {
            (Face::SemiBold, 15.0)
        } else {
            (Face::Medium, ui_theme::sizes().ui)
        };
        let font_size = p.fit(face, size, label, room);
        let label = truncate_to_fit(p, face, font_size, label, room);
        let tw = p.measure(face, font_size, &label);
        let lx = x + ((w - tw) * 0.5).round();
        p.text_line(face, font_size, h, lx, y, ink, &label);
    }
    hits.push(hit);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_segmented(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    items: &[(Option<ButtonId>, &str)],
    active_idx: usize,
    desktop: bool,
) {
    let count = items.len().max(1);
    let slice_w = w / count as f32;
    // Whole-dp edges: neighbouring hit rects then meet exactly instead of overlapping by a rounding error.
    let edge = |i: usize| (x + i as f32 * slice_w).round();
    if let Some(p) = ui.paint() {
        // Phone: white pill on a #1d1d22 track. Desktop: accent-tinted pill on a faint track.
        let (inset, outer_r) = if desktop {
            (3.0, 13.0_f32.min(h * 0.5))
        } else {
            (4.0, h * 0.5)
        };
        let inner_r = if desktop {
            (outer_r - 3.0).max(6.0)
        } else {
            (h - 2.0 * inset).max(1.0) * 0.5
        };
        let track = if desktop {
            color::hex(0xffffff, 12)
        } else {
            color::hex(0x1d1d22, 255)
        };
        p.rounded(x, y, w, h, outer_r, track);

        let inner_w = (w - 2.0 * inset).max(1.0);
        let seg_w = inner_w / count as f32;
        if active_idx < items.len() {
            let px = x + inset + active_idx as f32 * seg_w;
            let py = y + inset;
            let ph = (h - 2.0 * inset).max(1.0);
            let fill = if desktop {
                palette::mix(palette::accent(), color::hex(0x1a1a1e, 255), 0.25)
            } else {
                color::hex(0xffffff, 255)
            };
            p.rounded(px, py, seg_w, ph, inner_r, fill);
        }

        let ui_size = if desktop { ui_theme::sizes().ui } else { 15.0 };
        for (i, &(id, label)) in items.iter().enumerate() {
            let px = x + inset + i as f32 * seg_w;
            let (hx, hw) = (edge(i), edge(i + 1) - edge(i));
            let active = i == active_idx;
            let hovered = id.is_some_and(|id| {
                HitRect {
                    id,
                    x: hx,
                    y,
                    w: hw,
                    h,
                }
                .contains(p.cursor)
            });
            let (face, ink) = if active {
                let ink = if desktop {
                    palette::mix(palette::accent(), color::hex(0xffffff, 255), 0.4)
                } else {
                    color::hex(0x121212, 255)
                };
                (Face::SemiBold, ink)
            } else if hovered {
                (Face::Medium, palette::body())
            } else {
                (Face::Medium, color::hex(0xb6b4bd, 255))
            };
            let room = (seg_w - 8.0).max(12.0);
            let size = p.fit(face, ui_size, label, room);
            let fit = truncate_to_fit(p, face, size, label, room);
            let tw = p.measure(face, size, &fit);
            let lx = px + ((seg_w - tw) * 0.5).round();
            p.text_line(face, size, h, lx, y, ink, &fit);
        }
    }
    for (i, &(id, _)) in items.iter().enumerate() {
        if let Some(id) = id {
            hits.push(HitRect {
                id,
                x: edge(i),
                y,
                w: edge(i + 1) - edge(i),
                h,
            });
        }
    }
}

pub(super) const SWITCH_WIDTH: f32 = 46.0;

/// Keep the track compact but allow taps above and below it within this row.
pub(super) fn draw_m3_switch(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    right: f32,
    row_y: f32,
    row_h: f32,
    enabled: bool,
) {
    let (w, h) = (SWITCH_WIDTH, 26.0);
    let x = right - w;
    let y = row_y + (row_h - h) * 0.5;
    let target = row_h.min(44.0);
    let hit = HitRect {
        id,
        x,
        y: row_y + (row_h - target) * 0.5,
        w,
        h: target,
    };
    if let Some(p) = ui.paint() {
        let hovered = hit.contains(p.cursor);
        let radius = h * 0.5;
        let (track_fill, track_border) = match (enabled, hovered) {
            (true, false) => (
                palette::accent(),
                color::with_alpha(palette::accent_star(), 0.70),
            ),
            (true, true) => (palette::accent_star(), palette::accent_star()),
            (false, false) => (palette::surface(), palette::border()),
            (false, true) => (
                palette::surface_hover(),
                color::with_alpha(palette::accent_star(), 0.50),
            ),
        };
        p.rounded(x, y, w, h, radius, track_fill);
        p.border(x, y, w, h, radius, track_border);

        let d = (h - 6.0).max(12.0);
        let thumb_col = if enabled {
            palette::bg_outer()
        } else {
            palette::muted()
        };
        let pad = (h - d) * 0.5;
        let tx = if enabled { x + w - pad - d } else { x + pad };
        let ty = y + pad;
        p.rounded(tx, ty, d, d, d * 0.5, thumb_col);
        if enabled {
            draw_icon_check(
                p,
                tx + d * 0.5,
                ty + d * 0.5,
                (d * 0.56).max(9.0),
                palette::accent(),
            );
        }
    }
    hits.push(hit);
}

/// The square portrait Detail action balances the play triangle's bounds and
/// ink centroid, rather than shifting an already right-extending glyph farther right.
pub(super) const PHONE_DETAIL_PLAY_ANCHOR_X: f32 = 0.491;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_play_button(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &str,
    with_play_icon: bool,
    portrait_detail: bool,
) {
    let hit = HitRect { id, x, y, w, h };
    if let Some(p) = ui.paint() && p.fine.get() {
        let ink = palette::bg_outer();
        p.rounded(x, y, w, h, h * 0.5, if hit.contains(p.cursor) { palette::accent_star() } else { palette::accent() });
        if with_play_icon && w <= h + 1.0 {
            draw_icon_play(p, x + w * 0.5, y + h * 0.5, if h >= 48.0 { 24.0 } else { 16.0 }, ink);
        } else {
            let at = pc_label(p, &hit, if with_play_icon { 24.0 } else { 0.0 }, label, ink);
            if with_play_icon {
                draw_icon_play(p, at, y + h * 0.5, 16.0, ink);
            }
        }
        hits.push(hit);
        return;
    }
    if let Some(p) = ui.paint() {
        let hovered = hit.contains(p.cursor);
        let fill = if hovered {
            palette::accent_star()
        } else {
            palette::accent()
        };
        p.rounded(x, y, w, h, h * 0.5, fill);
        if with_play_icon && w <= h + 1.0 && (portrait_detail || matches!(id, ButtonId::PlaySelected | ButtonId::InstallSelected)) && label == tr("Play") {
            let anchor = if portrait_detail { PHONE_DETAIL_PLAY_ANCHOR_X } else { 0.53 };
            draw_icon_play(p, x + w * anchor, y + h * 0.5, h * 0.36, palette::bg_outer());
            hits.push(hit);
            return;
        }
        let icon_span = if with_play_icon { 18.0 } else { 0.0 };
        let room = (w - 22.0 - icon_span).max(24.0);
        let font_size = p.fit(Face::SemiBold, 15.0, label, room);
        let label = truncate_to_fit(p, Face::SemiBold, font_size, label, room);
        let tw = p.measure(Face::SemiBold, font_size, &label);
        let total_w = tw + icon_span;
        let start_x = x + ((w - total_w) * 0.5).round();
        if with_play_icon {
            draw_icon_play(p, start_x + 5.0, y + h * 0.5, 11.0, palette::bg_outer());
        }
        p.text_line(
            Face::SemiBold,
            font_size,
            h,
            start_x + icon_span,
            y,
            palette::bg_outer(),
            &label,
        );
    }
    hits.push(hit);
}

/// The mini player's ready-to-play control: a white triangle on the bar, no plate. The whole
/// rect (at least 44 dp square) takes the tap.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_bare_play(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    portrait_player: bool,
) {
    if let Some(p) = ui.paint() {
        let (cx, cy) = (x + w * 0.5, y + h * 0.5);
        let ink = color::hex(0xffffff, 255);
        if portrait_player {
            let k = p.density / p.batch.scale;
            let points = super::phone_dock::mini_play_triangle(cx, cy + super::phone_dock::MINI_INK_SHIFT);
            p.batch.fill_quad(p.atlas, points.map(|[x, y]| [x * k, y * k]), ink);
        } else {
            draw_icon_play(p, cx - 1.0, cy, 20.0, ink);
        }
    }
    hits.push(HitRect { id, x, y, w, h });
}

/// Matches the visible diameter of the 28 dp Download ring after atlas padding.
pub(super) const PHONE_ADD_RING_DP: f32 = 26.0;

/// The mini player's add control: a plus in a 1.6 dp ring, `d` across.
pub(super) fn draw_icon_plus_ring(p: &mut Ui, cx: f32, cy: f32, d: f32, col: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::AddRing, cx, cy, d * 1.07, col) { return; }
    const SIDES: usize = 32;
    let r = d * 0.5 - 0.8;
    let at = |i: usize| {
        let (s, c) = (std::f32::consts::TAU * i as f32 / SIDES as f32).sin_cos();
        [cx + r * c, cy + r * s]
    };
    for i in 0..SIDES {
        stroke(p, at(i), at(i + 1), 1.6, col);
    }
    let a = d * 0.25;
    stroke(p, [cx - a, cy], [cx + a, cy], 1.6, col);
    stroke(p, [cx, cy - a], [cx, cy + a], 1.6, col);
}

/// The portrait app's optical 24 dp magnifier. Selected Search gains a solid core
/// with a clear gap inside the heavier ring, so the state doesn't rely on colour.
fn draw_portrait_magnifier(p: &mut Ui, cx: f32, cy: f32, ink: u32, selected: bool) {
    let (outer, ring, handle, tip) = if selected {
        (9.65_f32, 2.75_f32, 2.65_f32, 10.6_f32)
    } else {
        (9.35_f32, 2.05_f32, 2.0_f32, 10.3_f32)
    };
    let (lx, ly) = (cx - 2.4, cy - 2.4);
    let root = (outer - ring * 0.6) * std::f32::consts::FRAC_1_SQRT_2;
    stroke(p, [lx + root, ly + root], [cx + tip, cy + tip], handle, ink);
    // Build an actual annulus over the dock scrim; never fake the hole with page colour.
    const SIDES: usize = 32;
    let k = p.density / p.batch.scale;
    let point = |i, r: f32| {
        let (sin, cos) = (std::f32::consts::TAU * i as f32 / SIDES as f32).sin_cos();
        [(lx + cos * r) * k, (ly + sin * r) * k]
    };
    for i in 0..SIDES {
        let inner = outer - ring;
        p.batch.fill_quad(p.atlas, [
            point(i, outer), point(i + 1, outer),
            point(i + 1, inner), point(i, inner),
        ], ink);
    }
    if selected {
        let core = 4.75;
        p.rounded(lx - core, ly - core, 2.0 * core, 2.0 * core, core, ink);
    }
}

/// Icon-only portrait Profiles header tools. The artwork is 24 dp; the full
/// original 44 dp button remains the target, with no persistent touch-hover plate.
pub(super) fn draw_portrait_profile_tool(
    ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, id: ButtonId, x: f32, y: f32, d: f32,
) {
    if let Some(p) = ui.paint() {
        let (cx, cy) = (x + d * 0.5, y + d * 0.5);
        let ink = palette::text();
        if id == ButtonId::ToggleProfileSearch {
            draw_portrait_magnifier(p, cx, cy, ink, false);
        } else {
            debug_assert_eq!(id, ButtonId::OpenNewProfile);
            let arm = 10.75;
            stroke(p, [cx - arm, cy], [cx + arm, cy], 2.1, ink);
            stroke(p, [cx, cy - arm], [cx, cy + arm], 2.1, ink);
        }
    }
    hits.push(HitRect { id, x, y, w: d, h: d });
}

/// Dock paths mirror the mobile HTML, without changing the shared toolbar icons.
fn draw_dock_icon(p: &mut Ui, cx: f32, cy: f32, size: f32, col: u32, icon: RailIcon, active: bool) {
    let s = size / 24.0;
    let at = |[x, y]: [f32; 2]| [cx + (x - 12.0) * s, cy + (y - 12.0) * s];
    if matches!(icon, RailIcon::Home) && active {
        // Filled roof and walls leave the doorway open, as in the mobile mock.
        let k = p.density / p.batch.scale;
        let pixel = |point| {
            let [x, y] = at(point);
            [x * k, y * k]
        };
        for points in [
            [[3.0, 10.0], [12.0, 2.0], [21.0, 10.0], [3.0, 10.0]],
            [[3.0, 10.0], [21.0, 10.0], [21.0, 14.0], [3.0, 14.0]],
            [[3.0, 14.0], [9.0, 14.0], [9.0, 21.0], [3.0, 21.0]],
            [[15.0, 14.0], [21.0, 14.0], [21.0, 21.0], [15.0, 21.0]],
        ] {
            p.batch.fill_quad(p.atlas, points.map(pixel), col);
        }
        return;
    }
    let path = match icon {
        RailIcon::Home => "M3 10l9-8 9 8v10a1 1 0 0 1-1 1h-5v-7H9v7H4a1 1 0 0 1-1-1Z",
        RailIcon::Search => "M21 21l-5.4-5.4 M18 10.5a7.5 7.5 0 1 1-15 0 7.5 7.5 0 1 1 15 0",
        RailIcon::Mods => "M4 4v16M9 4v16M14 4l6 16",
        RailIcon::Skins => "M8 3 2 6l1 6 3-1v10h12V11l3 1 1-6-6-3a4 4 0 0 1-8 0Z",
    };
    let weight = if active { 2.5 } else { 1.85 } * s;
    for (points, closed) in svg_path(path) {
        for pair in points.windows(2) {
            stroke(p, at(pair[0]), at(pair[1]), weight, col);
        }
        if closed && let (Some(a), Some(b)) = (points.last(), points.first()) {
            stroke(p, at(*a), at(*b), weight, col);
        }
    }
}

/// One mobile dock destination. Active tabs use a heavier glyph as well as a brighter label.
pub(super) fn draw_nav_item(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    active: bool,
    icon: RailIcon,
    label: &str,
    portrait_icons: bool,
) {
    let hit = HitRect { id, x, y, w, h };
    if let Some(p) = ui.paint() {
        // A touch cursor lingers at its last position. Portrait tabs read as
        // selected by page, never by a sticky hover plate under another glyph.
        let hovered = !portrait_icons && hit.contains(p.cursor);
        if !active && hovered {
            p.rounded(x, y, w, h, 10.0, palette::surface());
        }
        let ink = if active || hovered {
            palette::text()
        } else {
            palette::dim()
        };
        let face = if active { Face::SemiBold } else { Face::Medium };
        let lbl_sz = 11.0;
        let label = truncate_to_fit(p, face, lbl_sz, label, w - 6.0);
        let lw = p.measure(face, lbl_sz, &label);
        let icon_cx = x + w * 0.5;
        // Optical sizes rather than identical viewboxes: the open book and roof
        // occupy less of the path than the jersey. Keep their touch target fixed.
        let (icon_y, label_y) = if portrait_icons {
            super::phone_dock::nav_ink_offsets(h)
        } else {
            (-7.5, 4.0)
        };
        if portrait_icons {
            let cy = y + h * 0.5 + icon_y;
            use super::contour_icons::{Icon, draw};
            // Contour's selected atlas tile is missing the optical core. Use the
            // same procedural magnifier for both states so selecting only adds the
            // core and weight, with no lens movement.
            if matches!(icon, RailIcon::Search) {
                draw_portrait_magnifier(p, icon_cx, cy, ink, active);
            } else {
                let glyph = match (icon, active) {
                    (RailIcon::Home, false) => Icon::Home,
                    (RailIcon::Home, true) => Icon::HomeActive,
                    (RailIcon::Mods, false) => Icon::Profiles,
                    (RailIcon::Mods, true) => Icon::ProfilesActive,
                    (RailIcon::Skins, false) => Icon::Skins,
                    (RailIcon::Skins, true) => Icon::SkinsActive,
                    (RailIcon::Search, _) => unreachable!("portrait Search draws its optical core"),
                };
                if !draw(p, glyph, icon_cx, cy, 26.0, ink) {
                    let size = match icon {
                        RailIcon::Home => 27.5,
                        RailIcon::Mods => 28.0,
                        _ => 25.0,
                    };
                    draw_dock_icon(p, icon_cx, cy, size, ink, icon, active);
                }
            }
        } else {
            let size = if h >= 48.0 { 23.0 } else { 20.0 };
            draw_dock_icon(p, icon_cx, y + h * 0.5 + icon_y, size, ink, icon, active);
        }
        if !label.is_empty() {
            p.text_line(
                face,
                lbl_sz,
                14.0,
                x + (w - lw) * 0.5,
                y + h * 0.5 + label_y,
                ink,
                &label,
            );
        }
    }
    hits.push(hit);
}

/// Filled mobile Profiles marker. It conveys a pinned item, not a press target.
pub(super) fn draw_phone_pin(p: &mut Ui, cx: f32, cy: f32, size: f32, ink: u32) {
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Pin, cx, cy, size, ink) { return; }
    let s = size / 24.0;
    let k = p.density / p.batch.scale;
    let at = |[x, y]: [f32; 2]| [cx + (x - 12.0) * s, cy + (y - 12.0) * s];
    stroke(p, at([9.0, 15.0]), at([3.0, 21.0]), 2.5 * s, ink);
    // The canonical pin silhouette, filled for readability at metadata size.
    for points in [
        [[15.0, 3.0], [21.0, 9.0], [18.0, 10.0], [14.0, 6.0]],
        [[14.0, 6.0], [18.0, 10.0], [14.0, 15.0], [9.0, 10.0]],
        [[9.0, 10.0], [14.0, 15.0], [14.0, 19.0], [5.0, 10.0]],
    ] {
        let xy = points.map(|point| {
            let [x, y] = at(point);
            [x * k, y * k]
        });
        p.batch.fill_quad(p.atlas, xy, ink);
    }
}

pub(super) fn draw_scrollbar(
    p: &mut Ui,
    x: f32,
    y: f32,
    h: f32,
    visible: usize,
    total: usize,
    offset: usize,
) {
    if total <= visible || visible == 0 || h < 24.0 {
        return;
    }
    p.rounded(
        x,
        y,
        4.0,
        h,
        2.0,
        color::with_alpha(palette::border_subtle(), 0.55),
    );
    let thumb_h = (visible as f32 / total as f32 * h).clamp(20.0, h);
    let max_off = total - visible;
    let frac = (offset.min(max_off) as f32 / max_off as f32).clamp(0.0, 1.0);
    let thumb_y = y + (h - thumb_h) * frac;
    p.rounded(
        x,
        thumb_y,
        4.0,
        thumb_h,
        2.0,
        color::with_alpha(palette::accent(), 0.36),
    );
}

pub(super) fn count_label(n: usize, singular: &str, plural: &str) -> String {
    if n == 1 {
        format!("1 {singular}")
    } else {
        format!("{n} {plural}")
    }
}

pub(super) fn profile_stats_line(profile: &Profile) -> String {
    let counts = format!(
        "{}, {}",
        count_label(profile.mods, tr("mod"), tr("mods")),
        count_label(profile.worlds, tr("world"), tr("worlds"))
    );
    match profile.size {
        0 => counts,
        bytes => format!("{counts}, {}", format_size(bytes)),
    }
}

/// Each game log line's level: 0 information, 1 a warning, 2 an error, from its `[thread/LEVEL]`
/// tag as the desktop launcher reads it (launcher/src/console_page.rs); a line without a tag
/// goes on with the entry above (a stack trace, a long message) and takes its level.
pub(super) fn log_levels(lines: &[String]) -> Vec<u8> {
    let mut level = 0;
    lines
        .iter()
        .map(|line| {
            if line.starts_with('[') {
                level = if line.contains("/ERROR]") || line.contains("/FATAL]") {
                    2
                } else {
                    u8::from(line.contains("/WARN]"))
                };
            }
            level
        })
        .collect()
}

pub(super) fn effective_profile_state(profile: &Profile, setup: &Setup) -> ProfileState {
    if profile.id == VANILLA {
        match setup {
            Setup::Needed => ProfileState::Available,
            Setup::Running(p) => ProfileState::Installing(p.clone()),
            Setup::Failed { error, .. } => ProfileState::Failed(error.clone()),
            Setup::Ready => ProfileState::Installed,
        }
    } else {
        profile.state.clone()
    }
}

pub(super) fn account_short(account: &Account) -> &str {
    match account {
        Account::Microsoft { name } | Account::Ely { name } | Account::Offline { name } => {
            name.as_str()
        }
    }
}

pub(super) fn account_provider_tag(account: &Account) -> &'static str {
    match account {
        Account::Microsoft { .. } => "Microsoft",
        Account::Ely { .. } => "Ely.by",
        Account::Offline { .. } => tr("Offline"),
    }
}

pub(super) fn format_size(bytes: u64) -> String {
    if bytes == 0 {
        tr("Base game").to_owned()
    } else if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    } else {
        format!("{:.0} KB", (bytes as f64 / 1_000.0).max(1.0))
    }
}

pub(super) fn stage_index(stage: Stage) -> usize {
    match stage {
        Stage::Check => 0,
        Stage::Download => 1,
        Stage::Verify => 2,
        Stage::Prepare => 3,
    }
}

pub(super) fn stage_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Check => tr("Check"),
        Stage::Download => tr("Download"),
        Stage::Verify => tr("Verify"),
        Stage::Prepare => tr("Prepare"),
    }
}

pub(super) fn stage_heading(stage: Stage) -> &'static str {
    match stage {
        Stage::Check => tr("Checking installed game files"),
        Stage::Download => tr("Downloading Minecraft 26.3 resources"),
        Stage::Verify => tr("Verifying SHA-1 file integrity"),
        Stage::Prepare => tr("Preparing runtime resources"),
    }
}

pub(super) fn stage_fraction(progress: &Progress) -> f32 {
    if progress.total == 0 {
        return 0.0;
    }
    (progress.done as f64 / progress.total as f64).clamp(0.0, 1.0) as f32
}

pub(super) fn format_progress_stats(progress: &Progress, frac: f32) -> (String, String) {
    let pct = (frac * 100.0).round() as u32;
    match progress.stage {
        Stage::Download => {
            let done_mb = progress.done as f64 / 1_000_000.0;
            let total_mb = progress.total as f64 / 1_000_000.0;
            let left = if progress.total > 0 {
                format!("{done_mb:.1} / {total_mb:.1} MB")
            } else {
                format!("{done_mb:.1} MB")
            };
            let right = if progress.bytes_per_second > 0 && progress.total > progress.done {
                let speed = progress.bytes_per_second as f64 / 1_000_000.0;
                let eta = (progress.total - progress.done) / progress.bytes_per_second.max(1);
                trf(
                    "{pct}%  ·  {speed} MB/s  ·  {eta} s left",
                    &[
                        ("pct", &pct.to_string()),
                        ("speed", &format!("{speed:.1}")),
                        ("eta", &eta.to_string()),
                    ],
                )
            } else {
                format!("{pct}%")
            };
            (left, right)
        }
        Stage::Prepare => {
            let left = if progress.total > 0 {
                trf(
                    "Step {done} of {total}",
                    &[
                        ("done", &progress.done.to_string()),
                        ("total", &progress.total.to_string()),
                    ],
                )
            } else {
                tr("Running preparer...").to_owned()
            };
            (left, format!("{pct}%"))
        }
        Stage::Check | Stage::Verify => {
            let left = if progress.total > 0 {
                trf(
                    "{done} / {total} files",
                    &[
                        ("done", &progress.done.to_string()),
                        ("total", &progress.total.to_string()),
                    ],
                )
            } else {
                tr("Scanning files...").to_owned()
            };
            (left, format!("{pct}%"))
        }
    }
}

pub(super) fn truncate_to_fit(ui: &Ui, face: Face, size: f32, text: &str, max_w: f32) -> String {
    if max_w <= 12.0 {
        return String::new();
    }
    if ui.measure(face, size, text) <= max_w {
        return text.to_owned();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let candidate = format!("{out}{ch}...");
        if ui.measure(face, size, &candidate) > max_w {
            break;
        }
        out.push(ch);
    }
    format!("{out}...")
}

pub(super) fn wrap_lines(ui: &Ui, face: Face, size: f32, text: &str, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let candidate = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && ui.measure(face, size, &candidate) > max_w {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}
