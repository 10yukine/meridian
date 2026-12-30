use crate::download_gate::{DownloadGate, State as GateState};
use crate::downloads::{self, Artifact, CANCELLED, Checksum, ProgressFn};
use super::{AtomicBool, Path, sources};
use horizon_prepare::java::Jdk;
use std::{
    ffi::{CStr, OsStr, OsString},
    fs,
    io::BufReader,
    num::NonZeroUsize,
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::Duration,
};

const URL: &str = "https://github.com/AngelAuraMC/angelauramc-openjdk-build/releases/download/download_jre25/jre25-android-arm64.tar.xz";
const DIGEST: &str = "d3eb7afe2240c26728a1bb440502c5f18ac3883e932d202dd7f0c9bcbbce4c37";
pub(super) const LENGTH: usize = 38_031_580;

#[derive(Clone, Debug, PartialEq, Eq)]
enum WarmState {
    Idle,
    Running,
    Done,
    Failed(String),
}

/// Coordinates silent first-boot download + unpack of Android OpenJDK 25 with `prepare()`,
/// so tapping Install before warm completes joins the running task instead of racing it.
pub(super) struct JavaWarm {
    state: Mutex<WarmState>,
    done_cv: Condvar,
    download_gate: Mutex<Arc<DownloadGate>>,
    downloaded: Arc<AtomicU64>,
    unpacking: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    sink: Arc<Mutex<Option<ProgressFn>>>,
}

impl JavaWarm {
    pub(super) fn new() -> Self {
        Self {
            state: Mutex::new(WarmState::Idle),
            done_cv: Condvar::new(),
            download_gate: Mutex::new(Arc::default()),
            downloaded: Arc::new(AtomicU64::new(0)),
            unpacking: Arc::new(AtomicBool::new(false)),
            cancel: Arc::new(AtomicBool::new(false)),
            sink: Arc::new(Mutex::new(None)),
        }
    }

    pub(super) fn is_unpacking(&self) -> bool {
        self.unpacking.load(Relaxed)
    }

    pub(super) fn cancel(&self) {
        self.cancel.store(true, Relaxed);
    }

    /// Stops the background download and waits for it to end (an unpack finishes first).
    pub(super) fn stop(&self) {
        self.cancel.store(true, Relaxed);
        self.download_gate.lock().unwrap().cancel();
        let mut state = self.state.lock().unwrap();
        while matches!(*state, WarmState::Running) {
            state = self.done_cv.wait(state).unwrap();
        }
    }

    /// Warm and first launch share the same gate, including when the warm
    /// request was already in progress. Only terminal gates get replaced.
    pub(super) fn begin_download_gate(&self) -> Arc<DownloadGate> {
        let mut gate = self.download_gate.lock().unwrap();
        if matches!(gate.state(), GateState::Complete | GateState::Cancelled) {
            *gate = Arc::default();
        }
        Arc::clone(&gate)
    }

    pub(super) fn start_if_needed(self: &Arc<Self>, root: PathBuf) {
        if installed(&root) {
            return;
        }
        let mut state = self.state.lock().unwrap();
        if !matches!(*state, WarmState::Idle) {
            return;
        }
        *state = WarmState::Running;
        self.cancel.store(false, Relaxed);
        self.downloaded.store(0, Relaxed);
        self.unpacking.store(false, Relaxed);
        drop(state);

        let warm = Arc::clone(self);
        let gate = self.begin_download_gate();
        let spawned = std::thread::Builder::new()
            .name("launcher-java-warm".into())
            .spawn(move || {
                // A panic must still leave `Failed` and wake the waiters, or Install waits forever.
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    install_archive(
                        &root,
                        &warm.cancel,
                        &warm.downloaded,
                        &warm.unpacking,
                        &warm.sink,
                        &gate,
                    )
                }))
                .unwrap_or_else(|_| Err("The Java download stopped unexpectedly".into()));
                let mut state = warm.state.lock().unwrap();
                *state = match result {
                    Ok(()) => WarmState::Done,
                    Err(e) if e == CANCELLED => WarmState::Idle,
                    Err(e) => {
                        eprintln!("Meridian: background Java warm: {e}");
                        WarmState::Failed(e)
                    }
                };
                warm.done_cv.notify_all();
            });
        if let Err(e) = spawned {
            let mut state = self.state.lock().unwrap();
            *state = WarmState::Idle;
            eprintln!("Meridian: Java warm thread not started: {e}");
        }
    }

    pub(super) fn ensure_jdk(
        self: &Arc<Self>,
        root: &Path,
        setup_cancel: &AtomicBool,
        progress: ProgressFn,
        gate: &Arc<DownloadGate>,
    ) -> Result<Jdk, String> {
        let native = native_dir()?;
        let helper = native.join("libmeridian_java.so");
        if !helper.is_file() || !native.join("libc++_shared.so").is_file() {
            return Err("This APK is missing the installed Java launcher.".into());
        }
        if installed(root) {
            return open_jdk(root, &native, helper);
        }

        // Attach setup's byte counter and credit any bytes the warm worker already fetched.
        // The warm worker adds to `downloaded` under the sink lock, so each byte is credited once.
        let already = {
            let mut sink = self.sink.lock().unwrap();
            *sink = Some(Arc::clone(&progress));
            self.downloaded.load(Relaxed)
        };
        if already > 0 {
            progress(already);
        }
        let wait_result = {
            let mut state = self.state.lock().unwrap();
            while matches!(*state, WarmState::Running) {
                if setup_cancel.load(Relaxed) {
                    self.cancel.store(true, Relaxed);
                    *self.sink.lock().unwrap() = None;
                    return Err("Setup cancelled. Retry to continue.".into());
                }
                let (guard, _) = self
                    .done_cv
                    .wait_timeout(state, Duration::from_millis(50))
                    .unwrap();
                state = guard;
            }
            state.clone()
        };
        *self.sink.lock().unwrap() = None;

        if installed(root) {
            return open_jdk(root, &native, helper);
        }
        if setup_cancel.load(Relaxed) {
            return Err("Setup cancelled. Retry to continue.".into());
        }
        // Background warm hadn't started or hit a transient offline state: run cleanly under setup.
        if let WarmState::Failed(err) = &wait_result {
            eprintln!("Meridian: retrying Java install after warm error: {err}");
        }
        // The retry downloads from zero again: skip the bytes the bar already shows.
        let owed = AtomicU64::new(self.downloaded.swap(0, Relaxed));
        let sink = Arc::new(Mutex::new(Some(Arc::new(move |n| {
            let owed_before = owed.try_update(Relaxed, Relaxed, |o| Some(o.saturating_sub(n)));
            let skipped = owed_before.unwrap_or(0).min(n);
            if n > skipped {
                progress(n - skipped);
            }
        }) as ProgressFn)));
        install_archive(root, setup_cancel, &self.downloaded, &self.unpacking, &sink, gate)?;
        open_jdk(root, &native, helper)
    }
}

pub(crate) fn native_dir() -> Result<PathBuf, String> {
    let mut info = std::mem::MaybeUninit::<libc::Dl_info>::uninit();
    // The package manager installs the Java helper beside libmeridian.
    let found = unsafe { libc::dladdr(native_dir as *const () as *const _, info.as_mut_ptr()) };
    if found == 0 {
        return Err("Unable to locate the installed Java launcher.".into());
    }
    let info = unsafe { info.assume_init() };
    if info.dli_fname.is_null() {
        return Err("Android did not return a native library path.".into());
    }
    let name = unsafe { CStr::from_ptr(info.dli_fname) };
    Path::new(OsStr::from_bytes(name.to_bytes()))
        .parent()
        .map(Path::to_owned)
        .ok_or_else(|| "Missing native library directory.".into())
}

/// Whether the runtime is unpacked and is the pinned archive's: `install` then downloads nothing.
pub(super) fn installed(root: &Path) -> bool {
    let runtime = root.join(".local/java25");
    runtime.join("lib/modules").is_file()
        && runtime.join("lib/libjli.so").is_file()
        && fs::read_to_string(runtime.join(".archive-sha256"))
            .as_deref()
            .ok()
            == Some(DIGEST)
}

struct UnpackGuard<'a>(&'a AtomicBool);
impl Drop for UnpackGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Relaxed);
    }
}

fn install_archive(
    root: &Path,
    cancel: &AtomicBool,
    downloaded: &Arc<AtomicU64>,
    unpacking: &AtomicBool,
    sink: &Arc<Mutex<Option<ProgressFn>>>,
    gate: &Arc<DownloadGate>,
) -> Result<(), String> {
    let runtime = root.join(".local/java25");
    if installed(root) {
        return Ok(());
    }
    let temp = root.join(".local/launcher-tmp");
    fs::create_dir_all(&temp).map_err(|e| e.to_string())?;
    let archive = root.join(".local/java25.tar.xz");
    let artifact = Artifact {
        url: URL.to_owned(),
        path: archive.clone(),
        checksum: Checksum::Sha256(DIGEST.to_owned()),
        size: Some(LENGTH as u64),
        allow_redirects: true,
    };
    let on_bytes: ProgressFn = {
        let downloaded = Arc::clone(downloaded);
        let sink = Arc::clone(sink);
        Arc::new(move |n| {
            let sink = sink.lock().unwrap();
            downloaded.fetch_add(n, Relaxed);
            if let Some(cb) = sink.as_ref() {
                cb(n);
            }
        })
    };
    let downloader = downloads::shared()?;
    let fetched = downloads::run(downloads::gated_setup(Some(Arc::clone(gate)), downloader.download_one(&artifact, cancel, Some(&on_bytes))))?;
    if !fetched && downloaded.load(Relaxed) == 0 {
        downloaded.store(LENGTH as u64, Relaxed);
        if let Some(cb) = sink.lock().unwrap().as_ref() {
            cb(LENGTH as u64);
        }
    }
    if cancel.load(Relaxed) {
        return Err(CANCELLED.into());
    }
    let _unpack = {
        unpacking.store(true, Relaxed);
        UnpackGuard(unpacking)
    };
    let staging = runtime.with_extension("partial");
    for old in [&staging, &runtime] {
        if old.exists() {
            fs::remove_dir_all(old).map_err(|e| e.to_string())?;
        }
    }
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let file = fs::File::open(&archive).map_err(|e| e.to_string())?;
    let decoder = xz4rust::XzDecoder::in_heap_with_alloc_dict_size(1 << 20, 64 << 20);
    let reader = xz4rust::XzReader::new_with_buffer_size_and_decoder(
        BufReader::new(file),
        NonZeroUsize::new(1 << 16).unwrap(),
        decoder,
    );
    tar::Archive::new(reader)
        .unpack(&staging)
        .map_err(|e| format!("Unable to extract the Android Java runtime: {e}"))?;
    // No cancel check here: the unpack can't be interrupted, so a late cancel would only discard a
    // finished runtime. The caller checks `cancel` after.
    sources::write_file(&staging.join(".archive-sha256"), DIGEST.as_bytes())?;
    fs::rename(staging, &runtime).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&archive);
    Ok(())
}

fn open_jdk(root: &Path, native: &Path, helper: PathBuf) -> Result<Jdk, String> {
    let runtime = root.join(".local/java25");
    let temp = root.join(".local/launcher-tmp");
    fs::create_dir_all(&temp).map_err(|e| e.to_string())?;
    let libraries =
        std::env::join_paths([runtime.join("lib"), native.to_path_buf()])
            .map_err(|e| e.to_string())?;
    let env = [
        ("JAVA_HOME", runtime.clone().into_os_string()),
        (
            "JAVA_TOOL_OPTIONS",
            format!("-Djava.io.tmpdir={}", temp.display()).into(),
        ),
        ("TMPDIR", temp.into_os_string()),
        ("LD_LIBRARY_PATH", libraries),
    ]
    .map(|(key, value)| (OsString::from(key), value))
    .to_vec();
    Ok(Jdk::with_launcher(&runtime, helper, env))
}
