//! Android first-download state, independent of the shared install worker.
use std::cell::Cell;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Sheet {
    #[default]
    None,
    Mods,
    More,
    ConfirmCancel,
    Share,
}

#[derive(Debug)]
pub(super) struct FirstDownload {
    pub(super) owner: String,
    name: String,
    pub(super) share: super::profile_poster::Session,
    mods: Vec<(String, String)>,
    scroll_accum: f32,
    page_scroll: Cell<f32>,
    page_scroll_max: Cell<f32>,
    pub(super) started: Instant,
    transfer_eta: Option<TransferEta>,
    pub(super) sheet: Sheet,
    pub(super) sheet_motion: super::phone_sheet_motion::State<Sheet>,
    pub(super) mod_scroll: usize,
}

// Per first-run job. Anchor on bytes actually observed in this session, never the
// worker's lifetime average (which includes checks, pauses and retried files).
#[derive(Debug)]
struct TransferEta {
    total: u64,
    anchor_bytes: u64,
    anchor_at: Instant,
    seen_bytes: u64,
    last_advance: Instant,
    rate: Option<f64>,
}

impl FirstDownload {
    pub(super) fn observe_progress(&mut self, p: &Progress, state: Option<SetupDownload>, now: Instant) {
        if p.stage != Stage::Download || p.total == 0 || p.done >= p.total
            || matches!(state, Some(SetupDownload::Paused | SetupDownload::Pausing))
        {
            self.transfer_eta = None;
            return;
        }
        if self.transfer_eta.as_ref().is_none_or(|s| {
            s.total != p.total || p.done < s.seen_bytes
                || now.saturating_duration_since(s.last_advance) > Duration::from_secs(8)
        }) {
            self.transfer_eta = Some(TransferEta { total: p.total, anchor_bytes: p.done, anchor_at: now,
                seen_bytes: p.done, last_advance: now, rate: None });
            return;
        }
        let sample = self.transfer_eta.as_mut().expect("valid sample");
        if p.done == sample.seen_bytes { return; }
        sample.seen_bytes = p.done;
        sample.last_advance = now;
        let dt = now.saturating_duration_since(sample.anchor_at).as_secs_f64();
        if dt < 2.0 { return; }
        let window_rate = (p.done - sample.anchor_bytes) as f64 / dt;
        sample.rate = Some(sample.rate.map_or(window_rate, |old| old * 0.5 + window_rate * 0.5));
        sample.anchor_bytes = p.done;
        sample.anchor_at = now;
    }

    fn remaining(&self, p: &Progress, state: Option<SetupDownload>, now: Instant) -> Option<Duration> {
        let s = self.transfer_eta.as_ref()?;
        if p.stage != Stage::Download || p.total != s.total || p.done < s.seen_bytes || p.done >= p.total
            || matches!(state, Some(SetupDownload::Paused | SetupDownload::Pausing))
            || now.saturating_duration_since(s.last_advance) > Duration::from_secs(8)
        { return None; }
        // These are bytes remaining in the download, not an invented estimate for verification.
        let secs = ((p.total - p.done) as f64 / s.rate?).ceil();
        (secs.is_finite() && (1.0..=86_400.0).contains(&secs)).then(|| Duration::from_secs(secs as u64))
    }

    #[cfg(test)]
    pub(super) fn new(owner: String, started: Instant) -> Self {
        Self {
            owner,
            name: String::new(),
            mods: Vec::new(),
            scroll_accum: 0.0,
            page_scroll: Cell::new(0.0),
            page_scroll_max: Cell::new(0.0),
            started,
            transfer_eta: None,
            sheet: Sheet::None,
            sheet_motion: Default::default(),
            share: Default::default(),
            mod_scroll: 0,
        }
    }

    /// Closing a child sheet must not minimize or cancel the transfer.
    pub(super) fn back(&mut self) -> bool {
        if self.sheet == Sheet::None {
            return false;
        }
        self.sheet = if self.sheet == Sheet::ConfirmCancel {
            Sheet::More
        } else {
            Sheet::None
        };
        true
    }

    pub(super) fn elapsed(&self, now: Instant) -> String {
        clock(now.saturating_duration_since(self.started))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StageTone {
    Done,
    Current,
    Waiting,
}

pub(super) fn tone(index: usize, current: usize) -> StageTone {
    match index.cmp(&current) {
        std::cmp::Ordering::Less => StageTone::Done,
        std::cmp::Ordering::Equal => StageTone::Current,
        std::cmp::Ordering::Greater => StageTone::Waiting,
    }
}

pub(super) fn clock(duration: Duration) -> String {
    let secs = duration.as_secs();
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancel_back_returns_to_more_then_player() {
        let mut job = FirstDownload::new("profile-a".into(), Instant::now());
        job.sheet = Sheet::ConfirmCancel;
        assert!(job.back());
        assert_eq!(job.sheet, Sheet::More);
        assert!(job.back());
        assert!(!job.back());
        assert_eq!(job.owner, "profile-a");
    }
    #[test]
    fn mods_back_clears_only_the_sheet() {
        let mut job = FirstDownload::new("profile-b".into(), Instant::now());
        job.sheet = Sheet::Mods;
        job.mod_scroll = 2;
        assert!(job.back());
        assert_eq!(job.sheet, Sheet::None);
        assert_eq!(job.mod_scroll, 2);
    }
    #[test]
    fn only_one_stage_is_current() {
        for current in 0..4 {
            let states: Vec<_> = (0..4).map(|i| tone(i, current)).collect();
            assert_eq!(
                states.iter().filter(|s| **s == StageTone::Done).count(),
                current
            );
            assert_eq!(states[current], StageTone::Current);
            assert_eq!(
                states.iter().filter(|s| **s == StageTone::Waiting).count(),
                3 - current
            );
        }
    }
    #[test]
    fn transfer_eta_needs_real_progress_and_resets_on_pauses_and_stage_changes() {
        let at = Instant::now();
        let t = |n| at + Duration::from_secs(n);
        let data = |stage, done, total| Progress {
            stage, done, total, bytes_per_second: 99_999, note: None,
        };
        let run = Some(SetupDownload::Downloading);
        let pause = Some(SetupDownload::Paused);
        let mut job = FirstDownload::new("owner".into(), at);
        let a = data(Stage::Download, 20, 1000);
        let b = data(Stage::Download, 120, 1000);
        job.observe_progress(&a, run, t(0));
        assert_eq!(job.remaining(&a, run, t(0)), None);
        job.observe_progress(&b, run, t(2));
        assert_eq!(job.remaining(&b, run, t(2)), Some(Duration::from_secs(18)));
        assert_eq!(job.remaining(&b, run, t(11)), None);
        job.observe_progress(&b, pause, t(12));
        assert_eq!(job.remaining(&b, pause, t(12)), None);
        job.observe_progress(&b, run, t(99));
        assert_eq!(job.remaining(&b, run, t(99)), None);
        let c = data(Stage::Download, 220, 1000);
        job.observe_progress(&c, run, t(101));
        assert_eq!(job.remaining(&c, run, t(101)), Some(Duration::from_secs(16)));
        let d = data(Stage::Verify, 220, 1000);
        job.observe_progress(&d, None, t(101));
        assert_eq!(job.remaining(&d, None, t(101)), None);
    }

    #[test]
    fn player_rows_fit_portrait_viewports_without_moving_the_disabled_controls() {
        for (w, h) in [(320., 495.), (360., 640.), (393., 760.), (416., 860.), (440., 932.)] {
            let g = player_layout(19.0, h + 19.0, w * 0.875);
            assert!(g.art_w <= w * 0.875 && g.art_w > 80.0);
            assert!(g.art_y + g.art_w < g.title_y);
            assert!(g.title_y + 55.0 <= g.bar_y);
            assert!(g.bar_y + 29.0 < g.action_y - g.action_d * 0.5);
            assert!(g.action_y + g.action_d * 0.5 + 7.9 <= g.footer_y - 24.0);
            assert!(g.footer_y + 24.0 <= h + 19.0);
        }
    }

    #[test]
    fn measured_a32_player_aligns_with_width_matched_art_and_controls() {
        let density = 2.625;
        let logical_h = 2400.0 / density;
        let top = 112.0 / density;
        let static_top = 80.0 / density;
        let scale = 416.0 * density / 1080.0;
        let g = player_layout(top, logical_h * 0.964, 1080.0 / density * 0.875);
        for (actual, target) in [
            (g.art_y, 156.0), (g.art_w, 364.0),
            (g.bar_y, 677.0), (g.action_y, 759.0), (g.footer_y, 839.0),
            (player_header_top(top, static_top) + 26.0, 60.0),
        ] {
            assert!((actual * scale - target).abs() <= 2.0);
        }
        assert_eq!(player_header_top(43.0, 43.0), 43.0, "no known independent cutout");
        assert_eq!(player_header_top(43.0, 41.0), 41.0, "respect a deep visible bar");
    }

    #[test]
    fn minimized_prep_labels_clear_the_pause_target_on_phone_widths() {
        for width in (220..=512).map(|w| w as f32) {
            let mini = super::super::phone_dock::mini_player(16.0, 730.0, width, 44.0, width);
            let (x, _, w, h) = mini.plate;
            let text_w = minimized_text_width(&mini);
            assert!(text_w > 0.0);
            assert!(mini.text_x + text_w <= x + w - PREP_DOCK_CONTROL_W - 11.0);
            assert!(mini.cover.0 + mini.cover.2 <= mini.text_x);
            assert!(h >= 44.0);
        }
    }

    #[test]
    fn time_is_just_a_clock_value() {
        let start = Instant::now();
        let job = FirstDownload::new("profile".into(), start);
        assert_eq!(job.elapsed(start + Duration::from_secs(44)), "0:44");
        assert_eq!(clock(Duration::from_secs(3723)), "1:02:03");
    }
}

use super::widgets::{
    Canvas, HitRect, draw_icon_check, draw_icon_chevron, draw_icon_play, palette, stage_fraction, stage_index,
    truncate_to_fit,
};
use super::{Action, ButtonId, MobileLauncher, auth, contour_icons::{self, Icon}};
use crate::launcher_backend::{Progress, Setup, SetupDownload, Stage, i18n::tr};
use crate::ui_theme::{Face, Ui, color};

/// Vertical composition inside the phone's usable surface, after system insets.
/// The title/timeline, transport and utility row stay in reading order even on a short phone.
#[derive(Clone, Copy, Debug)]
struct PlayerLayout {
    art_y: f32, art_w: f32, title_y: f32, bar_y: f32, action_y: f32, action_d: f32, footer_y: f32,
}
fn player_layout(top: f32, bottom: f32, available_w: f32) -> PlayerLayout {
    let h = (bottom - top).max(1.0);
    let action_d = if h < 640.0 { 48.0 } else { 66.0 };
    let art_y = top + (h * 0.132).max(54.0);
    let title_gap = if h < 640.0 { (h * 0.042).max(10.0) } else { (h * 0.087).min(82.0) };
    let bar_gap = if h < 640.0 { 64.0 } else { 74.0 };
    let action_gap = (h * 0.102).clamp(65.0, 88.0);
    let footer_y = bottom - (h * 0.070).clamp(25.0, 60.0);
    // The footer and central control both have real touch targets. Compress the square first
    // rather than letting controls collide or pinning the title over the cover.
    let reserved = title_gap + bar_gap + action_gap + action_d * 0.5 + 8.0 + 24.0;
    let art_w = available_w.min(h * 0.46).min(footer_y - art_y - reserved).max(1.0);
    // The A32 cover already lines up in the width-matched reference. Adjust the
    // lower rhythm only on roomy phones, after locking the square's existing size.
    let roomy = ((h - 720.0) / 110.0).clamp(0.0, 1.0);
    let title_y = art_y + art_w + title_gap + 6.0 * roomy;
    let bar_y = title_y + bar_gap + 2.0 * roomy;
    let action_y = bar_y + action_gap - 3.0 * roomy;
    let footer_y = footer_y + 7.0 * roomy;
    PlayerLayout { art_y, art_w, title_y, bar_y, action_y, action_d, footer_y }
}

const PREP_DOCK_CONTROL_W: f32 = 48.0;

fn minimized_text_width(mini: &super::phone_dock::MiniPlayer) -> f32 {
    let (x, _, w, _) = mini.plate;
    (x + w - PREP_DOCK_CONTROL_W - 11.0 - mini.text_x).max(0.0).min(mini.text_w)
}

fn player_header_top(gestures_top: f32, taps_top: f32) -> f32 {
    (gestures_top - 9.0).max(taps_top.min(gestures_top))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Minimize,
    Mods,
    More,
    CloseSheet,
    AskCancel,
    ConfirmCancel,
    PauseResume,
    Discord,
    Share,
    Poster(super::phone_share::Command),
}

impl FirstDownload {
    pub(super) fn with_profile(
        owner: String,
        name: String,
        mods: Vec<(String, String)>,
        started: Instant,
    ) -> Self {
        Self {
            owner,
            name,
            mods,
            started,
            transfer_eta: None,
            sheet: Sheet::None,
            sheet_motion: Default::default(),
            share: Default::default(),
            mod_scroll: 0,
            scroll_accum: 0.0,
            page_scroll: Cell::new(0.0),
            page_scroll_max: Cell::new(0.0),
        }
    }

    pub(super) fn reset_page(&self) {
        self.page_scroll.set(0.0);
    }

    pub(super) fn scroll_page(&self, delta: f32) {
        self.page_scroll.set((self.page_scroll.get() - delta).clamp(0.0, self.page_scroll_max.get()));
    }

    pub(super) fn scroll_mods(&mut self, delta: f32) {
        if !delta.is_finite() {
            return;
        }
        self.scroll_accum += delta;
        let rows = (self.scroll_accum / 52.0).trunc() as isize;
        self.scroll_accum %= 52.0;
        self.mod_scroll = self
            .mod_scroll
            .saturating_add_signed(rows.saturating_neg())
            .min(self.mods.len().saturating_sub(1));
    }
}

fn status(progress: &Progress, download: Option<SetupDownload>) -> &'static str {
    if download == Some(SetupDownload::Paused) {
        return tr("Download paused");
    }
    if download == Some(SetupDownload::Pausing) {
        return tr("Pausing download");
    }
    tr(match progress.stage {
        Stage::Check => "Checking game files",
        Stage::Download => "Downloading game files",
        Stage::Verify => "Verifying game files",
        Stage::Prepare => "Preparing game files",
    })
}

fn hit(hits: &mut Vec<HitRect>, command: Command, x: f32, y: f32, w: f32, h: f32) {
    hits.push(HitRect {
        id: ButtonId::FirstDownload(command),
        x,
        y,
        w,
        h,
    });
}

fn center(p: &mut Ui, x: f32, y: f32, max: f32, size: f32, face: Face, ink: u32, label: &str) {
    let label = truncate_to_fit(p, face, size, label, max);
    let tw = p.measure(face, size, &label);
    p.text_line(face, size, size + 7.0, x - tw * 0.5, y, ink, &label);
}

fn transfer_icon(p: &mut Ui, x: f32, y: f32, size: f32, download: SetupDownload, ink: u32) {
    let icon = if download == SetupDownload::Paused { Icon::Play } else { Icon::Pause };
    if contour_icons::draw(p, icon, x, y, size, ink) { return; }
    if download == SetupDownload::Paused {
        draw_icon_play(p, x, y, size * 0.70, ink);
    } else {
        let bar_w = size * 0.17;
        let bar_h = size * 0.80;
        for center in [x - size * 0.17, x + size * 0.17] {
            p.rounded(center - bar_w * 0.5, y - bar_h * 0.5, bar_w, bar_h, bar_w * 0.21, ink);
        }
    }
}

fn skip_icon(p: &mut Ui, cx: f32, cy: f32, next: bool, ink: u32) {
    let dir = if next { 1.0 } else { -1.0 };
    let wide_end = cx - dir * 8.0;
    let point = cx + dir * 5.0;
    let k = p.density / p.batch.scale;
    let top = [wide_end * k, (cy - 7.0) * k];
    let bottom = [wide_end * k, (cy + 7.0) * k];
    let tip = [point * k, cy * k];
    let triangle = if next { [top, tip, bottom, top] } else { [top, bottom, tip, top] };
    p.batch.fill_quad(p.atlas, triangle, ink);
    p.rounded(cx + dir * 7.0 - 1.2, cy - 7.0, 2.4, 14.0, 0.5, ink);
}

fn progress_bar(p: &mut Ui, progress: &Progress, x: f32, y: f32, w: f32, h: f32) {
    let fraction = stage_fraction(progress);
    p.rounded(x, y, w, h, h * 0.5, color::hex(0xffffff, 70));
    if fraction > 0.0 {
        p.rounded(x, y, w * fraction, h, h * 0.5, color::hex(0xffffff, 255));
    }
}

impl MobileLauncher {
    pub(super) fn failed_phone_prep_name(&self) -> Option<&str> {
        if self.desktop || !self.android_add_sheet_enabled() {
            return None;
        }
        self.first_download.as_ref().map(|job| job.name.as_str())
    }

    pub(super) fn request_phone_preparation(
        &mut self,
        profile: &crate::launcher_backend::Profile,
        retry: bool,
    ) {
        let setup = self.backend.setup();
        if matches!(setup, Setup::Running(_)) || retry && !matches!(setup, Setup::Failed { .. }) {
            return;
        }
        let owner = profile.id.clone();
        let mods = self
            .backend
            .mods(&owner)
            .into_iter()
            .filter(|m| m.enabled)
            .map(|m| (m.info.name, m.info.version))
            .collect();
        self.first_download = Some(FirstDownload::with_profile(
            owner.clone(),
            profile.name.clone(),
            mods,
            Instant::now(),
        ));
        self.backend.install_profile(&owner);
        self.install_modal_open = matches!(
            self.backend.setup(),
            Setup::Running(_) | Setup::Failed { .. }
        );
        if !self.install_modal_open {
            self.first_download = None;
        }
    }

    pub(super) fn phone_first_download_active(&self) -> bool {
        self.android_add_sheet_enabled()
            && !self.desktop
            && self.first_download.is_some()
            && matches!(self.backend.setup(), Setup::Running(_))
    }

    pub(super) fn handle_first_download(&mut self, command: Command) -> Option<Action> {
        if command == Command::PauseResume {
            if self.phone_first_download_active()
                && self
                    .first_download
                    .as_ref()
                    .is_some_and(|job| job.sheet == Sheet::None)
            {
                match self.backend.setup_download() {
                    Some(SetupDownload::Downloading) => {
                        self.backend.set_setup_download_paused(true);
                    }
                    Some(SetupDownload::Paused) => {
                        self.backend.set_setup_download_paused(false);
                    }
                    _ => {}
                }
            }
            return None;
        }
        if !self.install_modal_open || !self.phone_first_download_active() {
            return None;
        }
        if let Command::Poster(c) = command {
            let job = self.first_download.as_ref()?;
            if job.sheet != Sheet::Share { return None; }
            return self.share_command(c, &job.share, &job.owner, &job.name, job.mods.len());
        }
        let Some(job) = self.first_download.as_mut() else {
            return None;
        };
        match (job.sheet, command) {
            (Sheet::None, Command::Share) => {
                job.share = Default::default();
                job.sheet = Sheet::Share;
            }
            (Sheet::None, Command::Discord) => return Some(auth::meridian_discord_action()),
            (Sheet::None, Command::Minimize) => {
                job.reset_page();
                self.install_modal_open = false;
            }
            (Sheet::None | Sheet::More, Command::Mods) => job.sheet = Sheet::Mods,
            (Sheet::None, Command::More) => job.sheet = Sheet::More,
            (_, Command::CloseSheet) => {
                job.back();
            }
            (Sheet::More, Command::AskCancel) => job.sheet = Sheet::ConfirmCancel,
            (Sheet::ConfirmCancel, Command::ConfirmCancel) => {
                self.backend.cancel_setup();
                self.install_modal_open = false;
                self.first_download = None;
            }
            _ => {}
        }
        None
    }

    pub(super) fn draw_profile_prep_transfer(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        d: f32,
        status: SetupDownload,
    ) {
        let enabled = status != SetupDownload::Pausing;
        if let Some(p) = ui.paint() {
            let radius = d * 0.5;
            let ink = if enabled {
                palette::accent()
            } else {
                color::with_alpha(palette::accent(), 0.48)
            };
            p.rounded(x, y, d, d, radius, ink);
            transfer_icon(
                p,
                x + radius,
                y + radius,
                d * 0.45,
                status,
                color::hex(0x17151c, 255),
            );
        }
        if enabled {
            hit(hits, Command::PauseResume, x, y, d, d);
        }
    }

    pub(super) fn draw_first_download_dock(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        job: &FirstDownload,
        progress: &Progress,
        mini: super::phone_dock::MiniPlayer,
    ) {
        let download = self.backend.setup_download();
        let enabled = matches!(
            download,
            Some(SetupDownload::Paused | SetupDownload::Downloading)
        );
        let control_w = PREP_DOCK_CONTROL_W;
        let (x, y, w, h) = mini.plate;
        let text_w = minimized_text_width(&mini);
        if let Some(p) = ui.paint() {
            let ink = super::phone_dock::mini_player_backdrop(self.cover_tint(&job.owner));
            p.rounded(x, y, w, h, mini.radius, ink);
            self.draw_mini_cover(p, &job.owner, mini.cover.0, mini.cover.1, mini.cover.2);
            let title = truncate_to_fit(p, Face::SemiBold, 13.5, &job.name, text_w);
            let detail = truncate_to_fit(p, Face::Regular, 12.0, status(progress, download), text_w);
            p.text_line(Face::SemiBold, 13.5, 22.0, mini.text_x, mini.title_y,
                color::hex(0xffffff, 255), &title);
            p.text_line(Face::Regular, 12.0, 18.0, mini.text_x, mini.meta_y,
                color::hex(0xffffff, super::phone_dock::MINI_META_ALPHA), &detail);
            transfer_icon(
                p,
                x + w - 25.0,
                y + h * 0.5,
                21.0,
                download.unwrap_or(SetupDownload::Pausing),
                color::hex(0xffffff, if enabled { 255 } else { 125 }),
            );
            progress_bar(p, progress, x + 8.0, y + h - 3.0, (w - 16.0).max(1.0), 2.0);
        }
        hits.push(HitRect {
            id: ButtonId::ViewInstallScreen,
            x,
            y,
            w: w - control_w,
            h,
        });
        if enabled {
            hit(
                hits,
                Command::PauseResume,
                x + w - control_w,
                y,
                control_w,
                h,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_first_download(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        job: &FirstDownload,
        progress: &Progress,
        (ui_w, ui_h, x, y, w, bottom): (f32, f32, f32, f32, f32, f32),
    ) {
        let h = (bottom - y).max(1.0);
        let center_x = x + w * 0.5;
        let viewport_top = self.portrait_static_top();
        let header_top = player_header_top(y, viewport_top);
        let inset = (w * 0.0625).clamp(12.0, 30.0);
        let left = x + inset;
        let right = x + w - inset;
        // The expanded player has an optical tail beneath its utility row, unlike the shell
        // dock. A smaller immersive nav gutter must not push that entire composition down.
        let player_bottom = bottom.min(ui_h - (ui_h * 0.036).clamp(18.0, 34.0));
        let PlayerLayout { art_y, art_w, title_y, bar_y, action_y, action_d, footer_y } =
            player_layout(y, player_bottom, right - left);
        // This page ends at the utility row. Let the cover reach the safe top
        // and keep the last tap target reachable even on a short screen.
        let max_scroll = (art_y - viewport_top).max(footer_y + 27.0 - player_bottom).max(0.0);
        job.page_scroll_max.set(max_scroll);
        let offset = job.page_scroll.get().clamp(0.0, max_scroll);
        job.page_scroll.set(offset);
        let (header_top, art_y, title_y, bar_y, action_y, footer_y) =
            (header_top - offset, art_y - offset, title_y - offset, bar_y - offset, action_y - offset, footer_y - offset);
        let download = self.backend.setup_download();
        let enabled = matches!(
            download,
            Some(SetupDownload::Paused | SetupDownload::Downloading)
        );
        let white = color::hex(0xffffff, 255);
        let muted = color::hex(0xd3cbd1, 255);
        let current = stage_index(progress.stage);
        if let Some(p) = ui.paint() {
            let tint = self.cover_tint(&job.owner);
            for i in 0..32 {
                let f = i as f32 / 31.0;
                let c = palette::mix(tint, color::hex(0x151419, 255), 1.0 - f * 0.83);
                p.rounded(
                    0.0,
                    ui_h * f * (31.0 / 32.0),
                    ui_w,
                    ui_h / 32.0 + 1.0,
                    0.0,
                    c,
                );
            }
        }
        let first_vertex = ui.paint().map(|p| p.batch.vertices.len());
        let first_hit = hits.len();
        if let Some(p) = ui.paint() {
            center(
                p,
                center_x,
                header_top + 8.0,
                w - 108.0,
                13.0,
                Face::Regular,
                white,
                tr("Preparing profile"),
            );
            center(
                p,
                center_x,
                header_top + 27.0,
                w - 108.0,
                15.0,
                Face::SemiBold,
                white,
                &format!("Minecraft {}", self.backend.profile_game(&job.owner)),
            );
            draw_icon_chevron(p, x + 32.0, header_top + 26.0, 20.0, white, false);
            for dy in [-6.0, 0.0, 6.0] {
                p.rounded(x + w - 33.5, header_top + 26.0 + dy - 1.5, 3.0, 3.0, 1.5, white);
            }
            self.draw_album_cover(p, &job.owner, center_x - art_w * 0.5, art_y, art_w);
            let label = truncate_to_fit(p, Face::SemiBold, 26.0, &job.name, right - left);
            p.text_line(Face::SemiBold, 26.0, 31.0, left, title_y, white, &label);
            let stage = status(progress, download);
            let stage = truncate_to_fit(
                p,
                Face::Regular,
                16.0,
                stage,
                (right - left - 86.0).max(1.0),
            );
            p.text_line(
                Face::Regular,
                16.0,
                22.0,
                left,
                title_y + 33.0,
                muted,
                &stage,
            );
            let step = format!("{} / 4", current + 1);
            let sw = p.measure(Face::Regular, 12.0, &step);
            p.text_line(
                Face::Regular,
                12.0,
                22.0,
                right - sw,
                title_y + 33.0,
                muted,
                &step,
            );
            progress_bar(p, progress, left, bar_y, right - left, 4.0);
            p.text_line(
                Face::Regular,
                12.0,
                20.0,
                left,
                bar_y + 9.0,
                muted,
                &job.elapsed(Instant::now()),
            );
            let pending = if download == Some(SetupDownload::Paused) {
                tr("Paused").to_owned()
            } else {
                job.remaining(progress, download, Instant::now()).map_or_else(
                    || tr("Estimating…").to_owned(), |time| format!("~{}", clock(time)))
            };
            let tw = p.measure(Face::Regular, 12.0, &pending);
            p.text_line(
                Face::Regular,
                12.0,
                20.0,
                right - tw,
                bar_y + 9.0,
                muted,
                &pending,
            );
            {
                // Keep the row's silhouette through non-interruptible checks/verification/prep.
                let glyph = download.unwrap_or(SetupDownload::Pausing);
                let disabled = color::hex(0xffffff, 89);
                if !contour_icons::draw(p, Icon::Shuffle, x + w * 0.094, action_y, 24.0, disabled) {
                    super::widgets::tabler(
                        p, x + w * 0.094, action_y, 23.0,
                        &["M3 7 H6 L16 17 H21 M17 13 L21 17 L17 21",
                          "M3 17 H6 L9 14 M13 10 L16 7 H21 M17 3 L21 7 L17 11"],
                        disabled,
                    );
                }
                if !contour_icons::draw(p, Icon::Previous, x + w * 0.29, action_y, 24.0, disabled) {
                    skip_icon(p, x + w * 0.29, action_y, false, disabled);
                }
                if !contour_icons::draw(p, Icon::Next, x + w * 0.71, action_y, 24.0, disabled) {
                    skip_icon(p, x + w * 0.71, action_y, true, disabled);
                }
                if !contour_icons::draw(p, Icon::Repeat, x + w * 0.906, action_y, 24.0, disabled) {
                    super::widgets::tabler(
                        p, x + w * 0.906, action_y, 23.0,
                        &["M4 11 V8 C4 7 5 6 6 6 H20 M16 2 L20 6 L16 10",
                          "M20 13 V16 C20 17 19 18 18 18 H4 M8 14 L4 18 L8 22"],
                        disabled,
                    );
                }
                let radius = action_d * 0.5;
                p.rounded(
                    center_x - radius,
                    action_y - radius,
                    action_d,
                    action_d,
                    radius,
                    color::hex(0xffffff, if enabled { 255 } else { 125 }),
                );
                transfer_icon(
                    p,
                    center_x,
                    action_y,
                    28.0,
                    glyph,
                    color::hex(0x17151c, 255),
                );
            }
            if w >= 220.0 { super::phone_detail::draw_share(p, right - 65.0, footer_y, 24.0, white); }
            auth::draw_meridian_discord(p, x + 32.0, footer_y, 24.0, white);
            if !contour_icons::draw(p, Icon::ModList, right - 9.0, footer_y, 24.0, white) {
                for dy in [-6.0, 0.0, 6.0] {
                    p.rounded(right - 19.0, footer_y + dy, 20.0, 2.0, 1.0, white);
                }
            }
        }
        let frame = job.sheet_motion.frame((job.sheet != Sheet::None).then_some(job.sheet), Instant::now(), self.motion.on.get());
        if frame.is_none() {
            hit(hits, Command::Minimize, x + 8.0, header_top + 2.0, 48.0, 48.0);
            hit(hits, Command::More, x + w - 56.0, header_top + 2.0, 48.0, 48.0);
            if w >= 220.0 { hit(hits, Command::Share, right - 89.0, footer_y - 24.0, 48.0, 48.0); }
            hit(hits, Command::Discord, x + 8.0, footer_y - 24.0, 48.0, 48.0);
            hit(
                hits,
                Command::Mods,
                right - 32.0,
                footer_y - 21.0,
                48.0,
                48.0,
            );
            if enabled {
                let radius = action_d * 0.5;
                hit(
                    hits,
                    Command::PauseResume,
                    center_x - radius,
                    action_y - radius,
                    action_d,
                    action_d,
                );
            }
        }
        let viewport_h = (player_bottom - viewport_top).max(0.0);
        super::widgets::clip_list(ui, hits, first_vertex, first_hit, 0.0, viewport_top, ui_w, viewport_h);
        let Some(frame) = frame else { return; };
        let start_hits = hits.len();
        if frame.kind == Sheet::Share {
            self.draw_share_sheet(
                ui, hits, &job.share, &job.owner, &job.name, job.mods.len(), (ui_w, ui_h, x, y, w, bottom),
                (frame.shown, frame.scrim, frame.actionable()),
                |c| ButtonId::FirstDownload(if c == super::phone_share::Command::Close { Command::CloseSheet } else { Command::Poster(c) }),
            );
            return;
        }
        let sheet_h = match frame.kind {
            Sheet::Mods => (h * 0.64).min(554.0),
            _ => 208.0,
        };
        let rest_top = bottom - sheet_h;
        let travel = ui_h - rest_top;
        let top = rest_top + frame.slide(travel);
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, ui_w, ui_h, 0.0, color::hex(0x000000, (160.0 * frame.scrim).round() as u8));
            p.rounded(
                x,
                top,
                w,
                travel + 18.0,
                18.0,
                color::hex(0x202022, 255),
            );
            p.rounded(
                center_x - 19.0,
                top + 11.0,
                38.0,
                4.0,
                2.0,
                color::hex(0x68686a, 255),
            );
        }
        hit(hits, Command::CloseSheet, x, y, w, (top - y).max(0.0));
        match frame.kind {
            Sheet::Mods => {
                if let Some(p) = ui.paint() {
                    p.text_line(
                        Face::SemiBold,
                        23.0,
                        29.0,
                        x + 18.0,
                        top + 27.0,
                        white,
                        tr("Installed mods"),
                    );
                    let sub = format!("{}  \u{00b7}  {}", job.name, job.mods.len());
                    let sub = truncate_to_fit(p, Face::Regular, 13.0, &sub, w - 36.0);
                    p.text_line(Face::Regular, 13.0, 23.0, x + 18.0, top + 57.0, muted, &sub);
                    let rows = ((sheet_h - 168.0) / 52.0).floor().max(0.0) as usize;
                    let first = job.mod_scroll.min(job.mods.len().saturating_sub(rows));
                    if job.mods.is_empty() {
                        p.text_line(
                            Face::Regular,
                            15.0,
                            23.0,
                            x + 18.0,
                            top + 98.0,
                            muted,
                            tr("No mods installed"),
                        );
                    }
                    for (i, (name, version)) in job.mods.iter().skip(first).take(rows).enumerate() {
                        let ry = top + 90.0 + 52.0 * i as f32;
                        p.rounded(x + 18.0, ry, 43.0, 43.0, 5.0, color::hex(0x3d3549, 255));
                        let initials: String = name
                            .chars()
                            .filter(|c| c.is_alphanumeric())
                            .take(2)
                            .collect::<String>()
                            .to_uppercase();
                        center(
                            p,
                            x + 39.5,
                            ry + 10.0,
                            39.0,
                            15.0,
                            Face::SemiBold,
                            white,
                            &initials,
                        );
                        let name = truncate_to_fit(p, Face::SemiBold, 15.0, name, w - 90.0);
                        let version = truncate_to_fit(p, Face::Regular, 12.0, version, w - 90.0);
                        p.text_line(Face::SemiBold, 15.0, 22.0, x + 73.0, ry, white, &name);
                        p.text_line(
                            Face::Regular,
                            12.0,
                            20.0,
                            x + 73.0,
                            ry + 21.0,
                            muted,
                            &version,
                        );
                    }
                    let tw = (w - 60.0) / 4.0;
                    for (i, label) in [tr("Check"), tr("Download"), tr("Verify"), tr("Prepare")]
                        .into_iter()
                        .enumerate()
                    {
                        let bx = x + 18.0 + i as f32 * (tw + 8.0);
                        let ty = bottom - 68.0;
                        let state = tone(i, current);
                        let active = state == StageTone::Current;
                        p.rounded(
                            bx,
                            ty,
                            tw,
                            62.0,
                            7.0,
                            if active {
                                color::hex(0x362c47, 255)
                            } else {
                                color::hex(0x29292d, 255)
                            },
                        );
                        let cx = bx + tw * 0.5;
                        let mark = color::hex(if active { 0xdbc4ff } else { 0xaaa4ae }, 255);
                        if state == StageTone::Done {
                            draw_icon_check(p, cx, ty + 20.0, 15.0, color::hex(0x79e6a2, 255));
                        } else {
                            let glyph = [
                                "M3 5 H15 M3 10 H12 M3 15 H8 M14 16 L17 19 L22 13",
                                "M12 3 V15 M7 10 L12 15 L17 10 M4 16 V20 H20 V16",
                                "M12 3 L20 6 V11 C20 16 17 20 12 22 C7 20 4 16 4 11 V6 Z M8 12 L11 15 L16 10",
                                "M12 3 L21 8 V16 L12 21 L3 16 V8 Z M3 8 L12 13 L21 8 M12 13 V21",
                            ][i];
                            let icon = [Icon::StepCheck, Icon::StepTransfer, Icon::StepVerify, Icon::StepPrepare][i];
                            if !contour_icons::draw(p, icon, cx, ty + 20.0, 19.0, mark) {
                                super::widgets::tabler(p, cx, ty + 20.0, 19.0, &[glyph], mark);
                            }
                        }
                        center(
                            p,
                            cx,
                            ty + 36.0,
                            tw - 6.0,
                            11.0,
                            Face::SemiBold,
                            mark,
                            label,
                        );
                    }
                }
            }
            Sheet::More | Sheet::ConfirmCancel => {
                let confirm = frame.kind == Sheet::ConfirmCancel;
                if let Some(p) = ui.paint() {
                    let title = if confirm {
                        tr("Cancel preparation?")
                    } else {
                        &job.name
                    };
                    let title = truncate_to_fit(p, Face::SemiBold, 20.0, title, w - 36.0);
                    p.text_line(
                        Face::SemiBold,
                        20.0,
                        26.0,
                        x + 18.0,
                        top + 36.0,
                        white,
                        &title,
                    );
                    p.text_line(
                        Face::Regular,
                        16.0,
                        42.0,
                        x + 18.0,
                        top + 81.0,
                        white,
                        if confirm {
                            tr("Keep preparing")
                        } else {
                            tr("Installed mods")
                        },
                    );
                    p.text_line(
                        Face::Regular,
                        16.0,
                        42.0,
                        x + 18.0,
                        top + 133.0,
                        color::hex(0xffb0a8, 255),
                        tr("Cancel preparation"),
                    );
                }
                hit(
                    hits,
                    if confirm {
                        Command::CloseSheet
                    } else {
                        Command::Mods
                    },
                    x,
                    top + 80.0,
                    w,
                    48.0,
                );
                hit(
                    hits,
                    if confirm {
                        Command::ConfirmCancel
                    } else {
                        Command::AskCancel
                    },
                    x,
                    top + 132.0,
                    w,
                    48.0,
                );
            }
            Sheet::None | Sheet::Share => {}
        }
        if !frame.actionable() { hits.truncate(start_hits); }
    }
}
