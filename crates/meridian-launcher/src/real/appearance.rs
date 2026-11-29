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
}

fn fingerprint(skin: &Skin) -> String {
    let mut hash = Sha256::new();
    hash.update([u8::from(skin.slim)]);
    hash.update(&skin.png);
    format!("{:x}", hash.finalize())
}

#[derive(Clone, Default)]
pub(super) struct Store(Arc<Mutex<std::collections::BTreeMap<PathBuf, Record>>>);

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
        let data = serde_json::to_vec(&record).map_err(|_| "Could not save appearance.")?;
        sources::write_file(&path, &data).map_err(|_| "Could not save appearance.".to_owned())?;
        records.insert(path, record);
        Ok(result)
    }
    fn snapshot(&self, root: &Path, key: &str) -> Result<Record, String> {
        let mut records = self.0.lock().unwrap();
        let path = Self::path(root, key)?;
        if let Some(record) = records.get(&path) {
            return Ok(record.clone());
        }
        let record = Self::read(&path)?;
        records.insert(path, record.clone());
        Ok(record)
    }
    pub(super) fn select_skin(&self, root: &Path, key: &str, skin: Skin) -> Result<(), String> {
        self.edit(root, key, |r| {
            r.skin = Some(skin);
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
            let choice = Cape { id };
            r.cape = Some(choice);
        })
    }
    pub(super) fn cape(&self, root: &Path, key: &str) -> Result<Option<Cape>, String> {
        let mut records = self.0.lock().unwrap();
        let path = Self::path(root, key)?;
        if !records.contains_key(&path) {
            records.insert(path.clone(), Self::read(&path)?);
        }
        Ok(records.get(&path).and_then(|record| {
            record
                .cape
                .as_ref()
                .filter(|cape| record.applied_cape.as_ref() != Some(*cape))
                .cloned()
        }))
    }
    pub(super) fn pending(&self, root: &Path, key: &str) -> Result<bool, String> {
        let r = self.snapshot(root, key)?;
        Ok(r.skin
            .as_ref()
            .is_some_and(|skin| r.applied_skin.as_deref() != Some(fingerprint(skin).as_str()))
            || r.cape
                .as_ref()
                .is_some_and(|cape| r.applied_cape.as_ref() != Some(cape)))
    }
    pub(super) fn apply(
        &self,
        root: &Path,
        key: &str,
        mut skin: impl FnMut(&Skin) -> Result<(), String>,
        mut cape: impl FnMut(&Cape) -> Result<(), String>,
    ) -> Result<(), String> {
        let current = self.snapshot(root, key)?;
        let mut error = None;
        if let Some(value) = current
            .skin
            .filter(|skin| current.applied_skin.as_deref() != Some(fingerprint(skin).as_str()))
        {
            match skin(&value) {
                Ok(()) => self.edit(root, key, |r| {
                    r.applied_skin = Some(fingerprint(&value));
                })?,
                Err(e) => error = Some(e),
            }
        }
        // Read again: a selection made during the skin upload supersedes the earlier snapshot.
        let current = self.snapshot(root, key)?;
        if let Some(value) = current
            .cape
            .filter(|cape| current.applied_cape.as_ref() != Some(cape))
        {
            match cape(&value) {
                Ok(()) => self.edit(root, key, |r| {
                    r.applied_cape = Some(value.clone());
                })?,
                Err(e) => {
                    if e == account::capes::NOT_OWNED {
                        // The account lost this cape: show the error once, not on every Play.
                        self.edit(root, key, |r| {
                            if r.cape.as_ref() == Some(&value) {
                                r.cape = r.applied_cape.clone();
                            }
                        })?;
                    }
                    error = error.or(Some(e));
                }
            }
        }
        if let Some(error) = error {
            return Err(error);
        }
        if self.pending(root, key)? {
            return Err("Appearance changed while syncing. Press Play again.".into());
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const KEY: &str = "microsoft-5627dd98-e6be-3c21-b8a8-e92344183641";
    const OTHER: &str = "microsoft-069a79f4-44e9-4726-a5be-fca90e38aaf5";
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
            .apply(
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
        assert_eq!(restored.cape(&root, KEY).unwrap(), None);
        restored
            .apply(
                &root,
                KEY,
                |_| panic!("duplicate skin"),
                |_| panic!("duplicate cape"),
            )
            .unwrap();
        restored.select_skin(&root, KEY, skin(2)).unwrap();
        assert!(!restored.pending(&root, KEY).unwrap());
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
        assert_eq!(restored.cape(&root, KEY).unwrap(), None);
        assert!(!restored.pending(&root, KEY).unwrap());
        fs::remove_dir_all(root).unwrap();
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
        let result = store.apply(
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
            .apply(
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
            .apply(
                &root,
                KEY,
                |_| Ok(()),
                |_| Err(account::capes::NOT_OWNED.into()),
            )
            .unwrap_err();
        assert_eq!(error, account::capes::NOT_OWNED);
        assert!(!store.pending(&root, KEY).unwrap());
        store.apply(&root, KEY, |_| Ok(()), |_| panic!("retried")).unwrap();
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
                .apply(&root, KEY, |_| Err("offline".into()), |_| Ok(()))
                .unwrap_err(),
            "offline"
        );
        Store::default()
            .apply(&root, KEY, |_| Ok(()), |_| panic!("duplicate cape"))
            .unwrap();
        fs::remove_dir_all(root).unwrap();
    }
}
