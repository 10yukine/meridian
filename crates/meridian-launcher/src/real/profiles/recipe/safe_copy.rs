//! Transaction for an exclusively owned profile folder; publish its entry only after every write.
use std::fs;
use std::io::Write;
use std::path::Path;

pub(super) fn create_and_publish(
    home: &Path,
    packages: &[(&str, Vec<u8>)],
    flags: &str,
    publish: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    use horizon_mod_package::mod_list::{DIR, FILE};
    // Never reuse an inactive, aliased, orphaned, or already-named directory.
    fs::create_dir(home).map_err(|e| e.to_string())?;
    let dir = home.join(DIR);
    let files: Vec<_> = packages
        .iter()
        .map(|(name, bytes)| (dir.join(name), bytes.as_slice()))
        .chain([(home.join(FILE), flags.as_bytes())])
        .collect();
    let result = (|| {
        fs::create_dir(&dir).map_err(|e| e.to_string())?;
        for (path, bytes) in &files {
            let mut file = fs::File::create_new(path).map_err(|e| e.to_string())?;
            file.write_all(bytes)
                .and_then(|_| file.sync_all())
                .map_err(|e| e.to_string())?;
        }
        publish()
    })();
    if result.is_err() {
        for (path, _) in &files {
            let _ = fs::remove_file(path);
        }
        let _ = fs::remove_dir(dir);
        let _ = fs::remove_dir(home);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let t = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let p = std::env::temp_dir().join(format!(
                "meridian-recipe-{}-{t}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&p).unwrap();
            Self(p)
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            // Test creates only the new temp root and its own fixtures.
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn both(zoom: &[u8], hud: &[u8]) -> [(&'static str, Vec<u8>); 2] {
        [
            ("logical_zoom.hmod", zoom.to_vec()),
            ("meridian_bedrock_hud.hmod", hud.to_vec()),
        ]
    }
    #[test]
    fn publishes_only_after_bundled_payloads_and_switches_exist() {
        let s = Scratch::new();
        let home = s.0.join("copy");
        create_and_publish(&home, &both(b"local zoom", b"local hud"), "flags", || {
            let dir = home.join(horizon_mod_package::mod_list::DIR);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
            assert_eq!(
                fs::read(dir.join("logical_zoom.hmod")).unwrap(),
                b"local zoom"
            );
            assert_eq!(
                fs::read(dir.join("meridian_bedrock_hud.hmod")).unwrap(),
                b"local hud"
            );
            assert_eq!(
                fs::read_to_string(home.join(horizon_mod_package::mod_list::FILE)).unwrap(),
                "flags"
            );
            Ok(())
        })
        .unwrap();
    }
    #[test]
    fn collision_never_replaces_an_existing_owner() {
        let s = Scratch::new();
        let home = s.0.join("taken");
        fs::create_dir(&home).unwrap();
        fs::write(home.join("world"), b"original").unwrap();
        assert!(
            create_and_publish(&home, &both(b"x", b"y"), "z", || panic!("must not be called")).is_err()
        );
        assert_eq!(fs::read(home.join("world")).unwrap(), b"original");
        assert_eq!(fs::read_dir(&home).unwrap().count(), 1);
    }
    #[test]
    fn failed_publish_cleans_just_the_new_owner() {
        let s = Scratch::new();
        let home = s.0.join("new");
        fs::write(s.0.join("sibling"), b"untouched").unwrap();
        assert_eq!(
            create_and_publish(&home, &both(b"x", b"y"), "z", || Err("fail".into())),
            Err("fail".into())
        );
        assert!(!home.exists());
        assert_eq!(fs::read(s.0.join("sibling")).unwrap(), b"untouched");
    }
}
