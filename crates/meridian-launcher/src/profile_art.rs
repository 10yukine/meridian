use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

pub const PICKED_FILE: &str = "picked-profile-image.bin";
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Choice {
    /// Built-in image 0..5, or None for custom image.
    pub builtin: Option<u8>,
    pub circle: bool,
    /// Lowercase SHA-256 of the normalized PNG, if using a custom image.
    pub custom: Option<String>,
    #[serde(default)]
    pub pinned: bool,
}
impl Default for Choice {
    fn default() -> Self {
        Self {
            builtin: Some(5),
            circle: false,
            custom: None,
            pinned: false,
        }
    }
}
impl Choice {
    pub fn for_profile(id: &str) -> Self {
        if id == crate::VANILLA {
            return Self::default();
        }
        let hash = id.bytes().fold(2166136261u32, |hash, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(16777619)
        });
        Self {
            builtin: Some((hash % 4) as u8),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug)]
pub struct Art {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Digest of normalized RGBA data for renderer caches.
    pub key: String,
}

fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_')
}
fn dir(root: &Path, id: &str) -> Result<PathBuf, String> {
    if !safe_id(id) {
        return Err("Invalid profile ID.".into());
    }
    Ok(root.join("profile-art").join(id))
}
fn dimensions(w: u32, h: u32) -> Result<(), String> {
    if w == 0 || h == 0 || w > 2048 || h > 2048 {
        return Err("Image dimensions must be at most 2048 pixels per side.".into());
    }
    Ok(())
}
/// Decode the three supported formats, validate dimensions before allocating pixels, and crop centrally.
fn decode_rgba(data: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    if data.is_empty() || data.len() as u64 > MAX_BYTES {
        return Err("Image must be no larger than 2 MiB.".into());
    }
    let (w, h, rgba) = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let mut decoder = png::Decoder::new(Cursor::new(data));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
        dimensions(reader.info().width, reader.info().height)?;
        let mut buf = vec![0; reader.output_buffer_size().ok_or("Invalid PNG size.")?];
        let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
        let channels = info.color_type.samples();
        let mut out = Vec::with_capacity(info.width as usize * info.height as usize * 4);
        for p in buf[..info.buffer_size()].chunks_exact(channels) {
            out.extend_from_slice(&match channels {
                4 => [p[0], p[1], p[2], p[3]],
                3 => [p[0], p[1], p[2], 255],
                2 => [p[0], p[0], p[0], p[1]],
                _ => [p[0], p[0], p[0], 255],
            });
        }
        (info.width, info.height, out)
    } else if data.len() >= 12 && data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        let mut d = image_webp::WebPDecoder::new(Cursor::new(data)).map_err(|e| e.to_string())?;
        let (w, h) = d.dimensions();
        dimensions(w, h)?;
        let channels = if d.has_alpha() { 4 } else { 3 };
        let mut px = vec![0; w as usize * h as usize * channels];
        d.read_image(&mut px).map_err(|e| e.to_string())?;
        let rgba = if channels == 4 {
            px
        } else {
            px.chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect()
        };
        (w, h, rgba)
    } else if data.starts_with(&[0xff, 0xd8]) {
        let mut d = zune_jpeg::JpegDecoder::new(data);
        d.decode_headers().map_err(|e| e.to_string())?;
        let info = d.info().ok_or("JPEG has no dimensions.")?;
        let (w, h) = (u32::from(info.width), u32::from(info.height));
        dimensions(w, h)?;
        let px = d.decode().map_err(|e| e.to_string())?;
        let pixels = w as usize * h as usize;
        let out = match px.len() {
            len if len == pixels => px.iter().flat_map(|v| [*v, *v, *v, 255]).collect(),
            len if len == pixels * 3 => px
                .chunks_exact(3)
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            _ => return Err("Unsupported JPEG color format.".into()),
        };
        (w, h, out)
    } else {
        return Err("Choose a PNG, JPEG or WebP image.".into());
    };
    Ok((w, h, rgba))
}

pub fn decode(data: &[u8]) -> Result<Art, String> {
    let (w, h, rgba) = decode_rgba(data)?;
    let size = w.min(h).min(512);
    let out = if w == size && h == size {
        rgba
    } else {
        square_rgba(&rgba, w, h, size)
    };
    let key = format!("{:x}", Sha256::digest(&out));
    Ok(Art {
        width: size,
        height: size,
        rgba: out,
        key,
    })
}

/// Center-crop a trusted, bounded announcement image to a reusable 16:9 UI slot.
pub fn decode_announcement(data: &[u8]) -> Result<Art, String> {
    let (w, h, source) = decode_rgba(data)?;
    let (width, height) = (512, 288);
    let crop_w = w.min((h * 16 / 9).max(1));
    let crop_h = h.min((w * 9 / 16).max(1));
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let sy = (h - crop_h) / 2 + y * crop_h / height;
        for x in 0..width {
            let sx = (w - crop_w) / 2 + x * crop_w / width;
            let i = ((sy * w + sx) * 4) as usize;
            rgba.extend_from_slice(&source[i..i + 4]);
        }
    }
    let key = format!("{:x}", Sha256::digest(&rgba));
    Ok(Art { width, height, rgba, key })
}

impl Art {
    /// Smaller atlas entries use the same filter as uploads. Keep source pixels at full size.
    pub fn pixels_at(&self, size: u32) -> std::borrow::Cow<'_, [u8]> {
        if size >= self.width {
            return std::borrow::Cow::Borrowed(&self.rgba);
        }
        std::borrow::Cow::Owned(square_rgba(&self.rgba, self.width, self.height, size))
    }
}

/// Decode a bounded 16:9 WebP login hero without cropping it like a profile image.
pub fn decode_login_hero(data: &[u8]) -> Result<Art, String> {
    if data.is_empty() || data.len() as u64 > MAX_BYTES {
        return Err("Image must be no larger than 2 MiB.".into());
    }
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(data)).map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    dimensions(w, h)?;
    if w * 9 != h * 16 || w < 16 {
        return Err("Login image must have a 16:9 aspect ratio.".into());
    }
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    let mut source = vec![0; w as usize * h as usize * channels];
    decoder.read_image(&mut source).map_err(|e| e.to_string())?;
    let width = (w.min(896) / 16) * 16;
    let height = width * 9 / 16;
    let mut rgba = vec![0; width as usize * height as usize * 4];
    for y in 0..height {
        for x in 0..width {
            let (x0, x1) = (x * w / width, (x + 1) * w / width);
            let (y0, y1) = (y * h / height, (y + 1) * h / height);
            let mut sums = [0u64; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let src = ((sy * w + sx) as usize) * channels;
                    let alpha = if channels == 4 { source[src + 3] } else { 255 };
                    sums[3] += u64::from(alpha);
                    for k in 0..3 {
                        sums[k] += u64::from(source[src + k]) * u64::from(alpha);
                    }
                }
            }
            let dst = ((y * width + x) * 4) as usize;
            if sums[3] > 0 {
                for k in 0..3 {
                    rgba[dst + k] = ((sums[k] + sums[3] / 2) / sums[3]) as u8;
                }
                let count = u64::from((x1 - x0) * (y1 - y0));
                rgba[dst + 3] = ((sums[3] + count / 2) / count) as u8;
            }
        }
    }
    let key = format!("{:x}", Sha256::digest(&rgba));
    Ok(Art {
        width,
        height,
        rgba,
        key,
    })
}

fn square_rgba(rgba: &[u8], w: u32, h: u32, size: u32) -> Vec<u8> {
    let side = w.min(h);
    let mut out = vec![0; size as usize * size as usize * 4];
    // Weight colors by opacity so hidden RGB at transparent edges cannot bleed into thumbnails.
    for y in 0..size {
        for x in 0..size {
            let x0 = (w - side) / 2 + x * side / size;
            let x1 = (w - side) / 2 + (x + 1) * side / size;
            let y0 = (h - side) / 2 + y * side / size;
            let y1 = (h - side) / 2 + (y + 1) * side / size;
            let mut sums = [0u64; 4];
            let count = u64::from((x1 - x0) * (y1 - y0));
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * w + sx) * 4) as usize;
                    let alpha = u64::from(rgba[i + 3]);
                    sums[3] += alpha;
                    for k in 0..3 {
                        sums[k] += u64::from(rgba[i + k]) * alpha;
                    }
                }
            }
            let i = ((y * size + x) * 4) as usize;
            if sums[3] > 0 {
                for k in 0..3 {
                    out[i + k] = ((sums[k] + sums[3] / 2) / sums[3]) as u8;
                }
                out[i + 3] = ((sums[3] + count / 2) / count) as u8;
            }
        }
    }
    out
}

/// Read picker result once. A cancellation returns an error so the UI can end its pending state.
pub fn take_picked(root: &Path) -> Option<Result<Art, String>> {
    let path = root.join(PICKED_FILE);
    let error = root.join(format!("{PICKED_FILE}.error"));
    if let Ok(f) = std::fs::File::open(&error) {
        let mut bytes = Vec::new();
        let _ = f.take(1024).read_to_end(&mut bytes);
        let _ = std::fs::remove_file(error);
        return Some(Err(String::from_utf8_lossy(&bytes).into_owned()));
    }
    let cancelled = root.join(format!("{PICKED_FILE}.cancelled"));
    if cancelled.exists() {
        let _ = std::fs::remove_file(cancelled);
        return Some(Err("Image selection cancelled.".into()));
    }
    let mut f = std::fs::File::open(&path).ok()?;
    let mut data = Vec::new();
    let r = (&mut f)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())
        .and_then(|_| decode(&data));
    drop(f);
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(root.join(format!("{PICKED_FILE}.name")));
    Some(r)
}
fn valid_hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
/// Store normalized custom artwork as a content-addressed PNG; returns the hash for Choice.custom.
pub fn save_custom(root: &Path, id: &str, art: &Art) -> Result<String, String> {
    dimensions(art.width, art.height)?;
    if art.width != art.height
        || art.width > 512
        || art.rgba.len() != art.width as usize * art.height as usize * 4
    {
        return Err("Invalid image.".into());
    }
    let hash = format!("{:x}", Sha256::digest(&art.rgba));
    let path = dir(root, id)?;
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    {
        let mut e = png::Encoder::new(&mut bytes, art.width, art.height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        e.write_header()
            .map_err(|e| e.to_string())?
            .write_image_data(&art.rgba)
            .map_err(|e| e.to_string())?;
    }
    let dest = path.join(format!("{hash}.png"));
    if !dest.exists() {
        std::fs::write(dest, bytes).map_err(|e| e.to_string())?;
    }
    Ok(hash)
}
pub fn load_custom(root: &Path, id: &str, hash: &str) -> Result<Art, String> {
    if !valid_hash(hash) {
        return Err("Invalid image ID.".into());
    }
    let data =
        std::fs::read(dir(root, id)?.join(format!("{hash}.png"))).map_err(|e| e.to_string())?;
    let art = decode(&data)?;
    if art.key != hash {
        return Err("Image checksum mismatch.".into());
    }
    Ok(art)
}
pub fn read_choice(root: &Path, id: &str) -> Choice {
    let Ok(path) = dir(root, id) else {
        return Choice::for_profile(id);
    };
    let Ok(data) = std::fs::read(path.join("choice.json")) else {
        return Choice::for_profile(id);
    };
    let Ok(choice) = serde_json::from_slice::<Choice>(&data) else {
        return Choice::for_profile(id);
    };
    if valid_choice(&choice) {
        choice
    } else {
        Choice::for_profile(id)
    }
}
fn valid_choice(c: &Choice) -> bool {
    match (&c.builtin, &c.custom) {
        (Some(i), None) => *i < 6,
        (None, Some(hash)) => valid_hash(hash),
        _ => false,
    }
}
pub fn write_choice(root: &Path, id: &str, choice: &Choice) -> Result<(), String> {
    if !valid_choice(choice) {
        return Err("Invalid icon choice.".into());
    }
    if let Some(hash) = &choice.custom {
        load_custom(root, id, hash)?;
    }
    let path = dir(root, id)?;
    std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
    let data = serde_json::to_vec(choice).map_err(|e| e.to_string())?;
    // Write beside the destination so the final rename stays on the same volume.
    crate::profile_art::write_atomic(&path.join("choice.json"), &data)
}
fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("json.part");
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(tmp, path).map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn profile_defaults_are_stable_and_keep_vanilla() {
        assert_eq!(Choice::for_profile(crate::VANILLA).builtin, Some(5));
        assert!(valid_choice(&Choice {
            builtin: Some(4),
            ..Choice::default()
        }));
        let choices: Vec<_> = (0..4)
            .map(|n| {
                Choice::for_profile(&format!("profile-{n}"))
                    .builtin
                    .unwrap()
            })
            .collect();
        assert!(choices.iter().all(|&index| index < 4));
        assert_eq!(
            choices
                .iter()
                .copied()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            4
        );
        assert_eq!(
            Choice::for_profile("profile-1"),
            Choice::for_profile("profile-1")
        );
    }
    #[test]
    fn legacy_and_pinned_choices_preserve_artwork() {
        let root =
            std::env::temp_dir().join(format!("meridian-choice-test-{}", std::process::id()));
        let id = "profile-pin-test";
        let path = dir(&root, id).unwrap();
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(
            path.join("choice.json"),
            br#"{"builtin":2,"circle":true,"custom":null}"#,
        )
        .unwrap();
        let legacy = read_choice(&root, id);
        assert_eq!(legacy.builtin, Some(2));
        assert!(legacy.circle);
        assert!(!legacy.pinned);

        let art = Art {
            width: 1,
            height: 1,
            rgba: vec![12, 34, 56, 255],
            key: String::new(),
        };
        let hash = save_custom(&root, id, &art).unwrap();
        let choice = Choice {
            builtin: None,
            circle: true,
            custom: Some(hash.clone()),
            pinned: true,
        };
        write_choice(&root, id, &choice).unwrap();
        assert_eq!(read_choice(&root, id), choice);
        assert_eq!(load_custom(&root, id, &hash).unwrap().rgba, art.rgba);

        let default = Choice::default();
        write_choice(&root, "default-profile", &default).unwrap();
        assert_eq!(read_choice(&root, "default-profile"), default);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn crops_and_roundtrips_rgba() {
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 4, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let pixels: Vec<u8> = (0..8).flat_map(|x| [x, 0, 0, 255]).collect();
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&pixels)
                .unwrap();
        }
        let art = decode(&png).unwrap();
        assert_eq!((art.width, art.height), (2, 2));
        assert_eq!(
            art.rgba.iter().step_by(4).copied().collect::<Vec<_>>(),
            [1, 2, 5, 6]
        );
    }
    #[test]
    fn built_in_art_decodes() {
        for bytes in [
            include_bytes!("../../horizon-client/src/mobile_launcher/art/profile-0.webp")
                .as_slice(),
            include_bytes!("../../horizon-client/src/mobile_launcher/art/profile-1.webp")
                .as_slice(),
            include_bytes!("../../horizon-client/src/mobile_launcher/art/profile-2.webp")
                .as_slice(),
            include_bytes!("../../horizon-client/src/mobile_launcher/art/profile-3.webp")
                .as_slice(),
            include_bytes!("../../horizon-client/src/mobile_launcher/art/profile-4.webp")
                .as_slice(),
            include_bytes!("../../horizon-client/src/mobile_launcher/art/profile-5.webp")
                .as_slice(),
        ] {
            let art = decode(bytes).unwrap();
            assert!(art.width >= 256 && art.width <= 512);
            assert_eq!(art.width, art.height);
            assert_eq!(art.rgba.len(), art.width as usize * art.height as usize * 4);
        }
    }
    #[test]
    fn login_hero_keeps_its_landscape_ratio_and_bounds() {
        let art = decode_login_hero(include_bytes!(
            "../../horizon-client/src/mobile_launcher/art/login-hero.webp"
        ))
        .unwrap();
        assert_eq!((art.width, art.height), (896, 504));
        assert_eq!(art.rgba.len(), 896 * 504 * 4);
        assert!(decode_login_hero(include_bytes!(
            "../../horizon-client/src/mobile_launcher/art/profile-0.webp"
        ))
        .is_err());
        assert!(decode_login_hero(&[]).is_err());
    }
    #[test]
    fn picker_cancel_and_error_clear_the_sidecars() {
        let path = std::env::temp_dir().join(format!("meridian-icon-test-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let cancel = path.join(format!("{PICKED_FILE}.cancelled"));
        std::fs::write(&cancel, "").unwrap();
        assert!(take_picked(&path).unwrap().is_err());
        assert!(!cancel.exists());
        let err = path.join(format!("{PICKED_FILE}.error"));
        std::fs::write(&err, "Picker failed").unwrap();
        assert_eq!(take_picked(&path).unwrap().unwrap_err(), "Picker failed");
        assert!(!err.exists());
        std::fs::remove_dir_all(path).unwrap();
    }
    #[test]
    fn rejects_bad_input_and_paths() {
        assert!(decode(&[]).is_err());
        assert!(decode(&vec![0; MAX_BYTES as usize + 1]).is_err());
        assert!(dir(Path::new("."), "../world").is_err());
        assert!(!valid_choice(&Choice {
            builtin: Some(6),
            circle: false,
            custom: None,
            pinned: false,
        }));
    }
}

#[test]
fn thumbnails_ignore_transparent_colors() {
    let pixels = [255, 0, 0, 255, 0, 255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 255];
    assert_eq!(square_rgba(&pixels, 2, 2, 1), [255, 0, 0, 128]);
}
