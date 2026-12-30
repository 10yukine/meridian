//! The last public replies and pictures, kept on disk so a launcher shows them before the network
//! answers. One file a URL: the URL, the body's length, the body. Every error is a miss.
//! Only public GET replies go in, never a token.

use std::{
    collections::hash_map::DefaultHasher,
    fs, io,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::SystemTime,
};

/// The folder's largest size: past it the oldest files go.
const LIMIT: u64 = 32 << 20;

static DIR: OnceLock<PathBuf> = OnceLock::new();
/// The folder's bytes, measured once and counted after that; held while writing.
static SIZE: Mutex<Option<u64>> = Mutex::new(None);

/// Sets the folder, once. Unset (tests, tools, the game), [`load`] and [`store`] do nothing.
pub fn set_dir(dir: PathBuf) {
    let _ = DIR.set(dir);
}

/// What [`store`] last kept for `url`.
pub fn load(url: &str) -> Option<Vec<u8>> {
    load_from(DIR.get()?, url)
}

pub fn store(url: &str, body: &[u8]) {
    if let Some(dir) = DIR.get() {
        let mut size = SIZE.lock().unwrap_or_else(|e| e.into_inner());
        let _ = store_in(dir, &mut size, LIMIT, url, body);
    }
}

// A std hasher with fixed keys, so a name is the same in every process. Should a Rust update
// change it, the old files are misses and age out.
fn file(dir: &Path, url: &str) -> PathBuf {
    let mut hash = DefaultHasher::new();
    url.hash(&mut hash);
    dir.join(format!("{:016x}", hash.finish()))
}

fn load_from(dir: &Path, url: &str) -> Option<Vec<u8>> {
    let mut data = fs::read(file(dir, url)).ok()?;
    let mut parts = data.splitn(3, |b| *b == b'\n');
    let (stored_url, length, body) = (parts.next()?, parts.next()?, parts.next()?);
    let body = body.len();
    // Another URL with the same name, or a cut-off file.
    if stored_url != url.as_bytes() || length != body.to_string().as_bytes() {
        return None;
    }
    let start = data.len() - body;
    data.drain(..start);
    Some(data)
}

fn files(dir: &Path) -> Vec<(SystemTime, u64, PathBuf)> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let info = entry.metadata().ok().filter(|info| info.is_file())?;
            Some((info.modified().ok()?, info.len(), entry.path()))
        })
        .collect()
}

fn store_in(
    dir: &Path,
    size: &mut Option<u64>,
    limit: u64,
    url: &str,
    body: &[u8],
) -> io::Result<()> {
    let mut data = format!("{url}\n{}\n", body.len()).into_bytes();
    data.extend_from_slice(body);
    let new = data.len() as u64;
    if new > limit {
        return Ok(());
    }
    // Every time: "Free up space" may have taken the folder.
    fs::create_dir_all(dir)?;
    let total = size.unwrap_or_else(|| files(dir).iter().map(|f| f.1).sum());
    let path = file(dir, url);
    let old = fs::metadata(&path).map_or(0, |info| info.len());
    let part = path.with_extension("part");
    fs::write(&part, data)?;
    fs::rename(&part, &path)?;
    let mut total = (total + new).saturating_sub(old);
    if total > limit {
        // Measured again: the count is stale once the folder was freed.
        let mut all = files(dir);
        total = all.iter().map(|f| f.1).sum();
        all.sort();
        for (_, length, old) in all {
            if total <= limit {
                break;
            }
            if old != path && fs::remove_file(old).is_ok() {
                total -= length;
            }
        }
    }
    *size = Some(total);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("horizon-cache-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn keeps_a_reply_and_misses_another_url_or_a_cut_off_file() {
        let dir = scratch("trip");
        let mut size = None;
        let url = "https://example.invalid/a";
        assert_eq!(load_from(&dir, url), None);
        store_in(&dir, &mut size, 1000, url, b"one\ntwo").unwrap();
        assert_eq!(load_from(&dir, url).as_deref(), Some(&b"one\ntwo"[..]));
        // Another URL's file under this one's name.
        let other = "https://example.invalid/b";
        fs::copy(file(&dir, url), file(&dir, other)).unwrap();
        assert_eq!(load_from(&dir, other), None);
        // A write cut short never takes the name; a cut-off file is a miss too.
        fs::write(file(&dir, other).with_extension("part"), b"half").unwrap();
        assert_eq!(load_from(&dir, other), None);
        let whole = fs::read(file(&dir, url)).unwrap();
        fs::write(file(&dir, url), &whole[..whole.len() - 1]).unwrap();
        assert_eq!(load_from(&dir, url), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn over_the_limit_the_oldest_goes() {
        let dir = scratch("limit");
        let mut size = None;
        let urls = ["https://e.invalid/1", "https://e.invalid/2", "https://e.invalid/3"];
        for (age, url) in urls[..2].iter().enumerate() {
            store_in(&dir, &mut size, 100, url, &[0; 20]).unwrap();
            let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + age as u64);
            fs::File::options()
                .write(true)
                .open(file(&dir, url))
                .unwrap()
                .set_modified(at)
                .unwrap();
        }
        // Each file is 43 bytes: the third passes 100.
        store_in(&dir, &mut size, 100, urls[2], &[0; 20]).unwrap();
        assert_eq!(load_from(&dir, urls[0]), None);
        assert!(load_from(&dir, urls[1]).is_some() && load_from(&dir, urls[2]).is_some());
        assert_eq!(size, Some(86));
        let _ = fs::remove_dir_all(dir);
    }
}
