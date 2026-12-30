use crate::{Account, AccountDetails, account, ely, valid_offline_name};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub(super) const SAVE_ERROR: &str = "Could not save your account. Try signing in again.";

pub(super) fn private_account_file(root: &Path) -> Option<PathBuf> {
    // On Windows the file is sealed to the signed-in user (DPAPI), so any folder will do.
    if cfg!(windows) {
        return Some(root.join("launcher-account.bin"));
    }
    // Only accept Android's internal data directories, including the path resolved through
    // /data/data on the primary user. A game folder on shared storage never receives credentials.
    let root = root.canonicalize().ok()?;
    ["/data/user", "/data/user_de", "/data/data"]
        .iter()
        .any(|private| root.starts_with(private))
        .then(|| root.join("launcher-account.json"))
}

// Keep only the material needed to restore the selected account. This type deliberately has no Debug.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case")]
pub(super) enum Remembered {
    Offline {
        name: String,
    },
    Microsoft {
        refresh_token: String,
        #[serde(default)]
        profile: Option<account::Account>,
    },
    Ely(ely::Session),
}

impl Remembered {
    pub(super) fn account(&self) -> Account {
        match self {
            Self::Offline { name } => Account::Offline { name: name.clone() },
            Self::Microsoft { profile, .. } => Account::Microsoft {
                name: profile
                    .as_ref()
                    .map_or_else(|| "Microsoft account".into(), |p| p.name.clone()),
            },
            Self::Ely(session) => Account::Ely {
                name: session.name.clone(),
            },
        }
    }

    /// Project the saved profile identifiers only; never read credentials or start a restore.
    pub(super) fn account_details(&self) -> AccountDetails {
        let mut details = AccountDetails::from(self.account());
        let provider_uuid = match self {
            Self::Microsoft { profile, .. } => profile.as_ref().map(|p| p.uuid.as_str()),
            Self::Ely(session) => Some(session.uuid()),
            Self::Offline { .. } => None,
        };
        if let Some(uuid) = provider_uuid {
            details.uuid = canonical_profile_uuid(uuid);
        }
        details
    }

    pub(super) fn same_player(&self, other: &Self) -> bool {
        match (self, other) {
            (
                Self::Microsoft {
                    profile: Some(a), ..
                },
                Self::Microsoft {
                    profile: Some(b), ..
                },
            ) => a.uuid == b.uuid,
            (Self::Ely(a), Self::Ely(b)) => a.uuid() == b.uuid(),
            _ => self.account() == other.account(),
        }
    }
}

pub(crate) fn canonical_profile_uuid(text: &str) -> Option<String> {
    let dashed = match text.len() {
        32 => false,
        36 => true,
        _ => return None,
    };
    let mut uuid = 0_u128;
    for (i, byte) in text.bytes().enumerate() {
        if dashed && matches!(i, 8 | 13 | 18 | 23) {
            if byte != b'-' {
                return None;
            }
        } else {
            uuid = (uuid << 4) | u128::from(char::from(byte).to_digit(16)?);
        }
    }
    (uuid != 0).then(|| horizon_protocol::crypto::uuid_string(uuid))
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Shelf {
    pub entries: Vec<Remembered>,
    pub active: Option<usize>,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Stored {
    Shelf(Shelf),
    Legacy(Remembered),
}

impl Shelf {
    pub(super) fn load(path: &Path) -> io::Result<Self> {
        remove_if_present(&path.with_extension("tmp"))?;
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let stored = unseal(bytes)
            .and_then(|json| serde_json::from_slice(&json).map_err(io::Error::other))
            .inspect_err(|_| set_aside(path))?;
        let mut shelf = match stored {
            Stored::Shelf(shelf) if shelf.active.is_none_or(|i| i < shelf.entries.len()) => shelf,
            Stored::Legacy(entry) => Self {
                entries: vec![entry],
                active: Some(0),
            },
            _ => {
                set_aside(path);
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Invalid active account",
                ));
            }
        };
        let old_active = shelf.active.take();
        let (mut index, mut kept) = (0, 0);
        shelf.entries.retain(|entry| {
            let valid = !matches!(entry, Remembered::Offline { name } if !valid_offline_name(name));
            if valid {
                if old_active == Some(index) {
                    shelf.active = Some(kept);
                }
                kept += 1;
            }
            index += 1;
            valid
        });
        Ok(shelf)
    }

    pub(super) fn save(&self, path: &Path) -> io::Result<()> {
        if self.entries.is_empty() {
            return remove(path);
        }
        let temp = path.with_extension("tmp");
        remove_if_present(&temp)?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let result = (|| {
            let mut file = options.open(&temp)?;
            let bytes = seal(serde_json::to_vec(self).map_err(io::Error::other)?)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = remove_if_present(&temp);
        }
        result
    }
}

#[cfg(test)]
mod account_detail_tests {
    use super::*;
    use crate::LoginMethod;

    #[test]
    fn provider_identifiers_are_validated_and_canonical() {
        const UUID: &str = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
        for valid in ["069A79F444E94726A5BEFCA90E38AAF5", UUID] {
            assert_eq!(canonical_profile_uuid(valid).as_deref(), Some(UUID));
        }
        for bad in [
            "00000000000000000000000000000000",
            "069a79f44-4e9-4726-a5be-fca90e38aaf5",
            "069a79f444e94726a5befca90e38aag5",
            " 069a79f444e94726a5befca90e38aaf5",
            "+69a79f444e94726a5befca90e38aaf5",
        ] {
            assert!(canonical_profile_uuid(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn current_provider_details_do_not_guess_or_mix_identifier_sources() {
        let microsoft = |profile| Remembered::Microsoft {
            profile,
            refresh_token: String::new(),
        };
        let details = microsoft(None).account_details();
        assert_eq!(details.login_method, LoginMethod::Microsoft);
        assert_eq!((details.player_name, details.uuid), (None, None));

        let prof = account::Account {
            name: "Example".into(),
            uuid: "069a79f444e94726a5befca90e38aaf5".into(),
            skin: None,
            cape: None,
        };
        let details = microsoft(Some(prof)).account_details();
        assert_eq!(details.player_name.as_deref(), Some("Example"));
        assert_eq!(details.uuid.as_deref(), Some("069a79f4-44e9-4726-a5be-fca90e38aaf5"));

        let ely = serde_json::from_str(
            r#"{"name":"Example","uuid":"550e8400e29b41d4a716446655440000","token":"","client":""}"#,
        )
        .unwrap();
        let details = Remembered::Ely(ely).account_details();
        assert_eq!(details.login_method, LoginMethod::ElyBy);
        assert_eq!(details.uuid.as_deref(), Some("550e8400-e29b-41d4-a716-446655440000"));
    }
}

/// What goes to disk: the JSON as is, except on Windows, where it is sealed with DPAPI (user
/// scope, so only this Windows user can read it back, on this PC).
#[cfg(not(windows))]
fn seal(json: Vec<u8>) -> io::Result<Vec<u8>> {
    Ok(json)
}

#[cfg(not(windows))]
fn unseal(bytes: Vec<u8>) -> io::Result<Vec<u8>> {
    Ok(bytes)
}

#[cfg(windows)]
fn seal(json: Vec<u8>) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::CryptProtectData;
    use std::ptr::null;
    // SAFETY: `input` and `output` are valid blobs for the call (see `dpapi`); the rest are unused.
    dpapi(&json, |input, output| unsafe {
        CryptProtectData(input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, output)
    })
}

#[cfg(windows)]
fn unseal(bytes: Vec<u8>) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::CryptUnprotectData;
    use std::ptr::{null, null_mut};
    // SAFETY: as in `seal`.
    dpapi(&bytes, |input, output| unsafe {
        CryptUnprotectData(input, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, output)
    })
}

#[cfg(windows)]
use windows_sys::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN};

/// Runs a DPAPI call on `data` and copies its output out, freeing the system's buffer.
#[cfg(windows)]
fn dpapi(
    data: &[u8],
    call: impl FnOnce(*const CRYPT_INTEGER_BLOB, *mut CRYPT_INTEGER_BLOB) -> i32,
) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(io::Error::other)?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    if call(&input, &mut output) == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: on success `pbData` points to `cbData` bytes that the system allocated for us.
    let bytes =
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize) }.to_vec();
    unsafe { LocalFree(output.pbData.cast()) };
    Ok(bytes)
}

/// An unreadable account file is renamed (keeping its 0600 mode) so the next sign-in's save
/// doesn't overwrite the other saved accounts in it.
fn set_aside(path: &Path) {
    let _ = fs::rename(path, path.with_extension("json.bad"));
}

pub(super) fn remove(path: &Path) -> io::Result<()> {
    remove_if_present(&path.with_extension("tmp"))?;
    remove_if_present(path)
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes an account file as the platform stores it (sealed on Windows).
    fn put(path: &Path, json: &[u8]) {
        fs::write(path, seal(json.to_vec()).unwrap()).unwrap();
    }

    #[test]
    fn loads_previous_single_account_without_exposing_a_session() {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let name = format!(
            "meridian-old-account-{:016x}.json",
            u64::from_ne_bytes(nonce)
        );
        let path = std::env::temp_dir().join(name);
        put(&path, br#"{"provider":"offline","name":"OldPlayer"}"#);
        let shelf = Shelf::load(&path).unwrap();
        assert_eq!(shelf.active, Some(0));
        assert_eq!(
            shelf.entries[0].account(),
            Account::Offline {
                name: "OldPlayer".into()
            }
        );
        remove(&path).unwrap();
    }

    #[test]
    fn an_unreadable_account_file_is_set_aside_not_left_to_be_overwritten() {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let path = std::env::temp_dir().join(format!(
            "meridian-bad-account-{:016x}.json",
            u64::from_ne_bytes(nonce)
        ));
        fs::write(&path, b"{ not json").unwrap();
        assert!(Shelf::load(&path).is_err());
        assert!(!path.exists());
        let bad = path.with_extension("json.bad");
        assert_eq!(fs::read(&bad).unwrap(), b"{ not json");
        fs::remove_file(&bad).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_seals_round_trip_and_a_flipped_byte_is_set_aside() {
        let json = br#"{"entries":[{"provider":"offline","name":"Steve"}],"active":0}"#.to_vec();
        let sealed = seal(json.clone()).unwrap();
        assert_ne!(sealed, json);
        assert_eq!(unseal(sealed.clone()).unwrap(), json);

        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let path = std::env::temp_dir().join(format!(
            "meridian-sealed-account-{:016x}.bin",
            u64::from_ne_bytes(nonce)
        ));
        let shelf = Shelf {
            entries: vec![Remembered::Offline { name: "Steve".into() }],
            active: Some(0),
        };
        shelf.save(&path).unwrap();
        assert_eq!(Shelf::load(&path).unwrap().entries.len(), 1);

        let mut bad = fs::read(&path).unwrap();
        let mid = bad.len() / 2;
        bad[mid] ^= 0xFF;
        fs::write(&path, &bad).unwrap();
        assert!(Shelf::load(&path).is_err());
        assert!(!path.exists());
        fs::remove_file(path.with_extension("json.bad")).unwrap();
    }

    #[test]
    fn discards_invalid_offline_names_and_preserves_the_selection() {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let path = std::env::temp_dir().join(format!(
            "meridian-invalid-account-{:016x}.json",
            u64::from_ne_bytes(nonce)
        ));
        put(&path, br#"{"provider":"offline","name":"bad name"}"#);
        let shelf = Shelf::load(&path).unwrap();
        assert!(shelf.entries.is_empty());
        assert_eq!(shelf.active, None);

        for (old_active, new_active) in [(0, None), (1, Some(0))] {
            let shelf = Shelf {
                entries: vec![
                    Remembered::Offline {
                        name: "bad name".into(),
                    },
                    Remembered::Offline {
                        name: "GoodName".into(),
                    },
                ],
                active: Some(old_active),
            };
            shelf.save(&path).unwrap();
            let shelf = Shelf::load(&path).unwrap();
            assert_eq!(shelf.entries.len(), 1);
            assert_eq!(shelf.active, new_active);
        }
        remove(&path).unwrap();
    }
}
