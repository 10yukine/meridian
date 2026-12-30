//! Account onboarding (Welcome, Offline name, Ely.by, Microsoft device code) and Account Switcher.

use super::widgets::{
    Canvas, HitRect, Tone, account_provider_tag, account_short, draw_button, draw_input_box,
    draw_player_head, draw_scrollbar, palette, truncate_to_fit, wrap_lines,
};
use super::{AuthForm, ButtonId, ElyField, MobileLauncher, motion, phone_updates};
use crate::launcher_backend::{
    Account, NEEDS_OWNER, NOT_APPROVED, SignIn, i18n::tr, valid_offline_name,
};
use crate::ui_theme::{self, Face, color};

pub(super) fn meridian_discord_action() -> super::Action {
    super::Action::OpenUrl("https://discord.gg/x9ZyBZA8nW".into())
}

pub(super) fn draw_meridian_discord(p: &mut ui_theme::Ui, cx: f32, cy: f32, size: f32, ink: u32) {
    // The official mark from the launcher atlas; the drawing below is the fallback.
    use super::contour_icons::{Icon, draw};
    if draw(p, Icon::Discord, cx, cy, size, ink) { return; }
    // Filled silhouette from horizon-theme/icons/glass/discord.svg.
    // Keep the eyes as transparent holes rather than painting over them.
    const ROWS: [u64; 64] = [
        0x0000000000000000, 0x0000000000000000, 0x0000000000000000, 0x0000000000000000,
        0x0000000000000000, 0x0000000000000000, 0x0000000000000000, 0x0000000000000000,
        0x00003e00007c0000, 0x0001ff0000ff8000, 0x0007ff0000ffe000, 0x003ffffffffffc00,
        0x007ffffffffffe00, 0x007ffffffffffe00, 0x00ffffffffffff00, 0x01ffffffffffff80,
        0x01ffffffffffff80, 0x03ffffffffffffc0, 0x03ffffffffffffc0, 0x07ffffffffffffe0,
        0x07ffffffffffffe0, 0x0ffffffffffffff0, 0x0ffffffffffffff0, 0x0ffffffffffffff0,
        0x1ffffffffffffff8, 0x1ffffffffffffff8, 0x1ffffffffffffffc, 0x3ffffffffffffffc,
        0x3fffe1ffff87fffc, 0x3fffc07ffe03fffc, 0x7fff803ffc01fffe, 0x7fff003ffc00fffe,
        0x7fff001ff800fffe, 0x7fff001ff800fffe, 0x7fff001ff800fffe, 0x7fff001ff800ffff,
        0xffff001ff800ffff, 0xffff003ffc00ffff, 0xffff803ffc01ffff, 0xffffc07ffe03ffff,
        0xffffe1ffff87ffff, 0xffffffffffffffff, 0xffffffffffffffff, 0xffffffffffffffff,
        0xffffffffffffffff, 0xffffffffffffffff, 0xffffffffffffffff, 0xffff7ffffffe7fff,
        0x7ffe1ffffff87ffe, 0x3fff83ffffc1fffc, 0x0fffe00ff007fff0, 0x07fff000000fffe0,
        0x01ffe0000007ff80, 0x007fc0000003fe00, 0x001fc0000003f800, 0x000380000001c000,
        0x0000000000000000, 0x0000000000000000, 0x0000000000000000, 0x0000000000000000,
        0x0000000000000000, 0x0000000000000000, 0x0000000000000000, 0x0000000000000000,
    ];
    let step = size / 64.0;
    let left = cx - size * 0.5;
    let top = cy - size * 0.5;
    for (y, mut mask) in ROWS.into_iter().enumerate() {
        while mask != 0 {
            let x = mask.trailing_zeros();
            let run = (mask >> x).trailing_ones();
            p.rounded(
                left + x as f32 * step, top + y as f32 * step,
                run as f32 * step, step, 0.0, ink,
            );
            mask &= !((u64::MAX >> (64 - run)) << x);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn clip_auth_form(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    first_vertex: usize,
    first_hit: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    if let Some(p) = ui.paint() {
        let scale = p.density / p.batch.scale;
        p.batch.clip_since(
            first_vertex,
            x * scale,
            y * scale,
            (x + w) * scale,
            (y + h) * scale,
        );
    }
    let mut end = first_hit;
    for i in first_hit..hits.len() {
        let bottom = (hits[i].y + hits[i].h).min(y + h);
        hits[i].y = hits[i].y.max(y);
        hits[i].h = bottom - hits[i].y;
        if hits[i].h > 0.0 {
            hits.swap(end, i);
            end += 1;
        }
    }
    hits.truncate(end);
}

pub(super) fn backdrop(p: &mut ui_theme::Ui, wide: bool, fx: f32, form_w: f32, y: f32, height: f32) {
    let (pw, ph) = (p.w, p.h);
    p.launcher_photo(0.0, 0.0, pw, ph);
    let bg = color::hex(0x121212, 255);
    let clear = color::hex(0x121212, 14);
    if wide {
        let cut = fx + form_w * 0.28;
        super::desktop::fade(p, 0.0, 0.0, cut, ph, 0.0, clear, bg, true);
        p.rounded(cut, 0.0, pw - cut, ph, 0.0, bg);
    } else {
        let cut = (y + (height - 310.0).max(height * 0.25)).max(1.0);
        super::desktop::fade(p, 0.0, 0.0, pw, cut, 0.0, clear, bg, false);
        p.rounded(0.0, cut, pw, ph - cut, 0.0, bg);
    }
}

impl MobileLauncher {
    /// Keep the focused field in view when focus or the visible height changes.
    /// Once it is visible, the user can scroll freely to the other controls.
    fn auth_form_offset(
        &self,
        form: AuthForm,
        needed_h: f32,
        visible_h: f32,
        field_top: f32,
        field_h: f32,
    ) -> f32 {
        let max_scroll = (needed_h - visible_h).max(0.0);
        self.auth_scroll_max.set(max_scroll);
        let view = (form, self.ely_field, visible_h);
        let mut offset = self.auth_scroll.get().clamp(0.0, max_scroll);
        if self.auth_view.replace(Some(view)) != Some(view) {
            let min = (field_top + field_h - visible_h).max(0.0);
            offset = offset.max(min).min(field_top).min(max_scroll);
        }
        self.auth_scroll.set(offset);
        offset
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_welcome(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        fx: f32,
        form_w: f32,
        show_cancel_add: bool,
    ) {
        let allowed = self.backend.game_allowed();
        let wide = w >= 560.0;
        let compact = avail_h < 400.0;
        let cx = fx + form_w * 0.5;
        let gap = if compact { 8.0 } else { 12.0 };
        let bh = if compact {
            ((avail_h - 78.0) / 3.0).clamp(32.0, 44.0)
        } else {
            51.0
        };
        let body = if allowed {
            bh * 3.0 + gap * 2.0
        } else {
            bh + 42.0
        };
        let title = if compact {
            42.0
        } else if wide {
            106.0
        } else {
            62.0
        };
        let logo = if compact { 34.0 } else { 62.0 };
        let group = body + title + logo + 16.0;
        let start = if wide {
            y + ((avail_h - group) * 0.5).max(0.0)
        } else {
            y + (avail_h - group - 40.0).max(0.0)
        };
        let button_top = (start + logo + 16.0 + title).min(y + avail_h - body);
        if let Some(p) = ui.paint() {
            let ty = button_top - title;
            if ty - logo - 6.0 >= y - 1.0 {
                super::widgets::draw_north_star_badge(p, cx - logo * 0.5, ty - logo - 6.0, logo);
            }
            if wide && !compact {
                p.text_centered(
                    Face::SemiBold,
                    37.0,
                    cx,
                    ty - 5.0,
                    palette::text(),
                    tr("Welcome"),
                );
                p.text_centered(
                    Face::SemiBold,
                    37.0,
                    cx,
                    ty + 36.0,
                    palette::text(),
                    tr("to Meridian"),
                );
            } else if ty >= y {
                let text = tr("Welcome to Meridian");
                let sz = p.fit(
                    Face::SemiBold,
                    if compact { 22.0 } else { 28.0 },
                    text,
                    form_w,
                );
                p.text_centered(Face::SemiBold, sz, cx, ty, palette::text(), text);
            }
        }
        let settings = if wide && !show_cancel_add && !compact { x + w - 44.0 } else { x };
        super::desktop::tool(ui, hits, ButtonId::OpenSettings, settings, y, 44.0);
        if show_cancel_add {
            let close = if wide { x + 48.0 } else { x + w - 44.0 };
            super::desktop::tool(ui, hits, ButtonId::CancelAddAccount, close, y, 44.0);
        }
        for (i, (id, label)) in [
            (ButtonId::SignInMicrosoft, tr("Continue with Microsoft")),
            (ButtonId::OpenElyEntry, tr("Continue with Ely.by")),
            (ButtonId::OpenOfflineEntry, tr("Play offline")),
        ]
        .into_iter()
        .enumerate()
        {
            if !allowed && i > 0 {
                break;
            }
            let by = button_top + i as f32 * (bh + gap);
            let hit = HitRect {
                id,
                x: fx,
                y: by,
                w: form_w,
                h: bh,
            };
            if let Some(p) = ui.paint() {
                let ink = if i == 0 {
                    palette::bg_outer()
                } else {
                    palette::text()
                };
                if i == 0 {
                    p.rounded(
                        fx,
                        by,
                        form_w,
                        bh,
                        bh * 0.5,
                        if hit.contains(p.cursor) {
                            palette::accent_star()
                        } else {
                            palette::accent()
                        },
                    );
                } else {
                    if hit.contains(p.cursor) {
                        p.rounded(fx, by, form_w, bh, bh * 0.5, palette::surface_hover());
                    }
                    p.border(fx, by, form_w, bh, bh * 0.5, color::hex(0xffffff, 137));
                }
                let sz = p.fit(Face::SemiBold, 15.0, label, form_w - 74.0);
                let fit = truncate_to_fit(p, Face::SemiBold, sz, label, form_w - 74.0);
                let tw = p.measure(Face::SemiBold, sz, &fit);
                p.text_line(
                    Face::SemiBold,
                    sz,
                    bh,
                    fx + (form_w - tw) * 0.5,
                    by,
                    ink,
                    &fit,
                );
                let iy = by + bh * 0.5;
                match i {
                    0 => {
                        for col in [0.0, 9.0] {
                            for row in [0.0, 9.0] {
                                p.rounded(fx + 18.0 + col, iy - 8.5 + row, 8.0, 8.0, 0.0, ink);
                            }
                        }
                    }
                    1 => {
                        p.text_line(
                            Face::SemiBold,
                            18.0,
                            bh,
                            fx + 20.0,
                            by,
                            color::hex(0x94cf60, 255),
                            "E",
                        );
                    }
                    _ => super::widgets::draw_icon_skins(p, fx + 26.0, iy, 18.0, ink),
                }
            }
            hits.push(hit);
        }
        if !allowed && let Some(p) = ui.paint() {
            let reason = tr(NEEDS_OWNER);
            let sz = p.fit(Face::Regular, 12.0, reason, form_w);
            let text = truncate_to_fit(p, Face::Regular, sz, reason, form_w);
            p.text_centered(
                Face::Regular,
                sz,
                cx,
                button_top + bh + 10.0,
                palette::muted(),
                &text,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_offline_entry(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        col_danger: u32,
    ) {
        let valid = valid_offline_name(self.offline_name.trim());
        let card_w = w.min(520.0);
        let card_x = x + ((w - card_w) * 0.5).round();
        let compact = avail_h < 212.0;
        let pad_y = if compact { 2.0 } else { 12.0 };
        let title_h = if compact { 20.0 } else { 38.0 };
        let title_sz = if compact { 16.0 } else { 26.0 };
        let sub_h = if compact { 0.0 } else { 19.0 };
        let gap1 = if compact { 4.0 } else { 18.0 };
        let field_h = if compact { 42.0 } else { 50.0 };
        let gap2 = if compact { 6.0 } else { 12.0 };
        let btn_h = if compact { 42.0 } else { 50.0 };
        let inner_x = card_x;
        let inner_w = card_w;

        let needed_h: f32 = pad_y * 2.0 + title_h + sub_h + gap1 + field_h + gap2 + btn_h;
        let card_h = needed_h.min(avail_h);
        let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
        let first_vertex = motion::mark(ui);
        let first_hit = hits.len();
        let offset = self.auth_form_offset(
            AuthForm::Offline,
            needed_h,
            card_h,
            pad_y + title_h + sub_h + gap1,
            field_h,
        );

        let count = self.offline_name.chars().count();
        let counter = format!("{count}/16");
        let counter_col = if !valid && !self.offline_name.is_empty() {
            col_danger
        } else {
            palette::muted()
        };
        let mut cy = cy_top + pad_y - offset;
        if let Some(p) = ui.paint() {
            let cw = p.measure(Face::Mono, ui_theme::small(), &counter);
            let compact_error = self.offline_error.as_deref().or_else(|| {
                (!valid && !self.offline_name.is_empty())
                    .then(|| tr("Enter 1-16 letters, digits, or underscores."))
            });
            let title = if compact {
                compact_error.unwrap_or(tr("Play offline"))
            } else {
                tr("Play offline")
            };
            let fit_title = truncate_to_fit(
                p,
                Face::SemiBold,
                title_sz,
                title,
                (inner_w - cw - 12.0).max(60.0),
            );
            p.text_line(
                Face::SemiBold,
                title_sz,
                title_h,
                inner_x,
                cy,
                if compact && compact_error.is_some() {
                    col_danger
                } else {
                    palette::text()
                },
                &fit_title,
            );
            p.text_line(
                Face::Mono,
                ui_theme::small(),
                title_h,
                inner_x + inner_w - cw,
                cy,
                counter_col,
                &counter,
            );
        }
        cy += title_h;

        let (sub_msg, sub_col) = if let Some(err) = self.offline_error.as_deref() {
            (err, col_danger)
        } else if !valid && !self.offline_name.is_empty() {
            (
                tr("Enter 1-16 letters, digits, or underscores."),
                col_danger,
            )
        } else {
            (
                tr("1 to 16 characters: A-Z, a-z, 0-9, or underscore."),
                palette::muted(),
            )
        };
        if !compact && let Some(p) = ui.paint() {
            let fit = truncate_to_fit(p, Face::Regular, ui_theme::small(), sub_msg, inner_w);
            p.text_line(
                Face::Regular,
                ui_theme::small(),
                sub_h,
                inner_x,
                cy,
                sub_col,
                &fit,
            );
        }
        cy += sub_h + gap1;

        draw_input_box(
            ui,
            hits,
            ButtonId::FocusOfflineName,
            inner_x,
            cy,
            inner_w,
            field_h,
            if self.offline_name.is_empty() { tr("Player Name") } else { "" },
            &self.offline_name,
            false,
            true,
        );
        cy += field_h + gap2;

        draw_button(
            ui,
            hits,
            ButtonId::ConfirmOffline,
            inner_x,
            cy,
            inner_w,
            btn_h,
            Tone::Primary,
            tr("Continue"),
        );
        if card_h < needed_h {
            clip_auth_form(
                ui,
                hits,
                first_vertex,
                first_hit,
                card_x,
                cy_top,
                card_w,
                card_h,
            );
            if let Some(p) = ui.paint() {
                draw_scrollbar(
                    p,
                    card_x + card_w - 8.0,
                    cy_top + 4.0,
                    card_h - 8.0,
                    card_h.round() as usize,
                    needed_h.round() as usize,
                    offset.round() as usize,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_ely_entry(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        col_danger: u32,
    ) {
        let card_w = w.min(540.0);
        let card_x = x + ((w - card_w) * 0.5).round();
        let compact = avail_h < 250.0;
        let pad_y = if compact { 0.0 } else { 12.0 };
        let hdr_h = if compact { 24.0 } else { 38.0 };
        let gap = if compact { 6.0 } else { 12.0 };
        let field_h = if compact { 42.0 } else { 48.0 };
        let btn_h = if compact { 42.0 } else { 50.0 };
        let inner_x = card_x;
        let inner_w = card_w;

        let needed_h: f32 = pad_y * 2.0 + hdr_h + gap + (field_h + gap) * 2.0 + btn_h;
        let card_h = needed_h.min(avail_h);
        let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
        let first_vertex = motion::mark(ui);
        let first_hit = hits.len();
        let field_top = pad_y
            + hdr_h
            + gap
            + if self.ely_field == ElyField::Username {
                0.0
            } else {
                field_h + gap
            };
        let offset = self.auth_form_offset(AuthForm::Ely, needed_h, card_h, field_top, field_h);

        let mut cy = cy_top + pad_y - offset;
        if let Some(p) = ui.paint() {
            let ely_title = tr("Sign in with Ely.by");
            let title_sz = if compact { 17.0 } else { 26.0 };
            let (heading, ink, size) = match &self.ely_error {
                Some(err) => (err.as_str(), col_danger, ui_theme::small()),
                None => (ely_title, palette::text(), title_sz),
            };
            let fit = truncate_to_fit(p, Face::SemiBold, size, heading, inner_w);
            p.text_line(Face::SemiBold, size, hdr_h, inner_x, cy, ink, &fit);
        }
        cy += hdr_h + gap;

        draw_input_box(
            ui,
            hits,
            ButtonId::FocusElyUsername,
            inner_x,
            cy,
            inner_w,
            field_h,
            if self.ely_username.is_empty() { tr("Username / Email") } else { "" },
            &self.ely_username,
            false,
            self.ely_field == ElyField::Username,
        );
        cy += field_h + gap;

        let half_w = (inner_w - 10.0) * 0.5;
        let otp_label = if half_w < 200.0 {
            tr("2FA (Opt)")
        } else {
            tr("2FA Code (Optional)")
        };
        draw_input_box(
            ui,
            hits,
            ButtonId::FocusElyPassword,
            inner_x,
            cy,
            half_w,
            field_h,
            if self.ely_password.is_empty() { tr("Password") } else { "" },
            &self.ely_password,
            true,
            self.ely_field == ElyField::Password,
        );
        draw_input_box(
            ui,
            hits,
            ButtonId::FocusElyOtp,
            inner_x + half_w + 10.0,
            cy,
            half_w,
            field_h,
            if self.ely_otp.is_empty() { otp_label } else { "" },
            &self.ely_otp,
            false,
            self.ely_field == ElyField::Otp,
        );
        cy += field_h + gap;

        draw_button(
            ui,
            hits,
            ButtonId::ConfirmEly,
            inner_x,
            cy,
            inner_w,
            btn_h,
            Tone::Primary,
            tr("Sign In"),
        );
        if card_h < needed_h {
            clip_auth_form(
                ui,
                hits,
                first_vertex,
                first_hit,
                card_x,
                cy_top,
                card_w,
                card_h,
            );
            if let Some(p) = ui.paint() {
                draw_scrollbar(
                    p,
                    card_x + card_w - 8.0,
                    cy_top + 4.0,
                    card_h - 8.0,
                    card_h.round() as usize,
                    needed_h.round() as usize,
                    offset.round() as usize,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_signin_progress(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        sign_in: &SignIn,
    ) {
        let compact_v = avail_h < 320.0;
        // Until Mojang approves the app, Microsoft sign-in can't work: the offline account is
        // the way in.
        let not_approved = matches!(sign_in, SignIn::Failed(e) if e == NOT_APPROVED);
        let (title, body) = match sign_in {
            SignIn::Failed(_) if not_approved => (
                tr("Microsoft sign-in isn't available yet"),
                tr(
                    "Mojang hasn't approved Meridian's sign-in yet. Play with an offline account until then.",
                ),
            ),
            SignIn::Failed(err) => (tr("Sign-in failed"), err.as_str()),
            _ => ("", ""),
        };

        match sign_in {
            SignIn::Starting => {
                let card_w = w.min(440.0);
                let card_x = x + ((w - card_w) * 0.5).round();
                let inner_x = card_x;
                let inner_w = card_w;
                let dots_h = 16.0_f32;
                let gap1 = if compact_v { 8.0 } else { 10.0 };
                let title_h = 28.0;
                let sub_h = 20.0;

                let card_h =
                    (dots_h + gap1 + title_h + sub_h).min(avail_h);
                let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();

                let mut cy = cy_top;
                if let Some(p) = ui.paint() {
                    let phase = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs_f64().rem_euclid(10.0) as f32 * std::f32::consts::PI;
                    let cx = card_x + card_w * 0.5;
                    let dot_r = 4.0;
                    for i in 0..3 {
                        let pulse = ((phase - i as f32 * 0.75).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
                        let dx = cx + (i as f32 - 1.0) * 16.0;
                        let dy = cy + dots_h * 0.5;
                        p.rounded(
                            dx - dot_r,
                            dy - dot_r,
                            dot_r * 2.0,
                            dot_r * 2.0,
                            dot_r,
                            color::with_alpha(palette::accent_star(), 0.28 + 0.72 * pulse),
                        );
                    }
                }
                cy += dots_h + gap1;

                if let Some(p) = ui.paint() {
                    let t_sz = if compact_v { 20.0 } else { 23.0 };
                    let heading = tr("Connecting...");
                    let fit_h = truncate_to_fit(p, Face::SemiBold, t_sz, heading, inner_w);
                    let tw = p.measure(Face::SemiBold, t_sz, &fit_h);
                    p.text_line(
                        Face::SemiBold,
                        t_sz,
                        title_h,
                        inner_x + ((inner_w - tw) * 0.5).max(0.0).round(),
                        cy,
                        palette::text(),
                        &fit_h,
                    );
                    cy += title_h;

                    let sub = tr("Contacting Microsoft sign-in...");
                    let fit_s = truncate_to_fit(p, Face::Regular, ui_theme::small(), sub, inner_w);
                    let sw = p.measure(Face::Regular, ui_theme::small(), &fit_s);
                    p.text_line(
                        Face::Regular,
                        ui_theme::small(),
                        sub_h,
                        inner_x + ((inner_w - sw) * 0.5).max(0.0).round(),
                        cy,
                        palette::muted(),
                        &fit_s,
                    );
                }
            }
            SignIn::Code { url, code } => {
                let card_w = w.min(500.0);
                let card_x = x + ((w - card_w) * 0.5).round();
                let inner_x = card_x;
                let inner_w = card_w;
                let eyebrow_h = 16.0_f32;
                let title_h = if compact_v { 24.0 } else { 28.0 };
                let gap1 = if compact_v { 8.0 } else { 12.0 };
                let box_h = if compact_v { 50.0 } else { 58.0 };
                let gap2 = if compact_v { 8.0 } else { 12.0 };
                let url_h = if compact_v { 20.0 } else { 24.0 };
                let gap3 = if compact_v { 10.0 } else { 14.0 };
                let btn_h: f32 = if compact_v { 44.0 } else { 50.0 };
                let card_h =
                    (eyebrow_h + title_h + gap1 + box_h + gap2 + url_h + gap3 + btn_h)
                        .min(avail_h);
                let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();

                let mut cy = cy_top;
                if let Some(p) = ui.paint() {
                    let eyebrow = tr("MICROSOFT SIGN-IN");
                    let ew = p.measure(Face::Medium, 11.0, eyebrow);
                    p.text_line(
                        Face::Medium,
                        11.0,
                        eyebrow_h,
                        inner_x + ((inner_w - ew) * 0.5).max(0.0).round(),
                        cy,
                        palette::accent_star(),
                        eyebrow,
                    );
                    cy += eyebrow_h;

                    let t_sz = if compact_v { 18.5 } else { 21.5 };
                    let heading = tr("Enter this code in your browser");
                    let fit_h = truncate_to_fit(p, Face::SemiBold, t_sz, heading, inner_w);
                    let tw = p.measure(Face::SemiBold, t_sz, &fit_h);
                    p.text_line(
                        Face::SemiBold,
                        t_sz,
                        title_h,
                        inner_x + ((inner_w - tw) * 0.5).max(0.0).round(),
                        cy,
                        palette::text(),
                        &fit_h,
                    );
                } else {
                    cy += eyebrow_h;
                }
                cy += title_h + gap1;

                let copy_w = 82.0_f32.min(inner_w * 0.30);
                let copy_h = 44.0_f32;
                let copy_x = inner_x + inner_w - copy_w - 7.0;
                let copy_y = cy + ((box_h - copy_h) * 0.5).round();
                if let Some(p) = ui.paint() {
                    p.rounded(inner_x, cy, inner_w, box_h, 10.0, palette::bg_outer());
                    p.border(
                        inner_x,
                        cy,
                        inner_w,
                        box_h,
                        10.0,
                        color::with_alpha(palette::accent_star(), 0.55),
                    );
                    let formatted = if code.len() == 8 && code.is_ascii() {
                        format!("{} {}", &code[..4], &code[4..])
                    } else {
                        code.to_owned()
                    };
                    let code_room = (copy_x - 8.0 - inner_x).max(40.0);
                    let c_sz = p.fit(
                        Face::Mono,
                        if compact_v { 24.0 } else { 28.0 },
                        &formatted,
                        code_room - 12.0,
                    );
                    let cw = p.measure(Face::Mono, c_sz, &formatted);
                    p.text_line(
                        Face::Mono,
                        c_sz,
                        box_h,
                        inner_x + ((code_room - cw) * 0.5).max(8.0).round(),
                        cy,
                        palette::text(),
                        &formatted,
                    );
                }
                draw_button(
                    ui,
                    hits,
                    ButtonId::CopySignInCode,
                    copy_x,
                    copy_y,
                    copy_w,
                    copy_h,
                    if self.code_copied {
                        Tone::Banner
                    } else {
                        Tone::Secondary
                    },
                    if self.code_copied {
                        tr("Copied")
                    } else {
                        tr("Copy")
                    },
                );
                cy += box_h + gap2;

                if let Some(p) = ui.paint() {
                    let msg = self.auth_code_hint.as_deref().or(self.status_note.as_deref()).unwrap_or(url.as_str());
                    let fit = truncate_to_fit(p, Face::Regular, ui_theme::small(), msg, inner_w);
                    let mw = p.measure(Face::Regular, ui_theme::small(), &fit);
                    p.text_line(
                        Face::Regular,
                        ui_theme::small(),
                        url_h,
                        inner_x + ((inner_w - mw) * 0.5).max(0.0).round(),
                        cy,
                        if self.code_copied {
                            palette::accent_star()
                        } else {
                            palette::muted()
                        },
                        &fit,
                    );
                }
                cy += url_h + gap3;

                let eff_btn_h = btn_h.min((cy_top + card_h - cy).max(34.0));
                draw_button(
                    ui,
                    hits,
                    ButtonId::OpenBrowserUrl,
                    inner_x,
                    cy,
                    inner_w,
                    eff_btn_h,
                    Tone::Primary,
                    tr("Open microsoft.com/link"),
                );
            }
            SignIn::Failed(_) => {
                let card_w = w.min(500.0);
                let card_x = x + ((w - card_w) * 0.5).round();
                let inner_x = card_x;
                let inner_w = card_w;
                let lines: Vec<String> =
                    wrap_lines(ui.ro(), Face::Regular, ui_theme::sizes().ui, body, inner_w)
                        .into_iter()
                        .take(3)
                        .collect();
                let btn_h: f32 = if compact_v { 44.0 } else { 50.0 };
                let content_h = 32.0 + 6.0 + lines.len() as f32 * 20.0 + 18.0 + btn_h;
                let card_h = content_h.min(avail_h);
                let cy_top = y + ((avail_h - card_h) * 0.5).max(0.0).round();
                let cy = cy_top;

                if let Some(p) = ui.paint() {
                    let t_sz = if compact_v { 19.5 } else { 21.5 };
                    let fit_t = truncate_to_fit(p, Face::SemiBold, t_sz, title, inner_w);
                    p.text_line(
                        Face::SemiBold,
                        t_sz,
                        30.0,
                        inner_x,
                        cy,
                        palette::text(),
                        &fit_t,
                    );
                    for (i, line) in lines.iter().enumerate() {
                        p.text_line(
                            Face::Regular,
                            ui_theme::sizes().ui,
                            20.0,
                            inner_x,
                            cy + 36.0 + i as f32 * 20.0,
                            palette::body(),
                            line,
                        );
                    }
                }
                let btn_y = cy + 36.0 + lines.len() as f32 * 20.0 + 18.0;
                let eff_btn_h = btn_h.min((cy_top + card_h - btn_y).max(34.0));
                let (go, go_label) = if not_approved {
                    (ButtonId::OpenOfflineEntry, tr("Use Offline Account"))
                } else {
                    (ButtonId::RetrySignIn, tr("Try Again"))
                };
                draw_button(
                    ui,
                    hits,
                    go,
                    inner_x,
                    btn_y,
                    inner_w,
                    eff_btn_h,
                    Tone::Primary,
                    go_label,
                );
            }
            SignIn::Idle | SignIn::Done(_) => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_account_switcher(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
        accounts: &[Account],
        active: Option<usize>,
        col_success: u32,
    ) {
        let compact_v = avail_h < 300.0;
        self.account_list_top.set(None);
        self.account_pages.set(1);

        let inner_x = x;
        let inner_w = w;
        let mut cy = y + if compact_v { 10.0 } else { 18.0 };
        let hdr_h = if self.desktop { 40.0 } else { 44.0 };

        let title_x = if self.desktop {
            draw_button(
                ui,
                hits,
                ButtonId::SettingsBack,
                inner_x,
                cy,
                84.0,
                hdr_h,
                Tone::Secondary,
                tr("Back"),
            );
            inner_x + 96.0
        } else {
            inner_x
        };
        if let Some(p) = ui.paint() {
            let max_title_w =
                (inner_w - 156.0 - 12.0 - if self.desktop { 96.0 } else { 0.0 }).max(40.0);
            let title_sz = if compact_v { 19.0 } else { 22.0 };
            let fit_title =
                truncate_to_fit(p, Face::SemiBold, title_sz, tr("Accounts"), max_title_w);
            p.text_line(
                Face::SemiBold,
                title_sz,
                hdr_h,
                title_x,
                cy,
                palette::text(),
                &fit_title,
            );
            p.rounded(
                x + 1.0,
                cy + hdr_h + if compact_v { 4.0 } else { 8.0 },
                w - 2.0,
                1.0,
                0.0,
                palette::border_subtle(),
            );
        }
        if !self.android_account_ui() || accounts.len() < super::phone_account::MAX_ACCOUNTS {
            draw_button(
                ui,
                hits,
                ButtonId::AddAccount,
                inner_x + inner_w - 156.0,
                cy,
                156.0,
                hdr_h,
                Tone::Primary,
                tr("+ Add account"),
            );
        }
        cy += hdr_h + if compact_v { 10.0 } else { 20.0 };

        let item_h = if compact_v { 54.0 } else { 66.0 };
        let gap = 8.0;
        let bottom = y + avail_h;
        self.account_list_top.set(Some(cy));
        if bottom - 8.0 - cy < item_h {
            return;
        }
        let (per_page, total_pages, rows_limit) =
            super::mods::pages(accounts.len(), cy, bottom, item_h + gap);
        self.account_pages.set(total_pages);
        let page = self.account_page.min(total_pages - 1);
        let shown = self.dots_at(2, page);
        let start = page * per_page;
        let end = (start + per_page).min(accounts.len());

        for (idx, acct) in accounts.iter().enumerate().skip(start).take(end - start) {
            if cy + item_h > rows_limit + 0.5 {
                break;
            }
            let is_active = active == Some(idx);
            let (rem_w, use_w) = if inner_w < 332.0 {
                (68.0, 48.0)
            } else if inner_w < 440.0 {
                (80.0, 64.0)
            } else {
                (96.0, 92.0)
            };
            let action_x = inner_x + inner_w - 18.0 - rem_w - use_w;
            if let Some(p) = ui.paint() {
                p.rounded(
                    inner_x,
                    cy,
                    inner_w,
                    item_h,
                    10.0,
                    if is_active {
                        color::with_alpha(palette::accent(), 0.16)
                    } else {
                        palette::surface()
                    },
                );
                p.border(
                    inner_x,
                    cy,
                    inner_w,
                    item_h,
                    10.0,
                    if is_active {
                        palette::accent_star()
                    } else {
                        palette::border()
                    },
                );
                let head_sz = (item_h - 16.0).clamp(32.0, 44.0);
                let head_y = cy + ((item_h - head_sz) * 0.5).round();
                let head = self.backend.player_head(acct);
                let short = account_short(acct);
                draw_player_head(p, inner_x + 12.0, head_y, head_sz, head.as_ref(), short);
                let tx = inner_x + head_sz + 24.0;
                let room = (action_x - tx - 8.0).max(0.0);
                let short = truncate_to_fit(p, Face::SemiBold, 17.0, short, room);
                let provider = truncate_to_fit(
                    p,
                    Face::Regular,
                    ui_theme::small(),
                    account_provider_tag(acct),
                    room,
                );
                p.text_line(
                    Face::SemiBold,
                    17.0,
                    22.0,
                    tx,
                    cy + if compact_v { 8.0 } else { 12.0 },
                    palette::text(),
                    &short,
                );
                p.text_line(
                    Face::Regular,
                    ui_theme::small(),
                    18.0,
                    tx,
                    cy + if compact_v { 28.0 } else { 36.0 },
                    palette::muted(),
                    &provider,
                );
            }

            let act_h = if self.desktop { 40.0 } else { 44.0 };
            let ay = cy + ((item_h - act_h) * 0.5).round();
            draw_button(
                ui,
                hits,
                ButtonId::RemoveAccount(idx),
                inner_x + inner_w - 10.0 - rem_w,
                ay,
                rem_w,
                act_h,
                Tone::Danger,
                tr("Sign out"),
            );
            if is_active {
                if let Some(p) = ui.paint() {
                    let active_label = truncate_to_fit(
                        p,
                        Face::Medium,
                        ui_theme::small(),
                        tr("Active"),
                        use_w - 4.0,
                    );
                    let aw = p.measure(Face::Medium, ui_theme::small(), &active_label);
                    p.text_line(
                        Face::Medium,
                        ui_theme::small(),
                        act_h,
                        inner_x + inner_w - 22.0 - rem_w - aw,
                        ay,
                        col_success,
                        &active_label,
                    );
                }
            } else {
                draw_button(
                    ui,
                    hits,
                    ButtonId::SwitchAccount(idx),
                    action_x,
                    ay,
                    use_w,
                    act_h,
                    Tone::Secondary,
                    tr("Use"),
                );
            }
            cy += item_h + gap;
        }

        super::mods::draw_page_dots(
            ui,
            hits,
            self.desktop.then_some(ButtonId::AccountsPrev),
            ButtonId::AccountsNext,
            inner_x,
            rows_limit,
            bottom,
            inner_w,
            page,
            shown,
            total_pages,
        );
    }
}

impl MobileLauncher {
    pub(super) fn android_account_ui(&self) -> bool {
        #[cfg(test)]
        let enabled = self.test_android_account_drawer;
        #[cfg(not(test))]
        let enabled = cfg!(target_os = "android");
        enabled && !self.desktop
    }

    pub(super) fn phone_account_portrait(&self, width: f32, height: f32) -> bool {
        self.android_account_ui() && height > width
    }

    pub(super) fn phone_accounts_block_input(&self) -> bool {
        self.phone_accounts.frame(std::time::Instant::now(), self.motion.on.get()).is_some()
    }

    fn in_phone_account_panel(&self, at: (f32, f32)) -> bool {
        self.phone_accounts_bounds.get().is_some_and(|(g, h)| g.contains(at, h))
    }

    pub(super) fn phone_account_utilities_at(&self, at: (f32, f32)) -> bool {
        self.in_phone_account_panel(at) && self.phone_accounts.in_utilities(at.1)
    }

    pub(super) fn phone_account_list_at(&self, at: (f32, f32)) -> bool {
        self.in_phone_account_panel(at) && self.phone_accounts.in_shelf(at.1)
    }

    pub(super) fn click_phone_accounts(
        &mut self,
        id: Option<ButtonId>,
        at: (f32, f32),
    ) -> Option<super::Action> {
        if !self.phone_accounts.is_open() { return None; }
        match id {
            Some(ButtonId::TogglePhoneAccountShelf) => self.phone_accounts.toggle_shelf(),
            Some(ButtonId::OpenMeridianDiscord) => {
                // Fixed community link supplied for this launcher, never a lookup on open/draw.
                return Some(meridian_discord_action());
            }
            Some(ButtonId::PhoneUpdates(phone_updates::Command::Open)) => {
                self.phone_accounts.clear();
                self.phone_updates.open();
            }
            Some(id @ (ButtonId::OpenHealthModal | ButtonId::OpenLog | ButtonId::OpenSettings)) => {
                self.phone_accounts.clear();
                return self.navigate(id);
            }
            Some(id @ (ButtonId::AddAccount | ButtonId::SwitchAccount(_))) if self.phone_accounts.expanded => {
                let accounts = self.backend.accounts();
                let active = self.backend.active_account();
                if accounts.is_empty() || !self.phone_accounts.matches(active, &accounts) {
                    return None; // Wait for a fresh paint if the shelf changed since the tap.
                }
                if let ButtonId::SwitchAccount(index) = id {
                    if index < accounts.len() && Some(index) != active {
                        return self.handle_button(id);
                    }
                } else if accounts.len() < super::phone_account::MAX_ACCOUNTS {
                    let origin = self.route;
                    let action = self.handle_button(id);
                    if self.adding_account {
                        self.phone_accounts_add_origin = Some(origin);
                        self.phone_accounts.clear();
                    }
                    return action;
                }
            }
            Some(ButtonId::AccountsNext) if self.phone_accounts.expanded => self.phone_accounts.turn(true),
            None if !self.in_phone_account_panel(at) => {
                self.phone_accounts.close(std::time::Instant::now(), self.motion.on.get());
            }
            _ => {}
        }
        None
    }

    const ADD_ACCOUNT_ROW: f32 = 50.0;

    fn draw_phone_account_shelf(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        page: &super::Page<'_>,
        (x, y, w): (f32, f32, f32),
        compact_add: bool,
    ) {
        use super::phone_account::{MAX_ACCOUNTS, SHELF};
        // Keep the backend indices before filtering. No sorting by display name: two
        // providers can legitimately have the same name, and the active slot can be anywhere.
        let add = page.accounts.len() < MAX_ACCOUNTS;
        let active = page.active.filter(|&i| i < page.accounts.len());
        let slots = page.accounts.len() - usize::from(active.is_some()) + usize::from(add);
        let (first, capacity, more) = self.phone_accounts.layout_shelf(y, w, slots);
        if compact_add {
            // No alternate avatar to sit beside yet. Keep the entire row tappable
            // and align its smaller plus and full-size label with the menu below.
            let h = Self::ADD_ACCOUNT_ROW;
            if let Some(p) = ui.paint() {
                let (cx, cy) = (x + 21.0, y + h * 0.5);
                p.rounded(x, y - 1.0, w, 1.0, 0.0, color::hex(0x404040, 255));
                p.rounded(cx - 13.0, cy - 13.0, 26.0, 26.0, 13.0, color::hex(0x404040, 255));
                super::widgets::tabler(p, cx, cy, 16.0, &["M4 12 H20 M12 4 V20"], palette::value());
                let label = tr("+ Add account").trim_start_matches('+').trim_start();
                let label = truncate_to_fit(p, Face::Regular, 16.5, label, w - 58.0);
                p.text_line(Face::Regular, 16.5, h, x + 48.0, y, palette::text(), &label);
            }
            hits.push(HitRect { id: ButtonId::AddAccount, x, y, w, h });
            return;
        }
        let accounts = page.accounts.iter().enumerate()
            .filter(|(i, _)| Some(*i) != active)
            .map(|(i, _)| ButtonId::SwitchAccount(i))
            .chain(add.then_some(ButtonId::AddAccount))
            .skip(first).take(capacity).enumerate()
            .chain(more.then_some((capacity, ButtonId::AccountsNext)));
        // Left-pack a sparse row; on narrow phones give the final Add label extra room.
        let columns = capacity + usize::from(more);
        let slot_w = (w / columns as f32).min(80.0);
        let add_w = if add && !more {
            (w - 44.0 * (columns - 1) as f32).min(80.0)
        } else { slot_w };
        let other_w = if add && !more && columns > 1 {
            ((w - add_w) / (columns - 1) as f32).floor().min(slot_w)
        } else { slot_w.floor() };
        for (slot, id) in accounts {
            let left = x + slot as f32 * other_w;
            let width = if id == ButtonId::AddAccount { add_w } else { other_w };
            let cx = left + width * 0.5;
            if let Some(p) = ui.paint() {
                const RADIUS: f32 = 17.0;
                const DIAMETER: f32 = RADIUS * 2.0;
                let cy = y + 26.0;
                let (circle_x, circle_y) = (cx - RADIUS, cy - RADIUS);
                let label = if let ButtonId::SwitchAccount(index) = id {
                    let account = &page.accounts[index];
                    let name = account_short(account);
                    let head = self.backend.cached_player_head(account);
                    super::widgets::draw_avatar(p, circle_x, circle_y, DIAMETER, head.as_ref(), name);
                    name
                } else {
                    p.rounded(circle_x, circle_y, DIAMETER, DIAMETER, RADIUS, color::hex(0x404040, 255));
                    let add = id == ButtonId::AddAccount;
                    let glyph = if add { "M4 12 H20 M12 4 V20" } else { "M9 5 L16 12 L9 19" };
                    super::widgets::tabler(p, cx, cy, 20.0, &[glyph], palette::value());
                    if add { tr("+ Add account").trim_start_matches('+').trim_start() } else { tr("Next") }
                };
                let label = truncate_to_fit(p, Face::Regular, 11.5, label, width - 6.0);
                let tw = p.measure(Face::Regular, 11.5, &label);
                p.text_line(Face::Regular, 11.5, 16.0, cx - tw * 0.5, y + 48.0, palette::text(), &label);
            }
            hits.push(HitRect { id, x: left, y, w: width, h: SHELF });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_phone_accounts(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        page: &super::Page<'_>,
        page_start: usize,
        safe: super::SafeInsets,
        openness: f32,
    ) {
        use super::phone_account::{Geometry, IDENTITY, SHELF};
        let (width, height) = (ui.ro().w, ui.ro().h);
        let g = Geometry::new((width, height), (safe.left, safe.top, safe.right, safe.bottom), openness);
        self.phone_accounts_bounds.set(Some((g, height)));
        if let Some(p) = ui.paint() {
            // Snap to the same physical edge as the drawer fill. The viewport clips the
            // right edge; no per-widget clipping, text reflow or change to earlier host layers.
            let dx = (g.revealed() * p.density).round() / p.batch.scale;
            for v in &mut p.batch.vertices[page_start..] {
                v.pos[0] += dx;
            }
            p.rounded(0.0, 0.0, width, height, 0.0, color::hex(0x000000, (164.0 * openness).round() as u8));
            p.rounded(g.x, 0.0, g.w, height, 0.0, color::hex(0x202020, 255));
        }
        // With room, the card stands low; the rows below it stay where they are.
        let lead = if g.content_h >= 420.0 { 4.0 } else { 0.0 };
        let (x, y, w, h) = (g.content_x, g.content_y + lead, g.content_w, g.content_h - lead);
        const RADIUS: f32 = 8.0;
        if w < 100.0 || h < IDENTITY { return; }
        let compact_add = page.active == Some(0) && page.accounts.len() == 1;
        let shelf_h = if compact_add { Self::ADD_ACCOUNT_ROW } else { SHELF };
        let can_expand = h >= IDENTITY + shelf_h;
        let expanded = can_expand && self.phone_accounts.expanded;
        let card_h = IDENTITY + if expanded { shelf_h } else { 0.0 };
        let painting = matches!(&*ui, Canvas::Draw(_));
        self.phone_accounts.present(page.active, page.accounts, painting);
        // An account update can shift the menu under a fingertip. Never dispatch
        // an unpainted utility row in place of a previously visible account tile.
        let menu_ready = painting || self.phone_accounts.matches(page.active, page.accounts);
        if let Some(p) = ui.paint() {
            let name = page.account.as_ref().map_or(tr("Account"), account_short);
            let sub = page.account.as_ref().map_or(tr("Not signed in"), account_provider_tag);
            let head = page.account.as_ref().and_then(|a| self.backend.cached_player_head(a));
            p.rounded(x, y, w, card_h, RADIUS, color::hex(0x292929, 255));
            super::widgets::draw_avatar(p, x + 8.0, y + 8.0, 48.0, head.as_ref(), name);
            let room = (w - 68.0 - if can_expand { 44.0 } else { 10.0 }).max(0.0);
            if room >= 20.0 {
                let name = truncate_to_fit(p, Face::SemiBold, 21.0, name, room);
                let sub = truncate_to_fit(p, Face::Regular, 13.0, sub, room);
                p.text_line(Face::SemiBold, 21.0, 28.0, x + 68.0, y + 7.0, palette::text(), &name);
                p.text_line(Face::Regular, 13.0, 20.0, x + 68.0, y + 36.0, palette::value(), &sub);
            }
            if can_expand {
                let arrow = if expanded { "M5 15 L12 8 L19 15" } else { "M5 9 L12 16 L19 9" };
                super::widgets::tabler(p, x + w - 23.0, y + IDENTITY * 0.5, 23.0, &[arrow], palette::text());
            }
        }
        if can_expand {
            hits.push(HitRect { id: ButtonId::TogglePhoneAccountShelf, x, y, w, h: IDENTITY });
        }
        if expanded {
            self.draw_phone_account_shelf(ui, hits, page, (x, y + IDENTITY, w), compact_add);
        }
        // The grouped card stays put. In short windows only its utility rows scroll.
        let utility_gap = match (expanded, compact_add) {
            (true, true) => 0.0,
            (true, false) => 4.0 - lead,
            (false, _) => 8.0 - lead,
        };
        let list_top = y + card_h + utility_gap;
        let bottom = y + h;
        let rows = [
            (ButtonId::OpenMeridianDiscord, "Meridian"),
            (ButtonId::OpenHealthModal, tr("Runtime Health")),
            (ButtonId::OpenLog, tr("Game Logs")),
            (ButtonId::PhoneUpdates(phone_updates::Command::Open), tr("Your Updates")),
            (ButtonId::OpenSettings, tr("Settings")),
        ];
        let row_h = ((bottom - list_top) / rows.len() as f32).floor().clamp(44.0, 48.0);
        let offset = self.phone_accounts.layout_utilities(list_top, bottom, row_h * rows.len() as f32);
        for (i, (id, label)) in rows.into_iter().enumerate() {
            let row_y = list_top + i as f32 * row_h - offset;
            let clip_top = list_top;
            let row_end = row_y + row_h;
            if row_end <= clip_top || row_y >= bottom {
                continue;
            }
            let full = row_y >= clip_top && row_end <= bottom;
            let hit = HitRect { id, x, y: row_y, w, h: row_h };
            if let Some(p) = ui.paint() {
                let start = p.batch.vertices.len();
                let (cx, cy) = (x + 20.0, row_y + row_h * 0.5);
                if full && hit.contains(p.cursor) {
                    p.rounded(x, row_y, w, row_h, RADIUS, color::hex(0x333333, 255));
                }
                if id == ButtonId::OpenMeridianDiscord {
                    draw_meridian_discord(p, cx, cy, 24.0, palette::text());
                } else if id == ButtonId::PhoneUpdates(phone_updates::Command::Open) {
                    if !super::contour_icons::draw(p, super::contour_icons::Icon::Updates, cx, cy, 27.0, palette::text()) {
                        super::desktop::icon(p, ButtonId::OpenUpdates, cx, cy, 27.0, palette::text());
                    }
                    self.draw_phone_updates_unread(p, x + w - 16.0, cy);
                } else if cfg!(target_os = "android") && id == ButtonId::OpenSettings {
                    super::widgets::draw_phone_drawer_gear(p, cx, cy, palette::text());
                } else if cfg!(target_os = "android") && id == ButtonId::OpenLog {
                    super::widgets::draw_phone_terminal(p, cx, cy, 30.0, palette::text());
                } else if id == ButtonId::OpenHealthModal {
                    if !super::contour_icons::draw(p, super::contour_icons::Icon::Health, cx, cy, 27.0, palette::text()) {
                        super::desktop::icon(p, id, cx, cy, 27.0, palette::text());
                    }
                } else {
                    super::desktop::icon(p, id, cx, cy, 27.0, palette::text());
                }
                let spare = if id == ButtonId::PhoneUpdates(phone_updates::Command::Open) { 26.0 } else { 10.0 };
                let label = truncate_to_fit(p, Face::Regular, 16.5, label, w - 45.0 - spare);
                p.text_line(Face::Regular, 16.5, row_h, x + 45.0, row_y, palette::text(), &label);
                if !full {
                    let scale = p.density / p.batch.scale;
                    p.batch.clip_since(start, x * scale, clip_top * scale, (x + w) * scale, bottom * scale);
                }
            }
            if full && menu_ready { hits.push(hit); }
        }
        // Do not make controls actionable while the incoming slide still clips their touch region.
        hits.retain(|hit| hit.x >= safe.left && hit.x + hit.w <= width - safe.right
            && hit.y >= safe.top && hit.y + hit.h <= height - safe.bottom);
    }
}
