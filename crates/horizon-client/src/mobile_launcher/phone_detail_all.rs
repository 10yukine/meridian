//! Installed-only All filter for Android portrait Detail.
use super::*;
use crate::launcher_backend::ProfileMod;
use std::sync::Arc;

const HEADING: f32 = 32.0;
type Files = [Vec<String>; 2];

const EMPTY_LINE: f32 = 22.0;
const EMPTY_GAP: f32 = 8.0;
const EMPTY_ACTION: f32 = 44.0;

fn empty_state_layout(
    top: f32, bottom: f32, requested_lines: usize, wants_action: bool,
) -> Option<(f32, usize, Option<f32>)> {
    let space = bottom - top;
    if space < EMPTY_LINE || requested_lines == 0 {
        return None;
    }
    // A short body gives up the gap before the button, then the text: the button says as much.
    let gap = (space - EMPTY_LINE - EMPTY_ACTION).clamp(0.0, EMPTY_GAP);
    let action = wants_action && space >= EMPTY_ACTION;
    let action_space = if action { gap + EMPTY_ACTION } else { 0.0 };
    let lines = requested_lines.min(2).min(((space - action_space) / EMPTY_LINE) as usize);
    let copy_height = EMPTY_LINE * lines as f32;
    let text_y = top + (space - copy_height - action_space) * 0.5;
    Some((text_y, lines, action.then_some(text_y + copy_height + gap)))
}

pub(super) fn draw_empty_state(
    ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
    (x, top, w, bottom): (f32, f32, f32, f32), title: &str,
    action: Option<(ButtonId, &str)>,
) {
    let room = (w - 32.0).max(1.0);
    let lines = widgets::wrap_lines(ui.ro(), Face::SemiBold, 15.0, title, room);
    let Some((text_y, count, action_y)) = empty_state_layout(top, bottom, lines.len(), action.is_some()) else {
        return;
    };
    if let Some(p) = ui.paint() {
        for (i, line) in lines.iter().take(count).enumerate() {
            let text = if i + 1 == count && lines.len() > count {
                format!("{line}…")
            } else {
                line.clone()
            };
            let fit = widgets::truncate_to_fit(p, Face::SemiBold, 15.0, &text, room);
            let width = p.measure(Face::SemiBold, 15.0, &fit);
            p.text_line(
                Face::SemiBold, 15.0, EMPTY_LINE, x + (w - width) * 0.5,
                text_y + i as f32 * EMPTY_LINE, palette::body(), &fit,
            );
        }
    }
    if let (Some((id, label)), Some(y)) = (action, action_y) {
        let width = (ui.ro().measure(Face::Medium, 14.0, label) + 32.0).max(124.0).min(room);
        widgets::draw_button(
            ui, hits, id, x + (w - width) * 0.5, y, width, EMPTY_ACTION, widgets::Tone::Secondary, label,
        );
    }
}

#[cfg(test)]
mod empty_state_tests {
    use super::*;

    #[test]
    fn centers_copy_and_action_in_the_visible_body() {
        assert_eq!(empty_state_layout(120.0, 320.0, 1, false), Some((209.0, 1, None)));
        assert_eq!(empty_state_layout(120.0, 320.0, 1, true), Some((183.0, 1, Some(213.0))));
        assert_eq!(empty_state_layout(120.0, 320.0, 2, true), Some((172.0, 2, Some(224.0))));
    }

    #[test]
    fn tight_body_never_clips_copy_or_adds_an_unusable_target() {
        assert_eq!(empty_state_layout(100.0, 121.0, 1, true), None);
        assert_eq!(empty_state_layout(100.0, 143.0, 4, true), Some((110.5, 1, None)));
        assert_eq!(empty_state_layout(100.0, 150.0, 4, true), Some((103.0, 0, Some(103.0))));
        assert_eq!(empty_state_layout(100.0, 174.0, 2, true), Some((100.0, 1, Some(130.0))));
        assert_eq!(empty_state_layout(100.0, 168.0, 1, true), Some((100.0, 1, Some(124.0))));
    }

    #[test]
    fn content_remains_centered_within_the_visible_viewport() {
        for h in 22..=460 {
            for lines in 1..=4 {
                for button in [false, true] {
                    let top = 308.25;
                    let bottom = top + h as f32;
                    let (y, rows, action) = empty_state_layout(top, bottom, lines, button).unwrap();
                    let content_end = action.map_or(y + rows as f32 * EMPTY_LINE, |ay| ay + EMPTY_ACTION);
                    assert!(y >= top && content_end <= bottom);
                    assert_eq!(top + bottom, y + content_end);
                    assert!(rows <= 2);
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct State {
    pub(super) selected: bool,
    pub(super) files: RefCell<Option<(String, Arc<Files>)>>,
    pub(super) installed_display: RefCell<super::installed_pack_art::Cache>,
}

impl MobileLauncher {
    pub(super) fn detail_all_active(&self, ui: &Canvas<'_, '_>, w: f32) -> bool {
        self.phone_detail_all.selected && self.detail_chip_layout(ui) && w >= 236.0
    }

    /// Shared owner-keyed archive inventory for Album and Find in profile.
    pub(super) fn installed_pack_inventory(&self, owner: &str) -> Arc<Files> {
        let mut cached = self.phone_detail_all.files.borrow_mut();
        if cached.as_ref().is_none_or(|(id, _)| id != owner) {
            let files = [ProfileContent::Packs, ProfileContent::Shaders].map(|kind| {
                self.pack_root.as_deref().map_or_else(Vec::new, |root| Self::installed_files(root, owner, kind))
            });
            *cached = Some((owner.to_owned(), Arc::new(files)));
        }
        cached.as_ref().unwrap().1.clone()
    }

    pub(super) fn detail_all_inventory(&self, owner: &str) -> (Arc<Files>, Vec<ProfileMod>) {
        let files = self.installed_pack_inventory(owner);
        let mut mods = if self.backend.profile_kind(owner).is_vanilla() {
            Vec::new()
        } else {
            self.backend.mods(owner)
        };
        let mut seen = std::collections::HashSet::new();
        mods.retain(|m| seen.insert(m.info.id.clone()) && (!self.installed_enabled_only || m.enabled));
        match self.installed_order {
            InstalledOrder::Profile => {}
            InstalledOrder::Name => mods.sort_by_cached_key(|m| m.info.name.to_lowercase()),
            InstalledOrder::Enabled => mods.sort_by_key(|m| !m.enabled),
            InstalledOrder::Size => mods.sort_by_key(|m| std::cmp::Reverse(m.info.size)),
        }
        (files, mods)
    }

    pub(super) fn detail_all_height(&self, owner: &str) -> f32 {
        let (files, mods) = self.detail_all_inventory(owner);
        [files[0].len(), files[1].len(), mods.len()].into_iter()
            .filter(|n| *n != 0)
            .map(|n| HEADING + n as f32 * phone_mod_actions::ROW)
            .sum()
    }

    pub(super) fn draw_detail_all(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        (x, mut y, w, end): (f32, f32, f32, f32),
        empty_bounds: (f32, f32, f32, f32), owner: &str,
    ) {
        let (files, mods) = self.detail_all_inventory(owner);
        let row = phone_mod_actions::ROW;
        if files.iter().all(Vec::is_empty) && mods.is_empty() {
            let title = if self.installed_enabled_only {
                tr("No matching installed content")
            } else {
                tr("No installed content yet")
            };
            draw_empty_state(ui, hits, empty_bounds, title, None);
            return;
        }
        for (group, title) in [tr("Packs"), tr("Shaders"), tr("Mods")].into_iter().enumerate() {
            let n = if group == 2 { mods.len() } else { files[group].len() };
            if n == 0 { continue; }
            if y + HEADING > 0.0 && y < end && let Some(p) = ui.paint() {
                // All three groups share the same left edge as their row artwork.
                p.text_line(Face::SemiBold, 16.0, HEADING, x, y, palette::text(), title);
            }
            y += HEADING;
            if group == 2 {
                for pm in &mods {
                    if y + row > 0.0 && y < end {
                        self.draw_phone_profile_mod_row(ui, hits, x, y, w, row, owner, pm);
                    }
                    y += row;
                }
            } else {
                let kind = if group == 0 { ProfileContent::Packs } else { ProfileContent::Shaders };
                let mut group_files: Vec<_> = files[group].iter().collect();
                if self.installed_order == InstalledOrder::Name {
                    group_files.sort_by_cached_key(|name| self.installed_pack_name_key(owner, kind, name));
                }
                for name in group_files {
                    if y + row > 0.0 && y < end {
                        self.draw_installed_pack_row(ui, hits, (x, y, w, row), owner, kind, name);
                    }
                    y += row;
                }
            }
        }
    }
}
