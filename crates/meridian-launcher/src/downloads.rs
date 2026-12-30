//! Bounded, streaming HTTP/2 + segmented Range downloader adapted from `launcher/src/downloads.rs`.
use crate::download_gate::{DownloadGate, Permit, Wait};
use futures_util::{StreamExt, stream};
use reqwest::{Client, Response, StatusCode, Url, header};
use sha2::Digest;
use std::{
    collections::HashMap,
    io::SeekFrom,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufWriter},
    sync::{OwnedSemaphorePermit, Semaphore},
};

pub(crate) const CANCELLED: &str = "Download cancelled. Retry to continue.";
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);

pub(crate) type ProgressFn = Arc<dyn Fn(u64) + Send + Sync>;

tokio::task_local! {
    static SETUP_GATE: Arc<DownloadGate>;
}

/// A scoped gate applies only to one setup job's transfer futures. Background
/// or profile catalogue downloads do not inherit it implicitly.
pub(crate) async fn gated_setup<T>(
    gate: Option<Arc<DownloadGate>>,
    future: impl std::future::Future<Output = T>,
) -> T {
    if let Some(gate) = gate { SETUP_GATE.scope(gate, future).await } else { future.await }
}

async fn admit_setup<'a>(
    gate: Option<&'a DownloadGate>,
    cancel: &AtomicBool,
) -> Result<Option<Permit<'a>>, Failure> {
    let Some(gate) = gate else { return Ok(None); };
    loop {
        if cancel.load(Relaxed) {
            return Err(Failure::permanent(CANCELLED));
        }
        match gate.admit() {
            Ok(permit) => return Ok(Some(permit)),
            Err(Wait::Paused) => tokio::time::sleep(Duration::from_millis(25)).await,
            Err(Wait::Cancelled) => return Err(Failure::permanent(CANCELLED)),
            Err(Wait::Complete) => return Err(Failure::permanent("Setup download is already complete.")),
        }
    }
}


#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Checksum {
    Sha1(String),
    Sha256(String),
}

impl Checksum {
    pub(crate) fn valid_format(&self) -> bool {
        match self {
            Self::Sha1(h) => h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()),
            Self::Sha256(h) => h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()),
        }
    }

    fn matches(&self, hex: &str) -> bool {
        match self {
            Self::Sha1(expected) | Self::Sha256(expected) => expected.eq_ignore_ascii_case(hex),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Artifact {
    pub(crate) url: String,
    pub(crate) path: PathBuf,
    pub(crate) checksum: Checksum,
    pub(crate) size: Option<u64>,
    pub(crate) allow_redirects: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Config {
    pub(crate) files: usize,
    pub(crate) connections: usize,
    pub(crate) per_host: usize,
    pub(crate) segments: usize,
    pub(crate) threshold: u64,
    pub(crate) minimum_segment: u64,
    pub(crate) connect_timeout: Duration,
    pub(crate) read_timeout: Duration,
    pub(crate) retries: u32,
    pub(crate) buffer: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            files: 32,
            connections: 48,
            per_host: 32,
            segments: 6,
            threshold: 4 << 20,
            minimum_segment: 1 << 20,
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(25),
            retries: 4,
            buffer: 128 << 10,
        }
    }
}

/// Coordinates asset download concurrency so background asset transfers run politely during
/// JAR/JRE downloads (`low` permits) and ramp immediately to full HTTP/2 parallelism (`high`) once
/// JARs complete.
pub(crate) struct Pacer {
    sem: Arc<Semaphore>,
    extra: AtomicUsize,
}

impl Pacer {
    pub(crate) fn new(low: usize, high: usize) -> Self {
        let low = low.max(1);
        let high = high.max(low);
        Self {
            sem: Arc::new(Semaphore::new(low)),
            extra: AtomicUsize::new(high - low),
        }
    }

    pub(crate) fn ramp(&self) {
        let n = self.extra.swap(0, Relaxed);
        if n > 0 {
            self.sem.add_permits(n);
        }
    }
}

type Sweeps = HashMap<PathBuf, Arc<tokio::sync::OnceCell<()>>>;

pub(crate) struct Downloader {
    config: Config,
    client: Client,
    network: Arc<Semaphore>,
    hosts: Mutex<HashMap<String, Arc<Semaphore>>>,
    paths: Mutex<HashMap<PathBuf, Weak<Semaphore>>>,
    sweeps: Mutex<Sweeps>,
}

/// What a download says when nothing answers.
pub(crate) const OFFLINE: &str = "No internet connection. Connect and try again.";

/// Without internet, which file it was doesn't matter.
pub(crate) fn plain(error: String) -> String {
    if error.contains(OFFLINE) { OFFLINE.into() } else { error }
}

#[derive(Debug)]
struct Failure {
    message: String,
    retry: bool,
    after: Duration,
    range: bool,
}

impl Failure {
    fn permanent(message: impl ToString) -> Self {
        Self {
            message: message.to_string(),
            retry: false,
            after: Duration::ZERO,
            range: false,
        }
    }

    fn transient(message: impl ToString) -> Self {
        Self {
            retry: true,
            ..Self::permanent(message)
        }
    }

    fn range(message: impl ToString) -> Self {
        Self {
            range: true,
            ..Self::permanent(message)
        }
    }
}

impl From<std::io::Error> for Failure {
    fn from(e: std::io::Error) -> Self {
        Self::permanent(e)
    }
}

impl From<reqwest::Error> for Failure {
    fn from(e: reqwest::Error) -> Self {
        Self {
            retry: e.is_timeout()
                || e.is_connect()
                || e.is_body()
                || e.is_decode()
                || e.is_request(),
            ..if e.is_connect() {
                eprintln!("Meridian: {:?}", e.without_url());
                Self::permanent(OFFLINE)
            } else {
                Self::permanent(e.without_url())
            }
        }
    }
}

struct Connection {
    response: Response,
    _global: OwnedSemaphorePermit,
    _host: OwnedSemaphorePermit,
}

impl Downloader {
    pub(crate) fn new(mut config: Config) -> Result<Self, String> {
        config.files = config.files.clamp(1, 256);
        config.connections = config.connections.clamp(1, 256);
        config.per_host = config.per_host.clamp(1, 256);
        config.segments = config.segments.clamp(1, 16);
        config.minimum_segment = config.minimum_segment.max(1);
        config.buffer = config.buffer.clamp(64 << 10, 256 << 10);
        let client = Client::builder()
            .user_agent(concat!("meridian-launcher/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(config.connect_timeout)
            .read_timeout(config.read_timeout)
            .pool_max_idle_per_host(config.per_host)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            network: Arc::new(Semaphore::new(config.connections)),
            config,
            client,
            hosts: Mutex::new(HashMap::new()),
            paths: Mutex::new(HashMap::new()),
            sweeps: Mutex::new(HashMap::new()),
        })
    }

    async fn request(
        &self,
        url: &str,
        allow_redirects: bool,
        range: Option<(u64, u64)>,
        etag: Option<&str>,
    ) -> Result<Connection, Failure> {
        let mut url = Url::parse(url).map_err(Failure::permanent)?;
        validate_url(&url)?;
        for _ in 0..=10 {
            let host = url
                .host_str()
                .ok_or_else(|| Failure::permanent("URL has no host"))?
                .to_owned();
            let budget = {
                let mut hosts = self.hosts.lock().unwrap();
                hosts
                    .entry(host)
                    .or_insert_with(|| Arc::new(Semaphore::new(self.config.per_host)))
                    .clone()
            };
            let host = budget.acquire_owned().await.unwrap();
            let global = self.network.clone().acquire_owned().await.unwrap();
            let mut request = self
                .client
                .get(url.clone())
                .header(header::ACCEPT_ENCODING, "identity");
            if let Some((start, end)) = range {
                request = request.header(header::RANGE, format!("bytes={start}-{end}"));
            }
            if let Some(etag) = etag {
                request = request.header(header::IF_RANGE, etag);
            }
            let response = request.send().await?;
            if response.status().is_redirection() {
                if !allow_redirects {
                    return Err(Failure::permanent(format!(
                        "{url} answered unexpected redirect {}",
                        response.status()
                    )));
                }
                let location = response
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|s| s.to_str().ok())
                    .ok_or_else(|| Failure::permanent("Redirect has no Location"))?;
                url = redirect_target(&url, location)?;
                continue;
            }
            if !response.status().is_success() {
                let status = response.status();
                let after = response
                    .headers()
                    .get(header::RETRY_AFTER)
                    .and_then(|s| s.to_str().ok())
                    .map(retry_after)
                    .unwrap_or_default();
                return Err(Failure {
                    message: format!("{url} answered {status}"),
                    retry: status == StatusCode::TOO_MANY_REQUESTS
                        || status == StatusCode::REQUEST_TIMEOUT
                        || status.is_server_error(),
                    after,
                    range: range.is_some()
                        && (status == StatusCode::RANGE_NOT_SATISFIABLE
                            || status == StatusCode::BAD_REQUEST),
                });
            }
            return Ok(Connection {
                response,
                _global: global,
                _host: host,
            });
        }
        Err(Failure::permanent("Too many redirects"))
    }

    async fn pause(&self, attempt: u32, after: Duration) {
        let mut random = [0; 8];
        let _ = getrandom::fill(&mut random);
        let jitter = u64::from_ne_bytes(random) % 251;
        tokio::time::sleep(
            after.min(MAX_RETRY_AFTER).max(Duration::from_millis(
                (250u64.saturating_mul(1u64 << attempt.min(7)) + jitter).min(30_000),
            )),
        )
        .await;
    }

    async fn piece(
        &self,
        artifact: &Artifact,
        path: &Path,
        bounds: Option<(u64, u64, u64)>,
        validator: Option<&str>,
        cancel: &AtomicBool,
        on_bytes: Option<&ProgressFn>,
    ) -> Result<(), Failure> {
        let gate = SETUP_GATE.try_with(Arc::clone).ok();
        let mut copied = 0u64;
        let mut validator = validator.map(str::to_owned);
        let (start, end, total) = bounds.unwrap_or((
            0,
            artifact.size.unwrap_or(0).saturating_sub(1),
            artifact.size.unwrap_or(0),
        ));
        for attempt in 0..=self.config.retries {
            if cancel.load(Relaxed) {
                return Err(Failure::permanent(CANCELLED));
            }
            if attempt > 0 && (validator.is_none() || total == 0) {
                copied = 0;
            }
            if copied > 0 && total > 0 && copied == end - start + 1 {
                return Ok(());
            }
            let ranged = bounds.is_some() || (copied > 0 && validator.is_some() && total > 0);
            let result = async {
                let admission = admit_setup(gate.as_deref(), cancel).await?;
                let mut connection = self
                    .request(
                        &artifact.url,
                        artifact.allow_redirects,
                        ranged.then_some((start + copied, end)),
                        validator.as_deref(),
                    )
                    .await?;
                drop(admission);
                let response = &mut connection.response;
                if ranged {
                    let expected = format!("bytes {}-{end}/{total}", start + copied);
                    if response.status() != StatusCode::PARTIAL_CONTENT
                        || response
                            .headers()
                            .get(header::CONTENT_RANGE)
                            .and_then(|v| v.to_str().ok())
                            != Some(expected.as_str())
                    {
                        return Err(Failure::range(
                            "Server ignored or changed the requested byte range",
                        ));
                    }
                } else if response.status() != StatusCode::OK {
                    return Err(Failure::range("Unexpected partial response"));
                }
                let tag = strong_etag(response);
                if validator.as_ref().is_some_and(|v| tag.as_ref() != Some(v)) {
                    return Err(Failure::range("Resource changed during transfer"));
                }
                if validator.is_none() {
                    validator = tag;
                }
                let expected = if ranged {
                    Some(end - start + 1 - copied)
                } else {
                    artifact.size.or(response.content_length())
                };
                if expected
                    .zip(response.content_length())
                    .is_some_and(|(a, b)| a != b)
                {
                    return Err(Failure::range("Inconsistent Content-Length"));
                }
                let mut file = fs::OpenOptions::new().write(true).open(path).await?;
                if !ranged {
                    file.set_len(0).await?;
                }
                file.seek(SeekFrom::Start(start + copied)).await?;
                let mut writer = BufWriter::with_capacity(self.config.buffer, file);
                let mut received = 0u64;
                let body = async {
                    loop {
                        // A pause is acknowledged only after this chunk's write and
                        // byte accounting complete. Other Tokio tasks keep running.
                        let _admission = admit_setup(gate.as_deref(), cancel).await?;
                        let Some(chunk) = response.chunk().await? else { break; };
                        if cancel.load(Relaxed) {
                            return Err(Failure::permanent(CANCELLED));
                        }
                        if expected.is_some_and(|n| received + chunk.len() as u64 > n) {
                            return Err(Failure::range("Response exceeds expected length"));
                        }
                        writer.write_all(&chunk).await?;
                        let len = chunk.len() as u64;
                        received += len;
                        if let Some(cb) = on_bytes {
                            cb(len);
                        }
                    }
                    if expected.is_some_and(|n| received != n) {
                        return Err(Failure::transient("Truncated response"));
                    }
                    Ok(())
                }
                .await;
                writer.flush().await?;
                copied += received;
                body
            }
            .await;
            match result {
                Ok(()) => return Ok(()),
                Err(e) if e.retry && attempt < self.config.retries && !cancel.load(Relaxed) => {
                    self.pause(attempt, e.after).await;
                }
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }

    async fn transfer(
        &self,
        artifact: &Artifact,
        path: &Path,
        cancel: &AtomicBool,
        on_bytes: Option<&ProgressFn>,
    ) -> Result<(), Failure> {
        let gate = SETUP_GATE.try_with(Arc::clone).ok();
        if let Some(size) = artifact.size.filter(|&size| {
            size >= self.config.threshold
                && size > self.config.minimum_segment
                && self.config.segments > 1
        }) {
            let mut attempt = 0;
            let probe = loop {
                if cancel.load(Relaxed) {
                    return Err(Failure::permanent(CANCELLED));
                }
                let admission = admit_setup(gate.as_deref(), cancel).await?;
                let response = self
                    .request(&artifact.url, artifact.allow_redirects, Some((0, 0)), None)
                    .await;
                drop(admission);
                match response {
                    Err(e) if e.retry && attempt < self.config.retries => {
                        self.pause(attempt, e.after).await;
                        attempt += 1;
                    }
                    result => break result,
                }
            };
            if let Ok(mut probe) = probe {
                let expected = format!("bytes 0-0/{size}");
                if probe.response.status() == StatusCode::PARTIAL_CONTENT
                    && probe
                        .response
                        .headers()
                        .get(header::CONTENT_RANGE)
                        .and_then(|v| v.to_str().ok())
                        == Some(expected.as_str())
                {
                    let validator = strong_etag(&probe.response);
                    let admission = admit_setup(gate.as_deref(), cancel).await?;
                    let valid = probe
                        .response
                        .chunk()
                        .await
                        .is_ok_and(|c| c.is_some_and(|c| c.len() == 1))
                        && probe.response.chunk().await.is_ok_and(|c| c.is_none());
                    drop(probe);
                    drop(admission);
                    if valid {
                        fs::OpenOptions::new()
                            .write(true)
                            .open(path)
                            .await?
                            .set_len(size)
                            .await?;
                        // More chunks than connections let fast streams steal remaining work from
                        // slow ones without another probe round-trip.
                        let chunk = self
                            .config
                            .minimum_segment
                            .max(size.div_ceil((self.config.segments * 4) as u64));
                        let result = stream::iter((0..size.div_ceil(chunk)).map(|i| {
                            self.piece(
                                artifact,
                                path,
                                Some((i * chunk, ((i + 1) * chunk).min(size) - 1, size)),
                                validator.as_deref(),
                                cancel,
                                on_bytes,
                            )
                        }))
                        .buffer_unordered(self.config.segments)
                        .collect::<Vec<_>>()
                        .await
                        .into_iter()
                        .collect::<Result<Vec<_>, _>>();
                        match result {
                            Ok(_) => return Ok(()),
                            Err(e) if e.range => {}
                            Err(e) => return Err(e),
                        }
                    }
                }
            } else if let Err(e) = probe
                && !e.range
            {
                return Err(e);
            }
        }
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .await?
            .set_len(0)
            .await?;
        match self
            .piece(artifact, path, None, None, cancel, on_bytes)
            .await
        {
            Err(e) if e.range => {
                fs::OpenOptions::new()
                    .write(true)
                    .open(path)
                    .await?
                    .set_len(0)
                    .await?;
                self.piece(artifact, path, None, None, cancel, on_bytes)
                    .await
            }
            result => result,
        }
    }

    pub(crate) async fn download_one(
        &self,
        artifact: &Artifact,
        cancel: &AtomicBool,
        on_bytes: Option<&ProgressFn>,
    ) -> Result<bool, String> {
        let start = Instant::now();
        let gate = SETUP_GATE.try_with(Arc::clone).ok();
        let mut fetched = false;
        // Retries and the single-stream fallback fetch bytes again: never report more than `size`.
        let capped = on_bytes.zip(artifact.size).map(|(cb, size)| cap_progress(cb, size));
        let on_bytes = capped.as_ref().or(on_bytes);
        let operation = async {
            if !artifact.checksum.valid_format() {
                return Err(Failure::permanent("Invalid expected checksum"));
            }
            let lock = {
                let mut paths = self.paths.lock().unwrap();
                match paths.get(&artifact.path).and_then(Weak::upgrade) {
                    Some(lock) => lock,
                    None => {
                        let lock = Arc::new(Semaphore::new(1));
                        paths.insert(artifact.path.clone(), Arc::downgrade(&lock));
                        lock
                    }
                }
            };
            let _unique = lock.acquire().await.unwrap();
            let parent = artifact
                .path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            self.sweep(parent).await;
            if valid_file(artifact, &artifact.path, self.config.buffer).await? {
                return Ok(());
            }
            fs::create_dir_all(parent).await?;
            let mut nonce = [0; 8];
            getrandom::fill(&mut nonce).map_err(Failure::permanent)?;
            let temporary = parent.join(format!(
                ".meridian-dl-{}-{:x}.part",
                std::process::id(),
                u64::from_ne_bytes(nonce)
            ));
            fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&temporary)
                .await?;
            let scratch = Scratch(temporary);
            let result = async {
                self.transfer(artifact, &scratch.0, cancel, on_bytes)
                    .await?;
                if !valid_file(artifact, &scratch.0, self.config.buffer).await? {
                    return Err(Failure::permanent(
                        "Downloaded size or checksum did not match.",
                    ));
                }
                if cancel.load(Relaxed) {
                    return Err(Failure::permanent(CANCELLED));
                }
                let _admission = admit_setup(gate.as_deref(), cancel).await?;
                if cancel.load(Relaxed) {
                    return Err(Failure::permanent(CANCELLED));
                }
                fs::rename(&scratch.0, &artifact.path).await?;
                fetched = true;
                Ok(())
            }
            .await;
            let _ = fs::remove_file(&scratch.0).await;
            result
        };
        let result = tokio::select! {
            biased;
            _ = wait_cancel(cancel) => Err(Failure::permanent(CANCELLED)),
            result = operation => result,
        };
        {
            let mut paths = self.paths.lock().unwrap();
            if paths
                .get(&artifact.path)
                .is_some_and(|p| p.strong_count() == 0)
            {
                paths.remove(&artifact.path);
            }
        }
        match result {
            Ok(()) => Ok(fetched),
            Err(e) if e.message == CANCELLED => Err(e.message),
            Err(e) => Err(format!(
                "{}: {} (after {:.2}s)",
                artifact.url,
                e.message,
                start.elapsed().as_secs_f64()
            )),
        }
    }

    pub(crate) async fn batch(
        &self,
        artifacts: &[Artifact],
        concurrency: usize,
        cancel: &AtomicBool,
        fail_fast: bool,
        on_bytes: Option<ProgressFn>,
        on_done: Option<Arc<dyn Fn(usize, usize) + Send + Sync>>,
    ) -> Result<usize, String> {
        if artifacts.is_empty() {
            return Ok(0);
        }
        let total = artifacts.len();
        let workers = concurrency.clamp(1, self.config.files);
        let mut completed = 0usize;
        let mut fetched = 0usize;
        let mut errors = 0usize;
        let mut first = None;
        let stream = stream::iter(artifacts.iter().map(|artifact| {
            let on_bytes = on_bytes.clone();
            async move { self.download_one(artifact, cancel, on_bytes.as_ref()).await }
        }))
        .buffer_unordered(workers);
        tokio::pin!(stream);
        while let Some(result) = stream.next().await {
            match result {
                Ok(did_fetch) => {
                    completed += 1;
                    if did_fetch {
                        fetched += 1;
                    }
                    if let Some(cb) = &on_done {
                        cb(completed, total);
                    }
                }
                Err(e) if e == CANCELLED => return Err(e),
                Err(e) => {
                    if fail_fast {
                        return Err(e);
                    }
                    errors += 1;
                    first.get_or_insert(e);
                }
            }
        }
        match first {
            Some(e) => Err(format!("{errors} of {total} files failed, the first: {e}")),
            None => Ok(fetched),
        }
    }

    pub(crate) async fn batch_paced(
        &self,
        artifacts: &[Artifact],
        pacer: Arc<Pacer>,
        cancel: &AtomicBool,
        abort: &AtomicBool,
        on_bytes: Option<ProgressFn>,
    ) -> Result<(), String> {
        if artifacts.is_empty() {
            return Ok(());
        }
        let combined = Arc::new(AtomicBool::new(false));
        let poll = Arc::clone(&combined);
        let total = artifacts.len();
        let max_workers = total.clamp(1, self.config.per_host.max(32));
        let mut errors = 0usize;
        let mut first = None;
        let work = async {
            let stream = stream::iter(artifacts.iter().map(|artifact| {
                let pacer = pacer.clone();
                let on_bytes = on_bytes.clone();
                let poll = Arc::clone(&poll);
                async move {
                    let _permit = pacer.sem.clone().acquire_owned().await.unwrap();
                    self.download_one(artifact, &poll, on_bytes.as_ref()).await
                }
            }))
            .buffer_unordered(max_workers);
            tokio::pin!(stream);
            while let Some(result) = stream.next().await {
                match result {
                    Ok(_) => {}
                    // Offline, thousands of files would each run through their retries first.
                    Err(e) if e == CANCELLED || e.contains(OFFLINE) => return Err(e),
                    Err(e) => {
                        errors += 1;
                        first.get_or_insert(e);
                    }
                }
            }
            match first {
                Some(e) => Err(format!("{errors} of {total} files failed, the first: {e}")),
                None => Ok(()),
            }
        };
        let watch = async {
            loop {
                if cancel.load(Relaxed) || abort.load(Relaxed) {
                    combined.store(true, Relaxed);
                    return;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        };
        tokio::select! {
            res = work => res,
            _ = watch => {
                // Give in-flight download_one futures a tick to observe `combined`.
                tokio::time::sleep(Duration::from_millis(30)).await;
                Err(CANCELLED.into())
            }
        }
    }

    pub(crate) async fn metadata(
        &self,
        url: &str,
        max_bytes: u64,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        let operation = async {
            for attempt in 0..=self.config.retries {
                if cancel.load(Relaxed) {
                    return Err(Failure::permanent(CANCELLED));
                }
                let result = async {
                    let mut connection = self.request(url, true, None, None).await?;
                    if connection.response.status() != StatusCode::OK {
                        return Err(Failure::permanent("Unexpected partial metadata response"));
                    }
                    let mut body = Vec::new();
                    while let Some(chunk) = connection.response.chunk().await? {
                        if cancel.load(Relaxed) {
                            return Err(Failure::permanent(CANCELLED));
                        }
                        if body.len() as u64 + chunk.len() as u64 > max_bytes {
                            return Err(Failure::permanent("Download exceeds the size limit."));
                        }
                        body.extend_from_slice(&chunk);
                    }
                    Ok(body)
                }
                .await;
                match result {
                    Ok(body) => return Ok(body),
                    Err(e) if e.retry && attempt < self.config.retries => {
                        self.pause(attempt, e.after).await;
                    }
                    Err(e) => return Err(e),
                }
            }
            unreachable!()
        };
        tokio::select! {
            biased;
            _ = wait_cancel(cancel) => Err(CANCELLED.into()),
            result = operation => result.map_err(|e| e.message),
        }
    }

    async fn sweep(&self, parent: &Path) {
        let once = self
            .sweeps
            .lock()
            .unwrap()
            .entry(parent.to_owned())
            .or_default()
            .clone();
        once.get_or_init(|| async {
            let parent = parent.to_owned();
            let _ = tokio::task::spawn_blocking(move || sweep_partials(&parent)).await;
        })
        .await;
    }
}

pub(crate) fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("launcher-http")
            .enable_all()
            .build()
            .expect("launcher download runtime")
    })
}

pub(crate) fn run<F: std::future::Future>(future: F) -> F::Output {
    runtime().block_on(future)
}

pub(crate) fn shared() -> Result<&'static Downloader, String> {
    static SHARED: OnceLock<Result<Downloader, String>> = OnceLock::new();
    SHARED
        .get_or_init(|| Downloader::new(Config::default()))
        .as_ref()
        .map_err(Clone::clone)
}

pub(crate) async fn valid_file(
    artifact: &Artifact,
    path: &Path,
    buffer: usize,
) -> Result<bool, std::io::Error> {
    let mut file = match fs::File::open(path).await {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let size = file.metadata().await?.len();
    if artifact.size.is_some_and(|expected| size != expected) {
        return Ok(false);
    }
    let mut buf = vec![0; buffer];
    let actual = match &artifact.checksum {
        Checksum::Sha1(_) => {
            let mut hash = sha1::Sha1::new();
            loop {
                let n = file.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                hash.update(&buf[..n]);
            }
            format!("{:x}", hash.finalize())
        }
        Checksum::Sha256(_) => {
            let mut hash = sha2::Sha256::new();
            loop {
                let n = file.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                hash.update(&buf[..n]);
            }
            format!("{:x}", hash.finalize())
        }
    };
    Ok(artifact.checksum.matches(&actual))
}

fn validate_url(url: &Url) -> Result<(), Failure> {
    if url.scheme() == "https" {
        return Ok(());
    }
    #[cfg(test)]
    if url.scheme() == "http" && matches!(url.host_str(), Some("127.0.0.1" | "localhost")) {
        return Ok(());
    }
    Err(Failure::permanent("Setup requires HTTPS downloads."))
}

fn redirect_target(url: &Url, location: &str) -> Result<Url, Failure> {
    let target = url.join(location).map_err(Failure::permanent)?;
    validate_url(&target)?;
    Ok(target)
}

fn cap_progress(report: &ProgressFn, size: u64) -> ProgressFn {
    let (report, sent) = (Arc::clone(report), AtomicU64::new(0));
    Arc::new(move |n| {
        let before = sent.fetch_add(n, Relaxed);
        let room = n.min(size.saturating_sub(before));
        if room > 0 {
            report(room);
        }
    })
}

fn retry_after(value: &str) -> Duration {
    value
        .trim()
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
        .unwrap_or_default()
        .min(MAX_RETRY_AFTER)
}

fn strong_etag(response: &Response) -> Option<String> {
    response
        .headers()
        .get(header::ETAG)
        .and_then(|s| s.to_str().ok())
        .filter(|s| s.starts_with('"') && s.ends_with('"'))
        .map(str::to_owned)
}

async fn wait_cancel(cancel: &AtomicBool) {
    loop {
        if cancel.load(Relaxed) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

fn sweep_partials(parent: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    let me = std::process::id();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((pid, nonce)) = name
            .to_str()
            .and_then(|s| s.strip_prefix(".meridian-dl-"))
            .and_then(|s| s.strip_suffix(".part"))
            .and_then(|s| s.split_once('-'))
        else {
            continue;
        };
        let Ok(pid) = pid.parse::<u32>() else {
            continue;
        };
        if pid == 0
            || pid == me
            || nonce.is_empty()
            || nonce.len() > 16
            || !nonce.bytes().all(|b| b.is_ascii_hexdigit())
        {
            continue;
        }
        if entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let path = self.0.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ = fs::remove_file(path).await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncBufReadExt;
    use tokio::net::TcpListener;

    fn temp_dir(tag: &str) -> PathBuf {
        let mut nonce = [0; 8];
        getrandom::fill(&mut nonce).unwrap();
        let dir = std::env::temp_dir().join(format!("meridian-dl-{tag}-{:016x}", u64::from_ne_bytes(nonce)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn a_failed_connection_reads_as_no_internet() {
        let closed = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
        let error = Client::new().get(format!("http://{closed}/")).send().await.unwrap_err();
        let failure = Failure::from(error);
        assert!(failure.retry);
        assert_eq!(failure.message, OFFLINE);
        assert_eq!(plain(format!("Mojang's 26.3 version file {OFFLINE}")), OFFLINE);
        assert_eq!(plain("The disk is full.".into()), "The disk is full.");
    }

    async fn serve_payload(payload: Vec<u8>, support_range: bool) -> (String, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let data = payload.clone();
                tokio::spawn(async move {
                    let (read_half, mut write_half) = socket.split();
                    let mut reader = tokio::io::BufReader::new(read_half);
                    let mut range_hdr = None;
                    let mut line = String::new();
                    loop {
                        line.clear();
                        if reader.read_line(&mut line).await.unwrap_or(0) == 0 {
                            return;
                        }
                        let trimmed = line.trim_end_matches(['\r', '\n']);
                        if trimmed.is_empty() {
                            break;
                        }
                        if let Some(rest) = trimmed
                            .strip_prefix("Range:")
                            .or_else(|| trimmed.strip_prefix("range:"))
                        {
                            range_hdr = Some(rest.trim().to_owned());
                        }
                    }
                    if support_range
                        && let Some(spec) = range_hdr.and_then(|s| s.strip_prefix("bytes=").map(str::to_owned))
                        && let Some((a, b)) = spec.split_once('-')
                    {
                        let start: usize = a.parse().unwrap();
                        let end: usize = b.parse().unwrap();
                        let slice = &data[start..=end];
                        let header = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {start}-{end}/{}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
                            slice.len(),
                            data.len()
                        );
                        let _ = write_half.write_all(header.as_bytes()).await;
                        let _ = write_half.write_all(slice).await;
                    } else {
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
                            data.len()
                        );
                        let _ = write_half.write_all(header.as_bytes()).await;
                        let _ = write_half.write_all(&data).await;
                    }
                });
            }
        });
        (format!("http://{addr}/blob.bin"), task)
    }

    #[test]
    fn segmented_range_download_reassembles_and_verifies() {
        let dir = temp_dir("range");
        let payload: Vec<u8> = (0..(2 * 1024 * 1024 + 137)).map(|i| (i % 251) as u8).collect();
        let sha256 = format!("{:x}", sha2::Sha256::digest(&payload));
        let dest = dir.join("out.bin");
        let config = Config {
            threshold: 512 * 1024,
            minimum_segment: 256 * 1024,
            segments: 4,
            ..Config::default()
        };
        let dl = Downloader::new(config).unwrap();
        let fetched = run(async {
            let (url, server) = serve_payload(payload.clone(), true).await;
            let artifact = Artifact {
                url,
                path: dest.clone(),
                checksum: Checksum::Sha256(sha256),
                size: Some(payload.len() as u64),
                allow_redirects: false,
            };
            let res = dl.download_one(&artifact, &AtomicBool::new(false), None).await;
            server.abort();
            res
        })
        .unwrap();
        assert!(fetched);
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scoped_pause_stops_progress_then_resumes_verified_loopback_transfer() {
        use crate::download_gate::State;
        let dir = temp_dir("scoped-pause");
        let payload: Vec<_> = (0..(2 * 1024 * 1024 + 137)).map(|i| (i % 251) as u8).collect();
        let dest = dir.join("out.bin");
        let sha256 = format!("{:x}", sha2::Sha256::digest(&payload));
        let dl = Downloader::new(Config { threshold: u64::MAX, ..Config::default() }).unwrap();
        run(async {
            let (url, server) = serve_payload(payload.clone(), false).await;
            let artifact = Artifact {
                url, path: dest.clone(), checksum: Checksum::Sha256(sha256),
                size: Some(payload.len() as u64), allow_redirects: false,
            };
            let gate = Arc::new(DownloadGate::default());
            let count = Arc::new(AtomicU64::new(0));
            let report_gate = Arc::clone(&gate);
            let report_count = Arc::clone(&count);
            let report: ProgressFn = Arc::new(move |n| {
                if report_count.fetch_add(n, Relaxed) == 0 {
                    assert!(report_gate.pause());
                }
            });
            let cancel = AtomicBool::new(false);
            let transfer = gated_setup(Some(Arc::clone(&gate)), dl.download_one(&artifact, &cancel, Some(&report)));
            let control = async {
                while gate.state() != State::Paused {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let before = count.load(Relaxed);
                assert!(before > 0 && before < payload.len() as u64);
                tokio::time::sleep(Duration::from_millis(80)).await;
                assert_eq!(count.load(Relaxed), before);
                assert!(!dest.exists());
                assert!(gate.resume());
            };
            let (result, ()) = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(transfer, control)
            }).await.expect("gated transfer hung");
            assert!(result.unwrap());
            assert_eq!(count.load(Relaxed), payload.len() as u64);
            server.abort();
        });
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn falls_back_to_single_stream_when_range_ignored() {
        let dir = temp_dir("fallback");
        let payload: Vec<u8> = (0..300_000u32).map(|i| (i % 199) as u8).collect();
        let sha1 = format!("{:x}", sha1::Sha1::digest(&payload));
        let dest = dir.join("out.bin");
        let config = Config {
            threshold: 64 * 1024,
            minimum_segment: 32 * 1024,
            segments: 4,
            ..Config::default()
        };
        let dl = Downloader::new(config).unwrap();
        let fetched = run(async {
            let (url, server) = serve_payload(payload.clone(), false).await;
            let artifact = Artifact {
                url,
                path: dest.clone(),
                checksum: Checksum::Sha1(sha1),
                size: Some(payload.len() as u64),
                allow_redirects: false,
            };
            let res = dl.download_one(&artifact, &AtomicBool::new(false), None).await;
            server.abort();
            res
        })
        .unwrap();
        assert!(fetched);
        assert_eq!(std::fs::read(&dest).unwrap(), payload);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn checksum_mismatch_rejects_and_leaves_no_file() {
        let dir = temp_dir("bad-hash");
        let payload = vec![7u8; 4096];
        let dest = dir.join("out.bin");
        let dl = Downloader::new(Config::default()).unwrap();
        let err = run(async {
            let (url, server) = serve_payload(payload, false).await;
            let artifact = Artifact {
                url,
                path: dest.clone(),
                checksum: Checksum::Sha256("0".repeat(64)),
                size: Some(4096),
                allow_redirects: false,
            };
            let res = dl.download_one(&artifact, &AtomicBool::new(false), None).await;
            server.abort();
            res
        })
        .unwrap_err();
        assert!(err.contains("checksum"), "{err}");
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn progress_never_passes_the_files_size_when_bytes_are_fetched_again() {
        let total = Arc::new(AtomicU64::new(0));
        let counted = Arc::clone(&total);
        let report: ProgressFn = Arc::new(move |n| {
            counted.fetch_add(n, Relaxed);
        });
        let capped = cap_progress(&report, 100);
        capped(60);
        capped(60); // a restart fetching the same bytes again
        capped(60);
        assert_eq!(total.load(Relaxed), 100);
    }

    #[tokio::test]
    async fn without_internet_the_first_failed_file_ends_the_batch() {
        let dir = temp_dir("offline");
        let closed = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap();
        let files: Vec<_> = (0..40).map(|i| Artifact {
            url: format!("http://{closed}/{i}"),
            path: dir.join(i.to_string()),
            checksum: Checksum::Sha256("0".repeat(64)),
            size: Some(1),
            allow_redirects: false,
        }).collect();
        let dl = Downloader::new(Config { retries: 0, ..Config::default() }).unwrap();
        let no = AtomicBool::new(false);
        let error = dl.batch_paced(&files, Arc::new(Pacer::new(1, 1)), &no, &no, None).await.unwrap_err();
        assert!(!error.contains("files failed"), "{error}");
        assert_eq!(plain(error), OFFLINE);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pacer_ramp_is_idempotent() {
        let pacer = Pacer::new(2, 6);
        assert_eq!(pacer.sem.available_permits(), 2);
        pacer.ramp();
        assert_eq!(pacer.sem.available_permits(), 6);
        pacer.ramp();
        assert_eq!(pacer.sem.available_permits(), 6);
    }
}
