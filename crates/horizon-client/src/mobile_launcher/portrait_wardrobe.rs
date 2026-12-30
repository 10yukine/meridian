//! Android portrait appearance page: identity, tactile presets and an in-place editor.
use super::contour_icons::{self as contour, Icon};
use super::*;
use crate::launcher_backend::Head;

const PILL: f32 = 48.0;
const INSET: f32 = 16.0;
const STRIP: f32 = 54.0;
const SLOT_PAGE_GAP: f32 = 12.0;
const SKIN_HEADER_START: f32 = 56.0;
const MIN_MODEL_STAGE: f32 = 148.0;

/// Resolve the same 8×8 front-and-hat face used by the cached account portrait,
/// but directly from the decoded local skin. No file reopening or network refresh.
pub(in crate::mobile_launcher) fn local_skin_head(skin: &[u8]) -> Option<Head> {
    if skin.len() != 64 * 64 * 4 {
        return None;
    }
    let pixel = |x: usize, y: usize| &skin[(y * 64 + x) * 4..][..4];
    let mut face = [0; 8 * 8 * 4];
    for (i, out) in face.chunks_exact_mut(4).enumerate() {
        let (x, y) = (i % 8, i / 8);
        let base = pixel(8 + x, 8 + y);
        let hat = pixel(40 + x, 8 + y);
        let hat_weight = u32::from(hat[3]) * 255;
        let base_weight = u32::from(base[3]) * (255 - u32::from(hat[3]));
        let weight = hat_weight + base_weight;
        if weight != 0 {
            for c in 0..3 {
                out[c] = ((u32::from(hat[c]) * hat_weight
                    + u32::from(base[c]) * base_weight + weight / 2) / weight) as u8;
            }
            out[3] = ((weight + 127) / 255) as u8;
        }
    }
    face.chunks_exact(4).any(|p| p[3] != 0).then_some(face)
}

fn visible_skin_tint(head: Option<&Head>, neutral: u32) -> u32 {
    head.filter(|head| head.chunks_exact(4).any(|p| p[3] >= 48))
        .map_or(neutral, |head| artwork::readable_artwork_tint(head))
}

#[derive(Clone, Copy)]
struct SkinHeader {
    back_y: f32,
    avatar: f32,
    avatar_y: f32,
    identity_gap: f32,
    name_y: f32,
    meta_y: f32,
    edit_x_shift: f32,
    edit_y: f32,
    section_y: f32,
    stage_y: f32,
}

fn skin_header(y: f32, h: f32) -> SkinHeader {
    // Keep the compact wardrobe unchanged. Grow only from the surplus above a
    // complete model/arms/cape strip, so the larger header does not hide those
    // controls in windows where the old portrait layout fitted them.
    let room = ((h - 524.0) / 64.0).clamp(0.0, 1.0);
    let (avatar, identity_gap, edit_y, section_y, stage_y) = if h < 490.0 {
        let d = if h >= 362.0 { 64.0 } else { 52.0 };
        (d, 13.0, y + d + 8.0, y + d + 56.0, y + d + 87.0)
    } else {
        // Tighten the identity group without pulling the Skins section or model
        // rail up. Compact layouts retain their original proportions.
        let d = 96.0 + 16.0 * room;
        let section_anchor = y + d + 10.0 + 21.0 * room;
        (d, 16.0, section_anchor - 15.0 * room, section_anchor + 54.0, section_anchor + 89.0)
    };
    let avatar_y = y + 2.0 - 2.0 * room;
    let mid = avatar_y + avatar * 0.5;
    SkinHeader {
        back_y: y - SKIN_HEADER_START + 4.0,
        avatar, avatar_y, identity_gap,
        // These are line boxes, not glyph bounds. The 30dp name and 18dp
        // metadata lines center above and below the avatar's midpoint.
        name_y: mid - 23.5 - 4.0 * room,
        meta_y: mid + 7.5 + 3.0 * room,
        edit_x_shift: 2.5 * room,
        edit_y, section_y, stage_y,
    }
}

#[derive(Clone, Copy)]
struct SkinBody {
    arms_h: f32,
    stage_h: f32,
    cape_strip_h: f32,
}

fn skin_body(h: f32, stage_offset: f32, has_capes: bool) -> SkinBody {
    let arms_h = if h >= 442.0 { PILL + 14.0 } else { 0.0 };
    let cape_header = if has_capes { PILL + 12.0 } else { 0.0 };
    let remaining = (h - stage_offset - arms_h - cape_header).max(0.0);
    let has_strip = has_capes && remaining >= MIN_MODEL_STAGE + STRIP + 5.0;
    let cape_strip_h = if has_strip { STRIP } else { 0.0 };
    let stage_h = (remaining - if has_strip { STRIP + 5.0 } else { 0.0 }).min(274.0);
    SkinBody { arms_h, stage_h, cape_strip_h }
}


#[cfg(test)]
mod skin_header_tests {
    use super::*;

    #[test]
    fn local_skin_face_keeps_hat_and_ignores_unseen_pixels() {
        let mut skin = vec![0; 64 * 64 * 4];
        let set = |skin: &mut [u8], x: usize, y: usize, rgba: [u8; 4]| {
            let at = (y * 64 + x) * 4;
            skin[at..at + 4].copy_from_slice(&rgba);
        };
        set(&mut skin, 0, 0, [255, 0, 0, 255]);
        assert_eq!(local_skin_head(&skin), None);
        set(&mut skin, 8, 8, [20, 170, 60, 255]);
        set(&mut skin, 40, 8, [220, 30, 180, 128]);
        set(&mut skin, 41, 8, [10, 20, 250, 255]);
        let face = local_skin_head(&skin).unwrap();
        assert_eq!(&face[..12], &[120, 100, 120, 255, 10, 20, 250, 255, 0, 0, 0, 0]);
        assert_eq!(local_skin_head(&skin[..128]), None);
    }

    #[test]
    fn header_uses_each_visible_heads_album_tint_and_has_neutral_fallback() {
        let mut green = [0; 8 * 8 * 4];
        let mut violet = green;
        for pixel in green.chunks_exact_mut(4) { pixel.copy_from_slice(&[34, 168, 92, 255]); }
        for pixel in violet.chunks_exact_mut(4) { pixel.copy_from_slice(&[142, 74, 230, 255]); }
        let neutral = 0xff121212;
        assert_eq!(visible_skin_tint(None, neutral), neutral);
        assert_eq!(visible_skin_tint(Some(&[0; 256]), neutral), neutral);
        assert_eq!(visible_skin_tint(Some(&green), neutral), artwork::readable_artwork_tint(&green));
        assert_ne!(visible_skin_tint(Some(&green), neutral), visible_skin_tint(Some(&violet), neutral));
    }

    #[test]
    fn roomy_header_matches_normalized_reference_anchors() {
        let stable = 30.0;
        let header = skin_header(stable + SKIN_HEADER_START, 700.0);
        assert_eq!(header.back_y + 22.0, 56.0);
        assert_eq!((header.avatar_y, header.avatar), (86.0, 112.0));
        assert_eq!(header.avatar_y + header.avatar * 0.5, 142.0);
        assert_eq!(header.name_y + 15.0, 129.5);
        assert_eq!(header.meta_y + 9.0, 161.5);
        assert_eq!((header.edit_x_shift, header.edit_y + PILL * 0.5), (2.5, 238.0));
        assert_eq!((header.section_y, header.stage_y), (283.0, 318.0));
    }

    #[test]
    fn adding_header_height_does_not_cover_existing_body_controls() {
        for h in 348..=830 {
            let h = h as f32;
            let y = 86.0;
            let header = skin_header(y, h);
            let start = header.stage_y - y;
            assert!(header.edit_y >= header.avatar_y + header.avatar);
            assert!(header.section_y >= header.edit_y + PILL);
            assert!(header.stage_y >= header.section_y + 27.0);
            for has_capes in [false, true] {
                let body = skin_body(h, start, has_capes);
                assert!(body.stage_h >= MIN_MODEL_STAGE, "{h}");
                let cape = if has_capes { PILL + 12.0 + if body.cape_strip_h > 0.0 { 5.0 + body.cape_strip_h } else { 0.0 } } else { 0.0 };
                assert!(start + body.stage_h + body.arms_h + cape <= h + 0.01, "{h}");
                if has_capes && h >= 524.0 { assert_eq!(body.cape_strip_h, STRIP); }
            }
        }
    }
}

fn slot_page_x(rail_x: f32, rail_width: f32, phase: f32) -> f32 {
    rail_x + (rail_width + SLOT_PAGE_GAP) * phase
}

#[cfg(test)]
#[test]
fn sliding_slots_keep_their_page_gap_in_both_directions() {
    for width in 80..=112 {
        let width = width as f32;
        for (from, to) in [(0, 1), (1, 0)] {
            for sample in 0..64 {
                let secs = SLOT_SLIDE_SECS * sample as f32 / 64.0;
                let (old, new) = skin_slot_slide_offset(from, to, secs).unwrap();
                let outgoing = slot_page_x(297.0, width, old);
                let incoming = slot_page_x(297.0, width, new);
                assert!(((incoming - outgoing).abs() - width - SLOT_PAGE_GAP).abs() < 0.001);
                assert_eq!(incoming > outgoing, from < to);
            }
        }
        assert_eq!(slot_page_x(297.0, width, 0.0), 297.0);
    }
}


fn outlined_action(
    ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, id: ButtonId, rect: Bounds, title: &str,
) {
    let (x, y, w, h) = rect;
    hits.push(HitRect { id, x, y, w, h });
    if let Some(p) = ui.paint() {
        let (vw, vh) = if id == ButtonId::EditSkin { (58.0, 30.0) } else { (w, 36.0) };
        let top = y + (h - vh) / 2.0;
        p.border(x + (w - vw) * 0.5, top, vw, vh, vh / 2.0, color::hex(0xffffff, 82));
        let size = 13.0;
        let label = truncate_to_fit(p, Face::SemiBold, size, title, vw - 15.0);
        let left = x + (w - p.measure(Face::SemiBold, size, &label)) * 0.5;
        p.text_line(Face::SemiBold, size, h, left, y, palette::text(), &label);
    }
}

impl MobileLauncher {
    pub(in crate::mobile_launcher) fn portrait_skin_page(&self, w: f32, h: f32) -> bool {
        // The landscape layout already handles desktop-like, short and externally
        // resized windows. Do not transplant this arrangement into that surface.
        self.android_add_sheet_enabled() && h > w && h >= 600.0 && (306.0..580.0).contains(&w)
            && w - self.safe.left - self.safe.right >= 300.0
            && h - self.safe.top - self.safe.bottom >= 544.0
    }

    pub(in crate::mobile_launcher) fn portrait_skin_content_top(&self) -> f32 {
        self.portrait_static_top() + SKIN_HEADER_START
    }

    pub(in crate::mobile_launcher) fn draw_portrait_skins(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, a: &Page<'_>,
        account: &Account, slots: &[Option<SkinSlot>], capes: &CapeState,
    ) {
        let (x, y, w, h) = (a.x, a.y, a.w, a.h);
        let before = self.wardrobe_open || self.cape_modal_open;
        let look = StageLook { page: true, ..self.stage_look(true, before) };
        let page = self.phone_slot_page(look.slot);
        let first = page * PORTRAIT_SLOTS;
        let end = (first + PORTRAIT_SLOTS).min(slots.len());
        let SkinHeader { back_y: by, avatar, avatar_y: av_y, identity_gap, name_y, meta_y,
            edit_x_shift, edit_y, section_y, stage_y } = skin_header(y, h);
        let name = account_short(account);
        let av_id = if self.phone_account_portrait(ui.ro().w, ui.ro().h) {
            ButtonId::OpenPhoneAccountDrawer
        } else {
            ButtonId::OpenAccountSwitcher
        };
        hits.extend([
            HitRect { id: ButtonId::GoHome, x, y: by, w: TAP, h: TAP },
            HitRect { id: av_id, x, y: av_y, w: avatar, h: avatar },
        ]);
        if let Some(p) = ui.paint() {
            let head = look.pick.and_then(|pick| local_skin_head(&pick.skin))
                .or_else(|| slots.get(look.slot).and_then(Option::as_ref)
                    .and_then(|slot| local_skin_head(&slot.skin)))
                .or_else(|| self.backend.cached_player_head(account))
                .or_else(|| slots.iter().flatten().find(|slot| slot.worn)
                    .and_then(|slot| local_skin_head(&slot.skin)));
            let tint = visible_skin_tint(head.as_ref(), palette::page());
            let width = p.w;
            home::phone_album_backdrop(p, width, 0.0, self.safe.top + 216.0, tint);
            widgets::draw_icon_back_arrow(p, x + 20.0, by + 22.0, palette::text());
            widgets::draw_avatar(p, x, av_y, avatar, head.as_ref(), name);
            let tx = x + avatar + identity_gap;
            let tw = w - avatar - identity_gap;
            let title = truncate_to_fit(p, Face::SemiBold, 24.0, name, tw);
            p.text_line(Face::SemiBold, 24.0, 30.0, tx, name_y, palette::text(), &title);
            let model = if look.slim { tr("Slim") } else { tr("Classic") };
            let subtitle = format!("{} · {model}", Self::skin_look_name(slots, look));
            let subtitle = truncate_to_fit(p, Face::Regular, 13.0, &subtitle, tw);
            p.text_line(Face::Regular, 13.0, 18.0, tx, meta_y, palette::body(), &subtitle);
            label(p, (x, section_y, w, 27.0), tr("Skins"), 20.0, palette::text());
        }
        outlined_action(ui, hits, ButtonId::EditSkin, (x - edit_x_shift, edit_y, 64.0, PILL), tr("Edit"));

        let has_capes = matches!(account, Account::Microsoft { .. });
        // The visible rail is one page, three spacious tiles next to the model. Only the few
        // very short portrait screens move the arms selector into the editor alone.
        let SkinBody { arms_h, stage_h, cape_strip_h } = skin_body(h, stage_y - y, has_capes);
        let rail = (w * 0.27).round().clamp(80.0, 112.0);
        let stage_w = w - rail - 16.0;
        let rail_x = x + stage_w + 16.0;
        let pager = HitRect { id: ButtonId::FlipPortraitSkinSlots, x: rail_x, y: stage_y - TAP, w: rail, h: TAP };
        let slide = if before { None } else { self.phone_skin_slot_slide() };
        if slots.len() > PORTRAIT_SLOTS {
            if let Some(p) = ui.paint() {
                if !contour::draw(p, Icon::Switch, x + w - 12.0, pager.y + TAP * 0.5, 23.0, palette::body()) {
                    widgets::tabler(p, x + w - 12.0, pager.y + TAP * 0.5, 23.0,
                        &["M4 8 H20 M16 4 L20 8 L16 12 M20 16 H4 M8 12 L4 16 L8 20"],
                        palette::body());
                }
            }
            if slide.is_none() { hits.push(pager); }
        }
        self.phone_stage(ui, hits, (x, stage_y, stage_w, stage_h), account, slots, capes, look);
        let slot_h = ((stage_h - 2.0 * SLOT_GAP) / PORTRAIT_SLOTS as f32).floor();
        if let Some((from, outgoing, incoming)) = slide {
            // Paint both pages inside the rail only. Neither moving page accepts input.
            let first_vertex = ui.paint().map(|p| p.batch.vertices.len());
            let first_hit = hits.len();
            let old_first = from * PORTRAIT_SLOTS;
            let old_end = (old_first + PORTRAIT_SLOTS).min(slots.len());
            self.phone_slots(ui, hits, (slot_page_x(rail_x, rail, outgoing), stage_y, rail, slot_h),
                &slots[old_first..old_end], 1, old_first, look.slot, true);
            self.phone_slots(ui, hits, (slot_page_x(rail_x, rail, incoming), stage_y, rail, slot_h),
                &slots[first..end], 1, first, look.slot, true);
            hits.truncate(first_hit);
            widgets::clip_list_paint(ui, first_vertex, rail_x, stage_y, rail, stage_h);
        } else {
            self.phone_slots(ui, hits, (rail_x, stage_y, rail, slot_h), &slots[first..end], 1, first, look.slot, true);
        }

        let model_bottom = stage_y + stage_h;
        if arms_h > 0.0 {
            arms(ui, hits, (x, model_bottom + 14.0, w, PILL), look.slim);
        }
        if has_capes {
            let offset = self.phone_skin.before.as_ref().map(|p| p.cape_scroll)
                .or_else(|| self.phone_skin.cape.as_ref().map(|p| p.cape_scroll));
            let row = (x, model_bottom + arms_h + 12.0, w, PILL, cape_strip_h);
            self.draw_cape_strip(ui, hits, row, capes, true, offset);
        }
    }

    pub(in crate::mobile_launcher) fn draw_portrait_wardrobe(
        &self, ui: &mut Canvas<'_, '_>, hits: &mut Vec<HitRect>, safe: Bounds, owner: &Account,
        frame: Option<super::phone_sheet_motion::Frame<bool>>,
    ) {
        let (x, top, w, max_h) = safe;
        let microsoft = matches!(owner, Account::Microsoft { .. });
        let slots = self.backend.skin_slots(owner);
        let capes = if microsoft { self.backend.capes() } else { CapeState::Idle };
        let look = self.stage_look(true, false);
        let upload = self.backend.skin_upload();
        let failure = self.skin_error.as_deref().or(match &upload {
            SkinUpload::Failed(why) if self.skin_retry => Some(why.as_str()),
            _ => None,
        });
        let status = failure.or_else(|| self.skin_uploading.then(|| tr("Saving…")));
        let note_h = if status.is_some() { 24.0 } else { 0.0 };
        let large_capes = matches!(&capes, CapeState::Ready(items) if items.len() >= 7);
        let h = if large_capes { max_h - 52.0 } else {
            (max_h - 8.0).min(if microsoft { 642.0 } else { 517.0 })
        };
        let rest_y = top + max_h - h;
        let y = rest_y + frame.map_or(0.0, |f| f.slide(ui.ro().h - rest_y));
        let ix = x + INSET;
        let iw = w - INSET * 2.0;
        let title_y = y + 13.0;
        let by = title_y + PILL + 5.0;
        let foot = y + h - PILL - 9.0;
        let has_strip = microsoft;
        let cape_h = if microsoft { 46.0 + if has_strip { 5.0 + STRIP } else { 0.0 } } else { 0.0 };
        let sh = if large_capes {
            // Keep the model above the separately scrollable grid. A short portrait
            // makes more room for one complete row, never by hiding the controls.
            (foot - by - (2.0 * PILL + 14.0 + 46.0 + 7.0 + note_h) - 82.0)
                .clamp(80.0, 202.0)
        } else {
            (foot - by - 44.0 - 10.0 - PILL - 8.0 - cape_h - 12.0 - note_h).clamp(96.0, 300.0)
        };
        self.phone_skin.bounds.set(Some((x, y, w, h)));
        if let Some(p) = ui.paint() {
            p.rounded(x, y, w, h, 18.0, palette::surface());
            // The bottom stays flat at the Android gesture gutter.
            p.rounded(x, y + h - 18.0, w, 18.0, 0.0, palette::surface());
            p.rounded(x + (w - 34.0) * 0.5, y + 8.0, 34.0, 4.0, 2.0, color::hex(0xffffff, 67));
            label(p, (ix, title_y, iw - PILL, PILL), tr("Wardrobe"), 20.0, palette::text());
            widgets::draw_icon_search(p, ix + iw - PILL * 0.5, title_y + PILL * 0.5, 18.0, palette::body(), true);
        }
        hits.push(HitRect { id: ButtonId::CloseWardrobe, x: ix + iw - PILL, y: title_y, w: PILL, h: PILL });
        self.phone_stage(ui, hits, (ix, by, iw, sh), owner, &slots, &capes, look);

        let name_y = by + sh + 3.0;
        let reset_w = 99.0;
        if let Some(p) = ui.paint() {
            label(p, (ix, name_y, iw - reset_w - 12.0, PILL), &Self::skin_look_name(&slots, look), 16.0, palette::text());
        }
        outlined_action(ui, hits, ButtonId::ResetSkinView, (ix + iw - reset_w, name_y, reset_w, PILL), tr("Reset view"));
        let arm_y = name_y + PILL + 3.0;
        arms(ui, hits, (ix, arm_y, iw, PILL), look.slim);
        if microsoft {
            let header_y = arm_y + PILL + 8.0;
            let row = (ix, header_y, iw, 46.0, if has_strip && !large_capes { STRIP } else { 0.0 });
            self.draw_cape_strip(ui, hits, row, &capes, true, None);
            if large_capes && let CapeState::Ready(items) = &capes {
                let grid_y = header_y + 46.0;
                self.draw_wardrobe_cape_grid(ui, hits,
                    (ix, grid_y, iw, (foot - 7.0 - note_h - grid_y).max(0.0)), items);
            }
        }

        let can_apply = self.can_use_phone_skin(slots[look.slot].as_ref());
        let apply_w = 106.0_f32.min((iw - 12.0) * 0.5);
        let apply_x = ix + iw - apply_w;
        if let Some(p) = ui.paint() {
            p.rounded(ix, foot - 7.0 - note_h, iw, 1.0, 0.0, palette::border_subtle());
            if let Some(status) = status {
                label(p, (ix, foot - note_h - 4.0, iw, note_h), status, 12.5,
                    if failure.is_some() { color::hex(0xff9b9b, 255) } else { palette::muted() });
            }
        }
        if !self.skin_uploading {
            let x = apply_x - apply_w - 12.0;
            hits.push(HitRect { id: ButtonId::PickSkin, x, y: foot, w: apply_w, h: PILL });
            if let Some(p) = ui.paint() {
                let label = truncate_to_fit(p, Face::SemiBold, 14.0, tr("Upload"), apply_w - 31.0);
                let tw = p.measure(Face::SemiBold, 14.0, &label);
                let left = x + (apply_w - 23.0 - tw) * 0.5;
                if !contour::draw(p, Icon::Upload, left + 8.0, foot + PILL / 2.0, 18.0, palette::text()) {
                    widgets::tabler(p, left + 8.0, foot + PILL / 2.0, 18.0,
                        &["M12 16 V4 M7 9 L12 4 L17 9 M4 15 V20 H20 V15"], palette::text());
                }
                p.text_line(Face::SemiBold, 14.0, PILL, left + 23.0, foot, palette::text(), &label);
            }
        }
        let (id, title) = if can_apply {
            (ButtonId::UseSkin, if self.skin_retry { tr("Retry") } else { tr("Use skin") })
        } else {
            (ButtonId::CloseWardrobe, tr("Done"))
        };
        draw_button(ui, hits, id, apply_x, foot, apply_w, PILL, Tone::Primary, title);
    }
}
