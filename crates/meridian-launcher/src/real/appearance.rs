//! Pending Microsoft appearance changes, keyed by the validated account UUID.
use super::*;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Skin {
    pub png: Vec<u8>,
    pub slim: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Cape {
    pub id: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Record {
    skin: Option<Skin>,
    cape: Option<Cape>,
    applied_skin: Option<String>,
    applied_cape: Option<Cape>,
    // Last verified Minecraft inventory and remote baseline. This is not authorization
    // to modify a remote cape; Play revalidates ownership with Minecraft.
    #[serde(default)]
    cape_inventory: Option<Vec<super::Cape>>,
    // These are only for in-flight work. A persisted queue is authorized again
    // on the next explicit Play, never by a token from a previous process.
    #[serde(skip)]
    incarnation: Arc<()>,
    #[serde(skip)]
    skin_revision: Arc<()>,
    #[serde(skip)]
    cape_revision: Arc<()>,
}

impl Record {
    fn pending_skin(&self) -> Option<&Skin> {
        self.skin.as_ref().filter(|skin| {
            self.applied_skin.as_deref() != Some(fingerprint(skin).as_str())
        })
    }

    fn pending_cape(&self) -> Option<&Cape> {
        self.cape.as_ref().filter(|cape| self.applied_cape.as_ref() != Some(*cape))
    }

    fn pending(&self) -> bool {
        self.pending_skin().is_some() || self.pending_cape().is_some()
    }
}

const CHANGED: &str = "Appearance changed while syncing. Press Play again.";
const ACCOUNT_CHANGED: &str = "Account changed.";

fn fingerprint(skin: &Skin) -> String {
    let mut hash = Sha256::new();
    hash.update([u8::from(skin.slim)]);
    hash.update(&skin.png);
    format!("{:x}", hash.finalize())
}

#[derive(Clone, Default)]
pub(super) struct Store(Arc<Mutex<std::collections::BTreeMap<PathBuf, Record>>>);

/// A consumed-once authorization for exactly what was pending for this account
/// when Play was accepted. It has no link to mutable selections except to check
/// whether an authorized field should be skipped and to record actual outcomes.
pub(super) struct PlayAppearance {
    store: Store,
    path: PathBuf,
    incarnation: Arc<()>,
    skin: Option<(Skin, String, Arc<()>)>,
    cape: Option<(Cape, Arc<()>)>,
}

impl Store {
    fn path(root: &Path, key: &str) -> Result<PathBuf, String> {
        let uuid = key
            .strip_prefix("microsoft-")
            .and_then(heads::parse_uuid)
            .ok_or("Invalid Microsoft account.")?;
        Ok(root
            .join("skins")
            .join(format!(
                "microsoft-{}",
                horizon_protocol::crypto::uuid_string(uuid)
            ))
            .join("appearance.json"))
    }
    fn read(path: &Path) -> Result<Record, String> {
        let file = match fs::File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Record::default()),
            Err(_) => return Err("Could not read saved appearance.".into()),
        };
        let mut bytes = Vec::new();
        file.take(6 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Could not read saved appearance.")?;
        let record = (bytes.len() <= 6 * 1024 * 1024)
            .then(|| serde_json::from_slice::<Record>(&bytes).ok())
            .flatten()
            .filter(|record| {
                !record.skin.as_ref().is_some_and(|skin| {
                    skin.png.len() > account::skins::MAX_PNG || heads::decode(&skin.png).is_none()
                })
            });
        Ok(record.unwrap_or_else(|| {
            // A corrupt file would fail every later read: set it aside and start fresh.
            let mut bad = path.as_os_str().to_owned();
            bad.push(".bad");
            let _ = fs::rename(path, bad);
            Record::default()
        }))
    }
    /// Forget an account's queued changes (sign-out), in memory and on disk.
    pub(super) fn remove(&self, root: &Path, key: &str) {
        let mut records = self.0.lock().unwrap();
        if let Ok(path) = Self::path(root, key) {
            records.remove(&path);
            // ponytail: best effort; if the delete fails, the queued change can come back when
            // the account is added again.
            let _ = fs::remove_file(path);
        }
    }
    fn edit<T>(
        &self,
        root: &Path,
        key: &str,
        f: impl FnOnce(&mut Record) -> T,
    ) -> Result<T, String> {
        let mut records = self.0.lock().unwrap();
        let path = Self::path(root, key)?;
        let mut record = match records.get(&path) {
            Some(record) => record.clone(),
            None => Self::read(&path)?,
        };
        let result = f(&mut record);
        Self::write(&path, &record)?;
        records.insert(path, record);
        Ok(result)
    }
    fn write(path: &Path, record: &Record) -> Result<(), String> {
        let data = serde_json::to_vec(record).map_err(|_| "Could not save appearance.")?;
        sources::write_file(path, &data).map_err(|_| "Could not save appearance.".to_owned())
    }
    fn with_record<T>(&self, path: &Path, f: impl FnOnce(&Record) -> T) -> Result<T, String> {
        let mut records = self.0.lock().unwrap();
        if !records.contains_key(path) {
            records.insert(path.to_owned(), Self::read(path)?);
        }
        Ok(f(&records[path]))
    }
    pub(super) fn select_skin(&self, root: &Path, key: &str, skin: Skin) -> Result<(), String> {
        self.edit(root, key, |r| {
            r.skin = Some(skin);
            // A picked skin is always sent: the account may wear another one by now.
            r.applied_skin = None;
            r.skin_revision = Arc::new(());
        })
    }
    pub(super) fn select_cape(
        &self,
        root: &Path,
        key: &str,
        id: Option<String>,
        active: Option<String>,
    ) -> Result<(), String> {
        self.edit(root, key, |r| {
            r.applied_cape = Some(Cape { id: active });
            r.cape = Some(Cape { id });
            r.cape_revision = Arc::new(());
        })
    }
    pub(super) fn cape(&self, root: &Path, key: &str) -> Result<Option<Cape>, String> {
        let path = Self::path(root, key)?;
        self.with_record(&path, |record| record.cape.clone())
    }

    pub(super) fn remembered_capes(
        &self,
        root: &Path,
        key: &str,
    ) -> Result<Option<Vec<super::Cape>>, String> {
        self.with_record(&Self::path(root, key)?, |r| r.cape_inventory.clone())
    }

    pub(super) fn remember_capes(
        &self,
        root: &Path,
        key: &str,
        capes: &[super::Cape],
    ) -> Result<(), String> {
        // A bounded cosmetic cache, not a copy of a service profile or credentials.
        if capes.len() > 128 || capes.iter().any(|c|
            c.id.is_empty() || c.id.len() > 128 || c.name.len() > 256
                || c.url.as_ref().is_some_and(|u| u.len() > 200)) {
            return Err("Could not cache cape inventory.".into());
        }
        self.edit(root, key, |r| r.cape_inventory = Some(capes.to_vec()))
    }

    #[cfg(test)]
    pub(super) fn pending(&self, root: &Path, key: &str) -> Result<bool, String> {
        self.with_record(&Self::path(root, key)?, Record::pending)
    }

    pub(super) fn capture_play(&self, root: &Path, key: &str) -> Result<Option<PlayAppearance>, String> {
        let path = Self::path(root, key)?;
        self.with_record(&path, |r| {
            let skin = r.skin.as_ref().and_then(|value| {
                let hash = fingerprint(value);
                (r.applied_skin.as_ref() != Some(&hash))
                    .then(|| (value.clone(), hash, r.skin_revision.clone()))
            });
            let cape = r.pending_cape().map(|value| (value.clone(), r.cape_revision.clone()));
            if skin.is_none() && cape.is_none() {
                return None;
            }
            Some(PlayAppearance {
                store: self.clone(),
                path: path.clone(),
                incarnation: r.incarnation.clone(),
                skin,
                cape,
            })
        })
    }
}

impl PlayAppearance {
    fn with_current<T>(&self, f: impl FnOnce(&Record) -> T) -> Result<T, String> {
        let records = self.store.0.lock().unwrap();
        let record = records.get(&self.path)
            .filter(|r| Arc::ptr_eq(&r.incarnation, &self.incarnation))
            .ok_or(ACCOUNT_CHANGED)?;
        Ok(f(record))
    }

    // Never reload a forgotten account from disk, even if the same UUID is added
    // again while the worker is in flight.
    fn record_outcome(&self, edit: impl FnOnce(&mut Record) -> bool) -> Result<(), String> {
        let mut records = self.store.0.lock().unwrap();
        let original = records.get_mut(&self.path)
            .filter(|r| Arc::ptr_eq(&r.incarnation, &self.incarnation))
            .ok_or(ACCOUNT_CHANGED)?;
        let mut next = original.clone();
        if edit(&mut next) {
            Store::write(&self.path, &next)?;
            *original = next;
        }
        Ok(())
    }

    pub(super) fn apply(
        self,
        mut push_skin: impl FnMut(&Skin) -> Result<(), String>,
        mut push_cape: impl FnMut(&Cape) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut error = None;
        // Never hold the store lock across a remote request. An edit after this
        // check may leave an already authorized request in flight, but that
        // request still receives only the payload captured by this Play.
        if let Some((value, hash, revision)) = &self.skin
            && self.with_current(|r| {
                Arc::ptr_eq(&r.skin_revision, revision) && r.applied_skin.as_ref() != Some(hash)
            })?
        {
            match push_skin(value) {
                Ok(()) => self.record_outcome(|r| {
                    // The sent value is now the remote baseline, even if the
                    // current selection was edited during this upload.
                    r.applied_skin = Some(hash.clone());
                    true
                })?,
                Err(e) => error = Some(e),
            }
        }
        if let Some((value, revision)) = &self.cape
            && self.with_current(|r| {
                Arc::ptr_eq(&r.cape_revision, revision)
                    && r.cape.as_ref() == Some(value)
                    && r.applied_cape.as_ref() != Some(value)
            })?
        {
            match push_cape(value) {
                Ok(()) => self.record_outcome(|r| {
                    r.applied_cape = Some(value.clone());
                    true
                })?,
                Err(e) => {
                    if e == account::capes::NOT_OWNED {
                        // Drop only the exact failed selection, not a later edit
                        // (even when it selected the same cape again).
                        self.record_outcome(|r| {
                            if !Arc::ptr_eq(&r.cape_revision, revision) {
                                return false;
                            }
                            r.cape = r.applied_cape.clone();
                            true
                        })?;
                    }
                    error = error.or(Some(e));
                }
            }
        }
        if let Some(error) = error {
            return Err(error);
        }
        if self.with_current(Record::pending)? {
            return Err(CHANGED.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str = "microsoft-5627dd98-e6be-3c21-b8a8-e92344183641";
    const OTHER: &str = "microsoft-069a79f4-44e9-4726-a5be-fca90e38aaf5";

    impl Store {
        fn fake_play(
            &self,
            root: &Path,
            key: &str,
            skin: impl FnMut(&Skin) -> Result<(), String>,
            cape: impl FnMut(&Cape) -> Result<(), String>,
        ) -> Result<(), String> {
            if let Some(delivery) = self.capture_play(root, key)? {
                delivery.apply(skin, cape)?;
            }
            Ok(())
        }
    }

    struct TestRoot(PathBuf);

    impl TestRoot {
        fn new() -> Self {
            let mut nonce = [0; 8];
            getrandom::fill(&mut nonce).unwrap();
            Self(std::env::temp_dir().join(format!(
                "meridian-play-appearance-{:x}", u64::from_ne_bytes(nonce),
            )))
        }
    }

    impl Drop for TestRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn skin(byte: u8) -> Skin {
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 64, 64);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&vec![byte; 64 * 64 * 4])
                .unwrap();
        }
        Skin { png, slim: false }
    }
    #[test]
    fn choices_survive_restart_and_only_final_choices_are_sent_on_play() {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let root = std::env::temp_dir().join(format!(
            "meridian-appearance-{:x}",
            u64::from_ne_bytes(nonce)
        ));
        let store = Store::default();
        store.select_skin(&root, KEY, skin(1)).unwrap();
        store.select_skin(&root, KEY, skin(2)).unwrap();
        store
            .select_cape(&root, KEY, Some("a".into()), None)
            .unwrap();
        store.select_cape(&root, KEY, None, None).unwrap();
        store
            .select_cape(&root, KEY, Some("b".into()), None)
            .unwrap();
        assert!(!store.pending(&root, OTHER).unwrap());
        let restored = Store::default();
        let mut skins = Vec::new();
        let mut capes = Vec::new();
        restored
            .fake_play(
                &root,
                KEY,
                |value| {
                    skins.push(value.clone());
                    Ok(())
                },
                |value| {
                    capes.push(value.clone());
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(skins, [skin(2)]);
        assert_eq!(
            capes,
            [Cape {
                id: Some("b".into())
            }]
        );
        assert!(!restored.pending(&root, KEY).unwrap());
        assert_eq!(restored.cape(&root, KEY).unwrap(), Some(Cape { id: Some("b".into()) }));
        restored
            .fake_play(
                &root,
                KEY,
                |_| panic!("duplicate skin"),
                |_| panic!("duplicate cape"),
            )
            .unwrap();
        // Picking the same skin again is sent again: the account may wear another one by now.
        restored.select_skin(&root, KEY, skin(2)).unwrap();
        assert!(restored.pending(&root, KEY).unwrap());
        restored
            .fake_play(&root, KEY, |_| Ok(()), |_| panic!("duplicate cape"))
            .unwrap();
        // A newly fetched server choice is the baseline, even after a previous sync.
        restored
            .select_cape(&root, KEY, Some("b".into()), Some("external".into()))
            .unwrap();
        assert_eq!(
            restored.cape(&root, KEY).unwrap(),
            Some(Cape {
                id: Some("b".into())
            })
        );
        restored
            .select_cape(&root, KEY, Some("external".into()), Some("external".into()))
            .unwrap();
        assert_eq!(restored.cape(&root, KEY).unwrap(), Some(Cape { id: Some("external".into()) }));
        assert!(!restored.pending(&root, KEY).unwrap());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn cached_capes_and_explicit_no_cape_survive_offline_reopen_and_play() {
        let root = TestRoot::new();
        let original = Store::default();
        let list = vec![crate::Cape {
            id: "a".into(),
            name: "Cape A".into(),
            url: Some("https://textures.minecraft.net/texture/abc".into()),
            active: true,
        }];
        original.remember_capes(&root.0, KEY, &list).unwrap();
        original.select_cape(&root.0, KEY, None, Some("a".into())).unwrap();
        drop(original);
        let reopened = Store::default();
        assert_eq!(reopened.remembered_capes(&root.0, KEY).unwrap(), Some(list.clone()));
        assert_eq!(reopened.remembered_capes(&root.0, OTHER).unwrap(), None);
        assert_eq!(reopened.cape(&root.0, KEY).unwrap(), Some(Cape { id: None }));
        assert_eq!(reopened.cape(&root.0, OTHER).unwrap(), None);
        assert!(reopened.pending(&root.0, KEY).unwrap());
        assert!(!reopened.pending(&root.0, OTHER).unwrap());
        reopened.fake_play(&root.0, KEY, |_| panic!("no selected skin"), |picked| {
            assert_eq!(picked.id, None);
            Ok(())
        }).unwrap();
        drop(reopened);
        let after_play = Store::default();
        assert_eq!(after_play.cape(&root.0, KEY).unwrap(), Some(Cape { id: None }));
        assert!(!after_play.pending(&root.0, KEY).unwrap());
    }

    #[test]
    fn successful_half_is_kept_and_newer_choice_is_not_lost() {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let root = std::env::temp_dir().join(format!(
            "meridian-appearance-{:x}",
            u64::from_ne_bytes(nonce)
        ));
        let store = Store::default();
        store.select_skin(&root, KEY, skin(1)).unwrap();
        store
            .select_cape(&root, KEY, Some("a".into()), None)
            .unwrap();
        let result = store.fake_play(
            &root,
            KEY,
            |_| {
                store.select_skin(&root, KEY, skin(0)).unwrap();
                Ok(())
            },
            |_| Err("offline".into()),
        );
        assert_eq!(result.unwrap_err(), "offline");
        let mut sent = Vec::new();
        store
            .fake_play(
                &root,
                KEY,
                |value| {
                    sent.push(value.clone());
                    Ok(())
                },
                |_| Ok(()),
            )
            .unwrap();
        assert_eq!(sent, [skin(0)]);
        assert!(!store.pending(&root, KEY).unwrap());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn a_corrupt_file_is_set_aside_and_a_lost_cape_is_dropped() {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let root = std::env::temp_dir().join(format!(
            "meridian-appearance-{:x}",
            u64::from_ne_bytes(nonce)
        ));
        let path = Store::path(&root, KEY).unwrap();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"").unwrap();
        let store = Store::default();
        assert!(!store.pending(&root, KEY).unwrap());
        store.select_skin(&root, KEY, skin(1)).unwrap();
        assert!(path.with_extension("json.bad").exists());
        assert!(store.pending(&root, KEY).unwrap());
        // The account no longer owns the queued cape: the error shows once, then it is gone.
        store
            .select_cape(&root, KEY, Some("gone".into()), Some("worn".into()))
            .unwrap();
        let error = store
            .fake_play(
                &root,
                KEY,
                |_| Ok(()),
                |_| Err(account::capes::NOT_OWNED.into()),
            )
            .unwrap_err();
        assert_eq!(error, account::capes::NOT_OWNED);
        assert!(!store.pending(&root, KEY).unwrap());
        store.fake_play(&root, KEY, |_| Ok(()), |_| panic!("retried")).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn successful_cape_is_not_repeated_when_skin_fails() {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let root = std::env::temp_dir().join(format!(
            "meridian-appearance-{:x}",
            u64::from_ne_bytes(nonce)
        ));
        let store = Store::default();
        store.select_skin(&root, KEY, skin(1)).unwrap();
        store
            .select_cape(&root, KEY, Some("a".into()), None)
            .unwrap();
        assert_eq!(
            store
                .fake_play(&root, KEY, |_| Err("offline".into()), |_| Ok(()))
                .unwrap_err(),
            "offline"
        );
        Store::default()
            .fake_play(&root, KEY, |_| Ok(()), |_| panic!("duplicate cape"))
            .unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn edits_between_play_and_worker_dispatch_wait_for_the_next_play() {
        let root = TestRoot::new();
        let store = Store::default();
        assert!(store.capture_play(&root.0, KEY).unwrap().is_none());
        store.select_skin(&root.0, KEY, skin(1)).unwrap();
        store.select_cape(&root.0, KEY, Some("original".into()), None).unwrap();
        let play = store.capture_play(&root.0, KEY).unwrap().unwrap();

        store.select_skin(&root.0, KEY, skin(2)).unwrap();
        let mut capes = Vec::new();
        let result = play.apply(
            |_| panic!("new skin cannot join earlier Play"),
            |value| { capes.push(value.id.clone()); Ok(()) },
        );
        assert_eq!(result.unwrap_err(), CHANGED);
        assert_eq!(capes, [Some("original".into())]);
        assert!(store.pending(&root.0, KEY).unwrap());

        let mut skins = Vec::new();
        store.fake_play(&root.0, KEY,
            |value| { skins.push(value.clone()); Ok(()) },
            |_| panic!("original cape already sent"),
        ).unwrap();
        assert_eq!(skins, [skin(2)]);
        assert!(!store.pending(&root.0, KEY).unwrap());
        assert!(!store.pending(&root.0, OTHER).unwrap());
    }

    #[test]
    fn no_cape_added_between_skin_and_cape_callbacks_can_join_old_play() {
        for original in [None, Some("original")] {
            let root = TestRoot::new();
            let store = Store::default();
            store.select_skin(&root.0, KEY, skin(1)).unwrap();
            if let Some(id) = original {
                store.select_cape(&root.0, KEY, Some(id.into()), None).unwrap();
            }
            let play = store.capture_play(&root.0, KEY).unwrap().unwrap();
            let result = play.apply(
                |value| {
                    assert_eq!(value, &skin(1));
                    store.select_cape(&root.0, KEY, Some("newer".into()), None).unwrap();
                    Ok(())
                },
                |_| panic!("a newly picked cape must await its own Play"),
            );
            assert_eq!(result.unwrap_err(), CHANGED);
            assert_eq!(store.cape(&root.0, KEY).unwrap(), Some(Cape { id: Some("newer".into()) }));
            store.fake_play(&root.0, KEY, |_| panic!("skin already sent"), |cape| {
                assert_eq!(cape.id.as_deref(), Some("newer"));
                Ok(())
            }).unwrap();
            assert!(!store.pending(&root.0, KEY).unwrap());
        }
    }

    #[test]
    fn round_trip_to_same_bytes_is_still_a_new_selection() {
        let root = TestRoot::new();
        let store = Store::default();
        store.select_skin(&root.0, KEY, skin(1)).unwrap();
        store.select_cape(&root.0, KEY, Some("a".into()), None).unwrap();
        let play = store.capture_play(&root.0, KEY).unwrap().unwrap();

        store.select_skin(&root.0, KEY, skin(2)).unwrap();
        store.select_skin(&root.0, KEY, skin(1)).unwrap();
        store.select_cape(&root.0, KEY, Some("b".into()), None).unwrap();
        store.select_cape(&root.0, KEY, Some("a".into()), None).unwrap();
        assert_eq!(play.apply(
            |_| panic!("skin A→B→A was not authorized again"),
            |_| panic!("cape A→B→A was not authorized again"),
        ).unwrap_err(), CHANGED);
        assert!(store.pending(&root.0, KEY).unwrap());
        store.fake_play(&root.0, KEY,
            |value| { assert_eq!(value, &skin(1)); Ok(()) },
            |value| { assert_eq!(value.id.as_deref(), Some("a")); Ok(()) },
        ).unwrap();
        assert!(!store.pending(&root.0, KEY).unwrap());
    }

    #[test]
    fn a_skin_picked_again_is_sent_again() {
        let root = TestRoot::new();
        let store = Store::default();
        store.select_skin(&root.0, KEY, skin(1)).unwrap();
        store.fake_play(&root.0, KEY, |_| Ok(()), |_| Ok(())).unwrap();
        assert!(!store.pending(&root.0, KEY).unwrap());
        // It may have been changed elsewhere since Meridian uploaded it.
        store.select_skin(&root.0, KEY, skin(1)).unwrap();
        assert!(store.pending(&root.0, KEY).unwrap());
    }

    #[test]
    fn results_mark_the_sent_baseline_not_a_new_selection_made_during_upload() {
        let root = TestRoot::new();
        let store = Store::default();
        store.select_skin(&root.0, KEY, skin(0)).unwrap();
        store.select_cape(&root.0, KEY, Some("used-to-wear".into()), None).unwrap();
        store.fake_play(&root.0, KEY, |_| Ok(()), |_| Ok(())).unwrap();
        store.select_skin(&root.0, KEY, skin(1)).unwrap();
        store.select_cape(&root.0, KEY, Some("send".into()), Some("used-to-wear".into())).unwrap();
        let play = store.capture_play(&root.0, KEY).unwrap().unwrap();

        let result = play.apply(|value| {
            assert_eq!(value, &skin(1));
            store.select_skin(&root.0, KEY, skin(0)).unwrap();
            Ok(())
        }, |value| {
            assert_eq!(value.id.as_deref(), Some("send"));
            store.select_cape(&root.0, KEY, Some("used-to-wear".into()), Some("used-to-wear".into())).unwrap();
            Ok(())
        });
        assert_eq!(result.unwrap_err(), CHANGED);
        // These are the choices the server *used to* have; returning to them is
        // still pending after the currently in-flight choices really succeeded.
        store.fake_play(&root.0, KEY,
            |value| { assert_eq!(value, &skin(0)); Ok(()) },
            |value| { assert_eq!(value.id.as_deref(), Some("used-to-wear")); Ok(()) },
        ).unwrap();
        assert!(!store.pending(&root.0, KEY).unwrap());
    }

    #[test]
    fn old_play_cannot_recreate_a_signed_out_record_or_write_into_its_replacement() {
        for re_add in [false, true] {
            let root = TestRoot::new();
            let store = Store::default();
            store.select_skin(&root.0, KEY, skin(1)).unwrap();
            store.select_cape(&root.0, KEY, Some("a".into()), None).unwrap();
            let play = store.capture_play(&root.0, KEY).unwrap().unwrap();

            let result = play.apply(|_| {
                store.remove(&root.0, KEY);
                if re_add {
                    store.select_skin(&root.0, KEY, skin(1)).unwrap();
                }
                Ok(())
            }, |_| panic!("old Play cannot upload cape after sign-out"));
            assert_eq!(result.unwrap_err(), ACCOUNT_CHANGED);
            let path = Store::path(&root.0, KEY).unwrap();
            assert_eq!(path.exists(), re_add, "don't recreate the forgotten record");
            if re_add {
                assert!(store.pending(&root.0, KEY).unwrap(), "same bytes on the new record aren't marked sent");
                store.fake_play(&root.0, KEY, |_| Ok(()), |_| panic!("old cape isn't queued")).unwrap();
            }
        }
    }

    #[test]
    fn not_owned_only_clears_the_failed_cape_revision() {
        let root = TestRoot::new();
        let store = Store::default();
        store.select_cape(&root.0, KEY, Some("saved".into()), None).unwrap();
        let play = store.capture_play(&root.0, KEY).unwrap().unwrap();
        let result = play.apply(|_| panic!("no queued skin"), |_| {
            store.select_cape(&root.0, KEY, Some("saved".into()), None).unwrap();
            Err(account::capes::NOT_OWNED.into())
        });
        assert_eq!(result.unwrap_err(), account::capes::NOT_OWNED);
        assert!(store.pending(&root.0, KEY).unwrap(), "a newer retry selection wasn't authorized or discarded");
        store.fake_play(&root.0, KEY, |_| panic!("no queued skin"), |value| {
            assert_eq!(value.id.as_deref(), Some("saved"));
            Ok(())
        }).unwrap();
        assert!(!store.pending(&root.0, KEY).unwrap());
    }
}
