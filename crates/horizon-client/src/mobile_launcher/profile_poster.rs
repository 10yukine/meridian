//! A locally rendered, self-contained profile poster. No frame capture, paths, credentials,
//! account data or download status are sent to Android. The preview downsamples these pixels.
use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use std::{
    cell::{Cell, RefCell},
    sync::{Arc, atomic::{AtomicU64, Ordering}},
};

pub(super) const W: usize = 540;
pub(super) const H: usize = 960;
pub(super) const PW: usize = W / 2;
pub(super) const PH: usize = H / 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Style {
    #[default]
    Solid,
    Fade,
    Night,
    Scene,
}
impl Style {
    pub(super) const ALL: [Self; 4] = [Self::Solid, Self::Fade, Self::Night, Self::Scene];
}

type Rgb = [u8; 3];
fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    std::array::from_fn(|i| {
        (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t.clamp(0., 1.)).round() as u8
    })
}
/// Alpha-aware histogram chooses a representative visible hue, not a lookup by builtin ID.
pub(super) fn tint(rgba: &[u8]) -> Rgb {
    let mut bins = [[0_u64; 4]; 216];
    for p in rgba.chunks_exact(4).step_by((rgba.len() / 4 / 3072).max(1)) {
        if p[3] < 48 {
            continue;
        }
        let (lo, hi) = (*p[..3].iter().min().unwrap(), *p[..3].iter().max().unwrap());
        // Ignore muddy shadows when a representative vivid part of the art exists.
        let chroma = u64::from(hi - lo) + 8;
        let light = u64::from(hi.clamp(12, 160));
        let weight = u64::from(p[3]) * chroma * chroma * light * light;
        let b = &mut bins
            [usize::from(p[0] / 48) * 36 + usize::from(p[1] / 48) * 6 + usize::from(p[2] / 48)];
        b[3] += weight;
        for c in 0..3 {
            b[c] += weight * u64::from(p[c]);
        }
    }
    let b = bins.iter().max_by_key(|b| b[3]).unwrap();
    if b[3] == 0 {
        return [87, 82, 109];
    }
    let rgb: Rgb = std::array::from_fn(|c| (b[c] / b[3]) as u8);
    // Keep near-black and washed-out white covers distinguishable from Night.
    mix(mix(rgb, [0, 0, 0], 0.10), [144, 144, 144], 0.14)
}

#[derive(Debug)]
pub(super) struct Poster {
    pub(super) id: u64,
    pub(super) tint: Rgb,
    rgba: Vec<u8>,
    pub(super) preview: Vec<u8>,
}
#[derive(Debug, Default, Clone)]
pub(super) struct Session {
    pub(super) style: Cell<Style>,
    image: RefCell<Option<Arc<Poster>>>,
    pub(super) note: Cell<Option<&'static str>>,
    pub(super) pending: Cell<Option<i64>>,
}
impl Session {
    pub(super) fn choose(&self, style: Style) {
        if self.style.replace(style) != style {
            self.image.borrow_mut().take();
        }
        self.note.set(None);
    }
    pub(super) fn with<F, T>(&self, make: impl FnOnce(Style) -> Poster, f: F) -> T
    where
        F: FnOnce(&Poster) -> T,
    {
        let mut cache = self.image.borrow_mut();
        f(cache.get_or_insert_with(|| Arc::new(make(self.style.get()))).as_ref())
    }
}
struct Pixels(Vec<u8>);
impl Pixels {
    fn set(&mut self, x: i32, y: i32, c: Rgb) {
        if x < 0 || y < 0 || x >= W as i32 || y >= H as i32 {
            return;
        }
        let i = (y as usize * W + x as usize) * 4;
        self.0[i..i + 3].copy_from_slice(&c);
        self.0[i + 3] = 255;
    }
    fn blend(&mut self, x: i32, y: i32, c: Rgb, alpha: f32) {
        if x < 0 || y < 0 || x >= W as i32 || y >= H as i32 {
            return;
        }
        let i = (y as usize * W + x as usize) * 4;
        let v = mix(self.0[i..i + 3].try_into().unwrap(), c, alpha);
        self.0[i..i + 3].copy_from_slice(&v);
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgb) {
        for yy in y.max(0)..(y + h).min(H as i32) {
            for xx in x.max(0)..(x + w).min(W as i32) {
                self.set(xx, yy, c);
            }
        }
    }
    fn rounded(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: Rgb) {
        for yy in 0..h {
            let dy = (r - yy).max(yy + 1 - (h - r)).clamp(0, r);
            let m = (r as f32 - ((r * r - dy * dy) as f32).sqrt()).round() as i32;
            self.rect(x + m, y + yy, w - m * 2, 1, c);
        }
    }
}
fn line(
    p: &mut Pixels,
    font: &FontRef<'_>,
    face: u8,
    text: &str,
    size: f32,
    x: i32,
    base: i32,
    right: i32,
    c: Rgb,
) {
    let sf = font.as_scaled(PxScale::from(
        size * font.height_unscaled() / font.units_per_em().unwrap_or(1000.),
    ));
    let mut clean: Vec<char> = text.chars().filter(|c| !c.is_control()).take(180).collect();
    // Use the same local shaper as the launcher for profile names/subtitles that
    // Geist cannot display. This also keeps RTL order correct in a shared PNG.
    if crate::ui_theme::system_launcher_text() && clean.iter().any(|&c| {
        crate::ui_theme::contextual_script(c) || (!c.is_whitespace() && font.glyph_id(c).0 == 0)
    }) {
        use horizon_client_render::android_runtime::launcher_text as system;
        let locale = crate::launcher_backend::i18n::current().code();
        let q = (size * 4.0).round() as u16;
        let valid = right.saturating_sub(x) as f32;
        let mut logical: String = clean.iter().collect();
        if let Some(metrics) = system::shape(&logical, locale, q, face, false) {
            if metrics.advance > valid {
                let mut lo = 0;
                let mut hi = clean.len();
                while lo < hi {
                    let mid = (lo + hi).div_ceil(2);
                    let candidate: String = clean[..mid].iter().copied().chain(std::iter::once('…')).collect();
                    if system::shape(&candidate, locale, q, face, false).is_some_and(|m| m.advance <= valid) {
                        lo = mid;
                    } else {
                        hi = mid - 1;
                    }
                }
                logical = clean[..lo].iter().copied().chain(std::iter::once('…')).collect();
            }
            if let Some(mask) = system::shape(&logical, locale, q, face, true) {
                for (i, &alpha) in mask.alpha.iter().enumerate() {
                    if alpha == 0 { continue; }
                    let mx = x + (i % mask.width as usize) as i32 - 3;
                    let my = base - mask.baseline + (i / mask.width as usize) as i32;
                    if mx >= x && mx < right {
                        p.blend(mx, my, c, alpha as f32 / 255.);
                    }
                }
                return;
            }
        }
    }
    let width = |chars: &[char]| {
        chars
            .iter()
            .map(|&c| sf.h_advance(font.glyph_id(c)))
            .sum::<f32>()
    };
    if width(&clean) > (right - x) as f32 {
        let ell = sf.h_advance(font.glyph_id('…'));
        while !clean.is_empty() && width(&clean) + ell > (right - x) as f32 {
            clean.pop();
        }
        clean.push('…');
    }
    let mut pen = x as f32;
    for c0 in clean {
        let id = font.glyph_id(c0);
        let advance = sf.h_advance(id);
        if let Some(g) =
            font.outline_glyph(id.with_scale_and_position(sf.scale(), point(pen, base as f32)))
        {
            let bb = g.px_bounds();
            g.draw(|a, b, cov| {
                let xx = bb.min.x as i32 + a as i32;
                if xx < right {
                    p.blend(xx, bb.min.y as i32 + b as i32, c, cov)
                }
            });
        }
        pen += advance;
    }
}
fn scene(p: &mut Pixels) {
    // Original illustrated voxel overlook, not a Mojang texture, logo or third-party screenshot.
    for y in 0..H as i32 {
        p.rect(
            0,
            y,
            W as i32,
            1,
            mix([78, 102, 150], [243, 181, 122], y as f32 / H as f32),
        );
    }
    p.rect(373, 96, 59, 59, [246, 213, 158]);
    for (x, y, w) in [
        (22, 118, 112),
        (80, 112, 39),
        (306, 179, 146),
        (415, 173, 46),
    ] {
        p.rect(x, y, w, 9, [208, 197, 178]);
    }
    for (z, base, pitch, col) in [
        (0, 492, 36, [86, 105, 125]),
        (1, 635, 28, [64, 92, 95]),
        (2, 804, 20, [45, 77, 70]),
        (3, 900, 16, [36, 62, 60]),
    ] {
        for x in (0..W as i32).step_by(pitch as usize) {
            let fx = x as f32 / 78. + z as f32;
            let yy = base + ((fx.sin() * 2.3 + (fx * 1.7).cos()) * 15. / 9.).round() as i32 * 9;
            p.rect(x, yy, pitch, H as i32 - yy, col);
            p.rect(x, yy, pitch, 5, mix(col, [150, 163, 125], 0.48));
            if z >= 2 && (x / pitch + 2 * z) % 7 == 0 {
                let tc = mix(col, [16, 34, 40], 0.6);
                p.rect(x + 7, yy - 45, 5, 45, tc);
                p.rect(x - 9, yy - 27, 37, 10, tc);
                p.rect(x - 3, yy - 38, 25, 14, tc);
                p.rect(x + 4, yy - 51, 11, 16, tc);
            }
        }
    }
}
// Paper is -6.04 degrees in the reference. Fit its measured footprint inside
// the unrotated 9:16 frame instead of tilting the full exported poster.
const BLOCKSCAPE_ROTATION: f32 = -6.0;
const BLOCKSCAPE_INNER: (i32, i32, i32, i32) = (65, 191, 410, 578);
const STANDARD_INNER: (i32, i32, i32, i32) = (31, 157, 478, 644);

fn blockscape_card(p: &mut Pixels, layer: &Pixels) {
    let (left, top, width, height) = BLOCKSCAPE_INNER;
    let (cx, cy) = (
        left as f32 + width as f32 / 2.,
        top as f32 + height as f32 / 2.,
    );
    let (sin, cos) = BLOCKSCAPE_ROTATION.to_radians().sin_cos();
    // Iterate only inside the rotated bounding box plus a shadow margin.
    let outer_x = (width as f32 * cos.abs() + height as f32 * sin.abs()) * 0.5 + 30.;
    let outer_y = (height as f32 * cos.abs() + width as f32 * sin.abs()) * 0.5 + 30.;
    for y in ((cy - outer_y).floor() as i32).max(0)..((cy + outer_y).ceil() as i32).min(H as i32) {
        for x in
            ((cx - outer_x).floor() as i32).max(0)..((cx + outer_x).ceil() as i32).min(W as i32)
        {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            let (sx, sy) = (dx * cos + dy * sin, -dx * sin + dy * cos);
            // Rounded-rectangle soft shadow, shifted down, under the tilted card only.
            let r = 19.;
            let ax = (sx - 2.).abs() - (width as f32 * 0.5 - r);
            let ay = (sy - 9.).abs() - (height as f32 * 0.5 - r);
            let dist = ax.max(0.).hypot(ay.max(0.)) + ax.max(ay).min(0.) - r;
            let shadow = (1. - dist.max(0.) / 16.).max(0.);
            if shadow > 0. {
                p.blend(x, y, [7, 12, 16], 0.46 * shadow * shadow);
            }

            let (u, v) = (sx + cx, sy + cy);
            let (ix, iy) = (u.floor() as i32, v.floor() as i32);
            if ix < left - 1 || ix >= left + width || iy < top - 1 || iy >= top + height {
                continue;
            }
            let (fx, fy) = (u - ix as f32, v - iy as f32);
            let mut rgba = [0.; 4];
            // Bilinear interpolation, premultiplied during the sample so the
            // transparent card corners don't acquire a dark pixel halo.
            for (xx, yy, weight) in [
                (0, 0, (1. - fx) * (1. - fy)),
                (1, 0, fx * (1. - fy)),
                (0, 1, (1. - fx) * fy),
                (1, 1, fx * fy),
            ] {
                let offset = (((iy + yy) as usize * W) + (ix + xx) as usize) * 4;
                let sample = &layer.0[offset..offset + 4];
                let alpha = f32::from(sample[3]) / 255. * weight;
                rgba[3] += alpha;
                for c in 0..3 {
                    rgba[c] += f32::from(sample[c]) * alpha;
                }
            }
            if rgba[3] > 0. {
                let rgb = std::array::from_fn(|c| (rgba[c] / rgba[3]).round() as u8);
                p.blend(x, y, rgb, rgba[3]);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_card(
    p: &mut Pixels,
    style: Style,
    name: &str,
    mods: usize,
    game: &str,
    side: usize,
    art: &[u8],
    circle: bool,
    card: Rgb,
    accent: Rgb,
) {
    let is_scene = style == Style::Scene;
    let (left, top, w, h) = if is_scene {
        BLOCKSCAPE_INNER
    } else {
        STANDARD_INNER
    };
    let (x, y, n) = if is_scene {
        (86, 213, 368)
    } else {
        (52, 179, 436)
    };
    let (name_y, sub_y, mark_y, brand_y) = if is_scene {
        (628, 670, 704, 728)
    } else {
        (665, 710, 738, 762)
    };
    p.rounded(left, top, w, h, 19, card);
    if side > 0 && side.checked_mul(side).and_then(|n| n.checked_mul(4)) == Some(art.len()) {
        for dy in 0..n {
            for dx in 0..n {
                let (u, v) = (
                    (dx as f32 + 0.5) - n as f32 / 2.,
                    (dy as f32 + 0.5) - n as f32 / 2.,
                );
                if circle && u * u + v * v > (n * n) as f32 * 0.25 {
                    continue;
                }
                let ii = 4
                    * ((dy as usize * side / n as usize) * side + dx as usize * side / n as usize);
                p.blend(
                    x + dx,
                    y + dy,
                    art[ii..ii + 3].try_into().unwrap(),
                    art[ii + 3] as f32 / 255.,
                );
            }
        }
    }
    // Geist is already the launcher face. Artist, username, profile ID and path never enter this card.
    let bold = FontRef::try_from_slice(include_bytes!(
        "../../../horizon-theme/fonts/Geist-SemiBold.ttf"
    ))
    .expect("bundled semibold");
    let reg = FontRef::try_from_slice(include_bytes!(
        "../../../horizon-theme/fonts/Geist-Regular.ttf"
    ))
    .expect("bundled regular");
    line(p, &bold, 2, name, 33., x, name_y, x + n, [255; 3]);
    let sub = if mods == 0 {
        format!("Minecraft {game}")
    } else if crate::launcher_backend::i18n::current() == crate::launcher_backend::Language::English {
        format!("Minecraft {game} · {mods} {}", if mods == 1 { "mod" } else { "mods" })
    } else {
        format!("Minecraft {game} · {}: {mods}", crate::launcher_backend::i18n::tr("Mods"))
    };
    line(p, &reg, 0, &sub, 24., x, sub_y, x + n, [224, 226, 229]);
    let brand = mix(accent, [255; 3], 0.80);
    // Alpha-only mask sampled from Meridian's own adaptive launcher foreground.
    let mask = include_bytes!("art/share-mark.alpha");
    for j in 0..31 {
        for i in 0..19 {
            p.blend(
                x + i,
                mark_y + j,
                brand,
                mask[(j * 78 / 31 * 48 + i * 48 / 19) as usize] as f32 / 255.,
            );
        }
    }
    line(p, &bold, 2, "Meridian", 21., x + 28, brand_y, x + n - 1, brand);
}

pub(super) fn render(
    style: Style,
    name: &str,
    mods: usize,
    game: &str,
    side: usize,
    art: &[u8],
    circle: bool,
) -> Poster {
    let accent = tint(art);
    let mut p = Pixels(vec![255; W * H * 4]);
    let mut card = mix(accent, [10, 13, 17], 0.70);
    match style {
        Style::Scene => {
            scene(&mut p);
            card = [28, 37, 42];
        }
        _ => {
            for y in 0..H {
                let c = match style {
                    Style::Solid => accent,
                    Style::Fade => mix(accent, [3, 4, 6], y as f32 / (H - 1) as f32),
                    _ => [12, 12, 13],
                };
                p.rect(0, y as i32, W as i32, 1, c);
            }
            if style == Style::Night {
                card = [4, 4, 5];
            }
        }
    }
    if style == Style::Scene {
        let mut layer = Pixels(vec![0; W * H * 4]);
        draw_card(
            &mut layer, style, name, mods, game, side, art, circle, card, accent,
        );
        blockscape_card(&mut p, &layer);
    } else {
        draw_card(&mut p, style, name, mods, game, side, art, circle, card, accent);
    }
    let mut preview = Vec::with_capacity(PW * PH * 4);
    for y in 0..PH {
        for x in 0..PW {
            let a = (2 * y * W + 2 * x) * 4;
            for c in 0..3 {
                preview.push(
                    ((u32::from(p.0[a + c])
                        + u32::from(p.0[a + 4 + c])
                        + u32::from(p.0[a + W * 4 + c])
                        + u32::from(p.0[a + W * 4 + 4 + c])
                        + 2)
                        / 4) as u8,
                );
            }
            preview.push(255);
        }
    }
    static SERIAL: AtomicU64 = AtomicU64::new(1);
    Poster {
        id: SERIAL.fetch_add(1, Ordering::Relaxed),
        tint: accent,
        rgba: p.0,
        preview,
    }
}
impl Poster {
    pub(super) fn png(&self) -> Result<Vec<u8>, png::EncodingError> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, W as u32, H as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header()?;
            writer.write_image_data(&self.rgba)?;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blockscape_only_tilts_inner_card_and_keeps_margin() {
        let p = render(Style::Scene, "Grove", 3, "26.3", 1, &[66, 99, 130, 255], false);
        let mut base = Pixels(vec![255; W * H * 4]);
        scene(&mut base);
        let px = |x: usize, y: usize| (y * W + x) * 4;
        let chalk = [28, 37, 42];
        let y = |x| {
            (140..230)
                .find(|&y| p.rgba[px(x, y)..px(x, y) + 3] == chalk)
                .unwrap()
        };
        // At these points the edge is straight and the card margin hides the art.
        let delta = y(140) as i32 - y(400) as i32;
        assert!(
            (26..=28).contains(&delta),
            "Expected -6 degrees, got rise {delta}"
        );
        for yy in 0..H {
            for xx in [0, 5, W - 6, W - 1] {
                let i = px(xx, yy);
                assert_eq!(
                    p.rgba[i..i + 4],
                    base.0[i..i + 4],
                    "No clipped card or shadow"
                );
            }
        }
        for yy in [0, 40, H - 41, H - 1] {
            let start = px(0, yy);
            assert_eq!(p.rgba[start..start + 4 * W], base.0[start..start + 4 * W]);
        }
    }

    #[test]
    fn accent_uses_visible_pixels_not_transparent_color() {
        assert_eq!(tint(&[1, 88, 200, 0]), tint(&[]));
        assert_eq!(
            tint(&[220, 41, 81, 255, 1, 88, 200, 0]),
            tint(&[220, 41, 81, 255])
        );
        assert_ne!(tint(&[220, 41, 81, 255]), tint(&[4, 129, 168, 255]));
    }

    #[test]
    fn preview_and_export_share_one_raster_for_each_selection() {
        let session = Session::default();
        let mut previous = None;
        for style in Style::ALL {
            session.choose(style);
            let id = session.with(
                |s| render(s, "Cherry Grove", 1, "26.3", 1, &[141, 87, 162, 255], false),
                |p| {
                    let png = p.png().unwrap();
                    let mut reader = png::Decoder::new(std::io::Cursor::new(png))
                        .read_info()
                        .unwrap();
                    let mut restored = vec![0; reader.output_buffer_size().unwrap()];
                    let info = reader.next_frame(&mut restored).unwrap();
                    assert_eq!((info.width, info.height), (W as u32, H as u32));
                    assert_eq!(restored, p.rgba);
                    for (x, y) in [(1, 1), (PW / 2, PH / 2), (PW / 3, PH - 1)] {
                        for c in 0..3 {
                            let i = (y * 2 * W + 2 * x) * 4 + c;
                            let val = (u32::from(restored[i])
                                + u32::from(restored[i + 4])
                                + u32::from(restored[i + W * 4])
                                + u32::from(restored[i + W * 4 + 4])
                                + 2)
                                / 4;
                            assert_eq!(p.preview[(y * PW + x) * 4 + c], val as u8);
                        }
                    }
                    p.id
                },
            );
            assert_ne!(previous, Some(id));
            session.choose(style);
            assert_eq!(
                session.with(|_| panic!("unchanged selection regenerated"), |p| p.id),
                id
            );
            previous = Some(id);
        }
    }
}
