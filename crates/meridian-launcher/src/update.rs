//! Read-only checks of Meridian's public release channel. Installation remains with Android.

use std::{
    io::Read,
    sync::{Arc, Mutex},
    time::Duration,
};

const CHANNEL: &str = "https://api.github.com/repos/10yukine/Meridian/releases/latest";
const RELEASE_PAGE: &str = "https://github.com/10yukine/Meridian/releases/tag/";
const APK: &str = "meridian-release-arm64-v8a.apk";
const WINDOWS_ZIP: &str = "meridian-windows-x64.zip";
/// The release asset this platform installs (none: it has no release to offer), and whether a
/// newer release without it is an error. Android's is. On a PC the zip may follow the APK, so
/// until it does the release reads as up to date.
const ASSET: (Option<&str>, bool) = if cfg!(target_os = "android") {
    (Some(APK), true)
} else if cfg!(windows) {
    (Some(WINDOWS_ZIP), false)
} else {
    (None, false)
};
const MAX_REPLY: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    /// Official release page; this checker does not download or install an APK.
    pub url: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Idle,
    Checking,
    NoRelease,
    UpToDate,
    Available(Offer),
    Unavailable(String),
}

#[derive(Clone, Default)]
pub struct Checker(Arc<Mutex<State>>);

impl Checker {
    pub fn state(&self) -> State {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Starts one check without blocking the launcher. A repeated tap while checking is ignored.
    pub fn check(&self) {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *state == State::Checking {
            return;
        }
        *state = State::Checking;
        let result = Arc::clone(&self.0);
        if std::thread::Builder::new()
            .name("meridian-update-check".into())
            .spawn(move || {
                let next = check_channel();
                *result.lock().unwrap_or_else(|e| e.into_inner()) = next;
            })
            .is_err()
        {
            *state = State::Unavailable("Could not start the update check.".into());
        }
    }
}

fn check_channel() -> State {
    check_url(CHANNEL, crate::VERSION)
}

fn check_url(url: &str, current: &str) -> State {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(15))
        .build();
    let response = match agent
        .get(url)
        .set("User-Agent", "Meridian-launcher")
        .set("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(response) => response,
        Err(ureq::Error::Status(404, _)) => return State::NoRelease,
        Err(_) => {
            return State::Unavailable("Could not check Meridian releases. Try again later.".into());
        }
    };
    let mut body = Vec::new();
    if response
        .into_reader()
        .take(MAX_REPLY + 1)
        .read_to_end(&mut body)
        .is_err()
        || body.len() as u64 > MAX_REPLY
    {
        return State::Unavailable("Could not read the release information.".into());
    }
    release_state(&body, current, ASSET.0, ASSET.1)
}

/// Stable three-part versions only: prereleases and unusual tags need an explicit release policy.
fn version(text: &str) -> Option<[u64; 3]> {
    let text = text.strip_prefix('v').unwrap_or(text);
    let mut parts = text.split('.');
    let mut out = [0; 3];
    for n in &mut out {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *n = part.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

fn release_state(body: &[u8], current: &str, asset: Option<&str>, missing_is_error: bool) -> State {
    let invalid =
        || State::Unavailable("Meridian release information is invalid or unsupported.".into());
    let Ok(data) = serde_json::from_slice::<serde_json::Value>(body) else {
        return invalid();
    };
    if data.get("draft").and_then(|v| v.as_bool()) != Some(false)
        || data.get("prerelease").and_then(|v| v.as_bool()) != Some(false)
    {
        return invalid();
    }
    let Some(tag) = data.get("tag_name").and_then(|v| v.as_str()) else {
        return invalid();
    };
    let (Some(candidate), Some(installed)) = (version(tag), version(current)) else {
        return invalid();
    };
    if candidate <= installed {
        return State::UpToDate;
    }
    let compatible = asset.is_some_and(|name| {
        data.get("assets")
            .and_then(|v| v.as_array())
            .is_some_and(|assets| {
                assets.iter().any(|asset| {
                    asset.get("name").and_then(|v| v.as_str()) == Some(name)
                        && asset.get("state").and_then(|v| v.as_str()) == Some("uploaded")
                })
            })
    });
    if !compatible {
        return if missing_is_error {
            State::Unavailable("The latest release has no compatible Android APK.".into())
        } else {
            State::UpToDate
        };
    }
    State::Available(Offer {
        version: tag.to_owned(),
        url: format!("{RELEASE_PAGE}{tag}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn releases_require_newer_stable_version_and_android_asset() {
        let release = |tag: &str, asset: &str| {
            format!(
                r#"{{"tag_name":"{tag}","draft":false,"prerelease":false,"assets":[{{"name":"{asset}","state":"uploaded"}}]}}"#
            )
        };
        assert_eq!(
            release_state(release("v0.1.0", APK).as_bytes(), "0.1.0", Some(APK), true),
            State::UpToDate
        );
        assert_eq!(
            release_state(release("v0.2.0", APK).as_bytes(), "0.1.0", Some(APK), true),
            State::Available(Offer {
                version: "v0.2.0".into(),
                url: format!("{RELEASE_PAGE}v0.2.0")
            })
        );
        assert!(matches!(
            release_state(release("v0.2.0", "other.apk").as_bytes(), "0.1.0", Some(APK), true),
            State::Unavailable(_)
        ));
        assert!(matches!(
            release_state(release("v0.2.0-rc1", APK).as_bytes(), "0.1.0", Some(APK), true),
            State::Unavailable(_)
        ));
        assert!(matches!(
            release_state(b"not json", "0.1.0", Some(APK), true),
            State::Unavailable(_)
        ));
    }

    #[test]
    fn a_pc_release_without_its_zip_is_not_an_error() {
        let release = |asset: &str| {
            format!(
                r#"{{"tag_name":"v0.2.0","draft":false,"prerelease":false,"assets":[{{"name":"{asset}","state":"uploaded"}}]}}"#
            )
        };
        let state = |body: &str, asset| release_state(body.as_bytes(), "0.1.0", asset, false);
        // Only the APK so far: the zip may follow, so this PC is up to date, not unavailable.
        assert_eq!(state(&release(APK), Some(WINDOWS_ZIP)), State::UpToDate);
        assert_eq!(state(&release(WINDOWS_ZIP), None), State::UpToDate);
        assert_eq!(
            state(&release(WINDOWS_ZIP), Some(WINDOWS_ZIP)),
            State::Available(Offer {
                version: "v0.2.0".into(),
                url: format!("{RELEASE_PAGE}v0.2.0")
            })
        );
        // A bad release is still an error, asset or not.
        assert!(matches!(
            state("not json", Some(WINDOWS_ZIP)),
            State::Unavailable(_)
        ));
    }

    #[test]
    fn empty_and_offline_channel_are_reported() {
        use std::{io::Write, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request);
            stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        });
        let url = format!("http://{address}/latest");
        assert_eq!(check_url(&url, "0.1.0"), State::NoRelease);
        server.join().unwrap();
        assert!(matches!(check_url(&url, "0.1.0"), State::Unavailable(_)));
    }
}
