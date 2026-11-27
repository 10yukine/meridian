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
    if str_field(&v, "id")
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

pub(crate) fn change(
    ep: &Endpoints,
    secrets: &Secrets,
    uuid: &str,
    id: Option<&str>,
    still_current: impl FnOnce() -> bool,
) -> Result<Vec<Cape>, String> {
    let owned = inventory(ep, secrets, uuid)?;
    if id.is_some_and(|id| !owned.iter().any(|c| c.id == id)) {
        return Err("This cape is not owned by this account.".into());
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
    let (status, _) = send(
        request,
        id.map(|id| Body::Json(json!({"capeId": id}))),
        "the Minecraft services",
    )?;
    checked(status)?;
    inventory(ep, secrets, uuid)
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
        let profile = json!({"id":"1234", "capes":[
            {"id":"owned", "state":"INACTIVE", "alias":"Migrator", "url":"http://textures.minecraft.net/texture/abc"},
            {"id":"worn", "state":"ACTIVE", "alias":"Vanilla"}
        ]}).to_string();
        let server = std::thread::spawn(move || {
            for _ in 0..7 {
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
                let deleting = line.starts_with("DELETE ");
                requests.lock().unwrap().push((line, auth, body));
                if deleting {
                    write!(
                        stream,
                        "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .unwrap();
                    continue;
                }
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    profile.len(),
                    profile
                )
                .unwrap();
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
        assert!(change(&ep, &secrets, "1234", Some("unowned"), || true).is_err());
        let capes = change(&ep, &secrets, "1234", Some("owned"), || true).unwrap();
        assert_eq!(capes.len(), 2);
        assert!(capes[1].active);
        change(&ep, &secrets, "1234", None, || true).unwrap();
        server.join().unwrap();
        let seen = seen.lock().unwrap();
        assert!(
            seen[2]
                .0
                .starts_with("PUT /minecraft/profile/capes/active ")
        );
        assert_eq!(seen[2].1, "Bearer secret");
        assert!(
            seen[5]
                .0
                .starts_with("DELETE /minecraft/profile/capes/active ")
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&seen[2].2).unwrap(),
            json!({"capeId":"owned"})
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
