use super::*;
use crate::Cape;

fn token(secrets: &Secrets) -> Result<&str, String> {
    if secrets.minecraft_expires_at <= now() {
        return Err("Microsoft session expired. Sign in again.".into());
    }
    Ok(&secrets.minecraft_token)
}

fn checked(status: u16) -> Result<(), String> {
    match status {
        200..=299 => Ok(()),
        401 | 403 => Err("Microsoft session expired. Sign in again.".into()),
        400 => Err("Minecraft did not accept this cape.".into()),
        429 => Err("Too many cape changes. Try again in a minute.".into()),
        _ => Err("The Minecraft services failed. Try again later.".into()),
    }
}

fn texture(url: &str) -> Option<String> {
    let hash = url
        .strip_prefix("https://textures.minecraft.net/texture/")
        .or_else(|| url.strip_prefix("http://textures.minecraft.net/texture/"))?;
    (!hash.is_empty() && hash.bytes().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("https://textures.minecraft.net/texture/{hash}"))
}

// These are public textures, fetched separately from the authenticated profile request.
const MAX_ART_BYTES: u64 = 256 * 1024;
const MAX_ART_ENTRIES: usize = 64;
const MAX_ART_WORKERS: usize = 4;
// Public, validated texture bytes only; at most 24 MiB on disk.
const MAX_DISK_ART_ENTRIES: usize = 96;

enum ArtStatus {
    Loading,
    Ready(crate::CapeArt),
    RetryAt(std::time::Instant),
}

#[derive(Default)]
pub(crate) struct ArtCache(std::sync::Arc<std::sync::Mutex<Vec<(String, ArtStatus)>>>);

impl ArtCache {
    pub(crate) fn pending(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .iter()
            .any(|(_, status)| matches!(status, ArtStatus::Loading))
    }

    pub(crate) fn get(&self, root: &std::path::Path, url: &str) -> Option<crate::CapeArt> {
        // Validate again at the network boundary, including exact HTTPS normalization.
        if texture(url).as_deref() != Some(url) {
            return None;
        }
        let mut entries = self.0.lock().unwrap();
        if let Some((_, status)) = entries.iter().find(|(key, _)| key == url) {
            match status {
                ArtStatus::Ready(art) => return Some(art.clone()),
                ArtStatus::Loading => return None,
                ArtStatus::RetryAt(at) if *at > std::time::Instant::now() => return None,
                ArtStatus::RetryAt(_) => {}
            }
        }
        if entries
            .iter()
            .filter(|(_, s)| matches!(s, ArtStatus::Loading))
            .count()
            >= MAX_ART_WORKERS
        {
            return None;
        }
        if let Some((_, status)) = entries.iter_mut().find(|(key, _)| key == url) {
            *status = ArtStatus::Loading;
        } else {
            if entries.len() >= MAX_ART_ENTRIES {
                let index = entries
                    .iter()
                    .position(|(_, s)| !matches!(s, ArtStatus::Loading))?;
                entries.remove(index);
            }
            entries.push((url.to_owned(), ArtStatus::Loading));
        }
        let cache = self.0.clone();
        let url = url.to_owned();
        let worker_url = url.clone();
        let disk = disk_art_path(root, url.as_str());
        if std::thread::Builder::new()
            .name("launcher-cape-art".into())
            .spawn(move || {
                let art = disk.as_deref().and_then(load_disk_art).or_else(|| {
                    let (png, art) = fetch_art(&worker_url)?;
                    if let Some(path) = disk.as_deref() {
                        // Serialize cache maintenance across the at most four workers.
                        let _serial = cache.lock().unwrap();
                        keep_disk_art(path, &png);
                    }
                    Some(art)
                });
                if let Some((_, status)) = cache
                    .lock()
                    .unwrap()
                    .iter_mut()
                    .find(|(key, _)| key == &worker_url)
                {
                    *status = art.map_or_else(
                        || {
                            ArtStatus::RetryAt(
                                std::time::Instant::now() + std::time::Duration::from_secs(60),
                            )
                        },
                        ArtStatus::Ready,
                    );
                }
            })
            .is_err()
        {
            if let Some((_, status)) = entries.iter_mut().find(|(key, _)| key == &url) {
                *status = ArtStatus::RetryAt(
                    std::time::Instant::now() + std::time::Duration::from_secs(60),
                );
            }
        }
        None
    }
}

fn disk_art_path(root: &std::path::Path, url: &str) -> Option<std::path::PathBuf> {
    if texture(url).as_deref() != Some(url) {
        return None;
    }
    let hash = url.strip_prefix("https://textures.minecraft.net/texture/")?;
    (hash.len() <= 128).then(|| root.join("cape-art").join(format!("{hash}.png")))
}

fn load_disk_art(path: &std::path::Path) -> Option<crate::CapeArt> {
    use std::io::Read;
    let mut png = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_ART_BYTES + 1).read_to_end(&mut png).ok()?;
    decode_art(&png)
}

fn keep_disk_art(path: &std::path::Path, png: &[u8]) {
    let Some(dir) = path.parent() else { return };
    let mut old = std::fs::read_dir(dir).into_iter().flatten().filter_map(Result::ok)
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            let name = e.path();
            (e.file_type().ok()?.is_file() && name.extension()?.to_str()? == "png"
                && name.file_stem()?.to_str()?.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| (meta.modified().ok(), name))
        }).collect::<Vec<_>>();
    if old.len() >= MAX_DISK_ART_ENTRIES && !path.exists() {
        old.sort_unstable_by_key(|(modified, _)| *modified);
        for (_, file) in old.iter().take(old.len() + 1 - MAX_DISK_ART_ENTRIES) {
            if std::fs::remove_file(file).is_err() { return; }
        }
    }
    let _ = crate::sources::write_file(path, png);
}

fn fetch_art(url: &str) -> Option<(Vec<u8>, crate::CapeArt)> {
    use std::io::Read;
    let response = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .get(url)
        .call()
        .ok()?;
    let mut png = Vec::new();
    response
        .into_reader()
        .take(MAX_ART_BYTES + 1)
        .read_to_end(&mut png)
        .ok()?;
    let art = decode_art(&png)?;
    Some((png, art))
}

fn decode_art(png: &[u8]) -> Option<crate::CapeArt> {
    use std::io::Cursor;
    if png.len() as u64 > MAX_ART_BYTES {
        return None;
    }
    let mut decoder = png::Decoder::new(Cursor::new(png));
    decoder.set_limits(png::Limits { bytes: 512 * 1024 });
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = (reader.info().width, reader.info().height);
    // Minecraft's cape atlas is 64x32 (or an integer-resolution multiple).
    if width < 64 || width > 256 || width % 64 != 0 || height != width / 2 {
        return None;
    }
    let scale = (width / 64) as usize;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut pixels).ok()?;
    let channels = frame.color_type.samples();
    let pixel = |x: usize, y: usize| -> Option<[u8; 4]> {
        let at = y * scale * frame.line_size + x * scale * channels;
        match &pixels[at..at + channels] {
            [r, g, b, a] => Some([*r, *g, *b, *a]),
            [r, g, b] => Some([*r, *g, *b, 255]),
            [l, a] => Some([*l, *l, *l, *a]),
            [l] => Some([*l, *l, *l, 255]),
            _ => None,
        }
    };
    let crop = |left: usize| -> Option<std::sync::Arc<[u8]>> {
        let mut rgba = Vec::with_capacity(10 * 16 * 4);
        for y in 1..17 {
            for x in left..left + 10 {
                rgba.extend_from_slice(&pixel(x, y)?);
            }
        }
        Some(rgba.into())
    };
    let mut edges = Vec::with_capacity(52 * 4);
    for (x, y) in (1..17).map(|y| (0, y))
        .chain((1..17).map(|y| (11, y)))
        .chain((1..11).map(|x| (x, 0)))
        .chain((11..21).map(|x| (x, 0)))
    {
        edges.extend_from_slice(&pixel(x, y)?);
    }
    Some(crate::CapeArt {
        width: 10,
        height: 16,
        rgba: crop(1)?,
        inner_rgba: crop(12)?,
        edge_rgba: edges.into(),
    })
}

pub(crate) fn inventory(
    ep: &Endpoints,
    secrets: &Secrets,
    uuid: &str,
) -> Result<Vec<Cape>, String> {
    let (status, v) = send(
        bearer(
            request_to("GET", &format!("{}/minecraft/profile", ep.minecraft)),
            token(secrets)?,
        ),
        None,
        "the Minecraft services",
    )?;
    checked(status)?;
    profile_capes(&v, uuid)
}

/// The capes in a Minecraft profile body, which must be the account's own.
fn profile_capes(v: &Value, uuid: &str) -> Result<Vec<Cape>, String> {
    if str_field(v, "id")
        .map(|id| id.replace('-', "").to_lowercase())
        .as_deref()
        != Some(uuid)
    {
        return Err("The Minecraft profile did not match the signed-in account.".into());
    }
    let items = v
        .get("capes")
        .and_then(Value::as_array)
        .ok_or("Could not read your capes.")?;
    items
        .iter()
        .map(|c| {
            let id = str_field(c, "id")
                .filter(|s| !s.is_empty())
                .ok_or("Could not read your capes.")?;
            let state = c
                .get("state")
                .and_then(Value::as_str)
                .ok_or("Could not read your capes.")?;
            if !matches!(state, "ACTIVE" | "INACTIVE") {
                return Err("Could not read your capes.".into());
            }
            Ok(Cape {
                name: str_field(c, "alias")
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Cape".into()),
                id,
                url: c.get("url").and_then(Value::as_str).and_then(texture),
                active: state == "ACTIVE",
            })
        })
        .collect()
}

pub(crate) const NOT_OWNED: &str = "This cape is not owned by this account.";

pub(crate) fn change(
    ep: &Endpoints,
    secrets: &Secrets,
    uuid: &str,
    id: Option<&str>,
    still_current: impl FnOnce() -> bool,
) -> Result<Vec<Cape>, String> {
    let mut owned = inventory(ep, secrets, uuid)?;
    if id.is_some_and(|id| !owned.iter().any(|c| c.id == id)) {
        return Err(NOT_OWNED.into());
    }
    if !still_current() {
        return Err("Account changed.".into());
    }
    let request = bearer(
        request_to(
            if id.is_some() { "PUT" } else { "DELETE" },
            &format!("{}/minecraft/profile/capes/active", ep.minecraft),
        ),
        token(secrets)?,
    );
    let (status, v) = send(
        request,
        id.map(|id| Body::Json(json!({"capeId": id}))),
        "the Minecraft services",
    )?;
    checked(status)?;
    // The reply is the updated profile; a second GET can still show the old cape. The account is
    // rate limited, so with no usable body the request that succeeded is trusted instead.
    if v.get("capes").is_some() {
        return profile_capes(&v, uuid);
    }
    owned.iter_mut().for_each(|c| c.active = Some(c.id.as_str()) == id);
    Ok(owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn owned_cape_is_selected_and_unowned_cape_is_never_sent() {
        use std::io::{BufRead, BufReader, Read, Write};
        use std::sync::{Arc, Mutex};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let requests = seen.clone();
        let profile = |active: &str| {
            let state = |id| if id == active { "ACTIVE" } else { "INACTIVE" };
            json!({"id":"1234", "capes":[
                {"id":"owned", "state":state("owned"), "alias":"Migrator", "url":"http://textures.minecraft.net/texture/abc"},
                {"id":"worn", "state":state("worn"), "alias":"Vanilla"}
            ]}).to_string()
        };
        // The server really changes its active cape: PUT answers with the new profile, DELETE
        // with no body, and nothing is fetched again afterwards.
        let server = std::thread::spawn(move || {
            let mut active = "worn".to_owned();
            for _ in 0..5 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut length = 0;
                let mut auth = String::new();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    let (k, v) = header.split_once(':').unwrap();
                    if k.eq_ignore_ascii_case("content-length") {
                        length = v.trim().parse().unwrap();
                    }
                    if k.eq_ignore_ascii_case("authorization") {
                        auth = v.trim().to_owned();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                if line.starts_with("DELETE ") {
                    active.clear();
                    write!(
                        stream,
                        "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                } else {
                    if line.starts_with("PUT ") {
                        active = serde_json::from_slice::<Value>(&body).unwrap()["capeId"]
                            .as_str()
                            .unwrap()
                            .to_owned();
                    }
                    let profile = profile(&active);
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        profile.len(),
                        profile
                    )
                    .unwrap();
                }
                requests.lock().unwrap().push((line, auth, body));
            }
        });
        let ep = Endpoints {
            minecraft: base,
            ..Endpoints::live()
        };
        let secrets = Secrets {
            refresh_token: "refresh".into(),
            sign_in_required: false,
            minecraft_token: "secret".into(),
            minecraft_expires_at: now() + 60,
            xuid: None,
            owns: true,
        };
        assert_eq!(
            change(&ep, &secrets, "1234", Some("unowned"), || true).unwrap_err(),
            NOT_OWNED
        );
        let capes = change(&ep, &secrets, "1234", Some("owned"), || true).unwrap();
        assert_eq!(capes.len(), 2);
        assert!(capes[0].active && !capes[1].active);
        let capes = change(&ep, &secrets, "1234", None, || true).unwrap();
        assert!(capes.iter().all(|c| !c.active));
        server.join().unwrap();
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 5);
        assert!(
            seen[2]
                .0
                .starts_with("PUT /minecraft/profile/capes/active ")
        );
        assert_eq!(seen[2].1, "Bearer secret");
        assert!(
            seen[4]
                .0
                .starts_with("DELETE /minecraft/profile/capes/active ")
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&seen[2].2).unwrap(),
            json!({"capeId":"owned"})
        );
    }

    #[test]
    fn cape_art_crop_and_limits() {
        fn encode(width: u32, height: u32) -> Vec<u8> {
            let mut bytes = Vec::new();
            {
                let mut encoder = png::Encoder::new(&mut bytes, width, height);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                let mut writer = encoder.write_header().unwrap();
                let mut data = vec![0; (width * height * 4) as usize];
                for y in 0..height {
                    for x in 0..width {
                        let i = ((y * width + x) * 4) as usize;
                        data[i..i + 4].copy_from_slice(&[x as u8, y as u8, 7, 255]);
                    }
                }
                writer.write_image_data(&data).unwrap();
            }
            bytes
        }
        for size in [64, 128, 256] {
            let art = decode_art(&encode(size, size / 2)).unwrap();
            let scale = (size / 64) as u8;
            assert_eq!((art.width, art.height, art.rgba.len()), (10, 16, 640));
            assert_eq!(&art.rgba[..4], &[scale, scale, 7, 255]);
            assert_eq!(&art.rgba[636..], &[10 * scale, 16 * scale, 7, 255]);
            assert_eq!(art.inner_rgba.len(), 640);
            assert_eq!(&art.inner_rgba[..4], &[12 * scale, scale, 7, 255]);
            assert_eq!(&art.inner_rgba[636..], &[21 * scale, 16 * scale, 7, 255]);
            assert_eq!(art.edge_rgba.len(), 52 * 4);
            let positions = (1..17).map(|y| (0, y))
                .chain((1..17).map(|y| (11, y)))
                .chain((1..11).map(|x| (x, 0)))
                .chain((11..21).map(|x| (x, 0)));
            for (actual, (x, y)) in art.edge_rgba.chunks_exact(4).zip(positions) {
                assert_eq!(actual, &[x * scale, y * scale, 7, 255]);
            }
        }
        assert!(decode_art(b"not png").is_none());
        assert!(decode_art(&vec![0; MAX_ART_BYTES as usize + 1]).is_none());
        assert!(decode_art(&encode(64, 64)).is_none());
        assert!(decode_art(&encode(512, 256)).is_none());
    }

    #[test]
    fn artwork_pending_only_while_a_worker_is_loading() {
        let cache = ArtCache::default();
        assert!(!cache.pending());
        cache.0.lock().unwrap().push(("texture".into(), ArtStatus::Loading));
        assert!(cache.pending());
        cache.0.lock().unwrap()[0].1 = ArtStatus::RetryAt(std::time::Instant::now());
        assert!(!cache.pending());
    }

    #[test]
    fn artwork_request_has_no_authorization_and_rejects_oversize() {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/texture", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut headers = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                headers.push_str(&line);
            }
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                MAX_ART_BYTES + 1
            )
            .unwrap();
            let _ = stream.write_all(&vec![0; MAX_ART_BYTES as usize + 1]);
            headers
        });
        assert!(fetch_art(&url).is_none());
        assert!(
            !server
                .join()
                .unwrap()
                .to_ascii_lowercase()
                .contains("authorization:")
        );
    }

    #[test]
    fn texture_only_accepts_minecraft_hashes() {
        assert_eq!(
            texture("http://textures.minecraft.net/texture/abc123"),
            Some("https://textures.minecraft.net/texture/abc123".into())
        );
        assert_eq!(
            texture("https://textures.minecraft.net.evil/texture/abc"),
            None
        );
        assert_eq!(
            texture("https://textures.minecraft.net/texture/abc?x=1"),
            None
        );
    }
}
