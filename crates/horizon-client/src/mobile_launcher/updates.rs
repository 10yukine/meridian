//! Update checks and release information from Meridian's public channel.

use super::widgets::{Canvas, HitRect, Tone, draw_button, draw_plate, palette, wrap_lines};
use super::{ButtonId, MobileLauncher};
use crate::launcher_backend::{
    i18n::{tr, trf},
    update::State,
};
use crate::ui_theme::Face;

impl MobileLauncher {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_updates(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        avail_h: f32,
    ) {
        let mut action = Some((ButtonId::CheckUpdates, tr("Check again")));
        let message = match self.updates.state() {
            State::Idle => tr("Check the Meridian release channel for a newer version.").to_owned(),
            State::Checking => {
                action = None;
                tr("Checking for updates…").to_owned()
            }
            State::NoRelease => tr(no_release_message(self.desktop)).to_owned(),
            State::UpToDate => tr("This launcher is up to date.").to_owned(),
            State::Unavailable(error) => tr(&error).to_owned(),
            State::Available(offer) => {
                action = Some((ButtonId::OpenReleasePage, tr("View release")));
                trf(
                    "Meridian {version} is available.",
                    &[("version", &offer.version)],
                )
            }
        };
        let pad = 16.0;
        let iw = w - pad * 2.0;
        let lines = wrap_lines(ui.ro(), Face::Regular, 12.5, &message, iw);
        let line_h = 18.0;
        let h = (124.0 + lines.len() as f32 * line_h).min(avail_h);
        let top = y + (avail_h - h) * 0.5;
        draw_plate(ui, x, top, w, h, palette::border());
        let ix = x + pad;
        if let Some(p) = ui.paint() {
            p.text_line(
                Face::SemiBold,
                18.0,
                30.0,
                ix,
                top + pad,
                palette::text(),
                tr("Meridian updates"),
            );
            for (i, line) in lines.iter().enumerate() {
                p.text_line(
                    Face::Regular,
                    12.5,
                    line_h,
                    ix,
                    top + 56.0 + i as f32 * line_h,
                    palette::body(),
                    line,
                );
            }
        }
        let by = top + h - pad - 36.0;
        let done_w = 82.0;
        draw_button(
            ui,
            hits,
            ButtonId::CloseUpdates,
            ix + iw - done_w,
            by,
            done_w,
            36.0,
            Tone::Secondary,
            tr("Done"),
        );
        if let Some((id, label)) = action {
            draw_button(
                ui,
                hits,
                id,
                ix,
                by,
                iw - done_w - 8.0,
                36.0,
                Tone::Primary,
                label,
            );
        }
    }
}

pub(super) fn no_release_message(desktop: bool) -> &'static str {
    if desktop {
        "There is no published release yet."
    } else {
        "There is no published Android release yet."
    }
}
