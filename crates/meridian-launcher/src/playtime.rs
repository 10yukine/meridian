//! Local gameplay time for the Android hand-off. The game and launcher are separate processes.
//! Never infer duration from last-played, login, download progress, or wall-clock time.
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        mpsc::{self, SyncSender},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

const FILE: &str = ".meridian-playtime-v1";
const INTERVAL: Duration = Duration::from_secs(15);
// A freeze/sleep with no lifecycle event must not inflate playtime after the app returns.
const MAX_SAMPLE: Duration = Duration::from_secs(5);

fn destination(root: &Path, id: &str) -> io::Result<PathBuf> {
    if id != crate::VANILLA && !crate::real::profiles::safe_id(id) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let root = fs::canonicalize(root)?;
    let dir = crate::profile_dir(&root, id);
    // Do not create a missing profile (or write through a linked profile/parent).
    if dir.canonicalize()? != dir || !dir.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(dir.join(FILE))
}

// Missing is a fresh profile. An invalid existing record is not zero: never overwrite it.
fn read_ms(path: &Path) -> io::Result<u64> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    if !meta.is_file() || meta.len() != 8 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = [0; 8];
    fs::File::open(path)?.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

pub(crate) fn recorded(root: &Path, id: &str) -> Option<u64> {
    // Even a sub-second session is a record; no record never invents past playtime.
    let ms = read_ms(&destination(root, id).ok()?).ok()?;
    (ms != 0).then_some(ms / 1_000)
}

/// When the profile was last played: a session writes its record as it goes.
pub(crate) fn last_played(root: &Path, id: &str) -> Option<std::time::SystemTime> {
    fs::metadata(destination(root, id).ok()?).ok()?.modified().ok()
}

fn write_ms(path: &Path, total: u64) -> io::Result<()> {
    if total == 0 {
        return Ok(());
    }
    // A profile may contain user-supplied files. Exclusive scratch creation, no following
    // an existing temp entry, and same-directory rename keep the previous total intact.
    let mut nonce = [0; 8];
    getrandom::fill(&mut nonce).map_err(|_| io::Error::other("temporary file unavailable"))?;
    let scratch = path.with_file_name(format!("{FILE}.{:016x}.tmp", u64::from_le_bytes(nonce)));
    let mut writer = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&scratch)?;
    let result = writer
        .write_all(&total.to_le_bytes())
        .and_then(|_| writer.sync_all());
    drop(writer);
    if let Err(e) = result.and_then(|_| fs::rename(&scratch, path)) {
        let _ = fs::remove_file(scratch);
        return Err(e);
    }
    Ok(())
}

#[derive(Default)]
struct Clock {
    total: Duration,
    last_active: Option<Instant>,
}

impl Clock {
    fn sample(&mut self, now: Instant, active: bool) {
        if let Some(last) = self.last_active
            && let Some(delta) = now.checked_duration_since(last)
            && delta <= MAX_SAMPLE
        {
            self.total = self.total.saturating_add(delta);
        }
        self.last_active = active.then_some(now);
    }
    fn millis(&self) -> u64 {
        self.total.as_millis().min(u64::MAX as u128) as u64
    }
}

struct Session {
    clock: Clock,
    queued: u64,
    writer: SyncSender<u64>,
    handle: JoinHandle<()>,
}

impl Session {
    fn open(root: &Path, id: &str) -> io::Result<Self> {
        let path = destination(root, id)?;
        let previous = read_ms(&path)?;
        let (writer, values) = mpsc::sync_channel(1);
        let handle = std::thread::Builder::new()
            .name("meridian-playtime".into())
            .spawn(move || {
                // This is the sole writer: game hand-offs start in fresh processes. A checkpoint
                // is a total, not a delta, so retries cannot double count. No fsync on render.
                let mut saved = previous;
                for total in values {
                    if total > saved && write_ms(&path, total).is_ok() {
                        saved = total;
                    }
                }
            })?;
        Ok(Self {
            clock: Clock {
                total: Duration::from_millis(previous),
                last_active: None,
            },
            queued: previous,
            writer,
            handle,
        })
    }

    fn sample(&mut self, active: bool) {
        self.clock.sample(Instant::now(), active);
        let total = self.clock.millis();
        let unqueued = total.saturating_sub(self.queued);
        if unqueued != 0
            && (!active || unqueued >= INTERVAL.as_millis() as u64)
            && self.writer.try_send(total).is_ok()
        {
            self.queued = total;
        }
    }

    fn finish(mut self) {
        self.sample(false);
        // Android's normal game return calls _exit: explicitly drain the worker first.
        let _ = self.writer.send(self.clock.millis());
        drop(self.writer);
        let _ = self.handle.join();
    }
}

// One launch owner per game process. The hand-off and event loop need not share a thread.
static GAME: Mutex<Option<Session>> = Mutex::new(None);

pub fn bind_game(root: &Path, id: &str) {
    *GAME.lock().unwrap_or_else(|e| e.into_inner()) = Session::open(root, id).ok();
}
pub fn sample(active: bool) {
    if let Some(s) = GAME.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        s.sample(active);
    }
}
pub fn finish_game() {
    let session = GAME.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(s) = session {
        s.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_only_observed_foreground_intervals_and_ignores_sleep() {
        let start = Instant::now();
        let mut clock = Clock::default();
        for (sec, active) in [
            (0, false),
            (30, true),
            (32, true),
            (34, false),
            (90, true),
            (92, true),
            (250, true),
            (251, false),
            (300, false),
        ] {
            clock.sample(start + Duration::from_secs(sec), active);
        }
        assert_eq!(clock.total, Duration::from_secs(7));
    }

    #[test]
    fn per_profile_records_survive_restart_without_spilling_into_another_profile() {
        let mut bytes = [0; 8];
        getrandom::fill(&mut bytes).unwrap();
        let root =
            std::env::temp_dir().join(format!("meridian-playtime-{:x}", u64::from_ne_bytes(bytes)));
        fs::create_dir_all(root.join("profiles/test")).unwrap();
        let path = destination(&root, "test").unwrap();
        assert_eq!(recorded(&root, "test"), None);
        write_ms(&path, 4_250).unwrap();
        let mut session = Session::open(&root, "test").unwrap();
        session.clock.total += Duration::from_millis(1_750);
        session.finish();
        assert_eq!(recorded(&root, "test"), Some(6));
        assert_eq!(recorded(&root, "vanilla"), None);
        assert!(last_played(&root, "test").is_some() && last_played(&root, "vanilla").is_none());
        assert!(destination(&root, "../other").is_err());
        fs::write(&path, b"invalid").unwrap();
        assert!(Session::open(&root, "test").is_err());
        assert_eq!(fs::read(&path).unwrap(), b"invalid");
        fs::remove_dir_all(root).unwrap();
    }
}
