//! Android portrait cover art. The preview is not a picker: only the labelled
//! upload action enters the existing Android image-import path.
use crate::mobile_launcher::contour_icons::{self as contour, Icon};
use super::super::{DesktopMenu, Setup, VANILLA, desktop, widgets};
use super::{
    Art, ButtonId, COVERS, Canvas, Choice, Editor, Face, HitRect, MobileLauncher, Tone, draw_button, palette, tr,
    truncate_to_fit,
};
use crate::ui_theme::color;

const TAP: f32 = 48.0;

pub(super) struct Preview {
    original: Choice,
    // The actual form, including any unsaved text and validation error. Do not
    // reconstruct it from the backend after the user visits the cover screen.
    name_sheet: Option<Box<DesktopMenu>>,
    options: bool,
}

impl MobileLauncher {
    pub(in super::super) fn phone_cover_open(&self) -> bool {
        self.icon_editor.as_ref().is_some_and(|e| e.phone.is_some())
    }

    fn current_cover_owner(&self, id: &str) -> bool {
        id != VANILLA
            && self.editable_profile_cover(id)
            && self.active_detail_for_sheet(id).is_some()
            && !matches!(self.backend.setup(), Setup::Running(_))
    }

    pub(in super::super) fn open_phone_cover(&mut self) {
        let id = self.backend.selected_profile();
        if self.icon_editor.is_some() || !self.current_cover_owner(&id) {
            return;
        }
        let from_name = match &self.library.menu {
            Some(DesktopMenu::ProfileForm { id: Some(owner), phone_detail: true, .. }) if owner == &id => true,
            Some(DesktopMenu::PhoneDetail(sheet)) if sheet.profile_id == id => false,
            None => false,
            _ => return,
        };
        self.edit_icon(ButtonId::EditIcon);
        let Some(editor) = self.icon_editor.as_mut() else {
            return;
        };
        let menu = self.library.menu.take();
        self.phone_detail_name.begin();
        editor.phone = Some(Preview {
            original: editor.choice.clone(),
            name_sheet: menu.filter(|_| from_name).map(Box::new),
            options: false,
        });
    }

    pub(super) fn close_icon_editor(&mut self) {
        if let Some(editor) = self.icon_editor.take()
            && let Some(sheet) = editor.phone.and_then(|phone| phone.name_sheet)
            // A new setup job may temporarily disable saves but does not invalidate this draft.
            && self.active_detail_for_sheet(&editor.id).is_some()
        {
            self.phone_detail_name.begin();
            self.library.menu = Some(*sheet);
        }
    }

    pub(in super::super) fn back_phone_cover(&mut self) -> bool {
        if !self.phone_cover_open() {
            return false;
        }
        self.edit_icon(ButtonId::CancelIcon);
        true
    }

    // Revalidate the owner and the active surface on dispatch, not just when
    // creating hit targets. Back from options discards nothing; Back from the
    // preview drops unsaved artwork and returns to the originating screen.
    pub(super) fn phone_cover_allows(&mut self, button: ButtonId) -> bool {
        let Some(editor) = &self.icon_editor else {
            return false;
        };
        if editor.picking {
            return false;
        }
        if !self.current_cover_owner(&editor.id) {
            self.close_icon_editor();
            return false;
        }
        let Some(Editor { phone: Some(phone), error, choice, .. }) = &mut self.icon_editor else {
            return false;
        };
        match button {
            ButtonId::CancelIcon if !phone.options => true,
            ButtonId::CoverOptions | ButtonId::CancelIcon => {
                phone.options = !phone.options;
                *error = None;
                false
            }
            ButtonId::UploadIcon => !phone.options,
            ButtonId::SelectIcon(_) | ButtonId::IconCircle(_) => phone.options,
            ButtonId::SaveIcon => !phone.options && phone.original != *choice,
            _ => false,
        }
    }

    pub(in super::super) fn draw_phone_cover(&self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>) -> bool {
        let Some(editor) = self.icon_editor.as_ref() else {
            return false;
        };
        let Some(phone) = &editor.phone else {
            return false;
        };
        let (w, h) = (ui.ro().w, ui.ro().h);
        let width = (w - self.safe.left - self.safe.right).min(560.0);
        let cx = (self.safe.left + w - self.safe.right) * 0.5;
        let bottom = h - self.safe.bottom;
        let top = 31.0_f32.max(self.safe.top).min(bottom - TAP).max(self.safe.top);
        let ready = self.current_cover_owner(&editor.id);
        if let Some(p) = ui.paint() {
            let tint = if ready { art_tint(editor.preview_art()) } else { palette::page() };
            desktop::fade(p, 0.0, 0.0, w, h, 0.0, tint, color::hex(0x121212, 255), false);
        }
        if width < 100.0 || bottom < top + TAP {
            return true;
        }
        let back = HitRect { id: ButtonId::CancelIcon, x: cx - width * 0.5 + 5.0, y: top, w: TAP, h: TAP };
        if let Some(p) = ui.paint() {
            if !contour::draw(p, Icon::Back, back.x + 24.0, back.y + 24.0, 27.0, palette::text()) {
                widgets::tabler(p, back.x + 24.0, back.y + 24.0, 27.0, &["M20 12 H4 M12 4 L4 12 L12 20"], palette::text());
            }
        }
        if !editor.picking {
            hits.push(back);
        }
        if !ready || width < 160.0 || bottom - top < 172.0 {
            return true;
        }
        if !phone.options && phone.original != editor.choice {
            label(ui, hits, ButtonId::SaveIcon, tr("Save"), cx + width * 0.5 - 46.0, top, 80.0, false);
        }

        // A14 app viewport (418 x 936): 323px artwork centered at y=388,
        // then a 182 x 52 pill at y=610 and the upload label at y=721.
        let mut controls = (h * 0.680 - 26.0).min(bottom - 112.0).max(top + TAP + 4.0);
        if phone.options {
            let count = COVERS.len() + usize::from(editor.custom.is_some());
            let capacity = ((width - 16.0) / TAP) as usize;
            // Wrap to balanced rows instead of orphaning a single custom image.
            let columns = if count <= capacity { count } else { count.div_ceil(2).min(capacity) };
            let cell = ((width - 16.0) / columns as f32).floor().min(60.0);
            let grid_h = count.div_ceil(columns) as f32 * cell;
            controls = controls.min(bottom - grid_h - 124.0);
            if controls < top + TAP {
                return true;
            }
            editor.draw_choices(ui, hits, cx - columns as f32 * cell * 0.5, controls, cell, columns);
            let shape_w = ((width - 24.0) * 0.5).min(108.0);
            let shape_y = controls + grid_h + 10.0;
            for (circle, x, text) in [(false, cx - shape_w - 4.0, tr("Box")), (true, cx + 4.0, tr("Circle"))] {
                let tone = if editor.choice.circle == circle { Tone::Banner } else { Tone::Secondary };
                draw_button(ui, hits, ButtonId::IconCircle(circle), x, shape_y, shape_w, TAP, tone, text);
            }
            label(ui, hits, ButtonId::CoverOptions, tr("Done"), cx, shape_y + 56.0, 140.0, true);
        } else {
            let options_w =
                (ui.ro().measure(Face::SemiBold, 17.0, tr("Cover options")) + 44.0).max(182.0).min(width - 16.0);
            label(ui, hits, ButtonId::CoverOptions, tr("Cover options"), cx, controls, options_w, true);
            let y = (h * 0.770 - 24.0).min(bottom - TAP).max(controls + 52.0);
            label(ui, hits, ButtonId::UploadIcon, tr("Change cover image"), cx, y, (width - 16.0).min(280.0), false);
        }
        if editor.picking {
            hits.clear();
        }
        let Some(p) = ui.paint() else {
            return true;
        };
        let start = top + TAP + 4.0;
        let end = controls - if editor.error.is_some() { 32.0 } else { 4.0 };
        let size = (width * 0.773).round().min(end - start);
        if size > 0.0 {
            let y = (h * 0.415 - size * 0.5).min(end - size).max(start);
            p.profile_album_cover(editor.preview_art(), cx - size * 0.5, y, size, editor.choice.circle, 512);
        }
        if let Some(error) = &editor.error
            && controls - start >= 26.0
        {
            let message = truncate_to_fit(p, Face::Regular, 13.0, error, width - 24.0);
            let x = cx - p.measure(Face::Regular, 13.0, &message) * 0.5;
            p.text_line(Face::Regular, 13.0, 24.0, x, controls - 28.0, palette::text(), &message);
        }
        true
    }
}

impl Editor {
    fn preview_art(&self) -> &Art {
        if let Some(i) = self.choice.builtin {
            return super::cover(i);
        }
        self.custom.as_deref().unwrap_or_else(|| super::cover(Choice::for_profile(&self.id).builtin.unwrap_or(5)))
    }
}

// Sample a small, bounded subset of the normalized cover. Give colorful pixels
// more weight than paper/sky and ignore hidden RGB in transparent pixels.
fn art_tint(art: &Art) -> u32 {
    let mut rgb = [0u64; 3];
    let mut total = 0;
    for pixel in art.rgba.chunks_exact(4).step_by((art.rgba.len() / (4 * 97)).max(1)) {
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]];
        let chroma = r.max(g).max(b) - r.min(g).min(b);
        let weight = (u64::from(chroma) + 12) * u64::from(pixel[3]);
        for (sum, c) in rgb.iter_mut().zip([r, g, b]) {
            *sum += u64::from(c) * weight;
        }
        total += weight;
    }
    let [r, g, b] = rgb.map(|v| (v / total.max(1)) as u32);
    let peak = r.max(g).max(b).max(1);
    let lum = (r * 3 + g * 6 + b) / 10;
    let cap = peak.min(192).min(peak * 124 / lum.max(1));
    let [r, g, b] = [r, g, b].map(|v| (v * cap / peak).max(20));
    color::hex((r << 16) | (g << 8) | b, 255)
}

fn label(
    ui: &mut Canvas<'_, '_>,
    hits: &mut Vec<HitRect>,
    id: ButtonId,
    text: &str,
    cx: f32,
    y: f32,
    w: f32,
    pill: bool,
) {
    let h = if pill { 52.0 } else { TAP };
    let x = cx - w * 0.5;
    hits.push(HitRect { id, x, y, w, h });
    if let Some(p) = ui.paint() {
        if pill {
            p.rounded(x, y, w, h, h * 0.5, color::hex(0xffffff, 255));
        }
        let ink = if pill { color::hex(0x080808, 255) } else { palette::text() };
        let text = truncate_to_fit(p, Face::SemiBold, 17.0, text, w - 12.0);
        let tx = cx - p.measure(Face::SemiBold, 17.0, &text) * 0.5;
        p.text_line(Face::SemiBold, 17.0, h, tx, y, ink, &text);
    }
}
