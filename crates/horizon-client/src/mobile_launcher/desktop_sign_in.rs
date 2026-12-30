//! The PC's way in: a card over the darkened launcher, with the ways to sign in on the left and a code for
//! the phone's camera on the right, and the two forms behind it.
use super::contour_icons::{self as contour, Icon};
use super::desktop::{field_text, icon, tool};
use super::desktop_menu::popover;
use super::shell::INSET;
use super::widgets::{
    Canvas, HitRect, Tone, draw_button, draw_icon_copy, draw_north_star_badge, palette, truncate_to_fit, wrap_lines,
};
use super::{AuthForm, ButtonId, ElyField, MobileLauncher, Route, artwork, qr};
use crate::launcher_backend::{
    NEEDS_OWNER, NOT_APPROVED, Setup, SignIn,
    i18n::{tr, trf},
    valid_offline_name,
};
use crate::ui_theme::{Face, Ui, color};

const CARD: (f32, f32) = (768.0, 356.0);
/// The room for text in each half of the card.
const ROOM: f32 = 336.0;

#[allow(clippy::too_many_arguments)]
fn centred(p: &mut Ui, face: Face, size: f32, line_h: f32, cx: f32, y: f32, ink: u32, text: &str) {
    let size = p.fit(face, size, text, ROOM);
    let text = truncate_to_fit(p, face, size, text, ROOM);
    let w = p.measure(face, size, &text);
    p.text_line(face, size, line_h, (cx - w * 0.5).round(), y, ink, &text);
}

/// Words that take a click, 32 high.
fn link(ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, id: ButtonId, (x, y): (f32, f32), size: f32, ink: u32, label: &str) {
    let w = ui.ro().measure(Face::SemiBold, size, label);
    let hit = HitRect { id, x: x - 4.0, y, w: w + 8.0, h: 32.0 };
    if let Some(p) = ui.paint() {
        let hover = hit.contains(p.cursor);
        p.text_line(Face::SemiBold, size, 32.0, x, y, if hover { palette::text() } else { ink }, label);
        if hover {
            p.rounded(x, y + 25.0, w, 1.0, 0.0, palette::text());
        }
    }
    hits.push(hit);
}

/// The launcher behind the card, without words and too dark to read.
fn behind(p: &mut Ui) {
    let (w, h) = (p.w, p.h);
    let (top, bottom) = (64.0, h - 80.0);
    let wide = w >= 1000.0;
    let (left, right) = if wide { (280.0, 288.0) } else { (72.0, 0.0) };
    let line = |p: &mut Ui, x: f32, y: f32, w: f32| p.rounded(x, y, w, 10.0, 3.0, color::hex(0xffffff, 46));
    p.rounded(0.0, 0.0, w, h, 0.0, color::hex(0x000000, 255));
    let (main_x, main_w) = (left + 16.0, w - left - right - 24.0);
    p.rounded(8.0, top, left, bottom - top, 8.0, palette::page());
    p.rounded(main_x, top, main_w, bottom - top, 8.0, palette::page());
    p.rounded(w * 0.5 - 200.0, 8.0, 400.0, 48.0, 24.0, palette::raised());
    let covers = (0..6u8).cycle();
    let rows = (0..).map(|row| top + 60.0 + row as f32 * 64.0).take_while(|y| y + 56.0 < bottom);
    for (y, cover) in rows.zip(covers.clone()) {
        p.profile_cover(artwork::cover(cover), 20.0, y, 48.0, false);
        if wide {
            line(p, 80.0, y + 10.0, 128.0);
            line(p, 80.0, y + 30.0, 84.0);
        }
    }
    let room = main_w - 48.0;
    let columns = ((room + 16.0) / 200.0).floor().max(1.0);
    let tile = ((room - (columns - 1.0) * 16.0) / columns).floor();
    let mut covers = covers.skip(3);
    let mut y = top + 24.0;
    while y < bottom {
        line(p, main_x + 24.0, y, 140.0);
        for column in 0..columns as usize {
            let x = main_x + 24.0 + column as f32 * (tile + 16.0);
            p.profile_album_cover(artwork::cover(covers.next().unwrap_or(0)), x, y + 28.0, tile, false, 512);
            line(p, x, y + tile + 40.0, tile * 0.6);
        }
        y += tile + 92.0;
    }
    if wide {
        p.rounded(w - right, top, right - 8.0, bottom - top, 8.0, palette::page());
        line(p, w - right + 16.0, top + 24.0, 96.0);
        p.rounded(w - right + 16.0, top + 56.0, right - 40.0, right - 40.0, 8.0, palette::raised());
    }
    // The bar covers what the tiles left below the panels.
    p.rounded(0.0, bottom, w, h - bottom, 0.0, color::hex(0x000000, 255));
    line(p, 16.0, h - 52.0, 120.0);
    line(p, 16.0, h - 32.0, 80.0);
    p.rounded(w - 116.0, h - 60.0, 100.0, 40.0, 20.0, palette::accent());
    p.rounded(0.0, 0.0, w, h, 0.0, color::hex(0x000000, 150));
}

impl MobileLauncher {
    pub(super) fn draw_desktop_sign_in(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, adding: bool, setup: &Setup, (good, bad): (u32, u32),
    ) {
        let (sw, sh) = (ui.ro().w, ui.ro().h);
        if self.route == Route::Settings || self.auth_form.is_some() {
            if let Some(p) = ui.paint() {
                p.rounded(0.0, 0.0, sw, sh, 0.0, palette::page());
            }
            let w = (sw - 48.0).min(640.0);
            return match self.auth_form {
                _ if self.route == Route::Settings && self.language_popup_open => {
                    self.draw_language_popup(ui, hits, ((sw - w) * 0.5).round(), 48.0, w, sh - 96.0, good);
                }
                Some(form) if self.route != Route::Settings => self.draw_sign_in_form(ui, hits, form, bad),
                _ => self.draw_desktop_settings(ui, hits, (INSET, 0.0, sw - 2.0 * INSET, sh), true, setup, (good, bad)),
            };
        }
        let (w, h) = CARD;
        let (x, y) = (((sw - w) * 0.5).round(), ((sh - h) * 0.5).round());
        if let Some(p) = ui.paint() {
            behind(p);
            popover(p, x, y, w, h, palette::page());
            p.rounded(x + w * 0.5, y + 32.0, 1.0, h - 64.0, 0.0, color::hex(0xffffff, 26));
        }
        self.draw_ways_in(ui, hits, adding, x + w * 0.25, y);
        self.draw_phone_code(ui, hits, x + w * 0.75, y);
        if adding {
            tool(ui, hits, ButtonId::CancelAddAccount, x + w - 48.0, y + 8.0, 40.0);
        }
    }

    /// The left half, centred on `cx`: Microsoft in the browser first, then the other ways.
    fn draw_ways_in(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, adding: bool, cx: f32, y: f32) {
        let state = self.backend.sign_in();
        let opened = self.auth_code_hint.is_some();
        let go = if opened { tr("Open again") } else { tr("Continue with Microsoft") };
        let (title_px, title) = if opened {
            let lines = |px| wrap_lines(ui.ro(), Face::SemiBold, px, tr("Code copied — paste it in your browser."), ROOM);
            let px = [24.0, 21.0, 18.0].into_iter().find(|&px| lines(px).len() < 3).unwrap_or(16.0);
            (px, lines(px))
        } else if adding {
            (24.0, vec![tr("Add account").to_owned()])
        } else {
            (24.0, vec![tr("Welcome").to_owned(), tr("to Meridian").to_owned()])
        };
        let size = ui.ro().fit(Face::SemiBold, 16.0, go, ROOM - 92.0);
        let go_w = (ui.ro().measure(Face::SemiBold, size, go) + 92.0).round();
        let id = if matches!(state, SignIn::Code { .. }) { ButtonId::OpenBrowserUrl } else { ButtonId::SignInMicrosoft };
        let pill = HitRect { id, x: (cx - go_w * 0.5).round(), y: y + 181.0, w: go_w, h: 48.0 };
        let waiting = state == SignIn::Starting;
        if let Some(p) = ui.paint() {
            let left = (cx - (p.measure(Face::SemiBold, 24.0, "Meridian") + 44.0) * 0.5).round();
            draw_north_star_badge(p, left, y + 32.0, 36.0);
            p.text_line(Face::SemiBold, 24.0, 36.0, left + 44.0, y + 32.0, palette::text(), "Meridian");
            let first = y + if title.len() < 2 { 110.0 } else { 96.0 };
            for (i, words) in title.iter().take(2).enumerate() {
                centred(p, Face::SemiBold, title_px, 29.0, cx, first + i as f32 * 29.0, palette::text(), words);
            }
            let fill = if waiting {
                color::with_alpha(palette::accent(), 0.5)
            } else if pill.contains(p.cursor) {
                palette::accent_star()
            } else {
                palette::accent()
            };
            p.rounded(pill.x, pill.y, pill.w, pill.h, 24.0, fill);
            p.text_line(Face::SemiBold, size, 48.0, pill.x + 32.0, pill.y, palette::bg_outer(), go);
            icon(p, ButtonId::OpenSourceCode, pill.x + pill.w - 40.0, pill.y + 24.0, 16.0, palette::bg_outer());
        }
        if !waiting {
            hits.push(pill);
        }
        let settings = tr("Settings");
        let settings_w = ui.ro().measure(Face::SemiBold, 14.0, settings);
        if !self.backend.game_allowed() {
            if let Some(p) = ui.paint() {
                let mut size = 14.0;
                let mut lines = wrap_lines(p, Face::Regular, size, tr(NEEDS_OWNER), ROOM);
                if lines.len() > 2 {
                    size = 13.0;
                    lines = wrap_lines(p, Face::Regular, size, tr(NEEDS_OWNER), ROOM);
                }
                for (i, words) in lines.iter().take(2).enumerate() {
                    centred(p, Face::Regular, size, 20.0, cx, y + 246.0 + i as f32 * 20.0, palette::muted(), words);
                }
            }
            return link(ui, hits, ButtonId::OpenSettings, (cx - settings_w * 0.5, y + 292.0), 14.0, palette::muted(), settings);
        }
        let (ask, offline) = (tr("No Microsoft account?"), tr("Play offline"));
        let wide = |size| ui.ro().measure(Face::Regular, size, ask) + 6.0 + ui.ro().measure(Face::SemiBold, size, offline);
        let size = 16.0 * (ROOM / wide(16.0)).min(1.0);
        let left = cx - wide(size) * 0.5;
        if let Some(p) = ui.paint() {
            p.text_line(Face::Regular, size, 32.0, left, y + 250.0, palette::muted(), ask);
        }
        let ask_w = ui.ro().measure(Face::Regular, size, ask) + 6.0;
        link(ui, hits, ButtonId::OpenOfflineEntry, (left + ask_w, y + 250.0), size, palette::text(), offline);
        let ely = tr("Sign in with Ely.by");
        let ely_w = ui.ro().measure(Face::SemiBold, 14.0, ely) + 28.0;
        let left = cx - (ely_w + settings_w) * 0.5;
        link(ui, hits, ButtonId::OpenElyEntry, (left, y + 292.0), 14.0, palette::muted(), ely);
        link(ui, hits, ButtonId::OpenSettings, (left + ely_w, y + 292.0), 14.0, palette::muted(), settings);
    }

    /// The right half, centred on `cx`: the page for the phone's camera and the code for it, or why there is none.
    fn draw_phone_code(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, cx: f32, y: f32) {
        let state = self.backend.sign_in();
        if let SignIn::Failed(why) = &state {
            let (title, why) = if why == NOT_APPROVED {
                (
                    tr("Microsoft sign-in isn't available yet"),
                    tr("Mojang hasn't approved Meridian's sign-in yet. Play with an offline account until then."),
                )
            } else {
                (tr("Sign-in failed"), why.as_str())
            };
            let again = state != SignIn::Failed(NOT_APPROVED.into());
            let title = wrap_lines(ui.ro(), Face::SemiBold, 24.0, title, ROOM);
            let mut lines = wrap_lines(ui.ro(), Face::Regular, 16.0, why, ROOM);
            lines.truncate(5);
            let total = title.len() as f32 * 29.0 + 8.0 + lines.len() as f32 * 22.0 + if again { 72.0 } else { 0.0 };
            let mut at = (y + (CARD.1 - total) * 0.5).round();
            for (words, face, size, line_h, ink) in title.iter().map(|words| (words, Face::SemiBold, 24.0, 29.0, palette::text()))
                .chain(lines.iter().map(|words| (words, Face::Regular, 16.0, 22.0, palette::muted())))
            {
                if let Some(p) = ui.paint() {
                    centred(p, face, size, line_h, cx, at + if size < 24.0 { 8.0 } else { 0.0 }, ink, words);
                }
                at += line_h;
            }
            if again {
                draw_button(ui, hits, ButtonId::RetrySignIn, cx - 70.0, at + 32.0, 140.0, 48.0, Tone::Secondary, tr("Try Again"));
            }
            return;
        }
        let code = if let SignIn::Code { url, code } = &state { Some((url.as_str(), code.as_str())) } else { None };
        // Without the code in it: Microsoft answers `?otc=` with "invalid_request" (29 December 2026).
        let cells = code.and_then(|(url, _)| qr::code(url));
        let (px, py) = (cx - 80.0, y + 46.0);
        if let Some(p) = ui.paint() {
            p.rounded(px, py, 160.0, 160.0, 8.0, if cells.is_some() { color::hex(0xffffff, 255) } else { palette::raised() });
            for (row, line) in cells.iter().flatten().enumerate() {
                // Dark cells in runs, so that no gap shows between two of them.
                let mut col = 0;
                for run in line.chunk_by(|a, b| a == b) {
                    if run[0] {
                        let (x, y) = (px + 22.0 + col as f32 * 4.0, py + 22.0 + row as f32 * 4.0);
                        p.rounded(x, y, run.len() as f32 * 4.0, 4.0, 0.0, color::hex(0x121212, 255));
                    }
                    col += run.len();
                }
            }
            if code.is_none() {
                for dot in [-16.0, 0.0, 16.0] {
                    p.rounded(cx + dot - 4.0, py + 76.0, 8.0, 8.0, 4.0, palette::muted());
                }
            }
            centred(p, Face::SemiBold, 24.0, 32.0, cx, y + 226.0, palette::text(), tr("Sign in with your phone"));
            let under = match code {
                Some((url, _)) => {
                    let page = url.trim_start_matches("https://").trim_start_matches("www.");
                    trf("Open {url} and enter the code.", &[("url", page)])
                }
                None => tr("Contacting Microsoft sign-in...").to_owned(),
            };
            centred(p, Face::Regular, 16.0, 22.0, cx, y + 260.0, palette::muted(), &under);
        }
        let Some((_, code)) = code else { return };
        let shown = if code.len() == 8 && code.is_ascii() {
            format!("{} {}", &code[..4], &code[4..])
        } else {
            code.to_owned()
        };
        let w = (ui.ro().measure(Face::Mono, 16.0, &shown) + 58.0).round();
        let chip = HitRect { id: ButtonId::CopySignInCode, x: (cx - w * 0.5).round(), y: y + 292.0, w, h: 32.0 };
        if let Some(p) = ui.paint() {
            let fill = if chip.contains(p.cursor) { 51 } else { 26 };
            p.rounded(chip.x, chip.y, w, 32.0, 16.0, color::hex(0xffffff, fill));
            p.text_line(Face::Mono, 16.0, 32.0, chip.x + 16.0, chip.y, palette::text(), &shown);
            let (cx, cy) = (chip.x + w - 22.0, chip.y + 16.0);
            if self.code_copied {
                contour::draw(p, Icon::Check, cx, cy, 16.0, palette::accent());
            } else {
                draw_icon_copy(p, cx, cy, 16.0, palette::text());
            }
        }
        hits.push(chip);
    }

    /// One column on an empty page: the title, the fields with their labels, the button and the way back.
    fn draw_sign_in_form(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, form: AuthForm, danger: u32) {
        const W: f32 = 324.0;
        const FIELD: f32 = 92.0;
        let state = self.backend.sign_in();
        let busy = form == AuthForm::Ely && state == SignIn::Starting;
        let (title, go, confirm, back, note, bad, fields) = match form {
            AuthForm::Offline => {
                let fits = self.offline_name.is_empty() || valid_offline_name(self.offline_name.trim());
                let (note, bad) = match &self.offline_error {
                    Some(why) => (why.clone(), true),
                    None if fits => (tr("1 to 16 characters: A-Z, a-z, 0-9, or underscore.").to_owned(), false),
                    None => (tr("Enter 1-16 letters, digits, or underscores.").to_owned(), true),
                };
                let name = (ButtonId::FocusOfflineName, tr("Player Name"), self.offline_name.clone(), true);
                (tr("Play offline"), tr("Continue"), ButtonId::ConfirmOffline, ButtonId::CancelOffline, note, bad, vec![name])
            }
            AuthForm::Ely => {
                let failed = if let SignIn::Failed(why) = &state { Some(why) } else { None };
                let note = self.ely_error.as_ref().or(failed).cloned().unwrap_or_default();
                let field = |id, label, text: String, at| (id, label, text, self.ely_field == at);
                let hidden = "*".repeat(self.ely_password.chars().count());
                let fields = vec![
                    field(ButtonId::FocusElyUsername, tr("Username / Email"), self.ely_username.clone(), ElyField::Username),
                    field(ButtonId::FocusElyPassword, tr("Password"), hidden, ElyField::Password),
                    field(ButtonId::FocusElyOtp, tr("2FA Code (Optional)"), self.ely_otp.clone(), ElyField::Otp),
                ];
                let go = if busy { tr("Connecting...") } else { tr("Sign In") };
                (tr("Sign in with Ely.by"), go, ButtonId::ConfirmEly, ButtonId::CancelEly, note, true, fields)
            }
        };
        let (sw, sh) = (ui.ro().w, ui.ro().h);
        let tight = sh < 720.0;
        let (mark, gap) = if tight { (0.0, 20.0) } else { (56.0, 36.0) };
        let size = ui.ro().fit(Face::SemiBold, if tight { 36.0 } else { 48.0 }, title, sw - 64.0);
        let title_h = (size * 1.2).round();
        let lines = if note.is_empty() { Vec::new() } else { wrap_lines(ui.ro(), Face::Regular, 14.0, &note, W) };
        let notes_h = if lines.is_empty() { 0.0 } else { lines.len() as f32 * 20.0 + 16.0 };
        let total = mark + title_h + gap + fields.len() as f32 * FIELD + notes_h + 48.0 + gap + 56.0;
        let (cx, x) = ((sw * 0.5).round(), ((sw - W) * 0.5).round());
        let mut y = ((sh - total) * 0.5).max(16.0).round();
        if let Some(p) = ui.paint() {
            if !tight {
                draw_north_star_badge(p, cx - 18.0, y, 36.0);
            }
            let w = p.measure(Face::SemiBold, size, title);
            p.text_line(Face::SemiBold, size, title_h, (cx - w * 0.5).round(), y + mark, palette::text(), title);
        }
        y += mark + title_h + gap;
        for (id, label, text, focused) in fields {
            let field = HitRect { id, x, y: y + 28.0, w: W, h: 48.0 };
            if let Some(p) = ui.paint() {
                p.text_line(Face::SemiBold, 14.0, 20.0, x, y, palette::text(), label);
                if form == AuthForm::Offline {
                    let count = format!("{}/16", text.chars().count());
                    let w = p.measure(Face::Regular, 14.0, &count);
                    p.text_line(Face::Regular, 14.0, 20.0, x + W - w, y, palette::muted(), &count);
                }
                let line = if focused || field.contains(p.cursor) { palette::text() } else { color::hex(0x7c7c7c, 255) };
                p.border(field.x, field.y, W, 48.0, 4.0, line);
                if focused {
                    p.border(field.x + 1.0, field.y + 1.0, W - 2.0, 46.0, 3.0, line);
                }
                let caret = focused.then_some(!text.is_empty());
                field_text(p, x + 14.0, field.y, W - 28.0, 48.0, 16.0, &text, palette::text(), caret);
            }
            hits.push(field);
            y += FIELD;
        }
        if let Some(p) = ui.paint() {
            for (i, words) in lines.iter().enumerate() {
                let ink = if bad { danger } else { palette::muted() };
                p.text_line(Face::Regular, 14.0, 20.0, x, y - 8.0 + i as f32 * 20.0, ink, words);
            }
        }
        y += notes_h;
        let taps = hits.len();
        draw_button(ui, hits, confirm, x, y, W, 48.0, Tone::Primary, go);
        if busy {
            hits.truncate(taps);
        }
        y += 48.0 + gap;
        if let Some(p) = ui.paint() {
            centred(p, Face::Regular, 16.0, 24.0, cx, y, palette::muted(), tr("Have a Microsoft account?"));
        }
        let label = tr("Continue with Microsoft");
        let w = ui.ro().measure(Face::SemiBold, 16.0, label);
        link(ui, hits, back, (cx - w * 0.5, y + 24.0), 16.0, palette::text(), label);
    }
}
