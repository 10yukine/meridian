use crate::launcher_backend::{
    profile_art::{self, Art},
    update::{self, PublicRelease, PublicReleaseError},
};
use serde::Deserialize;
use std::{
    io::Read,
    sync::{OnceLock, mpsc},
    time::{Duration, Instant},
};

const FEED: &str = "https://gknviytcihuodhxtajyi.supabase.co/rest/v1/announcements?select=id,title,badge,url,image_url&source=eq.discord&order=created_at.desc,id.desc&limit=8";
// This public, read-only Supabase publishable key is intended for the launcher.
// Never use the service (write) credential here.
const PUBLIC_KEY: &str = "sb_publishable_zEb09pPvB8yMEGb_X8iisA_DiWh4HGH";
const USER_AGENT: &str = concat!("Meridian/", env!("CARGO_PKG_VERSION"));

#[derive(Deserialize)]
struct Row {
    id: String,
    title: String,
    badge: String,
    url: Option<String>,
    image_url: Option<String>,
}

pub(super) struct Story {
    pub title: String,
    pub badge: String,
    pub url: String,
    pub art: Option<Art>,
    image_url: Option<String>,
}

fn display_text(value: &str, limit: usize) -> String {
    value
        .chars()
        .filter(|c| {
            !c.is_control()
                && !matches!(c,
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn trusted_path(url: &str, prefix: &str) -> bool {
    url.len() <= 512
        && url.starts_with(prefix)
        && url[prefix.len()..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-".contains(&b))
        && !url[prefix.len()..]
            .split('/')
            .any(|p| p == "." || p == "..")
}

fn accepted(row: Row) -> Option<(Story, Option<String>)> {
    let id = row.id.strip_prefix("discord:")?;
    if !(16..=22).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let title = display_text(&row.title, 100);
    let url = row.url?;
    if title.is_empty()
        || !(trusted_path(&url, "https://playmeridian.dev/")
            || trusted_path(&url, "https://github.com/10yukine/meridian/releases/"))
    {
        return None;
    }
    let image = row.image_url.filter(|url| {
        trusted_path(url, "https://playmeridian.dev/assets/")
            && [".png", ".jpg", ".jpeg", ".webp"]
                .iter()
                .any(|suffix| url.ends_with(suffix))
    });
    Some((
        Story {
            title,
            badge: display_text(&row.badge, 24),
            url,
            art: None,
            image_url: image.clone(),
        },
        image,
    ))
}

fn read(response: ureq::Response, cap: usize) -> Result<Vec<u8>, ()> {
    if response.status() != 200 {
        return Err(());
    }
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(cap as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if bytes.len() > cap {
        return Err(());
    }
    Ok(bytes)
}

const FEED_CAP: usize = 32 * 1024;
const IMAGE_CAP: usize = 1024 * 1024;

/// The card a feed reply holds, with the picture `art` finds for it.
fn story(body: &[u8], art: impl FnOnce(&str) -> Option<Art>) -> Result<Option<Story>, ()> {
    if body.len() > FEED_CAP {
        return Err(());
    }
    let rows: Vec<Row> = serde_json::from_slice(body).map_err(|_| ())?;
    let Some((mut story, image)) = rows.into_iter().take(8).find_map(accepted) else {
        return Ok(None);
    };
    story.art = image.and_then(|image| art(&image));
    Ok(Some(story))
}

/// A kept picture. Its URL changes with its content, so it is never fetched again.
fn stored_art(url: &str) -> Option<Art> {
    profile_art::decode_announcement(&horizon_core::disk_cache::load(url)?).ok()
}

/// The last run's card, under the same checks as a fresh one.
fn stored_story() -> Option<Story> {
    story(&horizon_core::disk_cache::load(FEED)?, stored_art).ok().flatten()
}

fn fetch() -> Result<Option<Story>, ()> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(5))
        .redirects(0)
        .build();
    let response = agent
        .get(FEED)
        .set("User-Agent", USER_AGENT)
        .set("apikey", PUBLIC_KEY)
        .set("Accept", "application/json")
        .call()
        .map_err(|_| ())?;
    let body = read(response, FEED_CAP)?;
    let story = story(&body, |image| {
        stored_art(image).or_else(|| {
            let response = agent.get(image).set("User-Agent", USER_AGENT).call().ok()?;
            let bytes = read(response, IMAGE_CAP).ok()?;
            let art = profile_art::decode_announcement(&bytes).ok()?;
            horizon_core::disk_cache::store(image, &bytes);
            Some(art)
        })
    })?;
    // Only a reply that parsed; one without a story replaces the last card too.
    horizon_core::disk_cache::store(FEED, &body);
    Ok(story)
}

// First-party, HUD-free art already curated for Meridian's repository/app.
const RELEASE_ART: [&[u8]; 5] = [
    include_bytes!("art/login-hero.webp"),
    include_bytes!("../../../../docs/media/readme/sunset.webp"),
    include_bytes!("../../../../docs/media/nether.webp"),
    include_bytes!("../../../../docs/media/underwater.webp"),
    include_bytes!("../../../../docs/media/village.webp"),
];

fn release_art_index(release_id: u64) -> usize {
    (release_id % RELEASE_ART.len() as u64) as usize
}

pub(super) fn release_art(release_id: u64) -> Option<&'static Art> {
    static ART: [OnceLock<Option<Art>>; RELEASE_ART.len()] =
        [const { OnceLock::new() }; RELEASE_ART.len()];
    let index = release_art_index(release_id);
    ART[index].get_or_init(|| profile_art::decode_announcement(RELEASE_ART[index]).ok()).as_ref()
}

fn duplicate_release(discord: &Story, release: &PublicRelease) -> bool {
    discord.url.trim_end_matches('/').eq_ignore_ascii_case(&release.url)
}

type Refresh = (Result<Option<Story>, ()>, Result<Option<PublicRelease>, PublicReleaseError>);

/// What the last run showed.
type Stored = (Option<Story>, Option<PublicRelease>);

#[derive(Default)]
pub(super) struct Feed {
    next: Option<Instant>,
    pending: Option<mpsc::Receiver<Refresh>>,
    /// The first refresh's stored cards, which arrive before its answer.
    stored: Option<mpsc::Receiver<Stored>>,
    current: Option<Story>,
    release: Option<PublicRelease>,
    refresh_failed: bool,
}

impl Feed {
    pub fn current(&self) -> Option<&Story> {
        self.current.as_ref().filter(|story| {
            self.release.as_ref().is_none_or(|release| !duplicate_release(story, release))
        })
    }

    pub fn release(&self) -> Option<&PublicRelease> {
        self.release.as_ref()
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn empty_status(&self) -> (bool, bool) {
        (self.next.is_none() || self.busy(), self.refresh_failed)
    }

    /// Shows the stored cards, unless an answer is already up.
    fn poll_stored(&mut self) -> bool {
        let Some(receiver) = &self.stored else { return false };
        let reply = receiver.try_recv();
        if matches!(reply, Err(mpsc::TryRecvError::Empty)) {
            return false;
        }
        self.stored = None;
        let Ok((story, release)) = reply else { return false };
        if self.current.is_some() || self.release.is_some() || (story.is_none() && release.is_none()) {
            return false;
        }
        self.current = story;
        self.release = release;
        true
    }

    pub fn poll(&mut self) -> bool {
        let stored = self.poll_stored();
        if let Some(receiver) = &self.pending {
            let result = match receiver.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return stored,
                Err(mpsc::TryRecvError::Disconnected) => (Err(()), Err(PublicReleaseError::Network)),
            };
            self.pending = None;
            let (discord, release) = result;
            // With no visible card, completion must replace the loading label
            // even when the sources return no stories or fail independently.
            let mut changed = stored || self.current.is_none() && self.release.is_none();
            self.refresh_failed = discord.is_err() || release.is_err();
            if let Ok(release) = release {
                changed |= self.release != release;
                self.release = release;
            }
            if let Ok(mut story) = discord {
                if let (Some(next), Some(prev)) = (&mut story, &mut self.current)
                    && next.art.is_none()
                    && next.image_url == prev.image_url
                {
                    next.art = prev.art.take();
                }
                self.current = story;
                changed = true;
            }
            return changed;
        }
        let now = Instant::now();
        if self.next.is_none_or(|next| next <= now) {
            let first = self.next.is_none();
            self.next = Some(now + Duration::from_secs(300));
            let (send, receive) = mpsc::sync_channel(1);
            let (send_stored, receive_stored) = mpsc::sync_channel(1);
            if std::thread::Builder::new()
                .name("meridian-announcements".into())
                .spawn(move || {
                    if first {
                        let release = update::stored_public_release();
                        if let Some(release) = &release {
                            let _ = release_art(release.id);
                        }
                        let _ = send_stored.send((stored_story(), release));
                    }
                    // Errors are source-local, and a failed refresh retains its last card.
                    let disc = fetch();
                    let release = update::latest_public_release();
                    // Decode off the UI thread. Missing/corrupt art falls back to the
                    // existing local launcher image without changing the release title.
                    if let Ok(Some(release)) = &release {
                        let _ = release_art(release.id);
                    }
                    let _ = send.send((disc, release));
                })
                .is_ok()
            {
                self.pending = Some(receive);
                self.stored = first.then_some(receive_stored);
            } else {
                self.refresh_failed = true;
                return self.current.is_none() && self.release.is_none();
            }
        }
        stored
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(url: &str, image: &str) -> Row {
        Row {
            id: "discord:1584227081909440593".into(),
            title: "The Meridian website is live".into(),
            badge: "Website".into(),
            url: Some(url.into()),
            image_url: Some(image.into()),
        }
    }
    #[test]
    fn accepts_launch_story_and_only_first_party_images() {
        let image = "https://playmeridian.dev/assets/launch.png";
        let (story, photo) = accepted(row("https://playmeridian.dev/", image)).unwrap();
        assert_eq!(story.title, "The Meridian website is live");
        assert_eq!(photo.as_deref(), Some(image));
        assert!(
            accepted(row(
                "https://playmeridian.dev/",
                "https://other.invalid/img.png"
            ))
            .unwrap()
            .1
            .is_none()
        );
    }
    #[test]
    fn published_release_art_is_stable_varied_and_decodable() {
        let mut distinct = std::collections::BTreeSet::new();
        for id in 918700550..918700555 {
            let art = release_art(id).unwrap();
            assert!(distinct.insert(&art.key), "{id} has duplicate artwork");
            assert_eq!(&art.key, &release_art(id + 5).unwrap().key);
        }
        assert_eq!(distinct.len(), 5);
        assert_eq!((0..5).map(release_art_index).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn matching_release_link_is_one_card_without_hiding_other_discord_stories() {
        let url = "https://github.com/10yukine/Meridian/releases/tag/v0.2.1";
        let release = PublicRelease { id: 23, title: "Release".into(), tag: "v0.2.1".into(), url: url.into() };
        let (mirror, _) = accepted(row("https://github.com/10yukine/meridian/releases/tag/v0.2.1", "")).unwrap();
        let mut feed = Feed { current: Some(mirror), release: Some(release), ..Feed::default() };
        assert!(feed.release().is_some() && feed.current().is_none());
        feed.current = Some(accepted(row("https://playmeridian.dev/", "")).unwrap().0);
        assert!(feed.release().is_some() && feed.current().is_some());
    }

    #[test]
    fn refresh_failures_are_independent_and_do_not_discard_the_other_source() {
        let (discord, _) = accepted(row("https://playmeridian.dev/", "")).unwrap();
        let release = PublicRelease {
            id: 24, title: "Published release".into(), tag: "v0.2.1".into(),
            url: "https://github.com/10yukine/Meridian/releases/tag/v0.2.1".into(),
        };
        let (send, receive) = mpsc::sync_channel(1);
        send.send((Err(()), Ok(Some(release)))).unwrap();
        let mut feed = Feed { current: Some(discord), pending: Some(receive), ..Feed::default() };
        assert!(feed.poll() && feed.release().is_some() && feed.current().is_some());

        let (send, receive) = mpsc::sync_channel(1);
        send.send((Ok(None), Err(PublicReleaseError::Network))).unwrap();
        feed.pending = Some(receive);
        assert!(feed.poll() && feed.release().is_some() && feed.current().is_none());
    }

    #[test]
    fn a_stored_card_shows_first_and_a_failed_refresh_keeps_it() {
        let body = br#"[{"id":"discord:1584227081909440593","title":"Stored","badge":"Website",
            "url":"https://playmeridian.dev/","image_url":null}]"#;
        let card = story(body, |_| None).unwrap();
        let mut feed = Feed { next: Some(Instant::now() + Duration::from_secs(300)), ..Feed::default() };
        let (send_stored, stored) = mpsc::sync_channel(1);
        let (send, pending) = mpsc::sync_channel(1);
        feed.stored = Some(stored);
        feed.pending = Some(pending);
        send_stored.send((card, None)).unwrap();
        assert!(feed.poll() && feed.busy() && feed.current().is_some());
        send.send((Err(()), Err(PublicReleaseError::Network))).unwrap();
        feed.poll();
        assert_eq!(feed.current().map(|story| story.title.as_str()), Some("Stored"));
        // A fresh reply without a story takes it down.
        let (send, pending) = mpsc::sync_channel(1);
        feed.pending = Some(pending);
        send.send((story(b"[]", |_| None), Ok(None))).unwrap();
        assert!(feed.poll() && feed.current().is_none());
    }

    #[test]
    fn first_refresh_distinguishes_pending_empty_and_failed_without_a_fake_release() {
        let mut feed = Feed::default();
        assert_eq!(feed.empty_status(), (true, false));
        assert!(feed.release().is_none());

        feed.next = Some(Instant::now() + Duration::from_secs(300));
        let (send, receive) = mpsc::sync_channel(1);
        feed.pending = Some(receive);
        assert_eq!(feed.empty_status(), (true, false));
        send.send((Ok(None), Ok(None))).unwrap();
        assert!(feed.poll());
        assert_eq!(feed.empty_status(), (false, false));

        let (send, receive) = mpsc::sync_channel(1);
        feed.pending = Some(receive);
        send.send((Ok(None), Err(PublicReleaseError::Network))).unwrap();
        assert!(feed.poll());
        assert_eq!(feed.empty_status(), (false, true));
        assert!(feed.release().is_none() && feed.current().is_none());

        let (send, receive) = mpsc::sync_channel(1);
        feed.pending = Some(receive);
        let (story, _) = accepted(row("https://playmeridian.dev/", "")).unwrap();
        send.send((Ok(Some(story)), Err(PublicReleaseError::Network))).unwrap();
        assert!(feed.poll());
        assert!(feed.release().is_none() && feed.current().is_some());
    }

    #[test]
    fn rejects_untrusted_destinations_and_traversal() {
        for url in [
            "https://playmeridian.dev.evil/",
            "https://playmeridian.dev/../x",
            "https://playmeridian.dev/%2e%2e",
            "https://playmeridian.dev/\\evil",
            "https://other.invalid/",
            "https://playmeridian.dev/?redirect=https://other.invalid",
        ] {
            assert!(accepted(row(url, "")).is_none(), "{url}");
        }
    }
}
