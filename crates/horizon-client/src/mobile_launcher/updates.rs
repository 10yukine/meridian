//! Update checks and release information from Meridian's public channel.

use super::widgets::{
    Canvas, HitRect, Tone, draw_button, draw_plate, palette, truncate_to_fit, wrap_lines,
};
use super::{ButtonId, MobileLauncher};
use crate::launcher_backend::{
    i18n::{tr, trf},
    update::State,
};
use crate::ui_theme::Face;

#[cfg(windows)]
use crate::launcher_backend::update::desktop::{StageState, Stager};

#[cfg(windows)]
#[derive(Default)]
pub(super) struct DesktopUpdate {
    pub(super) stager: Stager,
    last: StageState,
    last_check: State,
    pub(super) error: Option<String>,
}

#[cfg(windows)]
impl DesktopUpdate {
    pub(super) fn poll(&mut self, checker: &super::UpdateChecker) -> bool {
        let check = checker.state();
        if let State::Available(offer) = &check
            && self.last == StageState::Idle
        {
            self.stager.start(offer);
        }
        let stage = self.stager.state();
        let changed = self.last != stage || self.last_check != check;
        self.last = stage;
        self.last_check = check;
        changed
    }

    pub(super) fn retry(&mut self) {
        self.stager.retry();
        self.last = self.stager.state();
        self.error = None;
    }

    pub(super) fn ready(&self) -> bool {
        self.last == StageState::Ready
    }
}

impl MobileLauncher {
    #[cfg(windows)]
    pub fn start_update_check(&self) {
        self.updates.check();
    }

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
        let check = self.updates.state();
        let message = match &check {
            State::Idle => tr("Check the Meridian release channel for a newer version.").to_owned(),
            State::Checking => {
                action = None;
                tr("Checking for updates…").to_owned()
            }
            State::NoRelease => tr(no_release_message(self.desktop)).to_owned(),
            State::UpToDate => tr("This launcher is up to date.").to_owned(),
            State::Unavailable(error) => tr(error).to_owned(),
            State::Available(offer) => {
                action = Some((ButtonId::OpenReleasePage, tr("View release")));
                trf(
                    "Meridian {version} is available.",
                    &[("version", &offer.version)],
                )
            }
        };
        #[cfg(windows)]
        let message = match &self.desktop_update.last {
            StageState::Idle => message,
            StageState::Downloading => {
                action = None;
                tr("Downloading the update in the background…").to_owned()
            }
            // A running game keeps its program's file from being replaced.
            StageState::Ready if self.moving() || self.running_since.is_some() => {
                action = None;
                tr("Finish the current task before restarting Meridian.").to_owned()
            }
            StageState::Ready => {
                action = Some((ButtonId::RestartUpdate, tr("Restart to update")));
                match &check {
                    State::Available(offer) => trf(
                        "Meridian {version} is ready. Restart to install it.",
                        &[("version", &offer.version)],
                    ),
                    _ => tr("The update is ready. Restart Meridian to install it.").to_owned(),
                }
            }
            StageState::RolledBack => {
                action = Some((ButtonId::CheckUpdates, tr("Try again")));
                tr("The update could not start. You're still using the previous version.")
                    .to_owned()
            }
            StageState::Failed(_) => {
                action = Some((ButtonId::CheckUpdates, tr("Try again")));
                if self.desktop_update.error.is_some() {
                    tr("The update could not start. Download it again or open the release page.")
                        .to_owned()
                } else {
                    tr("The update could not be prepared. Check your connection and installation folder.").to_owned()
                }
            }
        };
        let compact = avail_h < 188.0 || w < 320.0;
        let pad = if compact { 10.0 } else { 16.0 };
        let iw = w - pad * 2.0;
        let mut lines = wrap_lines(ui.ro(), Face::Regular, 12.5, &message, iw);
        let line_h = if compact { 16.0 } else { 18.0 };
        let body_y = if compact { 39.0 } else { 56.0 };
        let button_h = if compact { 30.0 } else { 36.0 };
        let fixed = body_y + button_h + 2.0 * pad;
        let limit = ((avail_h - fixed) / line_h).floor().max(0.0) as usize;
        if lines.len() > limit {
            lines.truncate(limit);
            if let Some(last) = lines.last_mut() {
                last.push_str("…");
            }
        }
        let h = (fixed + lines.len() as f32 * line_h).min(avail_h);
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
                &truncate_to_fit(p, Face::SemiBold, 18.0, tr("Meridian updates"), iw),
            );
            for (i, line) in lines.iter().enumerate() {
                p.text_line(
                    Face::Regular,
                    12.5,
                    line_h,
                    ix,
                    top + body_y + i as f32 * line_h,
                    palette::body(),
                    &truncate_to_fit(p, Face::Regular, 12.5, line, iw),
                );
            }
        }
        let by = top + h - pad - button_h;
        let done_w = 82.0_f32.min(iw * 0.33);
        draw_button(
            ui,
            hits,
            ButtonId::CloseUpdates,
            ix + iw - done_w,
            by,
            done_w,
            button_h,
            Tone::Secondary,
            tr("Done"),
        );
        if let Some((id, label)) = action {
            let action_w = iw - done_w - 8.0;
            #[cfg(windows)]
            let action_w = if action_w >= 204.0
                && matches!(check, State::Available(_))
                && matches!(
                    self.desktop_update.last,
                    StageState::Failed(_) | StageState::RolledBack
                ) {
                let half = (action_w - 8.0) * 0.5;
                draw_button(
                    ui,
                    hits,
                    ButtonId::OpenReleasePage,
                    ix + half + 8.0,
                    by,
                    half,
                    button_h,
                    Tone::Secondary,
                    tr("View release"),
                );
                half
            } else {
                action_w
            };
            draw_button(
                ui,
                hits,
                id,
                ix,
                by,
                action_w,
                button_h,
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
