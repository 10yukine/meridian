//! Android portrait, profile-scoped installed search. No registry or install action.
use super::*;
use std::cell::Cell;

use super::phone_search_motion::{Pull, SPRING_SECS, TRAVEL, settle_spring};
const REVEAL_SECS: f32 = 0.18;
const CLOSE_SECS: f32 = 0.30;

// A quiet ease-in-out: no instant jump at dismissal, no overshoot at rest.
fn close_glide(start: f32, elapsed: f32) -> f32 {
    let t = (elapsed / CLOSE_SECS).clamp(0.0, 1.0);
    let remaining = 1.0 - t;
    start * remaining * remaining * (1.0 + 2.0 * t)
}

#[derive(Clone, Copy)]
enum SettleKind { Pull, Close }
impl SettleKind {
    fn duration(self) -> f32 {
        match self {
            Self::Pull => SPRING_SECS,
            Self::Close => CLOSE_SECS,
        }
    }
}

#[derive(Default)]
pub(super) struct Reveal {
    pub(super) bounds: Cell<Option<(f32, f32, f32, f32)>>,
    pub(super) cover_scroll_limit: Cell<Option<f32>>,
    owner: Option<String>,
    gesture: Option<Gesture>,
    cover_drag: bool,
    swallow_cover_drag: bool,
    settle: Option<Settle>,
}

struct Gesture {
    profile: String,
    pull: Option<Pull>,
}

struct Settle {
    profile: String,
    start: f32,
    velocity: f32,
    at: Instant,
    kind: SettleKind,
}

#[derive(Default)]
pub(super) struct Search {
    owner: String,
    pub(super) scroll: Cell<f32>,
    limit: Cell<f32>,
    previous: Option<String>,
    safe_top: f32,
    opened: Option<Instant>,
}

impl MobileLauncher {
    pub(super) fn phone_installed_revealed(&self, id: &str) -> bool {
        self.phone_installed_reveal.owner.as_deref() == Some(id)
    }

    pub(super) fn phone_installed_entry_dragging(&self, id: &str) -> bool {
        self.phone_installed_reveal.gesture.as_ref()
            .is_some_and(|gesture| gesture.profile == id && gesture.pull.is_some())
    }

    pub(super) fn phone_installed_reveal_fraction(&self, id: &str) -> f32 {
        let state = &self.phone_installed_reveal;
        if let Some(pull) = state.gesture.as_ref()
            .filter(|gesture| gesture.profile == id)
            .and_then(|gesture| gesture.pull.as_ref())
        {
            let position = pull.position();
            return (if self.motion.on.get() { position } else { position.min(TRAVEL) }) / TRAVEL;
        }
        let target = if self.phone_installed_revealed(id) { TRAVEL } else { 0.0 };
        let Some(settle) = state.settle.as_ref().filter(|s| s.profile == id) else {
            return target / TRAVEL;
        };
        if !self.motion.on.get() { return target / TRAVEL; }
        let elapsed = settle.at.elapsed().as_secs_f32();
        let position = match settle.kind {
            SettleKind::Pull => settle_spring(settle.start, target, settle.velocity, elapsed),
            SettleKind::Close => close_glide(settle.start, elapsed),
        };
        position / TRAVEL
    }

    pub(super) fn phone_installed_reveal_animating(&self) -> bool {
        self.motion.on.get() && self.phone_installed_reveal.settle.as_ref().is_some_and(|s| {
            s.at.elapsed().as_secs_f32() < s.kind.duration()
        })
    }

    fn close_phone_search_entry(&mut self, id: &str) {
        // Transfer the currently painted offset from scroll to the reveal settle.
        // The entry is logically closed and cannot be tapped throughout the glide.
        let scroll = self.feed_scroll.get().min(self.feed_limit.get());
        let start = (self.phone_installed_reveal_fraction(id) * TRAVEL - scroll).max(0.0);
        self.phone_installed_reveal = Reveal::default();
        self.feed_scroll.set(0.0);
        self.phone_installed_reveal.settle = (self.motion.on.get() && start > 0.0).then(|| Settle {
            profile: id.to_owned(), start, velocity: 0.0, at: Instant::now(), kind: SettleKind::Close,
        });
    }

    pub(super) fn apply_phone_search_cover_scroll(&mut self, next: f32) -> bool {
        if self.route != Route::Home || !self.profile_detail || self.phone_installed.is_some() {
            return false;
        }
        if self.phone_installed_reveal.swallow_cover_drag {
            return true;
        }
        if self.phone_installed_revealed(&self.backend.selected_profile())
            && self.phone_installed_reveal.cover_scroll_limit.get()
                .is_some_and(|limit| next > limit)
        {
            let dragging = self.phone_installed_reveal.cover_drag;
            let id = self.backend.selected_profile();
            self.close_phone_search_entry(&id);
            // The swipe that hid the entry is already consumed. A new swipe can scroll.
            self.phone_installed_reveal.swallow_cover_drag = dragging;
            return true;
        }
        false
    }

    pub(super) fn arm_phone_detail_pull(&mut self, (x, y): (f32, f32)) {
        let profile = self.backend.selected_profile();
        self.phone_installed_reveal.cover_drag = self.route == Route::Home && self.profile_detail
            && self.phone_installed.is_none()
            && self.phone_installed_revealed(&profile)
            && self.phone_installed_reveal.cover_scroll_limit.get().is_some();
        let arm = self.phone_installed_reveal.bounds.get().is_some_and(|(left, top, w, h)| {
            x >= left && x < left + w && y >= top && y < top + h
        }) && self.feed_scroll.get() <= 1.0 && self.route == Route::Home && self.profile_detail
            && self.phone_installed.is_none() && !self.phone_installed_revealed(&profile);
        self.phone_installed_reveal.gesture = arm.then_some(Gesture { profile, pull: None });
    }

    pub fn finish_phone_detail_pull_with_offset(&mut self, released: bool, dx: f32, dy: f32) {
        // The host reports the final lift position even when no final Move arrived.
        // Feed it to a captured sheet grip, never to the background scroll.
        if released && let Some(flow) = &mut self.phone_profile_create {
            flow.track_grip(dx, dy);
        }
        if released { self.track_phone_cape_grip(dx, dy); }
        if released && (dx != 0.0 || dy != 0.0)
            && self.phone_installed_reveal.gesture.as_ref().is_some_and(|g| g.pull.is_some()) {
            self.pull_phone_installed(dx, dy);
        }
        self.finish_phone_detail_pull(released);
    }

    pub fn finish_phone_detail_pull(&mut self, released: bool) {
        self.finish_phone_cape_grip(released);
        if let Some(flow) = &mut self.phone_profile_create
            && flow.finish_grip(released, self.motion.on.get())
        {
            self.phone_profile_create = None;
        }
        self.phone_installed_reveal.cover_drag = false;
        self.phone_installed_reveal.swallow_cover_drag = false;
        let Some(Gesture { profile, pull: Some(pull) }) = self.phone_installed_reveal.gesture.take() else { return };
        if self.route != Route::Home || !self.profile_detail || self.phone_installed.is_some()
            || self.backend.selected_profile() != profile
        {
            return;
        }
        self.phone_installed_reveal.owner = pull.opens(released).then(|| profile.clone());
        let now = Instant::now();
        self.phone_installed_reveal.settle = self.motion.on.get().then(|| Settle {
            profile, start: pull.position(), velocity: if released { pull.speed_at(now) } else { 0.0 },
            at: now, kind: SettleKind::Pull,
        });
    }

    pub(super) fn pull_phone_installed(&mut self, dx: f32, dy: f32) -> bool {
        let Some(mut gesture) = self.phone_installed_reveal.gesture.take() else { return false };
        if self.route != Route::Home || !self.profile_detail || self.phone_installed.is_some()
            || self.backend.selected_profile() != gesture.profile {
            return false;
        }
        let now = Instant::now();
        if let Some(pull) = &mut gesture.pull {
            pull.advance(dy, now);
        } else {
            // The host crosses touch slop first. Decide the axis once, then never leak
            // a reversal to the album scroll. A horizontal swipe leaves a settle alone.
            if !dx.is_finite() || !dy.is_finite() || dy <= 0.0 || dy < 1.5 * dx.abs() {
                return false;
            }
            let start = self.phone_installed_reveal_fraction(&gesture.profile) * TRAVEL;
            let mut pull = Pull::grab(start, now);
            pull.advance(dy, now);
            self.phone_installed_reveal.settle = None;
            gesture.pull = Some(pull);
        }
        self.phone_installed_reveal.gesture = Some(gesture);
        true
    }

    pub(super) fn phone_installed_alpha(&self) -> f32 {
        self.phone_installed.as_ref().and_then(|s| s.opened)
            .map_or(1.0, |at| self.motion.ease(at, 0.0, REVEAL_SECS))
    }

    pub(super) fn enter_phone_installed(&mut self, from_reveal: bool) {
        if !self.android_add_sheet_enabled() || self.route != Route::Home || !self.profile_detail
            || self.phone_installed.is_some()
        {
            return;
        }
        let owner = self.backend.selected_profile();
        // A pull entry is valid only while it is revealed for this exact owner.
        // The explicit toolbar magnifier opens this page directly, without a pull.
        if (from_reveal && !self.phone_installed_revealed(&owner))
            || !self.backend.profiles().iter().any(|p| p.id == owner)
        {
            return;
        }
        // Preserve Find's fresh-on-open behavior for files changed outside the UI.
        // Active searches and Album then share the same invalidatable inventory.
        *self.phone_detail_all.files.borrow_mut() = None;
        let previous = self.installed_search.replace(String::new());
        self.phone_installed = Some(Search { owner, previous, safe_top: self.safe.top, opened: Some(Instant::now()), ..Search::default() });
        self.focus_phone_installed();
    }

    pub(super) fn focus_phone_installed(&mut self) {
        if self.phone_installed.is_none() { return; }
        if !self.installed_search_focused {
            self.installed_search_ime_generation = self.installed_search_ime_generation.wrapping_add(1);
        }
        self.installed_search_uses_android_ime = true;
        self.installed_search_focused = true;
    }

    pub(super) fn leave_phone_installed(&mut self) -> bool {
        let Some(state) = self.phone_installed.take() else { return false };
        self.installed_search = state.previous;
        self.installed_search_focused = false;
        self.installed_search_uses_android_ime = false;
        if self.phone_installed_revealed(&state.owner) {
            self.close_phone_search_entry(&state.owner);
        }
        // Direct entry never consumes the underlying detail's scroll, owner, or origin.
        true
    }

    pub(super) fn reset_phone_installed_scroll(&mut self) -> bool {
        let Some(state) = &mut self.phone_installed else { return false };
        state.scroll.set(0.0);
        true
    }

    pub(super) fn scroll_phone_installed(&mut self, dy: f32) -> bool {
        let Some(state) = &mut self.phone_installed else { return false };
        state.scroll.set((state.scroll.get() - dy).clamp(0.0, state.limit.get()));
        true
    }

    pub(super) fn draw_phone_installed(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        x: f32, y: f32, w: f32, bottom: f32,
    ) {
        let Some(state) = &self.phone_installed else { return };
        let y = y.max(state.safe_top + 6.0);
        let input = self.installed_search.as_deref().unwrap_or("");
        let field_x = x + 48.0;
        let header_h = 44.0;
        if w < 136.0 || bottom - y < header_h { return; }
        if let Some(p) = ui.paint() {
            p.rounded(0.0, 0.0, p.w, y + header_h + 10.0, 0.0, palette::page());
            widgets::tabler(p, x + 20.0, y + 22.0, 24.0,
                &["M15 3l-8 9 8 9"], palette::text());
            p.rounded(0.0, y + header_h + 9.0, p.w, 1.0, 0.0, palette::border_subtle());
        }
        hits.push(HitRect { id: ButtonId::BackPhoneInstalled, x, y, w: 44.0, h: header_h });
        self.draw_installed_search_field(ui, hits, field_x, y, w - 48.0, header_h, input);
        let top = y + header_h + 10.0;
        if top >= bottom || self.backend.selected_profile() != state.owner { return; }

        let query = input.trim().to_lowercase();
        let matches = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
        let files = self.installed_pack_inventory(&state.owner);
        let packs = files[0].iter()
            .filter(|name| self.installed_pack_matches(&state.owner, ProfileContent::Packs, name, &query))
            .collect::<Vec<_>>();
        let shaders = files[1].iter()
            .filter(|name| self.installed_pack_matches(&state.owner, ProfileContent::Shaders, name, &query))
            .collect::<Vec<_>>();
        let mods = if self.backend.profile_kind(&state.owner).is_vanilla() {
            Vec::new()
        } else {
            self.backend.mods(&state.owner)
        };
        let mut seen = std::collections::HashSet::new();
        let mods = mods.iter().filter(|m| matches(&m.info.name) && seen.insert(m.info.id.as_str())).collect::<Vec<_>>();
        let rh = phone_mod_actions::ROW;
        let heading = 31.0;
        let heights = [packs.len(), shaders.len(), mods.len()].map(|n| {
            if n == 0 { 0.0 } else { heading + n as f32 * rh }
        });
        let total: f32 = heights.into_iter().sum();
        let limit = (total - (bottom - top)).max(0.0);
        state.limit.set(limit);
        state.scroll.set(state.scroll.get().min(limit));
        let mut cy = top - state.scroll.get();
        let vertices = ui.paint().map(|p| p.batch.vertices.len());
        let first_hit = hits.len();
        for (group, label) in [tr("Packs"), tr("Shaders"), tr("Mods")].into_iter().enumerate() {
            if heights[group] == 0.0 { continue; }
            if cy + heading > top && cy < bottom && let Some(p) = ui.paint() {
                p.text_line(Face::SemiBold, 16.0, heading, x, cy, palette::text(), label);
            }
            cy += heading;
            if group == 2 {
                for pm in &mods {
                    if cy + rh > top && cy < bottom {
                        self.draw_phone_profile_mod_row(ui, hits, x, cy, w, rh, &state.owner, pm);
                    }
                    cy += rh;
                }
            } else {
                let kind = if group == 0 { ProfileContent::Packs } else { ProfileContent::Shaders };
                for name in if group == 0 { &packs } else { &shaders } {
                    if cy + rh > top && cy < bottom {
                        self.draw_installed_pack_row(ui, hits, (x, cy, w, rh), &state.owner, kind, name);
                    }
                    cy += rh;
                }
            }
        }
        if total == 0.0 && let Some(p) = ui.paint() {
            let (title, subtitle) = if query.is_empty() {
                (tr("Find in profile"), tr("No installed content yet"))
            } else {
                (tr("No matching installed content"), "")
            };
            let ty = (top + (bottom - top) * 0.48 - 22.0).max(top);
            let font = if bottom - top >= 100.0 { 22.0 } else { 16.0 };
            let fit = truncate_to_fit(p, Face::SemiBold, font, title, w);
            let tx = x + (w - p.measure(Face::SemiBold, font, &fit)) * 0.5;
            p.text_line(Face::SemiBold, font, 36.0, tx, ty, palette::text(), &fit);
            if !subtitle.is_empty() && ty + 60.0 <= bottom {
                let copy = truncate_to_fit(p, Face::Regular, 14.0, subtitle, w);
                let sx = x + (w - p.measure(Face::Regular, 14.0, &copy)) * 0.5;
                p.text_line(Face::Regular, 14.0, 24.0, sx, ty + 36.0, palette::muted(), &copy);
            }
        }
        widgets::clip_list(ui, hits, vertices, first_hit, x, top, w, bottom - top);
    }
}

#[cfg(test)]
mod close_glide_tests {
    use super::{CLOSE_SECS, close_glide};

    #[test]
    fn close_starts_continuously_and_finishes_at_exact_rest() {
        assert_eq!(close_glide(97.0, 0.0), 97.0);
        assert_eq!(close_glide(97.0, CLOSE_SECS), 0.0);
        assert_eq!(close_glide(97.0, CLOSE_SECS + 0.1), 0.0);
    }

    #[test]
    fn close_stays_visible_and_eases_to_rest_without_bounce() {
        let start = 104.0;
        assert!(close_glide(start, 0.075) > start * 0.8);
        assert_eq!(close_glide(start, CLOSE_SECS * 0.5), start * 0.5);
        for i in 0..100 {
            let elapsed = CLOSE_SECS * i as f32 / 100.0;
            let next = CLOSE_SECS * (i + 1) as f32 / 100.0;
            assert!(close_glide(start, elapsed) >= close_glide(start, next));
        }
    }
}
