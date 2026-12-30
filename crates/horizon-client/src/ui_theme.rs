//! The design system's widgets drawn in the game: palette, type scale, radii,
//! control sizes and fonts from `menu_style`, given at startup (in the official
//! game `crates/horizon-theme`, `docs/design-system.md`). Every menu is vanilla's (`ui`); what is left
//! here draws Horizon's own overlays that vanilla has no screen for: the
//! on-screen keyboard a controller types with (`osk`), plus the
//! `horizon.txt` preferences.
//!
//! Build a [`Ui`] over the frame's `HudBatch` with [`Ui::new`], lay out in dp
//! (the launcher's logical pixels) and give every interactive widget a stable
//! `id`. Clicks run the same layout with [`Ui::dry`] and read [`Ui::hit`]: one
//! function draws and hit-tests, so they never disagree.
use crate::hud::{HudAtlas, HudBatch, Rect};
use ab_glyph::{Font as _, FontRef, PxScale, ScaleFont as _};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    path::Path,
};

/// A Horizon-only preference from `horizon.txt` beside `options.txt`
/// (`key:value` lines), so vanilla's options file stays exactly as vanilla
/// writes it.
pub fn preference(dir: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("horizon.txt")).ok()?;
    text.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        (k.trim() == key).then(|| v.trim().to_owned())
    })
}
/// Set (or with None remove) one preference, keeping the others.
pub(crate) fn set_preference(dir: &Path, key: &str, value: Option<&str>) {
    let text = std::fs::read_to_string(dir.join("horizon.txt")).unwrap_or_default();
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| l.split_once(':').is_none_or(|(k, _)| k.trim() != key))
        .map(str::to_owned)
        .collect();
    if let Some(v) = value {
        lines.push(format!("{key}:{v}"));
    }
    let mut out = lines.join("\n");
    out.push('\n');
    let _ = std::fs::write(dir.join("horizon.txt"), out);
}

/// The overlays' palette (`menu_style`) in the HUD's colour encoding, plus the
/// translucent plates the overlays draw over the game.
pub(crate) mod color {
    use horizon_client_render::menu_style::{self, OverlayColours};
    pub use menu_style::hud_colour as hex;
    fn p() -> &'static OverlayColours {
        &menu_style::get().overlay
    }
    /// The page, under every veil.
    pub fn bg() -> u32 {
        hex(p().page, 255)
    }
    /// Hover plates, secondary buttons, fields, the segmented track: the
    /// dark palette's soft plate, as ink over the veil so the plates read the
    /// same over any backdrop (over the page colour they are `plate_soft`).
    pub fn raised() -> u32 {
        hex(p().ink, 20)
    }
    /// Pressed plates and a switch that is off (`plate`, the same way).
    pub fn hover() -> u32 {
        hex(p().ink, 36)
    }
    /// One-pixel rules between rows, slider tracks.
    pub fn border() -> u32 {
        hex(p().rule, 255)
    }
    /// Text and selection (`ink`).
    pub fn text() -> u32 {
        hex(p().ink, 255)
    }
    /// Values and secondary text (`ink_soft`).
    pub fn muted() -> u32 {
        hex(p().ink_soft, 255)
    }
    pub fn accent() -> u32 {
        hex(p().accent, 255)
    }
    pub fn on_accent() -> u32 {
        hex(p().on_accent, 255)
    }
    pub(crate) fn with_alpha(c: u32, a: f32) -> u32 {
        let base = (c >> 24) as f32;
        (c & 0x00ff_ffff) | ((base * a.clamp(0.0, 1.0)).round() as u32) << 24
    }
}

/// The type scale and shapes (`menu_style`), in dp.
pub(crate) fn sizes() -> &'static horizon_client_render::menu_style::Sizes {
    &horizon_client_render::menu_style::get().sizes
}
pub(crate) fn small() -> f32 {
    sizes().caption
}
pub(crate) fn body() -> f32 {
    sizes().label
}
/// The boot screen's wordmark (`display`) and console lines (`micro`).
fn display() -> f32 {
    sizes().display
}
fn micro() -> f32 {
    sizes().micro
}
/// Fields; plates (hover rows, selection).
pub(crate) fn radius() -> f32 {
    sizes().radius
}
pub(crate) fn radius_plate() -> f32 {
    sizes().radius_plate
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Face {
    Regular,
    Medium,
    /// The wordmark and page titles (the design system's 500).
    SemiBold,
    /// Counts, timestamps and the boot screen's console lines.
    Mono,
    /// What `SemiBold` is in the PC's launcher ([`Ui::fine`]).
    Bold,
}
#[cfg(not(test))]
const TEST_FONTS: Option<horizon_client_render::menu_style::Fonts> = None;
#[cfg(test)]
const TEST_FONTS: Option<horizon_client_render::menu_style::Fonts> =
    Some(horizon_client_render::menu_style::Fonts {
        regular: horizon_theme::fonts::GEIST_REGULAR,
        medium: horizon_theme::fonts::GEIST_MEDIUM,
        semibold: horizon_theme::fonts::GEIST_SEMIBOLD,
        mono: horizon_theme::fonts::GEIST_MONO,
    });
struct Fonts {
    faces: [FontRef<'static>; 5],
    // The shared Geist is the phone/game family. Only the desktop launcher
    // opts into the newer PC faces; custom menu-style families stay as given.
    desktop_geist: bool,
}
impl Fonts {
    /// The faces given in `menu_style`; none given, none (unit tests take the design system's).
    fn load() -> Option<Self> {
        let given = horizon_client_render::menu_style::get()
            .fonts
            .or(TEST_FONTS)?;
        let f = |b: &'static [u8]| FontRef::try_from_slice(b).expect("given font");
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let bold = given.semibold;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let bold = include_bytes!("../../horizon-theme/fonts/Geist-Bold.ttf");
        // horizon-theme is a dev dependency of horizon-client-lib. Compare
        // the checked-in shared bytes directly only for desktop production.
        #[cfg(any(target_os = "android", target_os = "ios"))]
        let desktop_geist = false;
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let desktop_geist = given.regular == include_bytes!("../../horizon-theme/fonts/Geist-Regular.ttf").as_slice()
            && given.medium == include_bytes!("../../horizon-theme/fonts/Geist-Medium.ttf").as_slice()
            && given.semibold == include_bytes!("../../horizon-theme/fonts/Geist-SemiBold.ttf").as_slice()
            && given.mono == include_bytes!("../../horizon-theme/fonts/GeistMono-Regular.ttf").as_slice();
        Some(Self {
            faces: [
                f(given.regular),
                f(given.medium),
                f(given.semibold),
                f(given.mono),
                f(bold),
            ],
            desktop_geist,
        })
    }
    /// Exact PC designer fonts, never linked into Android/iOS binaries.
    fn desktop() -> Option<&'static Self> {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            static DESKTOP: std::sync::OnceLock<Fonts> = std::sync::OnceLock::new();
            Some(DESKTOP.get_or_init(|| {
                let f = |b: &'static [u8]| FontRef::try_from_slice(b).expect("bundled desktop Geist");
                Self {
                    faces: [
                        f(include_bytes!("../../horizon-theme/fonts/Geist-Desktop-Regular.ttf")),
                        f(include_bytes!("../../horizon-theme/fonts/Geist-Desktop-Medium.ttf")),
                        f(include_bytes!("../../horizon-theme/fonts/Geist-Desktop-SemiBold.ttf")),
                        f(include_bytes!("../../horizon-theme/fonts/GeistMono-Regular.ttf")),
                        f(include_bytes!("../../horizon-theme/fonts/Geist-Bold.ttf")),
                    ],
                    desktop_geist: false,
                }
            }))
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        { None }
    }
    /// OFL Pixelify Sans travels with the launcher. Only the Android launcher needs
    /// a bootstrap pixel face before the user's Minecraft assets are prepared.
    fn bootstrap_pixel() -> Option<&'static Self> {
        #[cfg(any(target_os = "android", test))]
        {
            static PIXEL: std::sync::OnceLock<Fonts> = std::sync::OnceLock::new();
            Some(PIXEL.get_or_init(|| {
                let medium = include_bytes!("../../horizon-theme/fonts/PixelifySans-Medium.ttf");
                let semibold = include_bytes!("../../horizon-theme/fonts/PixelifySans-SemiBold.ttf");
                let f = |b: &'static [u8]| FontRef::try_from_slice(b).expect("bundled Pixelify Sans");
                Self { faces: [f(medium), f(medium), f(semibold), f(medium), f(semibold)], desktop_geist: false }
            }))
        }
        #[cfg(not(any(target_os = "android", test)))]
        { None }
    }
    fn face(&self, f: Face) -> &FontRef<'static> {
        &self.faces[f as usize]
    }
    /// The ab_glyph scale for an em size in pixels.
    fn scale(&self, f: Face, px: f32) -> PxScale {
        let font = self.face(f);
        let upem = font.units_per_em().unwrap_or(1000.0);
        PxScale::from(px * font.height_unscaled() / upem)
    }
}
/// `text` without its `§` formatting codes (`StringDecomposer.iterateFormatted`
/// skips the `§` and the character after it, a lone trailing `§` too).
pub(crate) fn unformatted(text: &str) -> impl Iterator<Item = char> + '_ {
    let mut chars = text.chars();
    std::iter::from_fn(move || {
        loop {
            match chars.next()? {
                '§' => {
                    chars.next();
                }
                ch => return Some(ch),
            }
        }
    })
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    /// Raster origin (quarter pixels) and PC/legacy family selector ([`Ui::fine`]).
    Glyph(Face, u16, u16, u8, bool),
    BootstrapPixelGlyph(Face, u16, u16),
    PlatformLine(u64),
    /// A quarter disc (`false`) or a 1px quarter ring of this radius in pixels.
    Corner(u16, bool),
    Profile([u8; 16], u16, CoverMask),
    LauncherPhoto,
    AnnouncementPhoto(bool, [u8; 16]),
    SharePoster(u64),
    FacebookShareBadge,
    /// A picture made for its exact size: the place it belongs to (0: none) and what it shows.
    Bitmap(u64, u64),
}
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum CoverMask {
    RoundRect,
    Album,
    Discover,
    MiniPlayer,
    Circle,
}
impl CoverMask {
    fn from_flags(circle: bool, album: bool) -> Self {
        if circle { Self::Circle } else if album { Self::Album } else { Self::RoundRect }
    }
    fn radius(self, side: f32) -> f32 {
        match self {
            Self::Circle => side * 0.5,
            Self::RoundRect => standard_cover_radius(side),
            Self::Album => side * 0.017,
            Self::Discover => discover_art_radius(side),
            Self::MiniPlayer => side * 0.105,
        }
    }
}
/// No cover's corners are rounder than this on the PC, however large it is.
pub(crate) const PC_COVER_RADIUS: f32 = 6.0;
pub(crate) fn standard_cover_radius(side: f32) -> f32 {
    side * 0.075
}

pub(crate) fn discover_art_radius(side: f32) -> f32 {
    side * 0.025
}

#[derive(Clone, Copy)]
struct Cached {
    rect: Option<Rect>,
    /// Offset of the bitmap from the pen (glyphs) in pixels.
    left: f32,
    top: f32,
}
/// Glyphs and corner masks rasterized into the atlas region `horizon/ui-text`.
struct Cache {
    /// None: no fonts were given, and text comes from the pack's font (`pack_layout`).
    fonts: Option<Fonts>,
    entries: HashMap<Key, Cached>,
    shelf: (u32, u32, u32),
    recycle: bool,
    line_widths: HashMap<u64, f32>,
    pending: Vec<crate::font::Patch>,
    /// Atlas address and launcher partition mode. Neither shelf entries nor
    /// pending patches may cross a transition between launcher and game.
    atlas: (usize, bool),
}
thread_local! {
    static CACHE: RefCell<Option<Cache>> = const { RefCell::new(None) };
    static ANDROID_LAUNCHER_FRAME: Cell<bool> = const { Cell::new(false) };
    static PIXEL_FONT: Cell<bool> = const { Cell::new(false) };
    static MIN_DENSITY: Cell<f32> = const { Cell::new(1.0) };
    static MAX_DENSITY: Cell<f32> = const { Cell::new(f32::INFINITY) };
}
/// Limit launcher-specific atlas and font decisions to the Android launcher's
/// event loop. The game uses the same thread and the same themed UI library.
pub struct AndroidLauncherFrameScope(bool);
impl AndroidLauncherFrameScope {
    pub fn enter() -> Self {
        Self(ANDROID_LAUNCHER_FRAME.with(|flag| flag.replace(true)))
    }
}
impl Drop for AndroidLauncherFrameScope {
    fn drop(&mut self) { ANDROID_LAUNCHER_FRAME.with(|flag| flag.set(self.0)); }
}
/// Meridian: the smallest density `Ui` draws at, the display's own (a phone's ~2.6), so a
/// phone's launcher has its native apps' size, not a 1040x700 window's squeezed onto it.
pub fn set_min_density(density: f32) {
    MIN_DENSITY.with(|d| d.set(density));
}
/// Meridian: the largest density `Ui` draws at (no limit unless set). The PC launcher sets it to the
/// same value as the floor, so it keeps its own page size at any window size (R1).
pub fn set_max_density(density: f32) {
    MAX_DENSITY.with(|d| d.set(density));
}
/// Whether `Ui` draws text with the resource pack's pixel bitmap font instead of the modern
/// TrueType faces (default: `false`, modern font).
pub fn pixel_font() -> bool {
    PIXEL_FONT.with(Cell::get)
}
/// Toggle between the modern TrueType faces (`false`) and Minecraft's pixel bitmap font (`true`).
pub(crate) fn set_pixel_font(pixel: bool) {
    PIXEL_FONT.with(|flag| flag.set(pixel));
}
const LAUNCHER_FONT_KEY: &str = "launcherFont";
/// Load the persisted launcher font choice from `dir/horizon.txt` (`pixel` vs `modern`).
pub(crate) fn load_pixel_font_pref(dir: &Path) -> bool {
    let pixel = preference(dir, LAUNCHER_FONT_KEY).is_some_and(|v| v.eq_ignore_ascii_case("pixel"));
    set_pixel_font(pixel);
    pixel
}
/// Apply and persist the launcher font choice to `dir/horizon.txt`, preserving other preferences.
pub(crate) fn save_pixel_font_pref(dir: &Path, pixel: bool) {
    set_pixel_font(pixel);
    set_preference(
        dir,
        LAUNCHER_FONT_KEY,
        Some(if pixel { "pixel" } else { "modern" }),
    );
}
/// Whether this atlas has loaded the resource pack's pixel bitmap font (prepared 26.3 files exist).
pub fn pack_font_ready(atlas: &HudAtlas) -> bool {
    if system_launcher_text() { atlas.font.has_visible_default_glyph('A') }
    else { atlas.font.glyph('A').rect.is_some() }
}
/// Available only in the Android launcher, not the game.
pub(crate) fn system_launcher_text() -> bool {
    horizon_client_render::android_runtime::launcher_text::available()
}
/// Scripts and sequences that require contextual shaping or bidirectional ordering even
/// when a bitmap atlas happens to hold images for their individual Unicode scalars.
pub(crate) fn contextual_script(c: char) -> bool {
    matches!(c as u32,
        0x0590..=0x08ff | 0x0900..=0x0fff | 0x1000..=0x109f |
        0x1780..=0x17ff | 0x1a00..=0x1cff | 0x200c..=0x200f |
        0x202a..=0x202e | 0x2066..=0x2069 | 0xa840..=0xa87f |
        0xfb1d..=0xfdff | 0xfe70..=0xfeff | 0x1ee00..=0x1eeff)
}
fn use_pixel_pack_for_line(atlas: &HudAtlas, text: &str) -> bool {
    if !pixel_font() || !pack_font_ready(atlas) { return false; }
    // Other game/desktop typography stays as before. For Android launcher text a
    // single Latin A must not select a partial pack for a Japanese or Arabic row.
    !system_launcher_text() || text.is_ascii() || unformatted(text).all(|ch| {
        ch.is_whitespace() || (!contextual_script(ch) && atlas.font.has_visible_default_glyph(ch))
    })
}
/// Whether the bundled modern faces cover every non-whitespace character in `text`.
pub fn bundled_font_covers(text: &str) -> bool {
    let Some(fonts) = Fonts::load() else {
        return true;
    };
    text.chars().all(|ch| {
        ch.is_whitespace()
            || [Face::Regular, Face::Medium, Face::SemiBold, Face::Mono]
                .into_iter()
                .all(|face| fonts.face(face).glyph_id(ch).0 != 0)
    })
}
/// Reloaded atlases can occupy the same address with empty run-time slots.
pub fn reset_atlas() {
    CACHE.with(|cache| *cache.borrow_mut() = None);
}
/// Discard an *unsubmitted* batch and redraw it against a fresh UI page on overflow.
pub fn recycle_full_page(atlas: &HudAtlas) -> bool {
    with_cache(atlas, Cache::next_epoch)
}
/// Takes the first `rows` rows of the page, as a page full of pictures does.
#[cfg(test)]
pub(crate) fn fill_page(atlas: &HudAtlas, rows: u32) {
    with_cache(atlas, |c| c.shelf = (0, rows, 0));
}
/// How many rows of the page are in use.
#[cfg(test)]
pub(crate) fn used_rows(atlas: &HudAtlas) -> u32 {
    with_cache(atlas, |c| c.shelf.1 + c.shelf.2)
}
/// A lost/skipped surface frame may not have applied either UI or resource-pack patches.
pub fn retry_uploads(atlas: &HudAtlas, mut patches: Vec<crate::font::Patch>) {
    with_cache(atlas, |c| {
        patches.append(&mut c.pending);
        c.pending = patches;
    });
}
fn cache_identity(atlas: &HudAtlas) -> (usize, bool) {
    (atlas as *const HudAtlas as usize, ANDROID_LAUNCHER_FRAME.with(Cell::get))
}
fn with_cache<R>(atlas: &HudAtlas, f: impl FnOnce(&mut Cache) -> R) -> R {
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let id = cache_identity(atlas);
        let cache = c.get_or_insert_with(|| Cache {
            fonts: Fonts::load(),
            entries: HashMap::new(),
            shelf: (0, 0, 0),
            recycle: false,
            line_widths: HashMap::new(),
            pending: Vec::new(),
            atlas: id,
        });
        if cache.atlas != id {
            cache.atlas = id;
            cache.entries.clear();
            cache.shelf = (0, 0, 0);
            cache.recycle = false;
            cache.pending.clear();
        }
        f(cache)
    })
}
fn fade_swatch_color(rgb: u32, progress: f32) -> u32 {
    let mul = 1. - progress.clamp(0., 1.) * (245. / 255.);
    let channel = |shift: u32| ((((rgb >> shift) & 255) as f32 * mul).round() as u32) << shift;
    color::hex(channel(16) | channel(8) | channel(0), 255)
}

fn poster_preview_pixels(pixels: &[u8], (sw, sh): (u32, u32), (dw, dh): (u32, u32)) -> Vec<u8> {
    if (sw, sh) == (dw, dh) {
        return pixels.to_vec();
    }
    let mut out = Vec::with_capacity(dw as usize * dh as usize * 4);
    for y in 0..dh {
        for x in 0..dw {
            let mut sum = [0u32; 4];
            let mut count = 0;
            for sy in y * sh / dh..(y + 1) * sh / dh {
                for sx in x * sw / dw..(x + 1) * sw / dw {
                    let p = (sy as usize * sw as usize + sx as usize) * 4;
                    for (c, dst) in sum.iter_mut().enumerate() {
                        *dst += pixels[p + c] as u32;
                    }
                    count += 1;
                }
            }
            out.extend(sum.map(|v| ((v + count / 2) / count) as u8));
        }
    }
    out
}

impl Cache {
    // Reserve a narrow strip of the existing launcher page for these two
    // always-visible share assets. No extra atlas pixels or shelf allocations:
    // heavy catalog browsing cannot shrink the poster or evict the brand badge.
    fn share_slots(atlas: &HudAtlas) -> Option<(Rect, Rect)> {
        let page = atlas.sprites.get("horizon/ui-text")?;
        if !ANDROID_LAUNCHER_FRAME.with(Cell::get) || page.w < 2048 || page.h < 1024 {
            return None;
        }
        let aw = atlas.width as f32;
        let ah = atlas.height as f32;
        let rect = |y: u32, w: u32, h: u32| Rect {
            u0: page.u1 - 270.0 / aw,
            u1: page.u1 - (270 - w) as f32 / aw,
            v0: page.v0 + y as f32 / ah,
            v1: page.v0 + (y + h) as f32 / ah,
            w,
            h,
        };
        Some((rect(0, 270, 480), rect(481, 96, 96)))
    }

    fn region(atlas: &HudAtlas) -> Option<Rect> {
        let mut page = atlas.sprites.get("horizon/ui-text").copied()?;
        if let Some((poster, _)) = Self::share_slots(atlas) {
            page.u1 = poster.u0 - 1.0 / atlas.width as f32;
            page.w -= 271;
        }
        Some(page)
    }

    fn upload_fixed(&mut self, atlas: &HudAtlas, rect: Rect, rgba: Vec<u8>) -> Rect {
        self.pending.push(crate::font::Patch {
            x: (rect.u0 * atlas.width as f32).round() as u32,
            y: (rect.v0 * atlas.height as f32).round() as u32,
            width: rect.w,
            height: rect.h,
            rgba,
        });
        rect
    }
    /// Never recycle a slot while any vertex in the current batch can still sample it.
    /// A fitting allocation that runs out of space requests a new frame/epoch instead.
    fn next_epoch(&mut self) -> bool {
        if !std::mem::take(&mut self.recycle) { return false; }
        self.entries.clear();
        self.shelf = (0, 0, 0);
        true
    }
    fn place(&mut self, atlas: &HudAtlas, w: u32, h: u32) -> Option<(u32, u32, Rect)> {
        let region = Self::region(atlas)?;
        if w > region.w || h > region.h { return None; }
        let (mut x, mut y, mut row) = self.shelf;
        if x + w > region.w {
            x = 0;
            y += row + 1;
            row = 0;
        }
        if y + h > region.h {
            self.recycle = true;
            // The game never asks for a new page, so there it starts again at once.
            if !ANDROID_LAUNCHER_FRAME.with(Cell::get) {
                self.entries.clear();
                self.shelf = (0, 0, 0);
            }
            return None;
        }
        self.shelf = (x + w + 1, y, row.max(h));
        Some((x, y, region))
    }
    fn upload(&mut self, atlas: &HudAtlas, w: u32, h: u32, alpha: &[f32]) -> Option<Rect> {
        let rgba = alpha
            .iter()
            .flat_map(|a| [255, 255, 255, (a.clamp(0.0, 1.0) * 255.0).round() as u8])
            .collect();
        self.upload_rgba(atlas, w, h, rgba)
    }
    fn upload_rgba(&mut self, atlas: &HudAtlas, w: u32, h: u32, rgba: Vec<u8>) -> Option<Rect> {
        let (x, y, region) = self.place(atlas, w, h)?;
        let (ax, ay) = (
            (region.u0 * atlas.width as f32).round() as u32 + x,
            (region.v0 * atlas.height as f32).round() as u32 + y,
        );
        self.pending.push(crate::font::Patch {
            x: ax,
            y: ay,
            width: w,
            height: h,
            rgba,
        });
        let (aw, ah) = (atlas.width as f32, atlas.height as f32);
        Some(Rect {
            u0: ax as f32 / aw,
            v0: ay as f32 / ah,
            u1: (ax + w) as f32 / aw,
            v1: (ay + h) as f32 / ah,
            w,
            h,
        })
    }
    fn platform_line(
        &mut self, atlas: &HudAtlas, text: &str, px: f32, face: Face, paint: bool
    ) -> Option<(f32, Option<Rect>)> {
        use std::hash::{Hash, Hasher};
        use horizon_client_render::android_runtime::launcher_text::shape;
        let q = (px * 4.).round() as u16;
        let locale = crate::launcher_backend::i18n::current().code();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (text, locale, q, face).hash(&mut h);
        let id = h.finish();
        let key = Key::PlatformLine(id);
        if let Some(cached) = self.entries.get(&key) {
            return Some((cached.left, cached.rect));
        }
        if !paint && let Some(w) = self.line_widths.get(&id) {
            return Some((*w, None));
        }
        let line = shape(text, locale, q, face as u8, paint)?;
        if self.line_widths.len() >= 512 { self.line_widths.clear(); }
        self.line_widths.insert(id, line.advance);
        if !paint { return Some((line.advance, None)); }
        let rgba = line.alpha.iter().flat_map(|a| [255, 255, 255, *a]).collect();
        let rect = self.upload_rgba(atlas, line.width, line.height, rgba)?;
        self.entries.insert(key, Cached { rect: Some(rect), left: line.advance, top: 0. });
        Some((line.advance, Some(rect)))
    }

    fn typefaces(&self, pixel: bool, fine: bool) -> Option<&Fonts> {
        if pixel { return Fonts::bootstrap_pixel(); }
        let given = self.fonts.as_ref()?;
        if fine && given.desktop_geist { Fonts::desktop().or(Some(given)) } else { Some(given) }
    }
    fn glyph(&mut self, atlas: &HudAtlas, face: Face, id: ab_glyph::GlyphId, px: f32, pixel: bool, quarter: u8, fine: bool) -> Cached {
        let size = (px * 4.0).round() as u16;
        let key = if pixel { Key::BootstrapPixelGlyph(face, id.0, size) }
            else { Key::Glyph(face, id.0, size, quarter, fine) };
        if let Some(c) = self.entries.get(&key) {
            return *c;
        }
        let Some(fonts) = self.typefaces(pixel, fine) else {
            return Cached {
                rect: None,
                left: 0.0,
                top: 0.0,
            };
        };
        let scale = fonts.scale(face, f32::from(size) / 4.0);
        let glyph = id.with_scale_and_position(scale, ab_glyph::point(f32::from(quarter) / 4.0, 0.0));
        let made = match fonts.face(face).outline_glyph(glyph) {
            Some(outline) => {
                let b = outline.px_bounds();
                let (w, h) = (b.width() as u32, b.height() as u32);
                let mut alpha = vec![0.0; (w * h) as usize];
                outline.draw(|x, y, c| {
                    if x < w && y < h {
                        alpha[(y * w + x) as usize] = c;
                    }
                });
                // Light text on dark backgrounds reads thin: a gentle boost.
                for a in &mut alpha {
                    *a = a.powf(0.85);
                }
                Cached {
                    rect: self.upload(atlas, w, h, &alpha),
                    left: b.min.x,
                    top: b.min.y,
                }
            }
            None => Cached {
                rect: None,
                left: 0.0,
                top: 0.0,
            },
        };
        if made.rect.is_some() || made.left == 0.0 {
            self.entries.insert(key, made);
        }
        made
    }
    fn corner(&mut self, atlas: &HudAtlas, r: u16, ring: bool) -> Option<Rect> {
        let key = Key::Corner(r, ring);
        if let Some(c) = self.entries.get(&key) {
            return c.rect;
        }
        // The top-left quadrant of a circle centred at (r, r), 4x4 supersampled.
        let n = u32::from(r);
        let rf = f32::from(r);
        let mut alpha = vec![0.0; (n * n) as usize];
        for y in 0..n {
            for x in 0..n {
                let mut hits = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let px = x as f32 + (sx as f32 + 0.5) / 4.0;
                        let py = y as f32 + (sy as f32 + 0.5) / 4.0;
                        let d = ((px - rf).powi(2) + (py - rf).powi(2)).sqrt();
                        if d <= rf && (!ring || d >= rf - 1.0) {
                            hits += 1;
                        }
                    }
                }
                alpha[(y * n + x) as usize] = hits as f32 / 16.0;
            }
        }
        let rect = self.upload(atlas, n, n, &alpha);
        if rect.is_some() {
            self.entries.insert(
                key,
                Cached {
                    rect,
                    left: 0.0,
                    top: 0.0,
                },
            );
        }
        rect
    }
}

/// One frame of design-system drawing, in dp: the
/// launcher's logical pixels, scaled so the screen reads like the launcher's
/// 1040x700 window at any size.
pub struct Ui<'a> {
    pub atlas: &'a HudAtlas,
    pub batch: &'a mut HudBatch,
    /// The screen in dp.
    pub w: f32,
    pub h: f32,
    /// The cursor in dp.
    pub cursor: (f32, f32),
    /// Physical pixels per dp.
    pub density: f32,
    scale: f32,
    /// The PC's launcher: letters at quarter pixels, kerned and set tighter, and icons and pictures
    /// made for exactly the pixels they take, since the page is sampled without filtering.
    pub(crate) fine: Cell<bool>,
    /// The mouse is dragging the window's or a panel's edge: pictures keep a size that is already there.
    pub(crate) moving: Cell<bool>,
}
/// How much closer the PC sets the letters than the font does, in ems: the larger, the closer.
fn tracking(face: Face, size: f32) -> f32 {
    match face {
        Face::Mono => 0.0,
        Face::Bold => -0.015 - 0.025 * ((size - 14.0) / 10.0).clamp(0.0, 1.0),
        _ => -0.01,
    }
}
/// A line `width` dp thick through `points`, its ends and joins round, or with no width the area they enclose.
pub(crate) struct Shape {
    pub points: Vec<[f32; 2]>,
    pub closed: bool,
    pub width: f32,
}
pub(crate) fn hashed(value: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}
/// `src` cut to the shape of the new size around `focus` (0 to 1 each way) and resized to it: every
/// pixel is the mean of what it covers.
fn cut(src: &[u8], (sw, sh): (u32, u32), focus: (f32, f32), (dw, dh): (u32, u32)) -> Vec<u8> {
    let step = (sw as f32 / dw as f32).min(sh as f32 / dh as f32);
    let axis = |focus: f32, n: u32, limit: u32| -> Vec<(usize, Vec<f32>)> {
        let from = (limit as f32 - step * n as f32) * focus;
        (0..n)
            .map(|i| {
                let mid = from + (i as f32 + 0.5) * step;
                let reach = (step * 0.5).max(1.0);
                let first = ((mid - reach).floor().max(0.0) as usize).min(limit as usize - 1);
                let last = ((mid + reach).ceil() as usize).clamp(first + 1, limit as usize);
                let mut weights: Vec<f32> = (first..last)
                    .map(|s| {
                        let s = s as f32;
                        if step >= 1.0 {
                            ((s + 1.0).min(mid + step * 0.5) - s.max(mid - step * 0.5)).max(0.0)
                        } else {
                            (1.0 - (s + 0.5 - mid).abs()).max(0.0)
                        }
                    })
                    .collect();
                let sum = weights.iter().sum::<f32>().max(1e-6);
                weights.iter_mut().for_each(|w| *w /= sum);
                (first, weights)
            })
            .collect()
    };
    let (columns, rows) = (axis(focus.0, dw, sw), axis(focus.1, dh, sh));
    let stride = sw as usize * 4;
    let mut out = Vec::with_capacity(dw as usize * dh as usize * 4);
    let mut line = vec![0.0f32; stride];
    for (first, weights) in rows {
        line.fill(0.0);
        for (row, weight) in src.chunks_exact(stride).skip(first).zip(&weights) {
            for (sum, pixel) in line.chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                // By how solid it is, or the colour of clear pixels shows at the edges.
                let solid = f32::from(pixel[3]) * weight;
                (0..3).for_each(|c| sum[c] += f32::from(pixel[c]) * solid);
                sum[3] += solid;
            }
        }
        for (first, weights) in &columns {
            let mut sum = [0.0f32; 4];
            for (pixel, weight) in line.chunks_exact(4).skip(*first).zip(weights) {
                sum.iter_mut().zip(pixel).for_each(|(sum, v)| *sum += v * weight);
            }
            let solid = sum[3].max(1e-3);
            out.extend([sum[0] / solid, sum[1] / solid, sum[2] / solid, sum[3]].map(|v| v.round() as u8));
        }
    }
    out
}
/// The photo of the sign-in page and the announcement: width, height and pixels.
pub(crate) fn login_hero() -> Option<(u32, u32, Vec<u8>)> {
    crate::launcher_backend::profile_art::decode_login_hero(include_bytes!("mobile_launcher/art/login-hero.webp"))
        .ok()
        .map(|art| (art.width, art.height, art.rgba))
}
/// Its other form in [`Ui::photo`], with straight corners on the right.
const LEFT_PHOTO: u64 = 1;
/// Takes the corners off a picture `w` wide, `r` pixels round.
pub(crate) fn round_corners(rgba: &mut [u8], w: usize, r: f32) {
    let h = rgba.len() / 4 / w;
    let past = |i: usize, n: usize| ((i as f32 + 0.5 - n as f32 * 0.5).abs() - (n as f32 * 0.5 - r)).max(0.0);
    for (i, pixel) in rgba.chunks_exact_mut(4).enumerate() {
        let cover = (r + 0.5 - past(i % w, w).hypot(past(i / w, h))).clamp(0.0, 1.0);
        pixel[3] = (f32::from(pixel[3]) * cover).round() as u8;
    }
}
/// Vanilla's line: the baseline sits this many font pixels below its top, and the line is
/// [`PACK_LINE`] tall.
const PACK_ASCENT: f32 = 7.0;
const PACK_LINE: f32 = 9.0;
/// A design-system size `px` sets a line about this much taller than itself.
const PACK_LINE_PER_PX: f32 = 1.2;
/// How many quarter pixels [`Ui::fit`] steps a proportional shrink down at most, for a size
/// that rounded up.
const FIT_STEPS: usize = 8;
/// The whole-pixel scale the pack's font is drawn at for text of `px` physical pixels: the
/// nearest to the line it would have in the design system's fonts.
fn pack_scale(px: f32) -> f32 {
    (px * PACK_LINE_PER_PX / PACK_LINE).round().max(1.0)
}
/// `text` without `§` formatting codes, with Arabic letters shaped and RTL runs visually ordered
/// (borrowed without allocating on plain LTR text).
fn visual_text(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('§') {
        let stripped: String = unformatted(text).collect();
        std::borrow::Cow::Owned(crate::bidi::visual_str(&stripped).into_owned())
    } else {
        crate::bidi::visual_str(text)
    }
}
/// `text` laid out in the resource pack's own font, `px` physical pixels in size: what the
/// overlays draw when `menu_style` gives them no fonts (vanilla's look), so the on-screen
/// keyboard's keys keep their labels. Returns the advance and emits the glyph quads, as
/// `Ui::layout`.
fn pack_layout(
    atlas: &HudAtlas,
    density: f32,
    line: Option<f32>,
    px: f32,
    text: &str,
    mut emit: impl FnMut(f32, f32, f32, f32, Rect),
) -> f32 {
    let gui = pack_scale(px);
    let ascent = PACK_ASCENT * gui;
    let baseline = line.map(|l| ((l * density - PACK_LINE * gui) / 2.0 + ascent).round());
    let visual = visual_text(text);
    let mut pen = 0.0;
    for ch in visual.chars() {
        let g = atlas.font.glyph(ch);
        if let (Some(base), Some(rect)) = (baseline, g.rect) {
            emit(
                (pen + g.left * gui).round(),
                base + ((g.top - PACK_ASCENT) * gui).round(),
                (g.right - g.left) * gui,
                (g.bottom - g.top) * gui,
                rect,
            );
        }
        pen += g.advance * gui;
    }
    pen
}
impl<'a> Ui<'a> {
    /// `cursor` is in GUI pixels, like every screen's input.
    pub fn new(atlas: &'a HudAtlas, batch: &'a mut HudBatch, cursor: (f32, f32)) -> Self {
        let scale = batch.scale;
        let (pw, ph) = (batch.width * scale, batch.height * scale);
        let density = (pw / 1040.0)
            .min(ph / 700.0)
            .max(MIN_DENSITY.with(Cell::get))
            .min(MAX_DENSITY.with(Cell::get))
            .clamp(1.0, 4.0);
        Self {
            atlas,
            w: pw / density,
            h: ph / density,
            cursor: (cursor.0 * scale / density, cursor.1 * scale / density),
            density,
            scale,
            fine: Cell::new(false),
            moving: Cell::new(false),
            batch,
        }
    }
    /// Whether a picture this large (dp) is made for its pixels: not while its size follows the
    /// mouse, and none that would take most of the page.
    fn exact(&self, w: f32, h: f32) -> bool {
        self.fine.get() && !self.moving.get() && w * h * self.density * self.density < 1.6e6
    }
    /// Draws a picture of `w` by `h` physical pixels with its corner at (`x`, `y`), also physical,
    /// tinted with `ink` (see [`Self::made`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn bitmap(
        &mut self, place: u64, what: u64, x: f32, y: f32, w: u32, h: u32, ink: u32, make: impl FnOnce() -> Vec<u8>,
    ) {
        if let Some(rect) = self.made(place, what, (w, h), make) {
            let s = self.scale;
            self.batch.rect_uv(x / s, y / s, w as f32 / s, h as f32 / s, rect, ink);
        }
    }
    /// Where the page holds the picture `what`; `make` gives its RGBA once. One `place` (not 0) has
    /// one picture at a time, so that a new one takes the old one's room.
    pub(crate) fn made(&self, place: u64, what: u64, (w, h): (u32, u32), make: impl FnOnce() -> Vec<u8>) -> Option<Rect> {
        if w == 0 || h == 0 {
            return None;
        }
        let (atlas, key) = (self.atlas, Key::Bitmap(place, what));
        with_cache(atlas, |c| {
            if let Some(cached) = c.entries.get(&key) {
                return cached.rect;
            }
            let old = c.entries.iter().find_map(|(k, v)| match k {
                Key::Bitmap(p, _) if place != 0 && *p == place => Some((*k, v.rect?)),
                _ => None,
            });
            let rect = match old.filter(|(_, r)| (r.w, r.h) == (w, h)) {
                Some((k, r)) => {
                    c.entries.remove(&k);
                    c.upload_fixed(atlas, r, make())
                }
                None => c.upload_rgba(atlas, w, h, make())?,
            };
            c.entries.insert(key, Cached { rect: Some(rect), left: 0.0, top: 0.0 });
            Some(rect)
        })
    }
    /// The black shadow of a box with round corners: `alpha` inside it, gone `blur` outside it.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn shadow(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, blur: f32, alpha: u8) {
        let (x0, y0, x1, y1) = (self.px_x(x), self.px_y(y), self.px_x(x + w), self.px_y(y + h));
        let blur = (blur * self.density).round().min((x1 - x0).min(y1 - y0) * 0.5).floor();
        if blur < 1.0 {
            return;
        }
        // Four corners and the one pixel between them, which the sides stretch.
        let r = (radius * self.density).round();
        let n = blur + blur.max(r);
        let side = 2 * n as u32 + 1;
        let made = self.made(0, hashed(("shadow", blur as u32, r as u32)), (side, side), || {
            let past = |v: u32| (v as f32 - n).abs() - (n - blur + 0.5 - r);
            (0..side * side)
                .flat_map(|i| {
                    let (dx, dy) = (past(i % side), past(i / side));
                    let out = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
                    let t = (0.5 - out / (2.0 * blur)).clamp(0.0, 1.0);
                    [255, 255, 255, (t * t * (3.0 - 2.0 * t) * 255.0).round() as u8]
                })
                .collect()
        });
        let Some(rect) = made else { return };
        let s = self.scale;
        let cuts = |from: f32, to: f32| [from - blur, from - blur + n, to + blur - n, to + blur];
        let (xs, ys) = (cuts(x0, x1), cuts(y0, y1));
        let texels = |from: f32, to: f32| {
            let one = (to - from) / side as f32;
            [from, from + one * n, from + one * (n + 1.0), to]
        };
        let (us, vs) = (texels(rect.u0, rect.u1), texels(rect.v0, rect.v1));
        for (i, j) in (0..9).map(|i| (i % 3, i / 3)) {
            let (w, h) = (xs[i + 1] - xs[i], ys[j + 1] - ys[j]);
            if w > 0.0 && h > 0.0 {
                let part = Rect { u0: us[i], u1: us[i + 1], v0: vs[j], v1: vs[j + 1], ..rect };
                self.batch.rect_uv(xs[i] / s, ys[j] / s, w / s, h / s, part, color::hex(0x000000, alpha));
            }
        }
    }
    /// Lines and areas in one ink, each pixel as full as they cover it (`points` in dp).
    pub(crate) fn mask(&mut self, shapes: &[Shape], ink: u32) {
        use std::hash::{Hash, Hasher};
        let d = self.density;
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for (shape, at) in shapes.iter().flat_map(|s| s.points.iter().map(move |at| (s, at))) {
            for i in 0..2 {
                lo[i] = lo[i].min((at[i] - shape.width * 0.5) * d);
                hi[i] = hi[i].max((at[i] + shape.width * 0.5) * d);
            }
        }
        let corner = lo.map(|v| (v - 0.5).floor());
        let [w, h] = [0, 1].map(|i| (hi[i] + 0.5 - corner[i]).ceil());
        if ink >> 24 == 0 || !(1.0..=512.0).contains(&w) || !(1.0..=512.0).contains(&h) {
            return;
        }
        let shapes: Vec<(Vec<[f32; 2]>, bool, f32)> = shapes
            .iter()
            .map(|s| (s.points.iter().map(|at| [at[0] * d - corner[0], at[1] * d - corner[1]]).collect(), s.closed, s.width * d * 0.5))
            .collect();
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        for (points, closed, half) in &shapes {
            (points.len(), closed, (half * 64.0).round() as i32).hash(&mut hash);
            points.iter().flatten().for_each(|v| ((v * 64.0).round() as i32).hash(&mut hash));
        }
        let (columns, rows) = (w as u32, h as u32);
        self.bitmap(0, hash.finish(), corner[0], corner[1], columns, rows, ink, || {
            let mut rgba = Vec::with_capacity((columns * rows * 4) as usize);
            for i in 0..columns * rows {
                let (x, y) = ((i % columns) as f32 + 0.5, (i / columns) as f32 + 0.5);
                let mut cover = 0.0f32;
                for (points, closed, half) in &shapes {
                    let (mut near, mut inside) = (f32::MAX, false);
                    let last = if *closed || *half == 0.0 { Some([points[points.len() - 1], points[0]]) } else { None };
                    for [a, b] in points.windows(2).map(|p| [p[0], p[1]]).chain(last) {
                        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                        let t = (((x - a[0]) * dx + (y - a[1]) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
                        near = near.min((x - a[0] - t * dx).hypot(y - a[1] - t * dy));
                        if (a[1] > y) != (b[1] > y) && x < a[0] + dx * (y - a[1]) / dy {
                            inside = !inside;
                        }
                    }
                    let out = if *half > 0.0 { near - half } else if inside { -near } else { near };
                    cover = cover.max((0.5 - out).clamp(0.0, 1.0));
                }
                // The same boost as the letters' (see `Cache::glyph`).
                rgba.extend([255, 255, 255, (cover.powf(0.85) * 255.0).round() as u8]);
            }
            rgba
        });
    }
    /// The part of a photo around `focus`, made for exactly the pixels it takes.
    fn photo(
        &mut self, id: u64, (x, y, w, h): (f32, f32, f32, f32), radius: f32, focus: (f32, f32),
        art: impl FnOnce() -> Option<(u32, u32, Vec<u8>)>,
    ) {
        let (x0, y0) = (self.px_x(x), self.px_y(y));
        let (w, h) = ((self.px_x(x + w) - x0) as u32, (self.px_y(y + h) - y0) as u32);
        let r = (radius * self.density).round();
        self.bitmap(0, hashed((id, w, h, r as u32)), x0, y0, w, h, 0xffffffff, || {
            let Some((aw, ah, rgba)) = art() else { return vec![0; (w * h * 4) as usize] };
            let mut rgba = cut(&rgba, (aw, ah), focus, (w, h));
            round_corners(&mut rgba, w as usize, r);
            if id == LEFT_PHOTO {
                let half = w as usize / 2;
                rgba.chunks_exact_mut(4).enumerate().filter(|(i, _)| i % w as usize >= half).for_each(|(_, pixel)| pixel[3] = 255);
            }
            rgba
        });
    }
    /// Move rasterized glyphs into the batch's atlas uploads (real frames only).
    pub fn finish(self) {
        let pending = with_cache(self.atlas, |c| {
            c.next_epoch(); // no more vertices will be recorded in this frame
            std::mem::take(&mut c.pending)
        });
        self.batch.patches.extend(pending);
        // Pack glyphs `layout` borrowed from the resource pack's font.
        self.batch.patches.extend(self.atlas.font.take_patches());
    }

    // ---- geometry, snapped to physical pixels ----
    fn px_x(&self, v: f32) -> f32 {
        (v * self.density).round()
    }
    fn px_y(&self, v: f32) -> f32 {
        (v * self.density).round()
    }
    fn raw_fill(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, color: u32) {
        if x1 > x0 && y1 > y0 {
            let s = self.scale;
            self.batch.fill(
                self.atlas,
                x0 / s,
                y0 / s,
                (x1 - x0) / s,
                (y1 - y0) / s,
                color,
            );
        }
    }
    fn corner_quad(&mut self, rect: Rect, x: f32, y: f32, r: f32, flip: (bool, bool), color: u32) {
        let (u0, u1) = if flip.0 {
            (rect.u1, rect.u0)
        } else {
            (rect.u0, rect.u1)
        };
        let (v0, v1) = if flip.1 {
            (rect.v1, rect.v0)
        } else {
            (rect.v0, rect.v1)
        };
        let s = self.scale;
        let (gx, gy, gr) = (x / s, y / s, r / s);
        self.batch.quad(
            [[gx, gy], [gx + gr, gy], [gx + gr, gy + gr], [gx, gy + gr]],
            [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
            color,
        );
    }
    fn corners(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, ring: bool, color: u32) {
        if r < 1.0 {
            return;
        }
        let atlas = self.atlas;
        if let Some(rect) = with_cache(atlas, |c| c.corner(atlas, r as u16, ring)) {
            self.corner_quad(rect, x0, y0, r, (false, false), color);
            self.corner_quad(rect, x1 - r, y0, r, (true, false), color);
            self.corner_quad(rect, x1 - r, y1 - r, r, (true, true), color);
            self.corner_quad(rect, x0, y1 - r, r, (false, true), color);
        } else if !ring {
            // No room for the mask: square corners, not holes.
            for (x, y) in [(x0, y0), (x1 - r, y0), (x1 - r, y1 - r), (x0, y1 - r)] {
                self.raw_fill(x, y, x + r, y + r, color);
            }
        }
    }
    /// A filled rectangle with rounded corners.
    pub(crate) fn rounded(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
        if color >> 24 == 0 {
            return;
        }
        let (x0, y0, x1, y1) = (
            self.px_x(x),
            self.px_y(y),
            self.px_x(x + w),
            self.px_y(y + h),
        );
        let r = (radius * self.density)
            .round()
            .min(((x1 - x0) / 2.0).floor())
            .min(((y1 - y0) / 2.0).floor())
            .max(0.0);
        if r < 1.0 {
            self.raw_fill(x0, y0, x1, y1, color);
            return;
        }
        self.raw_fill(x0 + r, y0, x1 - r, y1, color);
        self.raw_fill(x0, y0 + r, x0 + r, y1 - r, color);
        self.raw_fill(x1 - r, y0 + r, x1, y1 - r, color);
        self.corners(x0, y0, x1, y1, r, false, color);
    }
    /// Round mask and continuous per-vertex colour; no overlapping scanlines.
    pub(crate) fn rounded_vertical_fade(
        &mut self, x: f32, y: f32, side: f32, rgb: u32,
    ) {
        let first = self.batch.vertices.len();
        let y0 = self.px_y(y) / self.scale;
        let y1 = self.px_y(y + side) / self.scale;
        self.rounded(x, y, side, side, side / 2., color::hex(0xffffff, 255));
        let height = (y1 - y0).max(1.);
        for vertex in &mut self.batch.vertices[first..] {
            vertex.color = fade_swatch_color(rgb, (vertex.pos[1] - y0) / height);
        }
    }

    /// A 1px rounded border.
    pub(crate) fn border(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
        if color >> 24 == 0 {
            return;
        }
        let (x0, y0, x1, y1) = (
            self.px_x(x),
            self.px_y(y),
            self.px_x(x + w),
            self.px_y(y + h),
        );
        let r = (radius * self.density)
            .round()
            .min(((x1 - x0) / 2.0).floor())
            .min(((y1 - y0) / 2.0).floor())
            .max(0.0);
        self.raw_fill(x0 + r, y0, x1 - r, y0 + 1.0, color);
        self.raw_fill(x0 + r, y1 - 1.0, x1 - r, y1, color);
        self.raw_fill(x0, y0 + r, x0 + 1.0, y1 - r, color);
        self.raw_fill(x1 - 1.0, y0 + r, x1, y1 - r, color);
        self.corners(x0, y0, x1, y1, r, true, color);
    }

    // ---- text ----
    /// `text` laid out at `px` pixels to the em: its advance in physical pixels.
    /// `§` codes are dropped (the design system keeps its own colours). A
    /// character Geist lacks, such as a pack's private-use icon, is the
    /// resource pack's default-font glyph: vanilla's 9px line scaled onto
    /// Geist's, or at GUI scale as the pack draws it when every character is
    /// such a glyph (a picture title).
    ///
    /// If `line` is provided, each quad's `(gx, gy, w, h, rect)` is emitted
    /// relative to `(x0, y0)` with baseline alignment in physical pixels,
    /// without heap allocation.
    #[allow(clippy::too_many_arguments)]
    fn layout(
        atlas: &HudAtlas,
        gui: f32,
        density: f32,
        fine: bool,
        line: Option<f32>,
        face: Face,
        px: f32,
        text: &str,
        mut emit: impl FnMut(f32, f32, f32, f32, Rect),
    ) -> f32 {
        let face = if fine && face == Face::SemiBold { Face::Bold } else { face };
        let closer = if fine { tracking(face, px / density) * px } else { 0.0 };
        with_cache(atlas, |c| {
            if use_pixel_pack_for_line(atlas, text) {
                return pack_layout(atlas, density, line, px, text, &mut emit);
            }
            // Android shapes scripts missing from Geist before Minecraft assets are installed.
            // Use logical Unicode here; Android performs its own shaping and bidi reordering.
            if system_launcher_text() && !text.is_ascii()
                && (unformatted(text).any(contextual_script) || c.typefaces(false, fine).is_none_or(|fonts|
                    unformatted(text).any(|ch| !ch.is_whitespace() && fonts.face(face).glyph_id(ch).0 == 0)))
            {
                let plain: std::borrow::Cow<'_, str> = if text.contains('§') {
                    std::borrow::Cow::Owned(unformatted(text).collect())
                } else { std::borrow::Cow::Borrowed(text) };
                if let Some((advance, rect)) = c.platform_line(atlas, &plain, px, face, line.is_some()) {
                    if let (Some(h), Some(rect)) = (line, rect) {
                        emit(-3.0, ((h * density - rect.h as f32) * 0.5).round(),
                            rect.w as f32, rect.h as f32, rect);
                    }
                    return advance;
                }
            }
            if c.fonts.is_none() {
                return pack_layout(atlas, density, line, px, text, &mut emit);
            }
            let visual = visual_text(text);
            // Choose one family for the whole line so kerning, fit and paint agree.
            // Unsupported scripts stay on their existing platform/Geist/pack path.
            let pixel = pixel_font() && ANDROID_LAUNCHER_FRAME.with(Cell::get)
                && Fonts::bootstrap_pixel().is_some_and(|f| visual.chars().all(|ch|
                    ch.is_whitespace() || f.face(face).glyph_id(ch).0 != 0));
            let (ascent, descent, scale, all_pack) = {
                let fonts = c.typefaces(pixel, fine).unwrap();
                let scale = fonts.scale(face, px);
                let f = fonts.face(face).as_scaled(scale);
                let (ascent, descent) = (f.ascent(), f.descent());
                // Only private-use picture titles draw at fixed GUI scale; real Unicode text in
                // non-Geist scripts (CJK, Arabic, Hindi, ...) scales with Geist's line height so
                // headings, captions and `Ui::fit` shrink cleanly.
                let all_pack = !visual.is_empty()
                    && visual.chars().all(|ch| {
                        let pua = ('\u{E000}'..='\u{F8FF}').contains(&ch)
                            || ('\u{F0000}'..='\u{10FFFF}').contains(&ch);
                        (pua && fonts.face(face).glyph_id(ch).0 == 0)
                            .then(|| atlas.font.glyph(ch))
                            .filter(|g| g.rect.is_some() || g.right <= 0.0)
                            .is_some()
                    });
                (ascent, descent, scale, all_pack)
            };
            let baseline =
                line.map(|l| ((l * density - (ascent - descent)) / 2.0 + ascent).round());
            let k = if all_pack {
                gui
            } else {
                (ascent - descent) / 9.0
            };
            let (mut pen, mut prev) = (0.0, None);
            for ch in visual.chars() {
                let is_pack = !ch.is_whitespace()
                    && c.typefaces(pixel, fine)
                        .is_some_and(|f| f.face(face).glyph_id(ch).0 == 0);
                let pack = is_pack
                    .then(|| atlas.font.glyph(ch))
                    // The pack lacks it too (its missing glyph): Geist's box, like vanilla's.
                    .filter(|g| g.rect.is_some() || g.right <= 0.0);
                if let Some(g) = pack {
                    if let (Some(base), Some(rect)) = (baseline, g.rect) {
                        // Vanilla's baseline is 7 below the line's top.
                        let (x, y) = ((pen + g.left * k).round(), ((g.top - 7.0) * k).round());
                        emit(
                            x,
                            base + y,
                            (g.right - g.left) * k,
                            (g.bottom - g.top) * k,
                            rect,
                        );
                    }
                    pen += g.advance * k;
                    prev = None;
                    continue;
                }
                let (id, advance, kern) = {
                    let Some(fonts) = c.typefaces(pixel, fine) else {
                        break;
                    };
                    let font = fonts.face(face);
                    let id = font.glyph_id(ch);
                    let f = font.as_scaled(scale);
                    (id, f.h_advance(id) + closer, prev.map_or(0.0, |p| f.kern(p, id)))
                };
                pen += kern;
                if let Some(base) = baseline
                    && !ch.is_whitespace()
                {
                    let quarters = if fine { (pen * 4.0).round() } else { 0.0 };
                    let g = c.glyph(atlas, face, id, px, pixel, quarters.rem_euclid(4.0) as u8, fine);
                    if let Some(rect) = g.rect {
                        emit(
                            if fine { (quarters / 4.0).floor() + g.left } else { (pen + g.left).round() },
                            base + g.top,
                            rect.w as f32,
                            rect.h as f32,
                            rect,
                        );
                    }
                }
                pen += advance;
                prev = Some(id);
            }
            pen
        })
    }
    /// The largest size, up to `size`, at which `text` fits `room` dp: what a label wider than
    /// its box is drawn at. The design system's fonts shrink in proportion, measured again
    /// since a size is drawn at quarter pixels. The pack's font (no fonts given) draws at whole
    /// scales only, so a proportional shrink can round back to the same width: it takes the
    /// largest whole scale that fits, and never goes below the font's own pixels (text wider
    /// than `room` even then keeps that size).
    pub(crate) fn fit(&self, face: Face, size: f32, text: &str, room: f32) -> f32 {
        let wide = self.measure(face, size, text);
        if wide <= room || wide <= 0.0 {
            return size;
        }
        if use_pixel_pack_for_line(self.atlas, text)
            || with_cache(self.atlas, |c| c.fonts.is_none())
        {
            let px = (size * self.density * 4.0).round() / 4.0;
            let scale = pack_scale(px);
            let fits = (room / (wide / scale)).floor().clamp(1.0, scale);
            return fits * PACK_LINE / PACK_LINE_PER_PX / self.density;
        }
        let quarter = 0.25 / self.density;
        let mut fit = size * room / wide;
        for _ in 0..FIT_STEPS {
            if self.measure(face, fit, text) <= room || fit <= quarter {
                break;
            }
            fit -= quarter;
        }
        fit
    }
    /// The advance of `text` in dp.
    pub(crate) fn measure(&self, face: Face, size: f32, text: &str) -> f32 {
        let px = (size * self.density * 4.0).round() / 4.0;
        Self::layout(
            self.atlas,
            self.scale,
            self.density,
            self.fine.get(),
            None,
            face,
            px,
            text,
            |_, _, _, _, _| {},
        ) / self.density
    }
    /// Draw a line of text in a `line`-tall box whose top is `y` (the
    /// launcher's line heights: about 1.45 × size for the interface);
    /// returns its width in dp.
    pub(crate) fn text_line(
        &mut self,
        face: Face,
        size: f32,
        line: f32,
        x: f32,
        y: f32,
        color: u32,
        text: &str,
    ) -> f32 {
        let px = (size * self.density * 4.0).round() / 4.0;
        let (x0, y0) = (self.px_x(x), self.px_y(y));
        let draw_line = if color >> 24 != 0 { Some(line) } else { None };
        let s = self.scale;
        let batch = &mut self.batch;
        let width = Self::layout(
            self.atlas,
            self.scale,
            self.density,
            self.fine.get(),
            draw_line,
            face,
            px,
            text,
            |gx, gy, w, h, rect| {
                batch.rect_uv((x0 + gx) / s, (y0 + gy) / s, w / s, h / s, rect, color);
            },
        );
        width / self.density
    }
    /// Text in a `1.45 × size` line box whose top is `y`.
    pub(crate) fn text(
        &mut self,
        face: Face,
        size: f32,
        x: f32,
        y: f32,
        color: u32,
        text: &str,
    ) -> f32 {
        self.text_line(face, size, (size * 1.45).round(), x, y, color, text)
    }
    pub(crate) fn text_centered(
        &mut self,
        face: Face,
        size: f32,
        cx: f32,
        y: f32,
        color: u32,
        text: &str,
    ) {
        let w = self.measure(face, size, text);
        self.text(face, size, cx - w / 2.0, y, color, text);
    }

    /// Draw the shared, unsquared photo with a centered cover crop. Only the UVs change on resize.
    pub(crate) fn launcher_photo(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.launcher_photo_rounded(x, y, w, h, 0.0);
    }

    /// Round the photo corners by slicing the existing atlas quad; no new texture.
    pub(crate) fn launcher_photo_rounded(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        if self.exact(w, h) {
            return self.photo(0, (x, y, w, h), radius, (0.30, 0.50), login_hero);
        }
        let photo = with_cache(self.atlas, |cache| {
            if let Some(cached) = cache.entries.get(&Key::LauncherPhoto) {
                return cached.rect;
            }
            let art = crate::launcher_backend::profile_art::decode_login_hero(include_bytes!(
                "mobile_launcher/art/login-hero.webp"
            ))
            .ok()?;
            let rect = cache.upload_rgba(self.atlas, art.width, art.height, art.rgba)?;
            cache.entries.insert(
                Key::LauncherPhoto,
                Cached {
                    rect: Some(rect),
                    left: 0.0,
                    top: 0.0,
                },
            );
            Some(rect)
        });
        if let Some(mut rect) = photo {
            let aspect = rect.w as f32 / rect.h as f32;
            let u = (rect.u1 - rect.u0) * (1.0 - w / h / aspect).max(0.0);
            let v = (rect.v1 - rect.v0) * (1.0 - h / w * aspect).max(0.0);
            rect.u0 += u * 0.30;
            rect.u1 -= u * 0.70;
            rect.v0 += v * 0.50;
            rect.v1 -= v * 0.50;
            self.rounded_uv(rect, (x, y, w, h), radius);
        }
    }

    // Keep one reusable atlas slot per source. Two visible cards must never alias the same slot.
    /// The launcher's photo at the left end of a card: straight on the right, where the card goes on.
    pub(crate) fn launcher_photo_left(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32) {
        if self.exact(w, h) {
            self.photo(LEFT_PHOTO, (x, y, w, h), radius, (0.30, 0.50), login_hero);
        } else {
            self.launcher_photo_rounded(x, y, w, h, radius);
        }
    }

    pub(crate) fn announcement_photo(
        &mut self, art: &crate::launcher_backend::profile_art::Art, github: bool,
        bounds: (f32, f32, f32, f32), radius: f32,
    ) -> bool {
        let (x, y, w, h) = bounds;
        if w <= 0.0 || h <= 0.0 || art.width != 512 || art.height != 288 { return false; }
        if self.exact(w, h) {
            self.photo(hashed(&art.key), bounds, radius, (0.5, 0.5), || Some((art.width, art.height, art.rgba.clone())));
            return true;
        }
        let mut digest = [0; 16];
        let Some(seed) = art.key.as_bytes().get(..16) else { return false; };
        digest.copy_from_slice(seed);
        let key = Key::AnnouncementPhoto(github, digest);
        let rect = with_cache(self.atlas, |cache| {
            if let Some(cached) = cache.entries.get(&key) { return cached.rect; }
            let old = cache.entries.keys().find(|k| matches!(k, Key::AnnouncementPhoto(source, _) if *source == github)).copied();
            let r = if let Some(r) = old.and_then(|k| cache.entries.remove(&k)).and_then(|c| c.rect) {
                cache.pending.push(crate::font::Patch {
                    x: (r.u0 * self.atlas.width as f32).round() as u32,
                    y: (r.v0 * self.atlas.height as f32).round() as u32,
                    width: art.width, height: art.height, rgba: art.rgba.clone(),
                });
                r
            } else { cache.upload_rgba(self.atlas, art.width, art.height, art.rgba.clone())? };
            cache.entries.insert(key, Cached {rect: Some(r), left: 0.0, top: 0.0});
            Some(r)
        });
        let Some(mut rect) = rect else { return false; };
        let u = (rect.u1 - rect.u0) * (1.0 - w / h * 9.0 / 16.0).max(0.0) * 0.5;
        let v = (rect.v1 - rect.v0) * (1.0 - h / w * 16.0 / 9.0).max(0.0) * 0.5;
        rect.u0 += u; rect.u1 -= u;
        rect.v0 += v; rect.v1 -= v;
        self.rounded_uv(rect, (x,y,w,h), radius);
        true
    }

    fn rounded_uv(&mut self, rect: Rect, (x, y, w, h): (f32, f32, f32, f32), radius: f32) {
        let k = self.density / self.scale;
        let r = radius.clamp(0.0, w.min(h) * 0.5);
        if r <= 0.0 {
            self.batch
                .rect_uv(x * k, y * k, w * k, h * k, rect, 0xffffffff);
            return;
        }
        let du = rect.u1 - rect.u0;
        let dv = rect.v1 - rect.v0;
        let mut band = |a: f32, b: f32, inset: f32| {
            let mut uv = rect;
            uv.u0 += du * inset / w;
            uv.u1 -= du * inset / w;
            uv.v0 += dv * a / h;
            uv.v1 = rect.v0 + dv * b / h;
            self.batch.rect_uv(
                (x + inset) * k,
                (y + a) * k,
                (w - 2.0 * inset) * k,
                (b - a) * k,
                uv,
                0xffffffff,
            );
        };
        let rows = (r * k).ceil().clamp(1.0, 24.0) as usize;
        for i in 0..rows {
            let a = r * i as f32 / rows as f32;
            let b = r * (i + 1) as f32 / rows as f32;
            let dy = r - (a + b) * 0.5;
            let inset = r - (r * r - dy * dy).max(0.0).sqrt();
            band(a, b, inset);
            band(h - b, h - a, inset);
        }
        if h > 2.0 * r {
            band(r, h - r, 0.0);
        }
    }

    /// The Facebook action uses a bundled brand asset, in its own atlas slot.
    pub(crate) fn facebook_share_badge(&mut self, x: f32, y: f32, side: f32) {
        if side <= 0. {
            return;
        }
        const ART: &[u8; 96 * 96 * 4] =
            include_bytes!("mobile_launcher/art/facebook-share.rgba");
        let rect = with_cache(self.atlas, |cache| {
            if let Some(cached) = cache.entries.get(&Key::FacebookShareBadge) {
                return cached.rect;
            }
            let rect = if let Some((_, badge)) = Cache::share_slots(self.atlas) {
                cache.upload_fixed(self.atlas, badge, ART.to_vec())
            } else {
                cache.upload_rgba(self.atlas, 96, 96, ART.to_vec())?
            };
            cache.entries.insert(
                Key::FacebookShareBadge,
                Cached { rect: Some(rect), left: 0., top: 0. },
            );
            Some(rect)
        });
        if let Some(rect) = rect {
            self.rounded_uv(rect, (x, y, side, side), 0.);
        } else {
            self.rounded(x, y, side, side, side * 0.5, color::hex(0x343434, 255));
            self.text_centered(Face::SemiBold, side * 0.34, x + side * 0.5,
                y + side * 0.32, 0xffffffff, "\u{2197}");
        }
    }

    /// One reusable slot for the current portrait poster, even after many profile/style changes.
    pub(crate) fn share_poster(
        &mut self,
        serial: u64,
        pixels: &[u8],
        dim: (u32, u32),
        bounds: (f32, f32, f32, f32),
    ) -> bool {
        let (tw, th) = dim;
        let (x, y, w, h) = bounds;
        if tw == 0 || th == 0 || pixels.len() != tw as usize * th as usize * 4 || w <= 0. || h <= 0. {
            return false;
        }
        let key = Key::SharePoster(serial);
        let rect = with_cache(self.atlas, |cache| {
            if let Some(c) = cache.entries.get(&key) {
                return c.rect;
            }
            let old = cache
                .entries
                .keys()
                .find(|k| matches!(k, Key::SharePoster(_)))
                .copied();
            let prev = old.and_then(|k| cache.entries.remove(&k)).and_then(|c| c.rect);
            // The portrait preview alone nearly fills the height of the shared
            // glyph atlas. When other art is already resident, prefer a smaller
            // display-only raster to a blank preview.
            let r = if let Some((poster, _)) = Cache::share_slots(self.atlas)
                .filter(|(r, _)| r.w == tw && r.h == th)
            {
                cache.upload_fixed(self.atlas, poster, pixels.to_vec())
            } else if let Some(r) = prev.filter(|r| r.w <= tw && r.h <= th) {
                cache.pending.push(crate::font::Patch {
                    x: (r.u0 * self.atlas.width as f32).round() as u32,
                    y: (r.v0 * self.atlas.height as f32).round() as u32,
                    width: r.w,
                    height: r.h,
                    rgba: poster_preview_pixels(pixels, (tw, th), (r.w, r.h)),
                });
                r
            } else {
                let mut slot = None;
                let region = Cache::region(self.atlas)?;
                for scale in [1, 2, 4] {
                    let w = (tw / scale).max(1);
                    let h = (th / scale).max(1);
                    let (left, top, row) = cache.shelf;
                    let y = if left + w > region.w { top + row + 1 } else { top };
                    if w > region.w || y + h > region.h {
                        continue;
                    }
                    slot = cache.upload_rgba(
                        self.atlas, w, h, poster_preview_pixels(pixels, (tw, th), (w, h)),
                    );
                    if slot.is_some() {
                        break;
                    }
                }
                if slot.is_none() && ANDROID_LAUNCHER_FRAME.with(Cell::get) {
                    cache.recycle = true;
                }
                slot?
            };
            cache.entries.insert(
                key,
                Cached {
                    rect: Some(r),
                    left: 0.,
                    top: 0.,
                },
            );
            Some(r)
        });
        if let Some(r) = rect {
            self.rounded_uv(r, (x, y, w, h), w * 0.075);
            true
        } else {
            false
        }
    }

    /// Rasterize the cover once per size bucket, sharing the UI atlas across the picker and Home.
    pub(crate) fn profile_cover(
        &mut self,
        art: &crate::launcher_backend::profile_art::Art,
        x: f32,
        y: f32,
        size: f32,
        circle: bool,
    ) {
        self.cover_tile(
            art,
            x,
            y,
            size,
            circle,
            if size >= 144.0 { 512 } else { 256 },
        );
    }

    /// An enlarged portrait cover keeps corners close to the album-art treatment.
    /// Explicitly circular profile artwork remains circular.
    pub(crate) fn profile_album_cover(
        &mut self,
        art: &crate::launcher_backend::profile_art::Art,
        x: f32,
        y: f32,
        size: f32,
        circle: bool,
        cap: usize,
    ) {
        self.masked_cover_tile(art, x, y, size, CoverMask::from_flags(circle, true), cap);
    }

    /// A separately keyed mask for small Android dock artwork; its rounded
    /// square must not replace the mask of the same image on any other surface.
    pub(crate) fn mini_player_cover(
        &mut self,
        art: &crate::launcher_backend::profile_art::Art,
        x: f32,
        y: f32,
        size: f32,
        circle: bool,
    ) {
        let mask = if circle { CoverMask::Circle } else { CoverMask::MiniPlayer };
        self.masked_cover_tile(art, x, y, size, mask, 128);
    }

    /// Decorations share the same 2048×1024 atlas with the active profile and text.
    /// Bound their sampling resolution independently of the size drawn on screen.
    pub(crate) fn cover_tile(
        &mut self,
        art: &crate::launcher_backend::profile_art::Art,
        x: f32,
        y: f32,
        size: f32,
        circle: bool,
        cap: usize,
    ) {
        self.masked_cover_tile(art, x, y, size, CoverMask::from_flags(circle, false), cap);
    }

    pub(crate) fn discover_cover_tile(
        &mut self,
        art: &crate::launcher_backend::profile_art::Art,
        x: f32,
        y: f32,
        size: f32,
    ) {
        self.masked_cover_tile(art, x, y, size, CoverMask::Discover, 128);
    }

    fn masked_cover_tile(
        &mut self,
        art: &crate::launcher_backend::profile_art::Art,
        x: f32,
        y: f32,
        size: f32,
        mask: CoverMask,
        cap: usize,
    ) {
        let width = art.width as usize;
        if width == 0
            || art.height != art.width
            || width > 512
            || art.rgba.len() != width * width * 4
        {
            return;
        }
        let exact = self.exact(size, size);
        let side = if exact {
            ((size * self.density).round() as usize).max(1)
        } else {
            ((size * self.density).ceil() as usize)
                .next_power_of_two()
                .clamp(32, cap)
                .min(width)
        };
        let Some(hash) = art
            .key
            .as_bytes()
            .get(..16)
            .and_then(|bytes| bytes.try_into().ok())
        else {
            return;
        };
        let key = Key::Profile(hash, side as u16, mask);
        let rect = with_cache(self.atlas, |cache| {
            if let Some(cached) = cache.entries.get(&key) {
                return cached.rect;
            }
            let mut pixels = if exact {
                cut(&art.rgba, (art.width, art.height), (0.5, 0.5), (side as u32, side as u32))
            } else {
                art.pixels_at(side as u32).into_owned()
            };
            let mut radius = mask.radius(side as f32);
            if self.fine.get() && mask != CoverMask::Circle {
                radius = radius.min(PC_COVER_RADIUS * self.density);
            }
            let edge = side as f32 * 0.5 - radius;
            for row in 0..side {
                for col in 0..side {
                    let offset = 4 * (row * side + col);
                    let dist =
                        |n: usize| ((n as f32 + 0.5 - side as f32 * 0.5).abs() - edge).max(0.0);
                    let alpha = (radius + 0.5 - dist(row).hypot(dist(col))).clamp(0.0, 1.0);
                    pixels[offset + 3] = (pixels[offset + 3] as f32 * alpha).round() as u8;
                }
            }
            let rect = cache.upload_rgba(self.atlas, side as u32, side as u32, pixels)?;
            cache.entries.insert(
                key,
                Cached {
                    rect: Some(rect),
                    left: 0.0,
                    top: 0.0,
                },
            );
            Some(rect)
        });
        if let Some(rect) = rect {
            let scale = self.density / self.scale;
            let (x, y, size) = if exact {
                (self.px_x(x) / self.density, self.px_y(y) / self.density, side as f32 / self.density)
            } else {
                (x, y, size)
            };
            self.batch.rect_uv(
                x * scale,
                y * scale,
                size * scale,
                size * scale,
                rect,
                0xffffffff,
            );
        }
    }
}

// ---- the boot screen ----

/// The boot screen's palette on the pure black: a white wordmark and dimmed
/// console lines (the theme's ink is for light pages).
const BOOT_TEXT: u32 = color::hex(0xFFFFFF, 255);
const BOOT_LOG: u32 = color::hex(0x9BA1A6, 255);

/// The boot screen while the menu is not ready yet: the wordmark centred on
/// pure black and the console's last lines at the bottom right, as the
/// terminal prints them.
pub fn draw_boot(atlas: &HudAtlas, batch: &mut HudBatch, logs: &[String]) {
    // Pure black under everything: the frame's panorama (the title artwork
    // once the bundle is in) must not leak through.
    batch.fill(
        atlas,
        0.0,
        0.0,
        batch.width,
        batch.height,
        color::hex(0x000000, 255),
    );
    wordmark(atlas, batch);
    draw_boot_log(atlas, batch, logs);
}

/// The wordmark's text size, its tagline's, and the height of both together.
fn boot_wordmark_sizes(ui: &Ui) -> (f32, f32, f32) {
    let size = (ui.w / 16.0).clamp(display(), 96.0);
    let small = (size * 0.25).clamp(micro(), 18.0);
    (size, small, size * 1.45 + small * 0.6 + small * 1.5)
}

/// The wordmark with its tagline, centred.
fn wordmark(atlas: &HudAtlas, batch: &mut HudBatch) {
    let mut ui = Ui::new(atlas, batch, (0.0, 0.0));
    let (size, small, block) = boot_wordmark_sizes(&ui);
    let top = (ui.h - block) / 2.0;
    ui.text_centered(Face::SemiBold, size, ui.w / 2.0, top, BOOT_TEXT, "Meridian");
    ui.text_centered(
        Face::Mono,
        small,
        ui.w / 2.0,
        top + size * 1.45 + small * 0.6,
        BOOT_LOG,
        "Built on Horizon",
    );
    ui.finish();
}

/// The console's last lines at the bottom left: long lines wrap word-wise, the block
/// grows upwards only into the space below the wordmark, not over it.
pub fn draw_boot_log(atlas: &HudAtlas, batch: &mut HudBatch, logs: &[String]) {
    if logs.is_empty() {
        return;
    }
    let mut ui = Ui::new(atlas, batch, (0.0, 0.0));
    let (size, line, pad) = (micro(), micro() * 1.5, 16.0);
    let (_, _, block) = boot_wordmark_sizes(&ui);
    let top = (ui.h + block) / 2.0 + pad;
    let max_w = ui.w / 2.0;
    let max_rows = (((ui.h - pad - top) / line) as usize).min(24);
    let mut y = ui.h - pad - line;
    let mut drawn = 0;
    'lines: for text in logs.iter().rev() {
        let chunks = wrapping_lines(&ui, Face::Mono, size, text, max_w);
        for chunk in chunks.iter().rev() {
            if drawn == max_rows {
                break 'lines;
            }
            ui.text(Face::Mono, size, pad, y, BOOT_LOG, chunk);
            y -= line;
            drawn += 1;
        }
    }
    ui.finish();
}

/// The lines `text` wraps into at `max_w`, word-wise; a word wider than
/// `max_w` on its own breaks at the edge.
pub(crate) fn wrapping_lines(ui: &Ui, face: Face, size: f32, text: &str, max_w: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let mut word = word;
        loop {
            let candidate = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if ui.measure(face, size, &candidate) <= max_w {
                line = candidate;
                break;
            }
            if line.is_empty() {
                // The word alone does not fit: hard-break it at the edge.
                let mut end = 0;
                for (i, ch) in word.char_indices() {
                    if i > 0 && ui.measure(face, size, &word[..i]) > max_w {
                        break;
                    }
                    end = i + ch.len_utf8();
                }
                lines.push(word[..end].to_owned());
                word = &word[end..];
            } else {
                lines.push(std::mem::take(&mut line));
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smaller_picture_is_the_mean_of_what_it_covers() {
        let grey = |v: u8| [v, v, v, 255];
        let four_by_two: Vec<u8> = [0, 100, 40, 80, 200, 100, 80, 40].into_iter().flat_map(grey).collect();
        assert_eq!(cut(&four_by_two, (4, 2), (0.0, 0.5), (1, 1)), grey(100));
        assert_eq!(cut(&four_by_two, (4, 2), (1.0, 0.5), (1, 1)), grey(60));
        assert_eq!(cut(&four_by_two, (4, 2), (0.5, 0.5), (4, 2)), four_by_two);
    }
    #[test]
    fn share_poster_fits_a_busy_atlas_and_reuses_the_small_slot() {
        let atlas = HudAtlas::boot();
        reset_atlas();
        with_cache(&atlas, |cache| cache.shelf = (0, 120, 0));
        let mut batch = HudBatch::scratch([416, 920]);
        let mut painter = Ui::new(&atlas, &mut batch, (0., 0.));
        let bounds = (10., 10., 200., 360.);
        assert!(painter.share_poster(1, &vec![12; 270 * 480 * 4], (270, 480), bounds));
        assert!(painter.share_poster(2, &vec![34; 270 * 480 * 4], (270, 480), bounds));
        with_cache(&atlas, |cache| {
            assert!(!cache.recycle);
            let patch = cache.pending.last().unwrap();
            assert_eq!((patch.width, patch.height), (135, 240));
            assert!(patch.rgba.iter().all(|&v| v == 34));
            assert_eq!(cache.shelf, (136, 120, 240));
        });
        reset_atlas();
    }

    #[test]
    fn share_assets_stay_full_size_when_launcher_shelf_is_exhausted() {
        let _scope = AndroidLauncherFrameScope::enter();
        let atlas = HudAtlas::launcher();
        reset_atlas();
        let page = Cache::region(&atlas).unwrap();
        let (poster, badge) = Cache::share_slots(&atlas).unwrap();
        assert!(page.u1 < poster.u0 && poster.v1 < badge.v0);
        assert_eq!((poster.w, poster.h), (270, 480));
        assert_eq!((badge.w, badge.h), (96, 96));
        let shelf = (page.w, page.h, 0);
        with_cache(&atlas, |cache| cache.shelf = shelf);

        let mut batch = HudBatch::scratch([416, 920]);
        let mut painter = Ui::new(&atlas, &mut batch, (0., 0.));
        let bounds = (10., 10., 200., 360.);
        let pixels = vec![12; 270 * 480 * 4];
        assert!(painter.share_poster(1, &pixels, (270, 480), bounds));
        painter.facebook_share_badge(20., 500., 58.);
        // The next frame reuses both slots without uploading unchanged content.
        assert!(painter.share_poster(1, &pixels, (270, 480), bounds));
        painter.facebook_share_badge(20., 500., 58.);
        with_cache(&atlas, |cache| {
            assert_eq!(cache.pending.len(), 2);
            assert_eq!(cache.shelf, shelf);
            assert!(!cache.recycle);
            assert_eq!(cache.pending[0].rgba, pixels);
            assert_eq!((cache.pending[0].width, cache.pending[0].height), (270, 480));
            assert_eq!(cache.pending[1].rgba.as_slice(),
                include_bytes!("mobile_launcher/art/facebook-share.rgba"));
        });
        // A style/profile change updates exactly the poster slot, with the full raster.
        let next = vec![34; 270 * 480 * 4];
        assert!(painter.share_poster(2, &next, (270, 480), bounds));
        with_cache(&atlas, |cache| {
            let patch = cache.pending.last().unwrap();
            assert_eq!((patch.x, patch.y), (cache.pending[0].x, cache.pending[0].y));
            assert_eq!(patch.rgba, next);
            assert_eq!(cache.shelf, shelf);
            assert_eq!(cache.pending.len(), 3);
            assert!(!cache.recycle);
            assert!(!cache.entries.contains_key(&Key::SharePoster(1)));
            assert!(cache.entries.contains_key(&Key::FacebookShareBadge));
        });
        reset_atlas();
    }

    #[test]
    fn switching_launcher_partition_mode_restarts_atlas_cache_at_same_address() {
        let atlas = HudAtlas::launcher();
        reset_atlas();
        let full = Cache::region(&atlas).unwrap();
        with_cache(&atlas, |cache| {
            let r = cache.upload_rgba(&atlas, full.w, 1, vec![5; full.w as usize * 4]).unwrap();
            cache.entries.insert(Key::LauncherPhoto, Cached { rect: Some(r), left: 0., top: 0. });
        });
        {
            let _scope = AndroidLauncherFrameScope::enter();
            let (poster, _) = Cache::share_slots(&atlas).unwrap();
            with_cache(&atlas, |cache| {
                assert_eq!(cache.shelf, (0, 0, 0));
                assert!(cache.entries.is_empty() && cache.pending.is_empty());
                let r = cache.upload_fixed(&atlas, poster, vec![8; 270 * 480 * 4]);
                cache.entries.insert(Key::SharePoster(1), Cached { rect: Some(r), left: 0., top: 0. });
                assert!(Cache::region(&atlas).unwrap().w < full.w);
            });
        }
        with_cache(&atlas, |cache| {
            assert_eq!(cache.shelf, (0, 0, 0));
            assert!(cache.entries.is_empty() && cache.pending.is_empty());
            assert_eq!(Cache::region(&atlas).unwrap().w, full.w);
            assert!(Cache::share_slots(&atlas).is_none());
            assert!(cache.place(&atlas, full.w, full.h).is_some());
        });
        reset_atlas();
    }

    #[test]
    fn album_cover_mask_keeps_circle_and_caches_square_variants_separately() {
        let hash = [7; 16];
        let album = CoverMask::from_flags(false, true);
        let standard = CoverMask::from_flags(false, false);
        let circle = CoverMask::from_flags(true, true);
        assert!(Key::Profile(hash, 512, album) != Key::Profile(hash, 512, standard));
        assert!(Key::Profile(hash, 512, circle)
            == Key::Profile(hash, 512, CoverMask::from_flags(true, false)));
        for size in [180.0, 220.0, 267.0, 300.0] {
            assert!((3.0..=5.2).contains(&album.radius(size)));
            assert!(standard.radius(size) > album.radius(size) * 4.0);
            assert_eq!(circle.radius(size), size * 0.5);
        }
    }

    #[test]
    fn mini_player_cover_mask_keeps_square_art_distinct_at_dock_size() {
        let mini = CoverMask::MiniPlayer;
        let side = 42.0;
        assert!((4.0..=5.0).contains(&mini.radius(side)));
        assert!(mini.radius(side) > CoverMask::RoundRect.radius(side));
        let hash = [9; 16];
        for other in [CoverMask::RoundRect, CoverMask::Album, CoverMask::Discover, CoverMask::Circle] {
            assert!(Key::Profile(hash, 128, mini) != Key::Profile(hash, 128, other));
        }
    }

    #[test]
    fn standard_bitmap_cover_clips_corners_without_resizing_or_touching_discover_mask() {
        let atlas = HudAtlas::boot();
        reset_atlas();
        let mut batch = HudBatch::scratch([416, 920]);
        let art = crate::launcher_backend::profile_art::Art {
            width: 64,
            height: 64,
            rgba: vec![255; 64 * 64 * 4],
            key: "isolated-thumb-fixture".to_owned(),
        };
        let mut ui = Ui::new(&atlas, &mut batch, (0.0, 0.0));
        ui.cover_tile(&art, 18.0, 100.0, 52.0, false, 128);
        ui.discover_cover_tile(&art, 18.0, 180.0, 52.0);
        ui.finish();
        assert!((standard_cover_radius(52.0) - 3.9).abs() < 0.01);
        let masks = batch.patches.iter().filter(|p| p.width == p.height && p.width >= 32).collect::<Vec<_>>();
        assert_eq!(masks.len(), 2, "same bitmap but two independent cached masks");
        let a = masks[0];
        let b = masks[1];
        assert_eq!((a.width, a.height), (b.width, b.height));
        assert_eq!(a.rgba[3], 0);
        assert!(b.rgba[3] > a.rgba[3]);
        let center = (a.width as usize / 2) * (a.width as usize + 1) * 4 + 3;
        assert_eq!((a.rgba[center], b.rgba[center]), (255, 255));
        reset_atlas();
    }

    #[test]
    fn atlas_reload_regenerates_text_and_corners_at_the_same_address() {
        let atlas = HudAtlas::build(&horizon_assets::resource_source::ResourceSource::directory(
            (Path::new("/nonexistent/horizon-test-assets")).to_owned(),
        ))
        .unwrap();
        reset_atlas();
        let draw = |cache: &mut Cache| {
            let glyph = cache
                .fonts
                .as_ref()
                .unwrap()
                .face(Face::Regular)
                .glyph_id('A');
            assert!(
                cache
                    .glyph(&atlas, Face::Regular, glyph, 16.0, false, 0, false)
                    .rect
                    .is_some()
            );
            assert!(cache.corner(&atlas, 8, false).is_some());
            std::mem::take(&mut cache.pending)
        };
        let before = with_cache(&atlas, draw);
        assert_eq!(before.len(), 2);
        assert!(with_cache(&atlas, draw).is_empty());
        reset_atlas();
        let after = with_cache(&atlas, draw);
        assert_eq!(after.len(), 2);
        for (a, b) in before.iter().zip(&after) {
            assert_eq!((a.x, a.y, a.width, a.height), (b.x, b.y, b.width, b.height));
            assert_eq!(a.rgba, b.rgba);
        }
        reset_atlas();
    }

    #[test]
    fn the_boot_atlas_holds_the_run_time_glyph_region_without_a_pack() {
        let atlas = HudAtlas::boot();
        assert_eq!((atlas.width, atlas.height), (1024, 1024));
        assert_eq!(
            atlas.sprites["horizon/ui-text"].texels((atlas.width, atlas.height)),
            (1024, 512)
        );
        assert_eq!(
            atlas.sprites["horizon/white"].texels((atlas.width, atlas.height)),
            (4, 4)
        );
    }

    #[test]
    fn the_boot_screen_centres_the_wordmark_and_left_aligns_the_console() {
        reset_atlas();
        let atlas = HudAtlas::boot();
        let mut batch = HudBatch::scratch([1280, 720]);
        draw_boot(&atlas, &mut batch, &[]);
        // The first quad is the pure black backdrop over the frame's panorama.
        let (w, h) = (batch.width, batch.height);
        let bg = &batch.vertices[..6];
        assert!(bg.iter().all(|v| v.color == 0xFF00_0000));
        assert!(bg.iter().all(|v| v.pos[0] == 0.0 || v.pos[0] == w));
        assert!(bg.iter().all(|v| v.pos[1] == 0.0 || v.pos[1] == h));
        assert!(
            !batch.patches.is_empty(),
            "the glyphs are queued for the atlas"
        );

        let mut batch = HudBatch::scratch([1280, 720]);
        wordmark(&atlas, &mut batch);
        let (min, max) = batch
            .vertices
            .iter()
            .map(|v| v.pos[0])
            .fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
        assert!(
            min < batch.width / 2.0 && max > batch.width / 2.0,
            "the wordmark straddles the centre"
        );
        assert!(((min + max) / 2.0 - batch.width / 2.0).abs() < 1.0);

        let long = "[12:34:56] [Render thread/INFO]: Horizon: resources loaded in 1.0s; 1240 block states, 1500 items, 62 biomes; 8 worker threads".to_owned();
        let mut batch = HudBatch::scratch([1280, 720]);
        draw_boot_log(&atlas, &mut batch, &[long]);
        let (min, max) = batch
            .vertices
            .iter()
            .map(|v| v.pos[0])
            .fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
        assert!(min >= 4.0, "the line stays inside the left inset");
        assert!(
            max - min <= batch.width / 2.0 + 1.0,
            "a too wide line is cut to half the screen"
        );

        // A phone in landscape: a long log stays below the wordmark.
        let mut batch = HudBatch::scratch([1280, 576]);
        wordmark(&atlas, &mut batch);
        let word = batch.vertices.len();
        draw_boot_log(&atlas, &mut batch, &vec!["resources loaded".to_owned(); 60]);
        let (above, below) = batch.vertices.split_at(word);
        let bottom = above.iter().map(|v| v.pos[1]).fold(f32::MIN, f32::max);
        assert!(!below.is_empty() && below.iter().all(|v| v.pos[1] > bottom));

        let mut batch = HudBatch::scratch([1280, 720]);
        let ui = Ui::new(&atlas, &mut batch, (0.0, 0.0));
        let lines = wrapping_lines(
            &ui,
            Face::Mono,
            micro(),
            "the quick brown fox jumps over the lazy dog",
            90.0,
        );
        assert!(lines.len() > 1, "a long line wraps");
        assert!(
            lines
                .iter()
                .all(|l| ui.measure(Face::Mono, micro(), l) <= 90.0),
            "every wrapped line fits"
        );
        assert_eq!(
            lines
                .iter()
                .map(|l| l.split_whitespace().count())
                .sum::<usize>(),
            9,
            "the wrap keeps every word"
        );

        let mut batch = HudBatch::scratch([1280, 720]);
        draw_boot_log(&atlas, &mut batch, &[]);
        assert!(batch.vertices.is_empty() && batch.patches.is_empty());
        reset_atlas();
    }

    /// The quads' top-left corners and UVs `text_line` draws for `text`.
    fn drawn(atlas: &HudAtlas, text: &str) -> (f32, Vec<([f32; 2], [f32; 2])>) {
        let mut batch = HudBatch::new(
            [1280, 720],
            crate::hud::GuiScale {
                requested: 0,
                unicode: false,
            },
        );
        let mut ui = Ui::new(atlas, &mut batch, (0.0, 0.0));
        let w = ui.text_line(Face::Medium, body(), 20.0, 10.0, 10.0, color::text(), text);
        let quads = batch
            .vertices
            .iter()
            .step_by(6)
            .map(|v| (v.pos, v.uv))
            .collect();
        (w, quads)
    }

    #[test]
    fn section_sign_codes_are_formatting_not_text() {
        reset_atlas();
        let atlas = HudAtlas::boot();
        // A pack's lang gives `menu.options` as "§6Options..." (vanilla draws it gold).
        assert_eq!(drawn(&atlas, "§6Options..."), drawn(&atlas, "Options..."));
        assert_eq!(drawn(&atlas, "§lA§r§"), drawn(&atlas, "A"));
        reset_atlas();
    }

    #[test]
    fn with_no_fonts_given_text_is_the_packs_font_at_the_asked_size() {
        let root = std::env::temp_dir().join(format!("hz-ui-nofonts-{}", std::process::id()));
        let font = root.join("assets/minecraft/font");
        let tex = root.join("assets/minecraft/textures/font");
        std::fs::create_dir_all(&font).unwrap();
        std::fs::create_dir_all(&tex).unwrap();
        std::fs::write(
            font.join("default.json"),
            r#"{"providers":[{"type":"bitmap","file":"minecraft:font/a.png","ascent":7,"chars":["a"]}]}"#,
        )
        .unwrap();
        let mut png = Vec::new();
        let mut enc = png::Encoder::new(&mut png, 8, 8);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .unwrap()
            .write_image_data(&[255; 256])
            .unwrap();
        std::fs::write(tex.join("a.png"), png).unwrap();
        reset_atlas();
        let atlas = HudAtlas::build(&horizon_assets::resource_source::ResourceSource::directory(
            root.clone(),
        ))
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let a = atlas.font.glyph('a');
        let uv = a.rect.map(|r| [r.u0, r.v0]).expect("the pack draws a");
        // A key's label: every letter is drawn, the pack's bitmap, as wide as the pack says, at
        // the whole-pixel scale nearest the asked size (23 px: a 27.6 px line, 3 font pixels).
        assert_eq!(pack_scale(23.0), 3.0);
        assert_eq!(
            pack_scale(19.0),
            3.0,
            "a 22.8 px line is nearer three than two"
        );
        assert_eq!(pack_scale(2.0), 1.0, "never below the font's own pixels");
        // A 27 px line holds the pack's 9-pixel line at scale 3 exactly: the baseline, 7 down,
        // is 21 px, so a glyph whose top is the font's ascent starts at the line's top.
        let mut quads = Vec::new();
        let w = pack_layout(&atlas, 1.0, Some(27.0), 23.0, "aa", |x, y, w, h, r| {
            quads.push((x, y, w, h, r))
        });
        assert_eq!(quads.len(), 2);
        assert!(quads.iter().all(|q| [q.4.u0, q.4.v0] == uv));
        assert!(
            quads
                .iter()
                .all(|q| q.1 == 21.0 + ((a.top - 7.0) * 3.0).round()),
            "{quads:?}"
        );
        assert!((w - 2.0 * a.advance * 3.0).abs() < 0.01, "{w}");
        // Measuring draws nothing but keeps the width.
        let mut drawn = 0;
        let mw = pack_layout(&atlas, 1.0, None, 23.0, "aa", |_, _, _, _, _| drawn += 1);
        assert!(drawn == 0 && mw == w);
        reset_atlas();
    }

    /// A pack font of one 8x8 glyph, `a`, in a scratch folder named after `tag`.
    fn one_glyph_pack(tag: &str) -> HudAtlas {
        let root = std::env::temp_dir().join(format!("hz-ui-{tag}-{}", std::process::id()));
        let font = root.join("assets/minecraft/font");
        let tex = root.join("assets/minecraft/textures/font");
        std::fs::create_dir_all(&font).unwrap();
        std::fs::create_dir_all(&tex).unwrap();
        std::fs::write(
            font.join("default.json"),
            r#"{"providers":[{"type":"bitmap","file":"minecraft:font/a.png","ascent":7,"chars":["a"]}]}"#,
        )
        .unwrap();
        let mut png = Vec::new();
        let mut enc = png::Encoder::new(&mut png, 8, 8);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .unwrap()
            .write_image_data(&[255; 256])
            .unwrap();
        std::fs::write(tex.join("a.png"), png).unwrap();
        reset_atlas();
        let atlas = HudAtlas::build(&horizon_assets::resource_source::ResourceSource::directory(
            root.clone(),
        ))
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        atlas
    }

    /// Start this thread's text cache for `atlas` with no fonts given, as vanilla's look runs
    /// (unit tests otherwise take the design system's).
    fn without_fonts(atlas: &HudAtlas) {
        CACHE.with(|c| {
            *c.borrow_mut() = Some(Cache {
                fonts: None,
                entries: HashMap::new(),
                shelf: (0, 0, 0),
                recycle: false,
                line_widths: HashMap::new(),
                pending: Vec::new(),
                atlas: cache_identity(atlas),
            })
        });
    }

    // Mobile fixtures run on Linux too: platform cfg alone cannot select the
    // right typeface. Check both logical modes in the same atlas so cached
    // glyphs cannot leak between them.
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    #[test]
    fn pc_and_legacy_font_metrics_and_raster_cache_remain_independent() {
        let atlas = HudAtlas::launcher();
        reset_atlas();
        let text = "AVATAR To Wa";
        let px = 22.0;
        let expected = |bytes: &'static [u8], face: Face, fine: bool, kern: bool| -> f32 {
            let font = FontRef::try_from_slice(bytes).unwrap();
            let scale = PxScale::from(px * font.height_unscaled() / font.units_per_em().unwrap_or(1000.0));
            let f = font.as_scaled(scale);
            let closer = if fine { tracking(face, px) * px } else { 0.0 };
            let mut prev = None;
            let mut pen = 0.0;
            for ch in text.chars() {
                let id = font.glyph_id(ch);
                if kern { pen += prev.map_or(0.0, |p| f.kern(p, id)); }
                pen += f.h_advance(id) + closer;
                prev = Some(id);
            }
            pen
        };
        let legacy = horizon_theme::fonts::GEIST_REGULAR;
        let pc = include_bytes!("../../horizon-theme/fonts/Geist-Desktop-Regular.ttf");
        let legacy_bold = horizon_theme::fonts::GEIST_SEMIBOLD;
        let pc_bold = include_bytes!("../../horizon-theme/fonts/Geist-Bold.ttf");
        let run = |fine, paint, face| {
            Ui::layout(&atlas, 1.0, 1.0, fine, paint, face, px, text, |_, _, _, _, _| {})
        };
        for (face, phone_bytes, pc_bytes, pc_face) in [
            (Face::Regular, legacy, &pc[..], Face::Regular),
            (Face::SemiBold, legacy_bold, &pc_bold[..], Face::Bold),
        ] {
            let mobile = expected(phone_bytes, face, false, true);
            let desktop = expected(pc_bytes, pc_face, true, true);
            assert!((run(false, None, face) - mobile).abs() < 0.001);
            assert!((run(true, None, face) - desktop).abs() < 0.001);
            assert!((run(false, Some(30.0), face) - mobile).abs() < 0.001);
            assert!((run(true, Some(30.0), face) - desktop).abs() < 0.001);
            assert!((run(false, Some(30.0), face) - mobile).abs() < 0.001);
        }
        with_cache(&atlas, |c| {
            assert!(c.entries.keys().any(|k| matches!(k, Key::Glyph(_, _, _, _, false))));
            assert!(c.entries.keys().any(|k| matches!(k, Key::Glyph(_, _, _, _, true))));
            // Modern PC fonts include an explicit kern table. A custom font
            // with that table must still kern when it uses legacy layout.
            let f = || FontRef::try_from_slice(pc).unwrap();
            c.fonts = Some(Fonts { faces: [f(), f(), f(), f(), f()], desktop_geist: false });
            c.entries.clear();
        });
        let kerned = expected(pc, Face::Regular, false, true);
        let unkerned = expected(pc, Face::Regular, false, false);
        assert_ne!(kerned, unkerned, "fixture pair must exercise an actual kern table");
        assert!((run(false, None, Face::Regular) - kerned).abs() < 0.001);
        reset_atlas();
    }
    #[test]
    fn first_install_pixel_toggle_changes_real_metrics_and_atlas_family() {
        let _scope = AndroidLauncherFrameScope::enter();
        let atlas = HudAtlas::launcher();
        assert!(!pack_font_ready(&atlas));
        reset_atlas();
        let text = "Minecraft Profiles";
        let render = || Ui::layout(&atlas, 1.0, 1.0, false, Some(28.), Face::Medium, 19., text,
            |_, _, _, _, _| {});
        let saved = pixel_font();
        set_pixel_font(false);
        let modern = render();
        set_pixel_font(true);
        let pixel = render();
        set_pixel_font(false);
        let modern_again = render();
        set_pixel_font(saved);
        assert_ne!(modern, pixel);
        assert_eq!(modern, modern_again);
        with_cache(&atlas, |c| {
            assert!(c.entries.keys().any(|k| matches!(k, Key::Glyph(..))));
            assert!(c.entries.keys().any(|k| matches!(k, Key::BootstrapPixelGlyph(..))));
        });
    }

    #[test]
    fn full_ui_page_keeps_live_uvs_until_the_batch_is_discarded() {
        let _scope = AndroidLauncherFrameScope::enter();
        let atlas = HudAtlas::launcher();
        with_cache(&atlas, |c| {
            let region = Cache::region(&atlas).unwrap();
            assert!(c.place(&atlas, region.w, region.h).is_some());
            let live = c.shelf;
            assert!(c.place(&atlas, 1, 1).is_none());
            assert_eq!(live, c.shelf);
            assert!(c.place(&atlas, 1, 1).is_none());
            assert!(c.next_epoch());
            let (x, y, _) = c.place(&atlas, 1, 1).unwrap();
            assert_eq!((x, y), (0, 0));
            assert!(!c.next_epoch());
        });
    }

    /// With the pack's font, a label wider than its key is drawn at the largest whole scale that
    /// fits, and its glyphs stay inside the room: a proportional shrink alone rounds back to the
    /// same scale (13 dp at scale 2, asked 70/80 of it: 11.375 dp, still scale 2).
    #[test]
    fn text_fitted_in_the_packs_font_stays_inside_its_room() {
        let atlas = one_glyph_pack("fit");
        without_fonts(&atlas);
        let mut batch = HudBatch::new(
            [1040, 700],
            crate::hud::GuiScale {
                requested: 1,
                unicode: false,
            },
        );
        let ui = Ui::new(&atlas, &mut batch, (0.0, 0.0));
        assert_eq!(ui.density, 1.0);
        let (face, size, label) = (Face::Medium, 13.0, "aaaa");
        let wide = ui.measure(face, size, label);
        let room = wide * 70.0 / 80.0;
        let once = size * room / wide;
        assert_eq!(
            ui.measure(face, once, label),
            wide,
            "one proportional shrink keeps scale 2"
        );
        let fit = ui.fit(face, size, label, room);
        assert!(ui.measure(face, fit, label) <= room);
        assert_eq!(
            ui.measure(face, fit, label),
            wide / 2.0,
            "the next whole scale down: 1"
        );
        // Drawn there, every glyph lies between the room's edges.
        let mut batch = HudBatch::new(
            [1040, 700],
            crate::hud::GuiScale {
                requested: 1,
                unicode: false,
            },
        );
        let mut ui = Ui::new(&atlas, &mut batch, (0.0, 0.0));
        let (x, density) = (10.0, ui.density);
        ui.text_line(face, fit, 20.0, x, 10.0, u32::MAX, label);
        assert!(!batch.vertices.is_empty());
        // The batch is in GUI pixels: physical pixels over its scale.
        for v in &batch.vertices {
            let dp = v.pos[0] * batch.scale / density;
            assert!(
                (x..=x + room).contains(&dp),
                "{dp} dp outside {x}..{}",
                x + room
            );
        }
        // Text that fits keeps its size; a word too wide even at the font's own pixels (a hint
        // wider than its panel) stays at scale 1 rather than vanishing.
        let ui = Ui::new(&atlas, &mut batch, (0.0, 0.0));
        assert_eq!(ui.fit(face, size, label, wide), size);
        let one = ui.measure(face, ui.fit(face, size, label, 1.0), label);
        assert_eq!(one, wide / 2.0);
        reset_atlas();
    }

    #[test]
    fn a_private_use_glyph_geist_lacks_is_the_packs_bitmap() {
        let root = std::env::temp_dir().join(format!("hz-ui-pua-{}", std::process::id()));
        let font = root.join("assets/minecraft/font");
        let tex = root.join("assets/minecraft/textures/font");
        std::fs::create_dir_all(&font).unwrap();
        std::fs::create_dir_all(&tex).unwrap();
        std::fs::write(
            font.join("default.json"),
            r#"{"providers":[{"type":"bitmap","file":"minecraft:font/icon.png","ascent":7,"chars":[""]}]}"#,
        )
        .unwrap();
        let mut png = Vec::new();
        let mut enc = png::Encoder::new(&mut png, 8, 8);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()
            .unwrap()
            .write_image_data(&[255; 256])
            .unwrap();
        std::fs::write(tex.join("icon.png"), png).unwrap();
        reset_atlas();
        let atlas = HudAtlas::build(&horizon_assets::resource_source::ResourceSource::directory(
            root.clone(),
        ))
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let icon = atlas.font.glyph('\u{e238}');
        let uv = icon
            .rect
            .map(|r| [r.u0, r.v0])
            .expect("the pack draws U+E238");
        // Alone (a picture label) and inside a Geist line, the quad is the pack's bitmap.
        for text in ["\u{e238}", "Quit \u{e238}"] {
            let (w, quads) = drawn(&atlas, text);
            assert_eq!(quads.last().unwrap().1, uv, "{text:?}");
            assert!(w > 0.0);
        }
        // Alone it is drawn as the pack draws it: 8 GUI pixels wide, advance 9.
        let (w, quads) = drawn(&atlas, "\u{e238}");
        assert_eq!(quads.len(), 1);
        let mut batch = HudBatch::new(
            [1280, 720],
            crate::hud::GuiScale {
                requested: 0,
                unicode: false,
            },
        );
        let ui = Ui::new(&atlas, &mut batch, (0.0, 0.0));
        assert!(
            (w * ui.density / ui.scale - icon.advance).abs() < 0.01,
            "{w}"
        );
        reset_atlas();
    }
}
