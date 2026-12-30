use super::{
    Action, ButtonId, MobileLauncher, ProfileCardShareDestination,
    profile_poster::{self as poster, Session, Style},
    widgets::{Canvas, HitRect, palette, truncate_to_fit},
};
use crate::launcher_backend::{ProfileMod, i18n::tr};
use crate::ui_theme::{Face, color};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Style(Style),
    CopyImage,
    CopyLink,
    Facebook,
    Discord,
    Messenger,
    More,
    Close,
}

// Only non-registry, non-bundled files used by this profile. Pack/shader filenames
// don't distinguish catalogue downloads from imports; don't infer their origin.
pub(super) fn unshared_local_mod(m: &ProfileMod) -> bool {
    m.enabled && m.local && !m.builtin
}

fn links_enabled() -> bool {
    !cfg!(feature = "offline-qa") && crate::launcher_backend::profile_recipe::android_links_enabled()
}

/// A shared link shows the profile's cover, which is uploaded for it.
fn covers_uploaded() -> bool {
    cfg!(target_os = "android") && links_enabled() && !cfg!(any(test, feature = "offline-qa"))
        && option_env!("MERIDIAN_COVER_UPLOAD_ENABLED") == Some("1")
}

fn share_ticket(session: &Session) -> i64 {
    use std::sync::atomic::{AtomicI64, Ordering};
    static NEXT: AtomicI64 = AtomicI64::new(1);
    let ticket = NEXT.fetch_add(1, Ordering::Relaxed);
    session.pending.set(Some(ticket));
    ticket
}

pub(super) const IMPORTED_WARNING_RGB: u32 = 0xe7bd83;

impl MobileLauncher {
    fn active_share_session(&self) -> Option<&Session> {
        if self.install_modal_open {
            return self.first_download.as_ref()
                .filter(|job| job.sheet == super::phone_first_download::Sheet::Share)
                .map(|job| &job.share);
        }
        match &self.library.menu {
            Some(super::DesktopMenu::PhoneDetail(sheet)) if sheet.notice => Some(&sheet.poster),
            _ => None,
        }
    }

    pub fn pending_share_ticket(&self) -> Option<i64> {
        self.active_share_session()?.pending.get()
    }

    /// Update only the preview which initiated the request. Closing and reopening
    /// a sheet must not reuse an older PNG, result, or retry.
    pub fn finish_card_share(&self, ticket: i64, result: i32) {
        let Some(session) = self.active_share_session() else { return; };
        if session.pending.get() != Some(ticket) { return; }
        session.pending.set(None);
        session.note.set(match result {
            1 => None, // Android accepted startActivity, not proof of receipt.
            2 => Some("Image copied"),
            3 => Some("Sharing interrupted. Tap again to retry."),
            4 => Some("Could not prepare the share image."),
            5 => Some("Couldn't open the share sheet"),
            6 => Some("Could not copy image"),
            7 => Some("Link copied"),
            8 => Some("Could not copy link"),
            9 => Some("Image saved"),
            10 => Some("Could not save image"),
            11 => None, // Cancelled in Android Files.
            _ => Some("Tap again to retry"),
        });
    }

    fn with_poster<T>(
        &self,
        session: &Session,
        owner: &str,
        name: &str,
        count: usize,
        f: impl FnOnce(&poster::Poster) -> T,
    ) -> T {
        session.with(
            |style| {
                let game = self.backend.profile_game(owner);
                self.with_profile_art(owner, |art, circle| {
                    poster::render(style, name, count, &game, art.width as usize, &art.rgba, circle)
                })
            },
            f,
        )
    }

    fn share_with_cover(&self, owner: &str, action: Action) -> Action {
        #[cfg(target_os = "android")]
        if covers_uploaded()
            && matches!(action, Action::ShareProfileLink { .. } | Action::ShareProfileCard { link: Some(_), .. })
        {
            let (width, height, rgba) = self.with_profile_art(owner, |art, _| {
                (art.width, art.height, art.rgba.clone())
            });
            return Action::ShareProfileCover { prior: Box::new(action), width, height, rgba };
        }
        let _ = owner;
        action
    }

    pub(super) fn share_command(
        &self,
        cmd: Command,
        session: &Session,
        owner: &str,
        name: &str,
        count: usize,
    ) -> Option<Action> {
        if session.pending.get().is_some() { return None; }
        match cmd {
            Command::Style(s) => session.choose(s),
            Command::CopyLink if links_enabled() => {
                let share = self.backend.export_profile_recipe(owner)
                    .and_then(|recipe| Ok((recipe.share_url()?, recipe.caption())));
                match share {
                    Ok((url, caption)) => {
                        let ticket = share_ticket(session);
                        session.note.set(Some("Preparing link."));
                        return Some(self.share_with_cover(owner, Action::ShareProfileLink { ticket, url, caption, destination: 2 }));
                    }
                    Err(_) => session.note.set(Some("Could not prepare a built-in profile link.")),
                }
            }
            Command::CopyLink => {}
            Command::Facebook if !links_enabled() => {}
            Command::CopyImage | Command::Facebook | Command::Discord | Command::Messenger | Command::More
                if cfg!(feature = "offline-qa") => session
                .note
                .set(Some("System sharing is disabled in Offline QA.")),
            Command::CopyImage | Command::Facebook | Command::Discord | Command::Messenger | Command::More => {
                let link = if links_enabled() && matches!(cmd, Command::Facebook | Command::Discord | Command::Messenger | Command::More) {
                    let share = self.backend.export_profile_recipe(owner)
                        .and_then(|recipe| Ok((recipe.share_url()?, recipe.caption())));
                    match share {
                        Ok(link) => Some(link),
                        Err(_) => {
                            session.note.set(Some("Could not prepare a built-in profile link."));
                            return None;
                        }
                    }
                } else { None };
                match self.with_poster(session, owner, name, count, |p| p.png()) {
                    Ok(png) => {
                        let ticket = share_ticket(session);
                        session.note.set(Some("Preparing image…"));
                        return Some(self.share_with_cover(owner, Action::ShareProfileCard {
                            ticket, png, link,
                            destination: match cmd {
                                Command::CopyImage => ProfileCardShareDestination::CopyImage,
                                Command::Discord => ProfileCardShareDestination::Discord,
                                Command::Messenger => ProfileCardShareDestination::Messenger,
                                Command::Facebook => ProfileCardShareDestination::Facebook,
                                _ => ProfileCardShareDestination::More,
                            },
                        }));
                    }
                    Err(_) => session.note.set(Some("Could not prepare the share image.")),
                }
            }
            Command::Close => {}
        }
        None
    }

    /// The preview is the local image that is attached, not the hosted link artwork.
    /// Layout and drawing use identical coordinates for paint/hits.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_share_sheet(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        session: &Session,
        owner: &str,
        name: &str,
        count: usize,
        (ui_w, ui_h, x, y, w, bottom): (f32, f32, f32, f32, f32, f32),
        (shown, scrim, actionable): (f32, f32, bool),
        id: impl Fn(Command) -> ButtonId,
    ) -> f32 {
        let first_hit = hits.len();
        let cx = x + w * 0.5;
        let row = 52_f32.min(w / 4.);
        let margin = 24.;
        // The reference uses a 9:16 poster, about 54% of the phone's width,
        // and keeps a separate full-height footer for the actual actions.
        let available = (bottom - y).max(0.);
        let compact = available < 355. || w < 285.;
        let circle: f32 = if compact { 44. } else { 58. };
        let action_top = if compact { 8. } else { 16. };

        // Told before anything is sent: the player's own picture leaves the phone.
        let note = session.note.get().or_else(|| {
            (covers_uploaded() && self.custom_cover(owner))
                .then_some("Anyone with the link can see your cover photo.")
        });
        let note_h = if note.is_some() { 21. } else { 0. };
        let links = links_enabled();
        let buttons: &[Command] = if links {
            &[Command::CopyLink, Command::Facebook, Command::Messenger, Command::Discord, Command::More]
        } else {
            &[Command::CopyImage, Command::Messenger, Command::Discord, Command::More]
        };
        // When Messenger adds a column, wrap before shrinking the standard circles.
        let lane_min = (circle + 4.).max(48.);
        let cols = buttons.len().min(((w / lane_min) as usize).max(1));
        let lane = (w / cols as f32).min(88.);
        let circle = circle.min((lane - 4.).max(1.));
        let action_row_h = action_top + circle + 33.;
        let action_h = action_row_h * buttons.len().div_ceil(cols) as f32;
        let show_styles = (!links || available >= 387.)
            && available >= margin + 8. + 51. + action_h + note_h;
        let selector_h = if show_styles { 51. } else { 0. };
        let trailing_h = 8. + selector_h + action_h + note_h;
        let poster_h = (available - margin - trailing_h).clamp(0., 390.).min(w * 0.54 * 16. / 9.);
        let top = (bottom - margin - poster_h - trailing_h).max(y);
        let ph_y = top + margin;
        let ph_w = poster_h * 9. / 16.;
        let selector_y = ph_y + poster_h + 8.;
        let footer = selector_y + selector_h;
        let target = |cmd, xx, yy, ww, hh| HitRect {
            id: id(cmd),
            x: xx,
            y: yy,
            w: ww,
            h: hh,
        };
        for (i, s) in Style::ALL.into_iter().enumerate().filter(|_| show_styles) {
            hits.push(target(
                Command::Style(s),
                cx + row * (i as f32 - 2.),
                selector_y,
                row,
                48.,
            ));
        }
        let actions = || buttons.iter().copied().enumerate().map(|(i, cmd)| {
            let first = i / cols * cols;
            let count = (buttons.len() - first).min(cols);
            (cmd, cx + (i % cols) as f32 * lane + (0.5 - count as f32 / 2.) * lane,
                footer + (i / cols) as f32 * action_row_h)
        });
        for (cmd, tx, row_y) in actions() {
            hits.push(target(cmd, tx - lane * 0.5, row_y + 1., lane, action_row_h - 1.));
        }
        if top > y {
            hits.push(target(Command::Close, x, y, w, top - y));
        }
        let slide = (1.0 - shown) * (ui_h - top).max(0.0);
        if !actionable { hits.truncate(first_hit); }
        let Some(p) = ui.paint() else {
            return top + slide;
        };
        let plate = color::hex(0x202020, 255);
        let white = color::hex(0xffffff, 255);
        p.rounded(0., 0., ui_w, ui_h, 0., color::hex(0, (168.0 * scrim).round() as u8));
        let first_vertex = p.batch.vertices.len();
        p.rounded(x, top, w, ui_h - top + 18., 18., plate);
        p.rounded(cx - 19., top + 9., 38., 4., 2., color::hex(0xffffff, 76));
        if poster_h >= 1. || show_styles {
            self.with_poster(session, owner, name, count, |card| {
                if poster_h >= 1. && !p.share_poster(
                        card.id,
                        &card.preview,
                        (poster::PW as u32, poster::PH as u32),
                        (cx - ph_w / 2., ph_y, ph_w, poster_h),
                    ) {
                    let message = tr("Artwork preview unavailable");
                    let font = 13.;
                    let text = truncate_to_fit(p, Face::SemiBold, font, message, ph_w);
                    let tw = p.measure(Face::SemiBold, font, &text);
                    p.text_line(Face::SemiBold, font, poster_h, cx - tw / 2., ph_y,
                        palette::muted(), &text);
                }
                if !show_styles { return; }
                let [r, g, b] = card.tint;
                let rgb = ((r as u32) << 16) | ((g as u32) << 8) | b as u32;
                for (i, s) in Style::ALL.into_iter().enumerate() {
                    let sx = cx + (i as f32 - 1.5) * row;
                    let sy = selector_y + 24.;
                    let outline = if session.style.get() == s {
                        white
                    } else {
                        color::hex(0x616161, 255)
                    };
                    p.rounded(sx - 17., sy - 17., 34., 34., 17., outline);
                    let fill = match s {
                        Style::Solid | Style::Fade => rgb,
                        Style::Scene => 0x404f54,
                        Style::Night => 0x090909,
                    };
                    if s == Style::Fade {
                        p.rounded_vertical_fade(sx - 14.8, sy - 14.8, 29.6, rgb);
                    } else {
                        p.rounded(
                            sx - 14.8, sy - 14.8, 29.6, 29.6, 14.8,
                            color::hex(fill, 255),
                        );
                    }
                    if s == Style::Scene {
                        for (dx, dy, h) in [(-9., 0., 6.), (-3., -5., 11.), (3., -2., 8.)] {
                            p.rounded(sx + dx, sy + dy, 6., h, 0., color::hex(0xaed5a2, 255));
                        }
                    }
                }
            });
        }
        p.rounded(x, footer, w, 1., 0., color::hex(0x363636, 255));
        for (cmd, tx, row_y) in actions() {
            let cy = row_y + action_top + circle * 0.5;
            if cmd != Command::Facebook {
                p.rounded(tx - circle * 0.5, row_y + action_top, circle, circle, circle * 0.5,
                    color::hex(match cmd { Command::Discord => 0x5865f2, Command::Messenger => 0x0866ff, _ => 0x343434 }, 255));
            }
            let label = match cmd {
                Command::CopyLink => {
                    super::widgets::tabler(p, tx, cy, 23., &[
                        "M10 13 L14 9", "M8 16 L6 18 A4 4 0 0 1 0 12 L5 7 A4 4 0 0 1 11 7",
                        "M13 9 L17 5 A4 4 0 0 1 23 11 L18 16 A4 4 0 0 1 12 16",
                    ], white);
                    tr("Copy link")
                }
                Command::Facebook => {
                    p.facebook_share_badge(tx - circle * 0.5, row_y + action_top, circle);
                    "Facebook"
                }
                Command::CopyImage => {
                    super::widgets::tabler(p, tx, cy, 23., &[
                        "M9 8 H20 V21 H9 Z", "M16 5 V3 H4 V17 H6",
                    ], white);
                    tr("Copy image")
                }
                Command::Messenger => {
                    use super::contour_icons::{Icon, draw};
                    if !draw(p, Icon::Messenger, tx, cy, circle * 0.56, white) {
                        super::widgets::tabler(p, tx, cy, 25., &[
                            "M4 17 Q2 14 2 11 Q2 3 12 3 Q22 3 22 11 Q22 19 12 19 Q9 19 7 18 L4 21 Z",
                            "M5 14 L10 9 L13 12 L19 8 L14 14 L11 11 Z",
                        ], white);
                    }
                    "Messenger"
                }
                Command::Discord => {
                    super::auth::draw_meridian_discord(p, tx, cy, circle * 0.56, white);
                    "Discord"
                }
                _ => {
                    for dx in [-6., 0., 6.] {
                        p.rounded(tx + dx - 1.5, cy - 1.5, 3., 3., 1.5, white);
                    }
                    tr("More")
                }
            };
            let size = p.fit(Face::Regular, 12., label, (lane - 4.).max(1.));
            p.text_centered(Face::Regular, size, tx, row_y + action_top + circle + 6., white, label);
        }
        if let Some(note) = note {
            p.text_centered(
                Face::Regular,
                p.fit(Face::Regular, 11., tr(note), (w - 24.).max(1.)),
                cx,
                footer + action_h,
                color::hex(0xc9c9c9, 255),
                tr(note),
            );
        }
        let last_vertex = p.batch.vertices.len();
        super::motion::shape_range(p, first_vertex..last_vertex, 1.0, 0.0, slide, 1.0, 0.0, 0.0, 0.0);
        top + slide
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launcher_backend::ModInfo;

    #[test]
    fn imported_mod_hint_only_for_enabled_local_files() {
        let m = |enabled, local, builtin| ProfileMod {
            info: ModInfo { id: "fixture".into(), name: "Fixture".into(), description: String::new(), version: "1".into(), size: 0 },
            enabled,
            local,
            builtin,
        };
        assert!(!unshared_local_mod(&m(true, false, false)));
        assert!(!unshared_local_mod(&m(true, true, true)));
        assert!(!unshared_local_mod(&m(false, true, false)));
        assert!(unshared_local_mod(&m(true, true, false)));
    }
}
