use sha2::{Digest, Sha256};
use std::{io::Read, time::Duration};

const MAX_BODY: usize = 65_536;
const CANONICAL: &str = "https://playmeridian.dev/share/p/";
const RICH: &str = "https://playmeridian.dev/share/c/";
const ENDPOINT: &str = "https://playmeridian.dev/share/cover";

fn segment(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn rich_url(token: &str, id: &str) -> Option<String> {
    (segment(token, 1, 683) && segment(id, 22, 22)).then(|| format!("{RICH}{id}/{token}"))
}

fn thumbnail(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    if !(1..=1024).contains(&width)
        || !(1..=1024).contains(&height)
        || rgba.len() != width as usize * height as usize * 4
    {
        return None;
    }
    // Center crop and flatten over an opaque neutral background. Encode from
    // pixels, never pass source file data or metadata to the server.
    let side = width.min(height) as usize;
    let left = (width as usize - side) / 2;
    let top = (height as usize - side) / 2;
    let mut rgb = vec![0; 256 * 256 * 3];
    for samples in [256, 128, 64] {
        for (i, dst) in rgb.chunks_exact_mut(3).enumerate() {
            let x = ((i % 256) * samples / 256 * side / samples) + left;
            let y = ((i / 256) * samples / 256 * side / samples) + top;
            let src = &rgba[(y * width as usize + x) * 4..][..4];
            let a = u16::from(src[3]);
            for (d, s) in dst.iter_mut().zip(src) {
                *d = ((u16::from(*s) * a + 24 * (255 - a) + 127) / 255) as u8;
            }
        }
        let mut body = Vec::new();
        image_webp::WebPEncoder::new(&mut body)
            .encode(&rgb, 256, 256, image_webp::ColorType::Rgb8)
            .ok()?;
        if body.len() <= MAX_BODY {
            return Some(body);
        }
    }
    None
}

pub fn upload(url: &str, width: u32, height: u32, rgba: &[u8]) -> Option<String> {
    let token = url.strip_prefix(CANONICAL).filter(|s| segment(s, 1, 683))?;
    let body = thumbnail(width, height, rgba)?;
    let digest = format!("{:x}", Sha256::digest(token.as_bytes()));
    let reply = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(3))
        .build()
        .post(ENDPOINT)
        .set("Content-Type", "image/webp")
        .set("X-Meridian-Recipe-Digest", &digest)
        .send_bytes(&body)
        .ok()?;
    if reply.status() != 201 {
        return None;
    }
    let mut bytes = Vec::new();
    reply
        .into_reader()
        .take(1025)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 1024 {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    rich_url(token, value.get("id")?.as_str()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_redirects_or_url_injection_in_rich_result() {
        let id = "Abcdefghijklmnopqrstuv";
        assert_eq!(
            rich_url("valid_Token", id).unwrap(),
            format!("{RICH}{id}/valid_Token")
        );
        assert!(rich_url("a?redirect=x", id).is_none());
        assert!(rich_url("valid", "https://third.invalid/").is_none());
    }

    #[test]
    fn opaque_thumbnail_is_bounded_and_single_image() {
        assert!(thumbnail(1025, 1, &[]).is_none());
        let body = thumbnail(3, 2, &[123; 24]).unwrap();
        assert!(body.len() <= MAX_BODY);
        assert_eq!(&body[..4], b"RIFF");
        assert_eq!(&body[8..16], b"WEBPVP8L");
        let chunk = u32::from_le_bytes(body[16..20].try_into().unwrap()) as usize;
        assert_eq!(body.len(), 20 + chunk + chunk % 2);
    }
}
