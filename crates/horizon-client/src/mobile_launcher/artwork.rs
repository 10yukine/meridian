//! Profile artwork, shared by the profile picker, Home and the editor.
mod phone;

use super::widgets::{Canvas, HitRect, Tone, draw_button, draw_plate, palette, truncate_to_fit};
use super::{Action, ButtonId, MobileLauncher};
use crate::launcher_backend::{
    i18n::tr,
    profile_art::{self, Art, Choice},
};
use crate::ui_theme::{Face, Ui};
use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    sync::{Arc, OnceLock},
};

const COVERS: [&[u8]; 6] = [
    include_bytes!("art/profile-0.webp"),
    include_bytes!("art/profile-1.webp"),
    include_bytes!("art/profile-2.webp"),
    include_bytes!("art/profile-3.webp"),
    include_bytes!("art/profile-4.webp"),
    include_bytes!("art/profile-5.webp"),
];

pub(super) fn cover(index: u8) -> &'static Art {
    static ART: [OnceLock<Art>; 6] = [const { OnceLock::new() }; 6];
    ART[index as usize].get_or_init(|| {
        profile_art::decode(COVERS[index as usize]).expect("valid embedded profile cover")
    })
}

#[derive(Default)]
pub(super) struct Library(RefCell<HashMap<String, CachedCover>>);

#[derive(Clone)]
struct CachedCover {
    choice: Choice,
    custom: Option<Arc<Art>>,
    // The entry is removed on successful SaveIcon. Pin toggles don't invalidate the same pixels.
    photo_tint: OnceCell<u32>,
}
impl CachedCover {
    fn pixels(&self, id: &str) -> &Art {
        self.custom.as_deref().unwrap_or_else(|| {
            cover(self.choice.builtin.or_else(|| Choice::for_profile(id).builtin).unwrap_or(5))
        })
    }
    fn tint(&self, id: &str) -> u32 {
        *self.photo_tint.get_or_init(|| readable_artwork_tint(&self.pixels(id).rgba))
    }
}

/// Extract album-style tint from local RGBA art; share the contrast limit with Skins.
pub(super) fn readable_artwork_tint(rgba: &[u8]) -> u32 {
    let [r, g, b] = readable_cover_rgb(super::profile_poster::tint(rgba));
    crate::ui_theme::color::hex(u32::from_be_bytes([0, r, g, b]), 255)
}

/// The colour a photo gives the PC's page: its most vivid hue, equally bright for every photo.
pub(super) fn page_tint(rgba: &[u8]) -> u32 {
    // The brightest channel, and how far the darkest is below it.
    let span = |rgb: [f32; 3]| {
        let high = rgb.into_iter().fold(0.0, f32::max);
        (high, high - rgb.into_iter().fold(255.0, f32::min))
    };
    let mut hues = [[0.0_f32; 4]; 12];
    for p in rgba.chunks_exact(4).step_by((rgba.len() / 4 / 4096) | 1).filter(|p| p[3] > 127) {
        let rgb @ [r, g, b] = [p[0], p[1], p[2]].map(f32::from);
        let (high, vivid) = span(rgb);
        if vivid < 8.0 {
            continue;
        }
        let hue = if high == r {
            6.0 + (g - b) / vivid
        } else if high == g {
            2.0 + (b - r) / vivid
        } else {
            4.0 + (r - g) / vivid
        };
        for (sum, v) in hues[(hue * 2.0).round() as usize % 12].iter_mut().zip([r, g, b, 1.0]) {
            *sum += v * vivid.powi(3);
        }
    }
    let [r, g, b, all] = hues.into_iter().max_by(|a, b| a[3].total_cmp(&b[3])).unwrap_or_default();
    if all == 0.0 {
        return crate::ui_theme::color::hex(0x383838, 255); // a grey photo
    }
    let rgb = [r, g, b].map(|v| v / all);
    let (high, vivid) = span(rgb);
    let depth = (vivid / high * 1.15).clamp(0.5, 0.75);
    let [r, g, b] = rgb.map(|v| (128.0 * (1.0 - depth * (high - v) / vivid)).round() as u8);
    crate::ui_theme::color::hex(u32::from_be_bytes([0, r, g, b]), 255)
}

/// The colour of the announcement's photo.
pub(super) fn news_tint() -> u32 {
    static TINT: OnceLock<u32> = OnceLock::new();
    *TINT.get_or_init(|| page_tint(&crate::ui_theme::login_hero().map_or_else(Vec::new, |photo| photo.2)))
}

// Preserve the hue selected for the Share poster, but make white controls readable even on
// yellow or white covers. Opacity of text should not be the mechanism for darkening the plate.
fn readable_cover_rgb(mut rgb: [u8; 3]) -> [u8; 3] {
    let linear = |c: u8| {
        let s = f32::from(c) / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    loop {
        let lum = 0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2]);
        if lum <= 0.15 { return rgb; } // White contrast >= 5.25:1; dock darkens it further.
        rgb = rgb.map(|v| (f32::from(v) * 0.94).floor() as u8);
    }
}

pub(super) struct Editor {
    id: String,
    choice: Choice,
    custom: Option<Arc<Art>>,
    pub(super) picking: bool,
    error: Option<String>,
    phone: Option<phone::Preview>,
}

impl MobileLauncher {
    /// Android's premade cover is fixed. Named Vanilla is a separate, editable id.
    pub(super) fn editable_profile_cover(&self, id: &str) -> bool {
        #[cfg(test)]
        let android_phone = self.test_android_profile_create && !self.desktop;
        #[cfg(not(test))]
        let android_phone = cfg!(target_os = "android") && !self.desktop;
        !android_phone || id != crate::launcher_backend::VANILLA
    }

    fn load_cover(&self, id: &str) {
        let mut cache = self.artwork.0.borrow_mut();
        if !cache.contains_key(id) {
            let choice = self
                .pack_root
                .as_deref()
                .map(|root| profile_art::read_choice(root, id))
                .unwrap_or_else(|| Choice::for_profile(id));
            let art = self
                .pack_root
                .as_deref()
                .zip(choice.custom.as_deref())
                .and_then(|(root, hash)| profile_art::load_custom(root, id, hash).ok())
                .map(Arc::new);
            // Fall back at draw time so a missing file doesn't erase the pin, shape or custom key.
            cache.insert(id.to_owned(), CachedCover { choice, custom: art, photo_tint: OnceCell::new() });
        }
    }

    pub(super) fn pinned(&self, id: &str) -> bool {
        self.load_cover(id);
        self.artwork.0.borrow()[id].choice.pinned
    }

    /// Whether the cover is a picture the player picked.
    pub(super) fn custom_cover(&self, id: &str) -> bool {
        self.load_cover(id);
        self.artwork.0.borrow()[id].choice.custom.is_some()
    }

    pub(super) fn pin(&mut self, id: &str) {
        self.load_cover(id);
        let mut cache = self.artwork.0.borrow_mut();
        let Some(entry) = cache.get_mut(id) else {
            return;
        };
        let mut next = entry.choice.clone();
        next.pinned = !entry.choice.pinned;
        if let Some(root) = &self.pack_root
            && let Err(e) = profile_art::write_choice(root, id, &next)
        {
            self.status_note = Some(e);
            return;
        }
        entry.choice = next;
    }

    pub(super) fn cover_tint(&self, id: &str) -> u32 {
        self.load_cover(id);
        let cache = self.artwork.0.borrow();
        let entry = &cache[id];
        if self.desktop { return *entry.photo_tint.get_or_init(|| page_tint(&entry.pixels(id).rgba)); }
        if self.android_add_sheet_enabled() { return entry.tint(id); }
        let tint = match entry.choice.builtin {
            Some(0) => 0x306957,
            Some(1) => 0x7b4e87,
            Some(2) => 0x355b8c,
            Some(3) => 0x88382e,
            Some(4 | 5) => 0x31695e,
            _ => 0x312743,
        };
        crate::ui_theme::color::hex(tint, 255)
    }

    /// Share uses the identical resolved custom/builtin artwork (including missing-file fallback).
    pub(super) fn with_profile_art<T>(&self, id: &str, f: impl FnOnce(&Art, bool) -> T) -> T {
        self.load_cover(id);
        let cache = self.artwork.0.borrow();
        let entry = &cache[id];
        f(entry.pixels(id), entry.choice.circle)
    }

    pub(super) fn draw_cover(&self, ui: &mut Ui, id: &str, x: f32, y: f32, size: f32) {
        self.draw_cover_with(ui, id, x, y, size, false);
    }

    pub(super) fn draw_mini_cover(&self, ui: &mut Ui, id: &str, x: f32, y: f32, size: f32) {
        self.with_profile_art(id, |image, circle| ui.mini_player_cover(image, x, y, size, circle));
    }

    pub(super) fn draw_album_cover(&self, ui: &mut Ui, id: &str, x: f32, y: f32, size: f32) {
        self.draw_cover_with(ui, id, x, y, size, true);
    }

    fn draw_cover_with(&self, ui: &mut Ui, id: &str, x: f32, y: f32, size: f32, album: bool) {
        self.with_profile_art(id, |image, circle| {
            if album {
                ui.profile_album_cover(image, x, y, size, circle, 512);
            } else {
                ui.profile_cover(image, x, y, size, circle);
            }
        });
    }

    // The explicit owner is important when an Edit profile form was opened
    // from a context menu, rather than the currently drawn content page.
    pub(super) fn open_profile_icon_for(&mut self, id: String) {
        if !self.editable_profile_cover(&id) { return; }
        self.load_cover(&id);
        let CachedCover { choice, custom, .. } = self.artwork.0.borrow()[&id].clone();
        self.icon_editor = Some(Editor { id, choice, custom, picking: false, error: None, phone: None });
    }

    pub(super) fn edit_icon(&mut self, button: ButtonId) -> Option<Action> {
        if self.phone_cover_open() && !self.phone_cover_allows(button) {
            return None;
        }
        if button == ButtonId::EditIcon {
            let id = if self.route == super::Route::Home {
                self.backend.selected_profile()
            } else {
                self.effective_mods_profile_id(&self.backend.profiles())
            };
            self.open_profile_icon_for(id);
            return None;
        }
        if self.icon_editor.as_ref().is_some_and(|editor| !self.editable_profile_cover(&editor.id)) {
            self.icon_editor = None;
            return None;
        }
        let editor = self.icon_editor.as_mut()?;
        if editor.picking {
            return None;
        }
        if self.phone_detail_name.read_only() && !matches!(button, ButtonId::CancelIcon) {
            editor.error = Some(tr("Offline QA: profile changes are disabled.").to_owned());
            return None;
        }
        editor.error = None;
        match button {
            ButtonId::CancelIcon => self.close_icon_editor(),
            ButtonId::SelectIcon(i) => {
                if i < COVERS.len() as u8 {
                    editor.choice.builtin = Some(i);
                    editor.choice.custom = None;
                } else if let Some(art) = &editor.custom {
                    editor.choice.builtin = None;
                    editor.choice.custom = Some(art.key.clone());
                }
            }
            ButtonId::IconCircle(value) => editor.choice.circle = value,
            ButtonId::UploadIcon => {
                editor.picking = true;
                return Some(Action::PickProfileIcon);
            }
            ButtonId::SaveIcon => {
                let save = || -> Result<(), String> {
                    let root = self
                        .pack_root
                        .as_deref()
                        .ok_or_else(|| if cfg!(target_os = "android") { tr("Profile folder unavailable.") } else { "Profile folder unavailable." })?;
                    if editor.choice.builtin.is_none() {
                        let custom = editor.custom.as_ref().ok_or_else(|| if cfg!(target_os = "android") { tr("Choose an image first.") } else { "Choose an image first." })?;
                        profile_art::save_custom(root, &editor.id, custom)?;
                    }
                    profile_art::write_choice(root, &editor.id, &editor.choice)
                };
                match save() {
                    Ok(()) => {
                        self.artwork.0.borrow_mut().remove(&editor.id);
                        self.close_icon_editor();
                    }
                    Err(error) => editor.error = Some(error),
                }
            }
            _ => {}
        }
        None
    }

    /// Store a new profile's uploaded image only after Create returns its
    /// stable ID. The same content-addressed store powers existing covers.
    pub(super) fn save_draft_cover(&mut self, id: &str, art: &Art) -> Result<(), String> {
        let root = self.pack_root.as_deref().ok_or_else(|| tr("Profile folder unavailable.").to_owned())?;
        let hash = profile_art::save_custom(root, id, art)?;
        let choice = Choice { builtin: None, custom: Some(hash), ..Choice::for_profile(id) };
        profile_art::write_choice(root, id, &choice)?;
        self.artwork.0.borrow_mut().remove(id);
        Ok(())
    }

    pub fn icon_picker_unavailable(&mut self) {
        if self.desktop_form_cover_picking()
            && let Some(super::DesktopMenu::ProfileForm { cover_picking, error, .. }) = &mut self.library.menu
        {
            *cover_picking = false;
            *error = Some(tr("No file picker is available on this device.").into());
            return;
        }
        if let Some(editor) = &mut self.icon_editor {
            editor.picking = false;
            editor.error = Some(tr("No file picker is available on this device.").into());
        }
    }

    pub(super) fn poll_icon(&mut self) -> bool {
        if self.desktop_form_cover_picking() {
            let Some(result) = self.pack_root.as_deref().and_then(profile_art::take_picked) else {
                return false;
            };
            if let Some(super::DesktopMenu::ProfileForm { draft_cover, cover_picking, error, .. }) = &mut self.library.menu {
                *cover_picking = false;
                match result {
                    Ok(art) => {
                        *draft_cover = Some(Arc::new(art));
                        *error = None;
                    }
                    // Cancelling a re-pick retains the previous staged image.
                    Err(reason) if reason == "Image selection cancelled." => *error = None,
                    Err(reason) => *error = Some(reason),
                }
            }
            return true;
        }
        if self.phone_detail_name.read_only() { return false; }
        if self.icon_editor.as_ref().is_some_and(|editor| !self.editable_profile_cover(&editor.id)) {
            self.icon_editor = None;
            return false;
        }
        let Some(editor) = self.icon_editor.as_mut().filter(|e| e.picking) else {
            return false;
        };
        let Some(result) = self.pack_root.as_deref().and_then(profile_art::take_picked) else {
            return false;
        };
        // Consume this request's one-shot result, but never hand it to a different owner.
        if editor.phone.is_some() && self.backend.selected_profile() != editor.id {
            self.icon_editor = None;
            return true;
        }
        editor.picking = false;
        match result {
            Ok(art) => {
                editor.choice.builtin = None;
                editor.choice.custom = Some(art.key.clone());
                editor.custom = Some(Arc::new(art));
            }
            Err(error) => editor.error = Some(error),
        }
        true
    }
}

impl Editor {
    fn draw_choices(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>,
        left: f32, top: f32, cell: f32, columns: usize,
    ) {
        let count = COVERS.len() + usize::from(self.custom.is_some());
        for i in 0..count {
            let row_start = (i / columns) * columns;
            let gap = (columns - (count - row_start).min(columns)) as f32 * 0.5;
            let tx = left + (gap + (i % columns) as f32) * cell;
            let tile_y = top + (i / columns) as f32 * cell;
            let hit = HitRect {
                id: ButtonId::SelectIcon(i as u8),
                x: tx,
                y: tile_y,
                w: cell,
                h: cell,
            };
            if let Some(p) = ui.paint() {
                let art = if i < COVERS.len() {
                    cover(i as u8)
                } else {
                    self.custom.as_deref().unwrap()
                };
                let selected = self
                    .choice
                    .builtin
                    .map_or(i == COVERS.len(), |n| n as usize == i);
                if selected || hit.contains(p.cursor) {
                    let radius = if self.choice.circle { cell * 0.5 } else { 8.0 };
                    p.rounded(
                        tx + 1.0,
                        tile_y + 1.0,
                        cell - 2.0,
                        cell - 2.0,
                        radius,
                        if selected {
                            palette::accent()
                        } else {
                            palette::border()
                        },
                    );
                }
                p.profile_cover(art, tx + 4.0, tile_y + 4.0, cell - 8.0, self.choice.circle);
            }
            hits.push(hit);
        }
    }

    pub(super) fn draw(
        &self,
        ui: &mut Canvas<'_, '_>,
        hits: &mut Vec<HitRect>,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        let height = (h - 12.0).min(246.0);
        let top = y + (h - height) * 0.5;
        draw_plate(ui, x, top, w, height, palette::border());
        let left = x + 14.0;
        let width = w - 28.0;
        let row = (height / 5.5).clamp(30.0, 42.0);
        let button_w = (width * 0.21).min(84.0);
        if let Some(p) = ui.paint() {
            p.text_line(
                Face::SemiBold,
                16.0,
                row,
                left,
                top + 10.0,
                palette::text(),
                tr("Profile icon"),
            );
        }
        for (i, (label, circle)) in [(tr("Box"), false), (tr("Circle"), true)]
            .into_iter()
            .enumerate()
        {
            let tone = if self.choice.circle == circle {
                Tone::Banner
            } else {
                Tone::Secondary
            };
            draw_button(
                ui,
                hits,
                ButtonId::IconCircle(circle),
                left + width - button_w - (1 - i) as f32 * (button_w + 6.0),
                top + 10.0,
                button_w,
                row,
                tone,
                label,
            );
        }
        let count = COVERS.len() + usize::from(self.custom.is_some());
        let cell = (width / count as f32).min((height - 2.0 * row - 66.0).max(28.0));
        let tile_y = top + row + 18.0;
        self.draw_choices(ui, hits, left, tile_y, cell, count);
        let by = top + height - row - 12.0;
        if let Some(p) = ui.paint() {
            let msg = self
                .error
                .as_deref()
                .unwrap_or("PNG, JPEG, WebP · 2 MiB · 2048 px max");
            let fit = truncate_to_fit(p, Face::Regular, 12.0, msg, width);
            p.text_line(
                Face::Regular,
                12.0,
                (by - tile_y - cell).max(16.0),
                left,
                tile_y + cell,
                palette::muted(),
                &fit,
            );
        }
        let small = (width * 0.26).min(98.0);
        draw_button(
            ui,
            hits,
            ButtonId::UploadIcon,
            left,
            by,
            (width - 2.0 * small - 16.0).min(148.0),
            row,
            Tone::Secondary,
            tr("Upload image"),
        );
        draw_button(
            ui,
            hits,
            ButtonId::CancelIcon,
            left + width - 2.0 * small - 8.0,
            by,
            small,
            row,
            Tone::Ghost,
            tr("Cancel"),
        );
        draw_button(
            ui,
            hits,
            ButtonId::SaveIcon,
            left + width - small,
            by,
            small,
            row,
            Tone::Primary,
            tr("Save"),
        );
    }
}

#[cfg(test)]
mod artwork_tint_tests {
    use super::*;
    #[test]
    fn a_photo_gives_the_page_its_most_vivid_hue() {
        let photo = [[30, 30, 30, 255], [200, 60, 40, 255], [90, 90, 90, 255]].concat().repeat(50);
        let [r, g, b, _] = page_tint(&photo).to_le_bytes();
        assert!(r == 128 && g < 64 && b < 64);
        assert_eq!(page_tint(&[90, 90, 90, 255]).to_le_bytes()[..3], [0x38; 3]);
    }

    #[test]
    fn uploaded_pixels_not_profile_id_determine_the_phone_tint() {
        let entry = |rgba: Vec<u8>| CachedCover {
            choice: Choice { builtin: None, ..Default::default() },
            custom: Some(Arc::new(Art { width: 1, height: 1, rgba, key: "fixture".into() })),
            photo_tint: OnceCell::new(),
        };
        let red = entry(vec![255, 0, 0, 255]);
        let blue = entry(vec![0, 0, 255, 255]);
        assert_ne!(red.tint("same-owner"), blue.tint("same-owner"));
        assert_eq!(red.tint("same-owner"), red.tint("another-owner"));
        assert_eq!(readable_cover_rgb([255; 3]), [102; 3]);
    }
}
