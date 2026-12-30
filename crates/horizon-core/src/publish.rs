//! Giving a finished temporary file its name only if nothing has that name.

use std::{fs, io, path::Path};

/// Publishes `temporary` as `destination` unless something has that name (`AlreadyExists`).
/// A hard link does it atomically. Where none can be made (Android's app storage refuses
/// `link()`), the name is claimed with a new empty file and `temporary` renamed over it.
/// Afterwards `temporary` may or may not still exist.
// ponytail: a kill between the claim and the rename leaves an empty file at `destination`;
// a no-replace rename (`renameat2`) would close that, for one more dependency.
pub fn publish_new(temporary: &Path, destination: &Path) -> io::Result<()> {
    publish_with(temporary, destination, |from, to| fs::hard_link(from, to))
}

fn publish_with(
    temporary: &Path,
    destination: &Path,
    hard_link: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    match hard_link(temporary, destination) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {}
        linked => return linked,
    }
    drop(fs::File::create_new(destination)?);
    fs::rename(temporary, destination).inspect_err(|_| {
        let _ = fs::remove_file(destination);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publishes_the_whole_file_and_never_over_another_with_or_without_hard_links() {
        let dir = std::env::temp_dir().join(format!("horizon-publish-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for links in [true, false] {
            let link = |from: &Path, to: &Path| match links {
                true => fs::hard_link(from, to),
                false => Err(io::ErrorKind::PermissionDenied.into()),
            };
            let temporary = dir.join(format!("{links}.tmp"));
            let destination = dir.join(format!("{links}.dat"));
            fs::write(&temporary, b"the whole file").unwrap();
            publish_with(&temporary, &destination, link).unwrap();
            assert_eq!(fs::read(&destination).unwrap(), b"the whole file");
            // A link leaves the temporary the same file: the next one is new.
            let _ = fs::remove_file(&temporary);
            fs::write(&temporary, b"another").unwrap();
            let taken = publish_with(&temporary, &destination, link).unwrap_err();
            assert_eq!(taken.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read(&destination).unwrap(), b"the whole file");
        }
        // A rename that fails takes its claim back.
        let unclaimed = dir.join("none.dat");
        let refused = |_: &Path, _: &Path| Err(io::ErrorKind::PermissionDenied.into());
        assert!(publish_with(&dir.join("missing.tmp"), &unclaimed, refused).is_err());
        assert!(!unclaimed.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
