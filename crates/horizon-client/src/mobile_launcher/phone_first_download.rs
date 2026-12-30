//! Android first-download state, independent of the shared install worker.
use std::{cell::Cell, time::{Duration, Instant}};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Sheet {
    #[default]
    None,
    Mods,
    More,
    ConfirmCancel,
    Share,
}

/// A row of "Installed": its name, its second line, and a pack's or shader's file.
pub(super) type Item = (String, String, Option<(super::ProfileContent, String)>);

#[derive(Debug)]
pub(super) struct FirstDownload {
    pub(super) owner: String,
    name: String,
    pub(super) share: super::profile_poster::Session,
    /// What the player added (mods, packs, shaders) and its second line; `mods` of them are mods.
    items: Vec<Item>,
    mods: usize,
    scroll_accum: f32,
    pub(super) started: Instant,
    /// Since when the download is paused: the clock stands still meanwhile.
    paused: Option<Instant>,
    transfer_eta: Option<TransferEta>,
    pub(super) sheet: Sheet,
    pub(super) sheet_motion: super::phone_sheet_motion::State<Sheet>,
    /// The screen comes up from the bottom, as a player does, and goes back down.
    pub(super) screen_motion: super::phone_sheet_motion::State<()>,
    pub(super) mod_scroll: usize,
    /// How far the page is scrolled down, how far it can go, and a tap's way there (from, to, since).
    page: Cell<f32>,
    page_max: Cell<f32>,
    glide: Cell<Option<(f32, f32, Instant)>>,
}
const GLIDE_SECS: f32 = 0.32;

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
        if self.sheet == Sheet::ConfirmCancel && !can_cancel(p) { self.sheet = Sheet::None; }
        if state == Some(SetupDownload::Paused) {
            self.paused.get_or_insert(now);
        } else if let Some(since) = self.paused.take() {
            self.started += now.saturating_duration_since(since);
        }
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
        Self::with_profile(owner, String::new(), (Vec::new(), 0), started)
    }

    /// Where the page stands now.
    fn page_at(&self, now: Instant) -> f32 {
        if let Some((from, to, since)) = self.glide.get() {
            let t = now.saturating_duration_since(since).as_secs_f32() / GLIDE_SECS;
            self.page.set(to + (from - to) * (1.0 - t.min(1.0)).powi(3));
            if t >= 1.0 { self.glide.set(None); }
        }
        self.page.get().clamp(0.0, self.page_max.get())
    }

    /// A drag by `delta` (down is positive) moves the page, or the open list of mods.
    pub(super) fn scroll(&mut self, delta: f32, now: Instant) {
        match self.sheet {
            Sheet::None if delta.is_finite() => {
                let at = self.page_at(now);
                self.glide.set(None);
                self.page.set((at - delta).clamp(0.0, self.page_max.get()));
            }
            Sheet::Mods => self.scroll_mods(delta),
            _ => {}
        }
    }

    pub(super) fn scrolled(&self) -> f32 { self.page.get() }

    fn show_steps(&self, now: Instant, animate: bool) {
        let to = self.page_max.get();
        self.glide.set(animate.then_some((self.page_at(now), to, now)));
        if !animate { self.page.set(to); }
    }

    pub(super) fn animating(&self, now: Instant, animate: bool) -> bool {
        self.glide.get().is_some()
            || self.sheet_motion.animating(now, animate)
            || self.screen_motion.animating(now, animate)
    }

    /// Closing a child sheet must not minimize or cancel the transfer.
    pub(super) fn back(&mut self) -> bool {
        if self.sheet == Sheet::None {
            return false;
        }
        self.sheet = Sheet::None;
        true
    }

    pub(super) fn elapsed(&self, now: Instant) -> String {
        clock(self.paused.unwrap_or(now).saturating_duration_since(self.started))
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

/// Once everything is downloaded, the preparation runs to its end.
fn can_cancel(p: &Progress) -> bool { matches!(p.stage, Stage::Check | Stage::Download) }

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
    fn cancel_back_returns_to_the_player() {
        let mut job = FirstDownload::new("profile-a".into(), Instant::now());
        job.sheet = Sheet::ConfirmCancel;
        assert!(job.back());
        assert_eq!(job.sheet, Sheet::None);
        assert!(!job.back());
        assert_eq!(job.owner, "profile-a");
    }
    #[test]
    fn the_cancel_question_closes_once_it_can_do_nothing() {
        let now = Instant::now();
        let mut job = FirstDownload::new("profile".into(), now);
        job.sheet = Sheet::ConfirmCancel;
        for (stage, sheet) in [(Stage::Download, Sheet::ConfirmCancel), (Stage::Prepare, Sheet::None)] {
            job.observe_progress(&Progress { stage, done: 0, total: 0, bytes_per_second: 0, note: None }, None, now);
            assert_eq!(job.sheet, sheet);
        }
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
    fn player_rows_fit_portrait_viewports() {
        for (w, h) in [(320., 495.), (360., 640.), (393., 760.), (416., 860.), (440., 932.)] {
            let g = player_layout(75.0, h + 19.0, w - 48.0);
            assert!(g.art_w <= w - 48.0 && g.art_w > 80.0 && g.art_y >= 75.0);
            assert!(g.art_y + g.art_w + 12.0 < g.title - 12.0);
            assert!(g.title < g.status && g.status + 24.0 < g.bar && g.bar + 12.0 < g.time);
            assert!(g.time + 12.0 < g.action - PLAY_D * 0.5);
            assert!(g.action + PLAY_D * 0.5 <= g.footer - 24.0);
            assert!(g.footer + 24.0 <= g.card);
        }
    }

    /// The player's rows on a phone of 384 x 856.2 dp.
    #[test]
    fn player_rows_stand_where_they_were_measured() {
        let g = player_layout(84.4, 856.2, 336.0);
        for (ours, theirs) in [
            (g.art_y, 144.0), (g.art_w, 336.0), (g.title, 565.0), (g.status, 587.9), (g.bar, 622.9),
            (g.time, 641.3), (g.action, 698.3), (g.footer, 772.0), (g.card, 809.2),
        ] {
            assert!((ours - theirs).abs() < 0.5, "{ours} against {theirs}");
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

    #[test]
    fn time_stands_still_while_the_download_is_paused() {
        let start = Instant::now();
        let t = |n| start + Duration::from_secs(n);
        let p = Progress { stage: Stage::Download, done: 1, total: 9, bytes_per_second: 0, note: None };
        let mut job = FirstDownload::new("profile".into(), start);
        job.observe_progress(&p, Some(SetupDownload::Downloading), t(10));
        for at in [10, 50, 90] {
            job.observe_progress(&p, Some(SetupDownload::Paused), t(at));
            assert_eq!(job.elapsed(t(at + 5)), "0:10");
        }
        job.observe_progress(&p, Some(SetupDownload::Downloading), t(100));
        assert_eq!(job.elapsed(t(104)), "0:14");
    }

    #[test]
    fn the_page_scrolls_within_its_ends_and_a_tap_glides_to_the_steps() {
        let start = Instant::now();
        let mut job = FirstDownload::new("profile".into(), start);
        job.page_max.set(250.0);
        job.scroll(40.0, start);
        assert_eq!(job.page_at(start), 0.0);
        job.scroll(-90.0, start);
        assert_eq!(job.page_at(start), 90.0);
        job.show_steps(start, true);
        let half = job.page_at(start + Duration::from_millis(100));
        assert!(half > 90.0 && half < 250.0 && job.animating(start, true));
        assert_eq!(job.page_at(start + Duration::from_secs(1)), 250.0);
        assert!(!job.animating(start, true));
        job.scroll(-900.0, start);
        assert_eq!(job.page_at(start), 250.0);
        job.sheet = Sheet::Mods;
        job.scroll(100.0, start);
        assert_eq!(job.page_at(start), 250.0, "an open sheet holds the page");
    }
}

use super::widgets::{
    Canvas, HitRect, Tone, draw_icon_check, draw_icon_chevron, draw_icon_play, draw_question, palette,
    stage_fraction, stage_index, truncate_to_fit,
};
use super::{Action, ButtonId, MobileLauncher, auth, contour_icons::{self, Icon}};
use crate::launcher_backend::{Progress, Setup, SetupDownload, Stage, i18n::{tr, trf}};
use crate::ui_theme::{Face, Ui, color};

/// The playing screen of a music app: what stands under the cover keeps its distance to the bottom,
/// and the cover is in the middle of the room left below the header. All but `art_y` and `card`
/// (the top of the steps card, which peeks in at the bottom) are the middle of their row.
#[derive(Clone, Copy, Debug)]
struct PlayerLayout {
    art_y: f32, art_w: f32, title: f32, status: f32, bar: f32, time: f32, action: f32, footer: f32,
    card: f32,
}
const PLAY_D: f32 = 64.0;
fn player_layout(head: f32, bottom: f32, w: f32) -> PlayerLayout {
    const UNDER: f32 = 317.0;
    // A short phone gives the card's room to the cover.
    let peeks = bottom - head - UNDER >= w + 24.0;
    let base = if peeks { bottom } else { bottom + 44.0 };
    let room = base - head - UNDER;
    let art_w = w.min(room - 24.0).max(1.0);
    PlayerLayout {
        art_y: head + (room - art_w) * 0.5, art_w,
        title: base - 291.2, status: base - 268.3, bar: base - 233.3, time: base - 214.9,
        action: base - 157.9, footer: base - 84.2, card: if peeks { bottom - 47.0 } else { bottom + 8.0 },
    }
}
impl PlayerLayout {
    fn scrolled(self, by: f32) -> Self {
        Self {
            art_y: self.art_y - by, art_w: self.art_w, title: self.title - by, status: self.status - by,
            bar: self.bar - by, time: self.time - by, action: self.action - by, footer: self.footer - by,
            card: self.card - by,
        }
    }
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
    Steps,
    GitHub,
    Discord,
    Share,
    Poster(super::phone_share::Command),
}

impl FirstDownload {
    pub(super) fn with_profile(
        owner: String,
        name: String,
        (items, mods): (Vec<Item>, usize),
        started: Instant,
    ) -> Self {
        Self {
            owner,
            name,
            items,
            mods,
            started,
            paused: None,
            transfer_eta: None,
            sheet: Sheet::None,
            sheet_motion: Default::default(),
            screen_motion: Default::default(),
            share: Default::default(),
            mod_scroll: 0,
            scroll_accum: 0.0,
            page: Cell::new(0.0),
            page_max: Cell::new(0.0),
            glide: Cell::new(None),
        }
    }

    fn scroll_mods(&mut self, delta: f32) {
        if !delta.is_finite() {
            return;
        }
        self.scroll_accum += delta;
        let rows = (self.scroll_accum / 52.0).trunc() as isize;
        self.scroll_accum %= 52.0;
        self.mod_scroll = self
            .mod_scroll
            .saturating_add_signed(rows.saturating_neg())
            .min(self.items.len().saturating_sub(1));
    }
}

const STAGES: [Stage; 4] = [Stage::Check, Stage::Download, Stage::Verify, Stage::Prepare];

pub(super) fn stage_label(stage: Stage) -> &'static str {
    tr(match stage {
        Stage::Check => "Checking game files",
        Stage::Download => "Downloading game files",
        Stage::Verify => "Verifying game files",
        Stage::Prepare => "Preparing game files",
    })
}

pub(super) fn status(progress: &Progress, download: Option<SetupDownload>) -> &'static str {
    if download == Some(SetupDownload::Paused) {
        return tr("Download paused");
    }
    if download == Some(SetupDownload::Pausing) {
        return tr("Pausing download");
    }
    stage_label(progress.stage)
}

/// One stage of the preparation: what is done, what runs now with its progress, what is to come.
pub(super) fn step_row(p: &mut Ui, i: usize, progress: &Progress, x: f32, y: f32, w: f32) {
    let state = tone(i, stage_index(progress.stage));
    let ink = color::hex(0xffffff, if state == StageTone::Waiting { 128 } else { 255 });
    let (cx, cy) = (x + 11.0, y + STEP_H * 0.5);
    if state == StageTone::Done {
        draw_icon_check(p, cx, cy, 20.0, palette::accent());
    } else {
        let glyph = [
            "M3 5 H15 M3 10 H12 M3 15 H8 M14 16 L17 19 L22 13",
            "M12 3 V15 M7 10 L12 15 L17 10 M4 16 V20 H20 V16",
            "M12 3 L20 6 V11 C20 16 17 20 12 22 C7 20 4 16 4 11 V6 Z M8 12 L11 15 L16 10",
            "M12 3 L21 8 V16 L12 21 L3 16 V8 Z M3 8 L12 13 L21 8 M12 13 V21",
        ][i];
        let icon = [Icon::StepCheck, Icon::StepTransfer, Icon::StepVerify, Icon::StepPrepare][i];
        if !contour_icons::draw(p, icon, cx, cy, 22.0, ink) {
            super::widgets::tabler(p, cx, cy, 22.0, &[glyph], ink);
        }
    }
    let (tx, mut room) = (x + 38.0, w - 38.0);
    if state != StageTone::Current {
        let label = truncate_to_fit(p, Face::Regular, 15.0, stage_label(STAGES[i]), room);
        line(p, Face::Regular, 15.0, tx, cy, ink, &label);
        return;
    }
    let fraction = stage_fraction(progress);
    let percent = format!("{}%", (fraction * 100.0) as u32);
    let percent_w = p.measure(Face::SemiBold, 14.0, &percent);
    line(p, Face::SemiBold, 14.0, x + w - percent_w, cy, ink, &percent);
    room -= percent_w + 12.0;
    let label = truncate_to_fit(p, Face::SemiBold, 15.0, stage_label(STAGES[i]), room);
    line(p, Face::SemiBold, 15.0, tx, cy - 9.5, ink, &label);
    let detail = super::widgets::format_progress_stats(progress, fraction).0;
    let detail = truncate_to_fit(p, Face::Regular, 13.0, &detail, room);
    line(p, Face::Regular, 13.0, tx, cy + 10.0, color::hex(0xffffff, 179), &detail);
}
const STEP_H: f32 = 52.0;

/// A card of the page below the player: its title and, at the right, `aside`.
fn card(p: &mut Ui, (x, y, w, h): (f32, f32, f32, f32), title: &str, aside: &str, ink: u32) {
    p.rounded(x, y, w, h, 12.0, color::hex(0xffffff, 26));
    let aside_w = p.measure(Face::Regular, 13.0, aside);
    line(p, Face::Regular, 13.0, x + w - 16.0 - aside_w, y + 27.2, ink, aside);
    let title = truncate_to_fit(p, Face::SemiBold, 16.0, title, w - 44.0 - aside_w);
    line(p, Face::SemiBold, 16.0, x + 16.0, y + 27.2, color::hex(0xffffff, 255), &title);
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

/// One line of text with its middle at `y`; returns its width.
fn line(p: &mut Ui, face: Face, size: f32, x: f32, y: f32, ink: u32, label: &str) -> f32 {
    p.text_line(face, size, 24.0, x, y - 12.0, ink, label)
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

    fn draw_added_row(
        &self, p: &mut Ui, (x, y, w): (f32, f32, f32), owner: &str, (name, version, file): &Item,
    ) {
        let white = color::hex(0xffffff, 255);
        if let Some((kind, file)) = file {
            self.with_installed_pack_display(owner, *kind, file, |_, _, art| {
                super::pack_catalog::draw_catalogue_tile(p, (x, y, 43.0), name, art.into(), false, 5.0, 5.0);
            });
        } else {
            p.rounded(x, y, 43.0, 43.0, 5.0, color::hex(0x3d3549, 255));
            let initials: String =
                name.chars().filter(|c| c.is_alphanumeric()).take(2).collect::<String>().to_uppercase();
            center(p, x + 21.5, y + 10.0, 39.0, 15.0, Face::SemiBold, white, &initials);
        }
        let name = truncate_to_fit(p, Face::SemiBold, 15.0, name, w - 54.0);
        let version = truncate_to_fit(p, Face::Regular, 12.0, version, w - 54.0);
        p.text_line(Face::SemiBold, 15.0, 22.0, x + 55.0, y, white, &name);
        p.text_line(Face::Regular, 12.0, 20.0, x + 55.0, y + 21.0, color::hex(0xffffff, 179), &version);
    }

    /// What the player put into a profile, with how many of it are mods. What ships with
    /// Meridian isn't theirs, so plain Vanilla has nothing here.
    pub(super) fn added_items(&self, owner: &str) -> (Vec<Item>, usize) {
        use super::ProfileContent::{Packs, Shaders};
        use horizon_client_render::pack_browser::read_installed_display;
        let mut items: Vec<_> = self.backend.mods(owner).into_iter()
            .filter(|m| m.enabled && !m.builtin)
            .map(|m| (m.info.name, m.info.version, None))
            .collect();
        let mods = items.len();
        if let Some(root) = &self.pack_root {
            for (kind, label) in [(Packs, tr("Pack")), (Shaders, tr("Shader"))] {
                let Some(pack) = super::pack_kind::PackKind::from_content(kind) else { continue };
                let dir = crate::launcher_backend::profile_dir(root, owner).join(pack.folder());
                items.extend(Self::installed_files(root, owner, kind).into_iter().map(|file| {
                    let name = read_installed_display(&dir.join(&file)).map(|d| d.title);
                    let plain = || file.rsplit_once('.').map_or(&*file, |(stem, _)| stem).to_owned();
                    (name.unwrap_or_else(plain), label.to_owned(), Some((kind, file)))
                }));
            }
        }
        (items, mods)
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
        let items = self.added_items(&owner);
        self.first_download = Some(FirstDownload::with_profile(
            owner.clone(),
            profile.name.clone(),
            items,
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
            return self.share_command(c, &job.share, &job.owner, &job.name, job.mods);
        }
        let Some(job) = self.first_download.as_mut() else {
            return None;
        };
        match (job.sheet, command) {
            (Sheet::None, Command::Share) => {
                job.share = Default::default();
                job.sheet = Sheet::Share;
            }
            (Sheet::None, Command::Steps) => job.show_steps(Instant::now(), self.motion.on.get()),
            (Sheet::None, Command::GitHub) => return Some(Action::OpenUrl(super::SOURCE_CODE.into())),
            (Sheet::None, Command::Discord) => return Some(auth::meridian_discord_action()),
            (Sheet::None, Command::Minimize) => self.install_modal_open = false,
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

    /// Draws the first download over the page as it comes up or goes down, or, with `covering`, in
    /// the page's place once it is up. A page it hides must not be drawn: its pictures and this
    /// screen's cover don't fit in the atlas together.
    pub(super) fn draw_first_download_screen(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        setup: &Setup,
        (x, y, w, bottom): (f32, f32, f32, f32),
        covering: bool,
    ) -> bool {
        let (ui_w, ui_h) = (ui.ro().w, ui.ro().h);
        if ui_h <= ui_w || !self.phone_first_download_active() {
            return false;
        }
        let (Some(job), Setup::Running(progress)) = (&self.first_download, setup) else {
            return false;
        };
        let open = self.install_modal_open.then_some(());
        let Some(frame) = job.screen_motion.frame(open, Instant::now(), self.motion.on.get()) else {
            job.page.set(0.0);
            return false;
        };
        let up = frame.actionable();
        if covering && !up {
            return false;
        }
        *self.last_dialog.borrow_mut() = None;
        hits.clear();
        let start = super::motion::mark(ui);
        self.draw_first_download(ui, hits, job, progress, (ui_w, ui_h, x, y, w, bottom), up);
        super::motion::shape(ui, start, 1.0, 0.0, frame.slide(ui_h), 1.0, 0.0, 0.0);
        if !up { hits.clear(); }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_first_download(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        job: &FirstDownload,
        progress: &Progress,
        (ui_w, ui_h, x, y, w, bottom): (f32, f32, f32, f32, f32, f32),
        up: bool,
    ) {
        let h = (bottom - y).max(1.0);
        let center_x = x + w * 0.5;
        // The header buttons are static taps; never move them up through a real cutout.
        let header = player_header_top(y, self.portrait_static_top()) + 29.3;
        let inset = (w * 0.0625).min(24.0);
        let left = x + inset;
        let right = x + w - inset;
        // The gesture bar lies over the card; a row of buttons stands under it.
        let player_bottom = if ui_h - bottom < 40.0 { ui_h } else { bottom };
        let g = player_layout(header + 28.8, player_bottom, right - left);
        // The page goes on below the player: the steps, then what the player added.
        const SHOWN_MODS: usize = 4;
        let steps_h = 52.0 + STEP_H * 4.0 + 8.0;
        let mods_h = 52.0 + 52.0 * job.items.len().min(SHOWN_MODS) as f32 + 8.0;
        let end = g.card + steps_h + if job.items.is_empty() { 0.0 } else { 16.0 + mods_h };
        job.page_max.set((end + 16.0 - bottom).max(0.0));
        let page = job.page_at(Instant::now());
        let g = g.scrolled(page);
        let mods_top = g.card + steps_h + 16.0;
        // Below this line the page scrolls. Once the name is above it, the header shows it.
        let head = header + 38.7;
        let compact = ((head - g.status - 8.0) / 16.0).clamp(0.0, 1.0);
        let download = self.backend.setup_download();
        let enabled = matches!(
            download,
            Some(SetupDownload::Paused | SetupDownload::Downloading)
        );
        let white = color::hex(0xffffff, 255);
        let muted = color::hex(0xffffff, 179);
        let current = stage_index(progress.stage);
        let at = |f: f32| left + (right - left) * f;
        let (link, share) = (9.7, 60.1);
        if let Some(p) = ui.paint() {
            let tint = self.cover_tint(&job.owner);
            super::home::phone_album_backdrop(p, ui_w, 0.0, ui_h, tint);
            // Coming up, it shares the atlas with the page behind it.
            let cap = if up { 512 } else { 256 };
            self.with_profile_art(&job.owner, |art, circle| {
                p.profile_album_cover(art, center_x - g.art_w * 0.5, g.art_y, g.art_w, circle, cap);
            });

            let fraction = stage_fraction(progress);
            let percent = format!("{}%", (fraction * 100.0) as u32);
            let percent_w = p.measure(Face::SemiBold, 16.0, &percent);
            line(p, Face::SemiBold, 16.0, right - percent_w, (g.title + g.status) * 0.5, white, &percent);
            let room = (right - left - percent_w - 16.0).max(1.0);
            let name = truncate_to_fit(p, Face::SemiBold, 20.0, &job.name, room);
            line(p, Face::SemiBold, 20.0, left, g.title, white, &name);
            let stage = truncate_to_fit(p, Face::Regular, 16.0, status(progress, download), room);
            line(p, Face::Regular, 16.0, left, g.status, muted, &stage);

            progress_bar(p, progress, left, g.bar - 1.5, right - left, 3.0);
            let dot = at(fraction).clamp(left + 4.25, right - 4.25);
            p.rounded(dot - 4.25, g.bar - 4.25, 8.5, 8.5, 4.25, white);
            line(p, Face::Regular, 12.0, left, g.time, muted, &job.elapsed(Instant::now()));
            let pending = if download == Some(SetupDownload::Paused) {
                tr("Paused").to_owned()
            } else {
                job.remaining(progress, download, Instant::now()).map_or_else(
                    || tr("Estimating…").to_owned(), |time| format!("~{}", clock(time)))
            };
            let tw = p.measure(Face::Regular, 12.0, &pending);
            line(p, Face::Regular, 12.0, right - tw, g.time, muted, &pending);

            // Keep the row's silhouette through non-interruptible checks/verification/prep.
            let glyph = download.unwrap_or(SetupDownload::Pausing);
            let disabled = color::hex(0xffffff, 89);
            if !contour_icons::draw(p, Icon::Shuffle, left + 12.4, g.action, 27.0, disabled) {
                super::widgets::tabler(
                    p, left + 12.4, g.action, 23.0,
                    &["M3 7 H6 L16 17 H21 M17 13 L21 17 L17 21",
                      "M3 17 H6 L9 14 M13 10 L16 7 H21 M17 3 L21 7 L17 11"],
                    disabled,
                );
            }
            for (icon, f, next) in [(Icon::Previous, 0.258, false), (Icon::Next, 0.742, true)] {
                if !contour_icons::draw(p, icon, at(f), g.action, 30.0, disabled) {
                    skip_icon(p, at(f), g.action, next, disabled);
                }
            }
            if !contour_icons::draw(p, Icon::Repeat, right - 12.1, g.action, 27.0, disabled) {
                super::widgets::tabler(
                    p, right - 12.1, g.action, 23.0,
                    &["M4 11 V8 C4 7 5 6 6 6 H20 M16 2 L20 6 L16 10",
                      "M20 13 V16 C20 17 19 18 18 18 H4 M8 14 L4 18 L8 22"],
                    disabled,
                );
            }
            let radius = PLAY_D * 0.5;
            p.rounded(center_x - radius, g.action - radius, PLAY_D, PLAY_D, radius,
                color::hex(0xffffff, if enabled { 255 } else { 125 }));
            transfer_icon(p, center_x, g.action, 28.0, glyph, color::hex(0x121212, 255));

            super::home::news_github_mark(p, left + link - 10.0, g.footer - 10.0, 20.0, white);
            if w >= 220.0 {
                auth::draw_meridian_discord(p, left + share, g.footer, 22.0, white);
                super::phone_detail::draw_share(p, right - share, g.footer, 22.0, white);
            }
            let list = if job.items.is_empty() { disabled } else { white };
            if !contour_icons::draw(p, Icon::ModList, right - link, g.footer, 22.0, list) {
                for dy in [-6.0, 0.0, 6.0] {
                    p.rounded(right - link - 10.0, g.footer + dy, 20.0, 2.0, 1.0, list);
                }
            }

            let step = trf("Stage {n} of 4", &[("n", &(current + 1).to_string())]);
            card(p, (x + 16.0, g.card, w - 32.0, steps_h), tr("Preparing"), &step, muted);
            for i in 0..STAGES.len() {
                step_row(p, i, progress, x + 32.0, g.card + 52.0 + STEP_H * i as f32, w - 64.0);
            }
            if !job.items.is_empty() && mods_top < ui_h {
                card(p, (x + 16.0, mods_top, w - 32.0, mods_h), tr("Installed"), tr("Show all"), white);
                for (i, row) in job.items.iter().take(SHOWN_MODS).enumerate() {
                    self.draw_added_row(p, (x + 32.0, mods_top + 52.0 + 52.0 * i as f32, w - 64.0), &job.owner, row);
                }
            }

            // The header lies over what scrolls under it: unseen until the name stands in it.
            if page > 0.0 {
                let ink = super::home::phone_album_ink(tint);
                let end = palette::mix(palette::page(), ink, head / ui_h.max(1.0));
                super::desktop::fade(p, 0.0, 0.0, ui_w, head, 0.0, ink, palette::mix(ink, end, compact), false);
            }
            let ink = color::with_alpha(white, 1.0 - compact);
            if compact < 1.0 {
                center(p, center_x, header - 20.0, w - 108.0, 12.0, Face::Regular, ink, tr("Preparing profile"));
                let game = format!("Minecraft {}", self.backend.profile_game(&job.owner));
                center(p, center_x, header - 4.0, w - 108.0, 13.5, Face::SemiBold, ink, &game);
                draw_icon_chevron(p, x + 32.4, header + 1.3, 32.0, ink, false);
                for dy in [-7.5, 0.0, 7.5] {
                    p.rounded(x + w - 33.7, header + dy - 1.6, 3.2, 3.2, 1.6, ink);
                }
            }
            if compact > 0.0 {
                let ink = color::with_alpha(white, compact);
                let name = truncate_to_fit(p, Face::SemiBold, 16.0, &job.name, w - 96.0);
                line(p, Face::SemiBold, 16.0, x + 16.0, header - 5.2, ink, &name);
                let stage = truncate_to_fit(p, Face::Regular, 14.0, status(progress, download), w - 96.0);
                line(p, Face::Regular, 14.0, x + 16.0, header + 14.8, color::with_alpha(white, 0.7 * compact), &stage);
                let alpha = if enabled { compact } else { 0.49 * compact };
                transfer_icon(p, x + w - 37.0, header + 3.8, 24.0, glyph, color::with_alpha(white, alpha));
                p.rounded(0.0, head - 2.0, ui_w, 2.0, 0.0, color::with_alpha(white, 0.27 * compact));
                p.rounded(0.0, head - 2.0, ui_w * fraction, 2.0, 0.0, ink);
            }
        }
        let Some(frame) = job.sheet_motion.frame((job.sheet != Sheet::None).then_some(job.sheet), Instant::now(), self.motion.on.get()) else {
            if compact < 0.5 {
                hit(hits, Command::Minimize, x + 8.0, header - 24.0, 48.0, 48.0);
                hit(hits, Command::More, x + w - 56.0, header - 24.0, 48.0, 48.0);
            } else if enabled {
                hit(hits, Command::PauseResume, x + w - 61.0, header - 21.5, 48.0, 48.0);
            }
            // Only what can be seen between the header and the screen's end takes taps.
            let mut tap = |command, hx, hy: f32, hw, hh: f32| {
                let (top, end) = (hy.max(head), (hy + hh).min(ui_h));
                if end - top >= 8.0 { hit(hits, command, hx, top, hw, end - top); }
            };
            for (command, cx) in [(Command::GitHub, left + link), (Command::Discord, left + share),
                (Command::Share, right - share), (Command::Mods, right - link)] {
                if command == Command::Mods && job.items.is_empty() { continue; }
                if w >= 220.0 || matches!(command, Command::GitHub | Command::Mods) {
                    tap(command, cx - 24.0, g.footer - 24.0, 48.0, 48.0);
                }
            }
            if enabled {
                let radius = PLAY_D * 0.5;
                tap(Command::PauseResume, center_x - radius, g.action - radius, PLAY_D, PLAY_D);
            }
            if page + 1.0 < job.page_max.get() {
                tap(Command::Steps, x + 16.0, g.card, w - 32.0, steps_h);
            }
            if !job.items.is_empty() { tap(Command::Mods, x + 16.0, mods_top, w - 32.0, mods_h); }
            return;
        };
        let start_hits = hits.len();
        if frame.kind == Sheet::Share {
            self.draw_share_sheet(
                ui, hits, &job.share, &job.owner, &job.name, job.mods, (ui_w, ui_h, x, y, w, bottom),
                (frame.shown, frame.scrim, frame.actionable()),
                |c| ButtonId::FirstDownload(if c == super::phone_share::Command::Close { Command::CloseSheet } else { Command::Poster(c) }),
            );
            return;
        }
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, ui_w, ui_h, 0.0, color::hex(0x000000, (154.0 * frame.scrim).round() as u8));
        }
        if frame.kind == Sheet::ConfirmCancel {
            let start = super::motion::mark(ui);
            hit(hits, Command::CloseSheet, x, y, w, h);
            draw_question(
                ui, hits, (x + 16.0, y, w - 32.0, h), tr("Cancel preparation?"), "",
                (ButtonId::FirstDownload(Command::ConfirmCancel), Tone::Answer, tr("Cancel preparation")),
                (ButtonId::FirstDownload(Command::CloseSheet), tr("Keep preparing")),
            );
            super::motion::shape(ui, start, frame.shown, 0.0, 0.0, 1.0, 0.0, 0.0);
            if !frame.actionable() { hits.truncate(start_hits); }
            return;
        }
        let sheet_h = match frame.kind {
            Sheet::Mods => (106.0 + 52.0 * job.items.len() as f32).min(h * 0.64),
            _ if job.items.is_empty() => 161.0,
            _ => 217.0,
        };
        let rest_top = bottom - sheet_h;
        let travel = ui_h - rest_top;
        let top = rest_top + frame.slide(travel);
        if let Some(p) = ui.paint() {
            p.rounded(0.0, top, ui_w, travel + 20.0, 20.0, color::hex(0x202020, 255));
            p.rounded(center_x - 19.0, top + 11.0, 38.0, 4.0, 2.0, color::hex(0xffffff, 72));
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
                        tr("Installed"),
                    );
                    let sub = format!("{}  \u{00b7}  {}", job.name, job.items.len());
                    let sub = truncate_to_fit(p, Face::Regular, 13.0, &sub, w - 36.0);
                    p.text_line(Face::Regular, 13.0, 23.0, x + 18.0, top + 57.0, muted, &sub);
                    let rows = ((sheet_h - 100.0) / 52.0).floor().max(0.0) as usize;
                    let first = job.mod_scroll.min(job.items.len().saturating_sub(rows));
                    for (i, row) in job.items.iter().skip(first).take(rows).enumerate() {
                        self.draw_added_row(p, (x + 18.0, top + 90.0 + 52.0 * i as f32, w - 36.0), &job.owner, row);
                    }
                }
            }
            // The profile's own menu, with what can be done while it is being prepared.
            Sheet::More => {
                if let Some(p) = ui.paint() {
                    let (cover_y, tx) = (top + 32.5, x + 76.0);
                    self.draw_cover(p, &job.owner, x + 16.0, cover_y, 48.0);
                    let title = truncate_to_fit(p, Face::SemiBold, 16.0, &job.name, w - 92.0);
                    p.text_line(Face::SemiBold, 16.0, 25.0, tx, cover_y + 2.5, white, &title);
                    let game = format!("Minecraft {}", self.backend.profile_game(&job.owner));
                    p.text_line(Face::Regular, 13.0, 18.0, tx, cover_y + 27.5, palette::value(), &game);
                    p.rounded(0.0, top + 96.0, ui_w, 1.0, 0.0, color::hex(0x404040, 255));
                }
                for (i, (command, icon, label)) in [
                    (Command::Mods, Icon::ModList, tr("Installed")),
                    (Command::AskCancel, Icon::Close, tr("Cancel preparation")),
                ].into_iter().skip(usize::from(job.items.is_empty())).enumerate() {
                    let ry = top + 97.0 + 56.0 * i as f32;
                    let on = command != Command::AskCancel || can_cancel(progress);
                    let dim = color::hex(0xffffff, 89);
                    if let Some(p) = ui.paint() {
                        contour_icons::draw(p, icon, x + 28.0, ry + 28.0, 25.0, if on { palette::value() } else { dim });
                        let label = truncate_to_fit(p, Face::Regular, 16.0, label, w - 68.0);
                        p.text_line(Face::Regular, 16.0, 56.0, x + 52.0, ry, if on { white } else { dim }, &label);
                    }
                    if on { hit(hits, command, x + 16.0, ry, w - 32.0, 56.0); }
                }
            }
            // Drawn above, as a question.
            Sheet::ConfirmCancel => {}
            Sheet::None | Sheet::Share => {}
        }
        if !frame.actionable() { hits.truncate(start_hits); }
    }
}
