//! Portrait Profiles search is its own local page, not a filter on the list underneath.
use super::{
    ButtonId, Canvas, Face, HitRect, MobileLauncher, Profile, color,
    desktop::LibraryList, palette, phone_dock, tr, truncate_to_fit, widgets,
};

pub(super) struct Search {
    origin_scroll: f32,
    /// Height of the actual portrait surface at entry, before the keyboard.
    opened_height: f32,
    /// Resting body bounds captured before Android resizes for the keyboard.
    opened_viewport: (f32, f32),
    #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
    ticket: u64,
    pub(super) query: String,
    pub(super) focused: bool,
}

/// Return the existing search header geometry for this viewport.
fn search_header(top: f32, bottom: f32) -> (bool, f32, f32) {
    let short = bottom - top < 200.0;
    let center_y = top + if short { 26.0 } else { 28.0 };
    let divider = center_y + if short { 26.0 } else { 38.0 };
    (short, center_y, divider)
}

fn empty_state_y(body: f32, bottom: f32, short: bool) -> f32 {
    ((body + bottom) * 0.5 - if short { 31.0 } else { 27.0 }).max(body)
}

fn empty_state_layout(
    body: f32, bottom: f32, short: bool, resting_viewport: Option<(f32, f32)>,
) -> Option<(f32, bool)> {
    let available = bottom - body;
    if available < 32.0 { return None; }
    let show_hint = available >= 64.0;
    let y = if let Some((resting_top, resting_bottom)) = resting_viewport {
        let (resting_short, _, resting_divider) = search_header(resting_top, resting_bottom);
        let text_height = if show_hint { 43.0 + 20.0 } else { 32.0 };
        empty_state_y(resting_divider + 4.0, resting_bottom, resting_short)
            .clamp(body, bottom - text_height)
    } else {
        empty_state_y(body, bottom, short)
    };
    Some((y, show_hint))
}

impl Search {
    pub(super) fn hide_chrome(&self, width: f32, height: f32) -> bool {
        // A docked keyboard may resize the surface or shorten the normal text viewport.
        // Focus alone is not evidence: Android Back can hide the IME yet keep the caret.
        height < width || height < 330.0 || height < self.opened_height - 72.0
    }
}

impl MobileLauncher {
    #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
    #[doc(hidden)]
    pub fn android_profile_search_ime_ticket(&self) -> Option<u64> {
        self.phone_profile_search.as_ref().map(|s| s.ticket)
    }

    #[doc(hidden)]
    pub fn release_android_profile_search_ime(&mut self) -> bool {
        self.phone_profile_search.as_mut().is_some_and(|s| std::mem::take(&mut s.focused))
    }

    pub(super) fn enter_phone_profile_search(&mut self, width: f32, height: f32) -> bool {
        #[cfg(test)]
        let android = self.test_android_profile_search;
        #[cfg(not(test))]
        let android = cfg!(target_os = "android");
        if !android || height <= width || !self.profiles_page()
            || self.phone_profile_search.is_some() || self.library.search_open
        {
            return false;
        }
        #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
        {
            self.phone_profile_search_ticket = self.phone_profile_search_ticket.wrapping_add(1);
        }
        let safe = self.safe;
        let safe_bottom = height - safe.bottom;
        let dock_edge = if self.android_add_sheet_enabled() && width < 600.0 && height >= 300.0 {
            phone_dock::android_dock_edge(height, safe_bottom, self.android_dock_bottom)
        } else {
            safe_bottom
        };
        let dock_height = if height < 300.0 { 46.0 } else { phone_dock::resting_dock_height(height) };
        let mini_height = if phone_dock::mini_fits(width - safe.left - safe.right, safe_bottom - safe.top) {
            phone_dock::MINI_STRIP_HEIGHT
        } else {
            0.0
        };
        let opened_bottom = dock_edge - dock_height - mini_height - 8.0;
        self.phone_profile_search = Some(Search {
            origin_scroll: self.feed_scroll.replace(0.0),
            opened_height: height,
            opened_viewport: (safe.top, opened_bottom),
            #[cfg(any(test, all(target_os = "android", feature = "offline-qa")))]
            ticket: self.phone_profile_search_ticket,
            query: String::new(),
            focused: true,
        });
        true
    }

    pub(super) fn leave_phone_profile_search(&mut self) -> bool {
        let Some(search) = self.phone_profile_search.take() else {
            return false;
        };
        self.feed_scroll.set(search.origin_scroll);
        true
    }

    pub(super) fn draw_phone_profile_search(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, search: &Search, profiles: &[Profile],
        bottom: f32,
    ) {
        self.mod_lists.set(None);
        self.mod_pages.set([1, 1]);
        self.feed_limit.set(0.0);
        let (width, height) = (ui.ro().w, ui.ro().h);
        let safe = self.safe;
        let (left, top, right) = (safe.left, safe.top, width - safe.right);
        // Native A14 comparison: move the chrome toward the status inset and keep
        // the field optically slim without shrinking the existing touch targets.
        const TAP: f32 = 44.0;
        let (short, cy, divider) = search_header(top, bottom);
        let margin = if right - left < 210.0 { 4.0 } else { 13.0 };
        let back = HitRect {
            id: ButtonId::ToggleProfileSearch,
            x: left + margin, y: cy - TAP / 2.0, w: TAP, h: TAP,
        };
        let start = back.x + TAP + 11.0;
        let end = right - 16.0;
        let clear = !search.query.is_empty() && end - start >= 2.0 * TAP;
        let input = HitRect {
            id: ButtonId::FocusProfileSearch, x: start, y: back.y,
            w: end - start - if clear { TAP } else { 0.0 }, h: TAP,
        };
        if let Some(p) = ui.paint() {
            widgets::draw_icon_chevron_x(p, back.x + TAP * 0.5, cy, 30.0, palette::text(), true);
            p.rounded(start, cy - 16.0, end - start, 32.0, 4.0, color::hex(0x2a2a2a, 255));
            p.rounded(0.0, divider, width, 2.0, 0.0, color::hex(0x000000, 72));
            let empty = search.query.is_empty();
            let (face, size, ink) = if empty {
                (Face::SemiBold, 13.0, color::hex(0xb3b3b3, 255))
            } else {
                (Face::Medium, 14.0, palette::text())
            };
            let mut text = if empty { tr("Search profiles") } else { &search.query };
            let room = (input.w - 20.0).max(0.0);
            if !empty && search.focused {
                while !text.is_empty() && p.measure(face, size, text) > room {
                    text = &text[text.chars().next().unwrap().len_utf8()..];
                }
            }
            let fit = truncate_to_fit(p, face, size, text, room);
            p.text_line(face, size, TAP, start + 10.0, back.y, ink, &fit);
            if search.focused {
                let advance = if empty { -2.0 } else { p.measure(face, size, &fit) + 1.0 };
                p.rounded(start + 10.0 + advance, cy - 9.0, 1.0, 18.0, 0.0, palette::text());
            }
            if clear {
                widgets::draw_icon_search(p, end - 22.0, cy, 18.0, palette::text(), true);
            }
        }
        hits.extend([back, input]);
        if clear {
            hits.push(HitRect { id: ButtonId::ClearProfileSearch, x: end - TAP, y: back.y, w: TAP, h: TAP });
        }

        // A hidden filter never silently hides a match. Keep the real backend indices:
        // the shared renderer sorts these local results and can change their visual order.
        let needle = search.query.trim().to_lowercase();
        let (indices, matches): (Vec<usize>, Vec<Profile>) = if needle.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            profiles.iter().enumerate()
                .filter(|(_, profile)| profile.name.to_lowercase().contains(&needle))
                .map(|(index, profile)| (index, profile.clone()))
                .unzip()
        };
        let body = divider + 4.0;
        if matches.is_empty() {
            // Match the unfocused welcome anchor while the keyboard has room for it.
            // No-match copy still follows the current result viewport.
            let resting_viewport = (needle.is_empty() && search.hide_chrome(width, height))
                .then_some(search.opened_viewport);
            if let Some((y, show_hint)) = empty_state_layout(body, bottom, short, resting_viewport)
                && let Some(p) = ui.paint()
            {
                let (title, hint) = if needle.is_empty() {
                    (tr("Find a profile"), tr("Search your launch profiles by name."))
                } else {
                    (tr("No matching profiles"), tr("Try a different profile name."))
                };
                let w = right - left - 32.0;
                let size = if w < 250.0 { 20.0 } else { 25.0 };
                let center = (left + right) * 0.5;
                let title = truncate_to_fit(p, Face::SemiBold, size, title, w);
                let x = center - p.measure(Face::SemiBold, size, &title) * 0.5;
                p.text_line(Face::SemiBold, size, 32.0, x, y, palette::text(), &title);
                if show_hint {
                    let hint = truncate_to_fit(p, Face::Regular, 14.0, hint, w);
                    let x = center - p.measure(Face::Regular, 14.0, &hint) * 0.5;
                    p.text_line(Face::Regular, 14.0, 20.0, x, y + 43.0, palette::muted(), &hint);
                }
            }
        } else if body < bottom {
            let first = hits.len();
            self.draw_library_list(ui, hits, &matches, LibraryList {
                phone: true, x: left + 14.0, w: right - left - 28.0,
                top: body, bottom, compact: false, filters: false, row_h: 86.0,
            });
            for hit in &mut hits[first..] {
                if let ButtonId::SelectProfile(index) = &mut hit.id {
                    *index = indices[*index];
                }
            }
        }
    }
}

#[cfg(test)]
mod empty_state_tests {
    use super::{empty_state_layout, search_header};

    #[test]
    fn a14_opening_ime_does_not_move_the_welcome_copy_when_it_fits() {
        // 1080x2408 at 2.8125x, with the launcher dock and mini-player resting
        // below the results and the Samsung keyboard occupying the bottom 1000 px.
        let top = 34.0;
        let resting_bottom = 856.0 - 6.0 - 69.0 - 56.0 - 8.0;
        let ime_bottom = 498.0;
        let (short, _, divider) = search_header(top, resting_bottom);
        let (ime_short, _, ime_divider) = search_header(top, ime_bottom);
        let resting = empty_state_layout(divider + 4.0, resting_bottom, short, None).unwrap();
        let ime = empty_state_layout(ime_divider + 4.0, ime_bottom, ime_short, Some((top, resting_bottom))).unwrap();
        assert_eq!(resting, (383.5, true));
        assert_eq!(ime, resting);
        assert_eq!(
            empty_state_layout(ime_divider + 4.0, ime_bottom, ime_short, None),
            Some((274.0, true)),
            "no-match placement remains based on the smaller visible area",
        );
    }

    #[test]
    fn short_keyboard_viewports_keep_visible_text_above_the_keyboard() {
        let top = 24.0;
        let resting = Some((top, 620.0));
        for (bottom, expected) in [
            (286.0, Some((223.0, true))),
            (140.0, Some((108.0, false))),
            (105.0, None),
        ] {
            let (short, _, divider) = search_header(top, bottom);
            assert_eq!(empty_state_layout(divider + 4.0, bottom, short, resting), expected);
        }
    }
}
