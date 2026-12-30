//! Compile-time Android QA only. No account sessions, files, workers or network.
use super::*;
use crate::launcher_backend::{Cape, CapeArt, ProfileMod, SkinSlot, decode_picked_skin};
use horizon_client_render::pack_browser::{Browser, Hit, ProjectType};
use std::sync::Arc;

const REFUSED: &str = "Unavailable in offline QA. No external action was taken.";
const FIXTURE_NAME: &str = "QA_Player";
const FIRST_DOWNLOAD_ID: &str = "qa-first-download";
const PLAY_FIRST_DOWNLOAD: bool = cfg!(all(target_os = "android", feature = "offline-qa"));

/// A fixed in-memory clock for the Offline QA APK. It cannot do real work.
#[derive(Default)]
struct SimulatedSetup {
    resumed_at: Option<Instant>,
    accumulated: u64,
}

impl SimulatedSetup {
    fn millis(&self, now: Instant) -> u64 {
        self.accumulated.saturating_add(self.resumed_at.map_or(0, |start| {
            now.saturating_duration_since(start).as_millis().min(u64::MAX as u128) as u64
        }))
    }

    fn snapshot(&self, now: Instant) -> Setup {
        use crate::launcher_backend::{Progress, Stage};
        let ms = self.millis(now);
        let (stage, done, total) = match ms {
            0..1500 => (Stage::Check, ms, 1500),
            1500..46500 => (Stage::Download, ms - 1500, 45000),
            46500..49500 => (Stage::Verify, ms - 46500, 3000),
            49500..53500 => (Stage::Prepare, ms - 49500, 4000),
            _ => return Setup::Ready,
        };
        Setup::Running(Progress {
            stage, done, total, bytes_per_second: 0,
            note: Some("Synthetic offline QA; no game files downloaded.".into()),
        })
    }
}

const FIXTURE_CAPES: [(&str, &str); 2] = [
    ("qa-aurora", "QA Aurora"),
    ("qa-ember", "QA Ember"),
];

struct Fixture {
    selected: String,
    slots: [Option<SkinSlot>; SKIN_SLOTS],
    sign_in: SignIn,
    skin_result: SkinUpload,
    active_cape: Option<String>,
    prep: Option<SimulatedSetup>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            selected: "cherry-grove".into(),
            slots: std::array::from_fn(|slot| {
                if slot != 0 && slot != 3 {
                    return None;
                }
                let mut rgba = Vec::with_capacity(64 * 64 * 4);
                for y in 0..64_u8 {
                    for x in 0..64_u8 {
                        rgba.extend_from_slice(&[
                            if slot == 0 { 80 } else { 210 },
                            45 + x * 3,
                            45 + y * 3,
                            255,
                        ]);
                    }
                }
                Some(SkinSlot {
                    png: Vec::new(), // No file payload; use the decoded preview pixels only.
                    skin: Arc::from(rgba),
                    slim: slot == 3,
                    worn: slot == 0,
                })
            }),
            sign_in: SignIn::Idle,
            skin_result: SkinUpload::Idle,
            active_cape: None,
            prep: None,
        }
    }

    fn zoom() -> ModInfo {
        ModInfo {
            id: "qa-zoom".into(),
            name: "Fixture Zoom".into(),
            description: "Synthetic offline catalogue entry.".into(),
            version: "1.0.0".into(),
            size: 0,
        }
    }
}

impl Backend for Fixture {
    fn account(&self) -> Option<Account> {
        // This enum shape opens the production cape UI. There is no authentication state,
        // account store, token, profile lookup, upload or game session behind this account.
        Some(Account::Microsoft { name: FIXTURE_NAME.into() })
    }
    fn sign_in_microsoft(&mut self) { self.sign_in = SignIn::Failed(REFUSED.into()); }
    fn sign_in(&self) -> SignIn { self.sign_in.clone() }
    fn sign_in_offline(&mut self, _name: &str) -> Result<Account, String> { Err(REFUSED.into()) }
    fn sign_out(&mut self) {}
    fn dismiss_sign_in(&mut self) { self.sign_in = SignIn::Idle; }
    fn remove_account(&mut self, _index: usize) -> Result<(), String> { Err(REFUSED.into()) }
    fn setup(&self) -> Setup {
        if let Some(sim) = self.prep.as_ref() {
            return sim.snapshot(Instant::now());
        }
        if PLAY_FIRST_DOWNLOAD && self.selected == FIRST_DOWNLOAD_ID {
            return Setup::Needed;
        }
        Setup::Ready
    }

    fn start_setup(&mut self) {
        if PLAY_FIRST_DOWNLOAD && self.selected == FIRST_DOWNLOAD_ID && self.prep.is_none() {
            self.prep = Some(SimulatedSetup { resumed_at: Some(Instant::now()), accumulated: 0 });
        }
    }

    fn install_profile(&mut self, id: &str) {
        if PLAY_FIRST_DOWNLOAD && id == FIRST_DOWNLOAD_ID && self.prep.is_none() {
            self.prep = Some(SimulatedSetup { resumed_at: Some(Instant::now()), accumulated: 0 });
        }
    }
    fn cancel_setup(&mut self) { self.prep = None; }

    fn setup_download(&self) -> Option<crate::launcher_backend::SetupDownload> {
        use crate::launcher_backend::{SetupDownload, Stage};
        let sim = self.prep.as_ref()?;
        let download = matches!(sim.snapshot(Instant::now()), Setup::Running(p) if p.stage == Stage::Download);
        download.then_some(if sim.resumed_at.is_some() { SetupDownload::Downloading } else { SetupDownload::Paused })
    }

    fn set_setup_download_paused(&mut self, paused: bool) -> bool {
        use crate::launcher_backend::SetupDownload;
        let state = self.setup_download();
        let Some(sim) = self.prep.as_mut() else { return false; };
        let now = Instant::now();
        if paused && state == Some(SetupDownload::Downloading) {
            sim.accumulated = sim.millis(now).min(46499);
            sim.resumed_at = None;
            true
        } else if !paused && state == Some(SetupDownload::Paused) {
            sim.resumed_at = Some(now);
            true
        } else { false }
    }
    fn profiles(&self) -> Vec<Profile> {
        [(VANILLA, "Vanilla"), ("cherry-grove", "Cherry Grove"), ("cherry-valley", "Cherry Valley")]
            .into_iter()
            .chain(PLAY_FIRST_DOWNLOAD.then_some((FIRST_DOWNLOAD_ID, "First Launch QA")))
            .map(|(id, name)| Profile {
                game: crate::launcher_backend::engines::MAIN.into(),
                id: id.into(),
                name: name.into(),
                description: "Synthetic offline QA profile.".into(),
                mods: if id == VANILLA { 0 } else { 1 },
                size: 0,
                worlds: 0,
                state: if id == FIRST_DOWNLOAD_ID && !self.prep.as_ref().is_some_and(|sim|
                    matches!(sim.snapshot(Instant::now()), Setup::Ready)) {
                    ProfileState::Available
                } else { ProfileState::Installed },
            })
            .collect()
    }
    fn selected_profile(&self) -> String { self.selected.clone() }
    fn select_profile(&mut self, id: &str) -> Result<(), String> {
        if !(matches!(id, VANILLA | "cherry-grove" | "cherry-valley")
            || PLAY_FIRST_DOWNLOAD && id == FIRST_DOWNLOAD_ID) {
            return Err(REFUSED.into());
        }
        self.selected = id.into();
        Ok(())
    }
    fn skin_slots(&self, account: &Account) -> [Option<SkinSlot>; SKIN_SLOTS] {
        if self.account().as_ref() == Some(account) { self.slots.clone() }
        else { std::array::from_fn(|_| None) }
    }
    fn cached_player_head(&self, account: &Account) -> Option<crate::launcher_backend::Head> {
        if self.account().as_ref() != Some(account) {
            return None;
        }
        let slot = self.slots.iter().flatten().find(|slot| slot.worn)?;
        if slot.skin.len() != 64 * 64 * 4 {
            return None;
        }
        let mut face = [0; 8 * 8 * 4];
        for (y, row) in face.chunks_exact_mut(8 * 4).enumerate() {
            let at = ((y + 8) * 64 + 8) * 4;
            row.copy_from_slice(&slot.skin[at..at + 8 * 4]);
        }
        Some(face)
    }
    fn skin_upload(&self) -> SkinUpload {
        self.skin_result.clone()
    }
    fn set_saved_skin_model(&mut self, owner: &Account, slot: usize, slim: bool) -> Result<(), String> {
        if self.account().as_ref() != Some(owner) { return Err("QA account changed.".into()); }
        self.slots.get_mut(slot).and_then(Option::as_mut)
            .ok_or("No saved QA skin.")?.slim = slim;
        Ok(())
    }
    fn save_skin_slot(&mut self, slot: usize, png: Vec<u8>, slim: bool) {
        let decoded = decode_picked_skin(png);
        self.skin_result = match decoded {
            Ok(pick) if slot < self.slots.len() => {
                for skin in self.slots.iter_mut().flatten() {
                    skin.worn = false;
                }
                self.slots[slot] = Some(SkinSlot {
                    png: pick.png,
                    skin: pick.skin,
                    slim,
                    worn: true,
                });
                SkinUpload::Done
            }
            Ok(_) => SkinUpload::Failed("Invalid QA skin slot.".into()),
            Err(why) => SkinUpload::Failed(why),
        };
    }
    fn capes(&self) -> CapeState {
        let known = FIXTURE_CAPES.iter().map(|(id, name)| ((*id).to_owned(), (*name).to_owned()));
        let extras = (3..=18).map(|n| (format!("qa-cape-{n:02}"), format!("QA Cape {n:02}")));
        CapeState::Ready(known.chain(extras).map(|(id, name)| Cape {
            active: self.active_cape.as_deref() == Some(id.as_str()), id, name, url: None,
        }).collect())
    }
    fn cape_art(&self, id: &str) -> Option<CapeArt> {
        let (base, stripe, edge): ([u8; 4], [u8; 4], [u8; 4]) = match id {
            "qa-aurora" => ([46, 29, 112, 255], [73, 232, 189, 255], [202, 159, 255, 255]),
            "qa-ember" => ([106, 21, 25, 255], [255, 171, 71, 255], [255, 219, 134, 255]),
            other => {
                let variant = other.strip_prefix("qa-cape-")?.parse::<u8>().ok()?;
                if !(3..=18).contains(&variant) || format!("qa-cape-{variant:02}") != other { return None; }
                ([variant * 11, 64, 100, 255], [50, variant * 12, 205, 255], [210, 205, variant * 12, 255])
            }
        };
        let panel = |inner: bool| -> Arc<[u8]> {
            let mut pixels = Vec::with_capacity(10 * 16 * 4);
            for y in 0..16 {
                for x in 0..10 {
                    let border = x == 0 || x == 9 || y == 0 || y == 15;
                    let band = if inner { (x + y + 2) % 7 == 0 } else { (x + y) % 7 < 2 };
                    pixels.extend_from_slice(if border { &edge } else if band { &stripe } else { &base });
                }
            }
            Arc::from(pixels)
        };
        Some(CapeArt {
            width: 10,
            height: 16,
            rgba: panel(false),
            inner_rgba: panel(true),
            edge_rgba: Arc::from(edge.repeat(16 + 16 + 10 + 10)),
        })
    }
    fn use_cape(&mut self, id: Option<String>) -> Result<(), String> {
        if id.as_ref().is_some_and(|id| !matches!(self.capes(), CapeState::Ready(capes) if capes.iter().any(|c| &c.id == id))) {
            return Err(REFUSED.into());
        }
        // Synthetic and process-local only, no account or files.
        self.active_cape = id;
        Ok(())
    }
    fn mod_search(&self) -> ModSearch { ModSearch::Done(vec![Self::zoom()]) }
    fn mods(&self, id: &str) -> Vec<ProfileMod> {
        if id == VANILLA { return Vec::new(); }
        if id == FIRST_DOWNLOAD_ID && PLAY_FIRST_DOWNLOAD {
            return (0..18).map(|i| ProfileMod {
                info: ModInfo { id: format!("qa-prep-{}", i+1), name: format!("Fixture Mod {}", i+1),
                    version: format!("1.0.{i}"), description: "Synthetic only".into(), size: 0 },
                enabled: true, local: false, builtin: false,
            }).collect();
        }
        vec![ProfileMod {
            info: Self::zoom(),
            enabled: true,
            local: false,
            builtin: false,
        }]
    }
    fn game_log(&self, _profile: &str) -> Vec<String> {
        vec![
            "[00:00:01] [main/INFO]: Synthetic fixture only.".into(),
            "[00:00:02] [main/WARN]: Offline QA; no game ran.".into(),
        ]
    }
    fn set_language(&mut self, _language: Language) {}
}

/// Populate only the cache that Home, Search and Add already read. Creating a
/// Browser allocates its channel; this fixture never starts search, icon or
/// download work, and deliberately does not provide an install root.
fn offline_project_cache() -> Vec<Browser> {
    [
        (ProjectType::ResourcePack, "qa-birch-pack", "Fixture Birch Pack"),
        (ProjectType::Shader, "qa-lantern-shader", "Fixture Lantern Shader"),
    ]
    .into_iter()
    .map(|(kind, id, title)| {
        let mut browser = Browser::for_project(kind);
        browser.hits.push(Hit {
            id: id.into(),
            title: title.into(),
            author: "Offline QA fixture".into(),
            description: "Synthetic read-only fixture. No download.".into(),
            downloads: 0,
            icon_url: String::new(),
        });
        browser
    })
    .collect()
}

impl MobileLauncher {
    /// Deliver an embedded test PNG instead of launching a platform activity.
    #[doc(hidden)]
    pub fn receive_offline_qa_skin(&mut self) {
        let png = include_bytes!("offline_qa_sample_skin.png").to_vec();
        self.phone_picked_skin(decode_picked_skin(png));
    }

    #[doc(hidden)]
    pub fn new_offline_qa() -> Self {
        let mut screen = Self::new(Box::new(Fixture::new()));
        screen.discovery = offline_project_cache();
        screen
    }
}
