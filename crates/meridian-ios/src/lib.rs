//! Scratch (test7, STEP12-ZERO): can this phone run OpenJDK Zero (no JIT) inside the app and run Mojang's data generator?
//!
//! `start` runs one probe on a background thread and writes every step to `Documents/java-probe.log`
//! (the Files app shows it). It never blocks or crashes the game on a failure it can see: a failed
//! step is logged and the probe stops. A JVM that crashes the process can't be caught, so a marker
//! file stops the next launch from trying again.
//!
//! The VM is OpenJDK Mobile's Zero (a C++ interpreter, so no JIT and no executable memory), built by the
//! `ci/ios-zero` workflow and linked into the app (libjvm.a and the JDK's natives, see build.rs). Its
//! runtime image sits in the app bundle at `lib/` (and `.`): the VM takes java.home from the executable's folder.
#![cfg(target_os = "ios")]

use jni_sys::{JNIEnv, JavaVM, JavaVMInitArgs, JavaVMOption, jclass, jint, jstring, jvalue};
use std::ffi::{CStr, CString, c_void};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Pins from the same research-lock.json the launcher reads: the version, its version JSON's sha1
/// and its server jar's sha1.
const LOCK: &str = include_str!("../../../research-lock.json");
const MAX_JSON: u64 = 16 * 1024 * 1024;

static LOG: Mutex<Option<File>> = Mutex::new(None);
/// Set once this probe's thread is attached to the JVM it created.
static VM_UP: AtomicBool = AtomicBool::new(false);
/// When the data generator started and where its blocks report goes, for `at_exit`.
static DATAGEN: Mutex<Option<(Instant, PathBuf)>> = Mutex::new(None);

macro_rules! say {
    ($($arg:tt)*) => { log(&format!($($arg)*)) };
}

/// One line with a UTC timestamp, written whole and kept by the OS even if the process dies next.
fn log(line: &str) {
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ");
    if let Ok(mut guard) = LOG.lock() {
        if let Some(file) = guard.as_mut() {
            let _ = file.write_all(format!("{now} {line}\n").as_bytes());
            let _ = file.flush();
        }
    }
}

/// Starts the probe. `documents` is the app's Documents folder.
pub fn start(documents: PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("java-probe".into())
        // The JVM's main thread is this one: give it room.
        .stack_size(16 << 20)
        .spawn(move || {
            let file = OpenOptions::new()
                .append(true)
                .create(true)
                .open(documents.join("java-probe.log"));
            let Ok(file) = file else { return };
            *LOG.lock().unwrap() = Some(file);
            if let Err(panic) = std::panic::catch_unwind(|| run(&documents)) {
                say!("probe panicked: {panic:?}");
            }
            // A thread must detach from the JVM before it ends, so it stays.
            while VM_UP.load(Ordering::Relaxed) {
                std::thread::park();
            }
        });
    drop(spawned);
}

fn run(documents: &Path) {
    let begun = Instant::now();
    say!("---- probe test7 (OpenJDK Zero in-process, no JIT) start (pid {}) ----", std::process::id());
    let ios = sysctl_string(c"kern.osproductversion");
    // SAFETY: plain libSystem calls with no arguments.
    let (parent, available) = unsafe { (libc::getppid(), os_proc_available_memory()) };
    say!(
        "device {} iOS {ios}, RAM {} MB, memory left before the limit {} MB, parent pid {parent}",
        sysctl_string(c"hw.machine"),
        sysctl_u64(c"hw.memsize") >> 20,
        available >> 20,
    );

    // Step 1: Zero needs no JIT, so nothing to wait for.
    // Step 2: Mojang's server jar (downloaded here, on the phone).
    let work = documents.join("java-probe");
    let jar = match server_jar(&work) {
        Ok(jar) => jar,
        Err(error) => return say!("server jar failed: {error}"),
    };

    // Step 3: the JVM.
    let attempt = work.join("attempt-test7");
    if attempt.exists() {
        return say!(
            "an earlier run started a JVM and never finished (it crashed or the app quit); \
             not trying again. Delete java-probe/attempt-test7 in Files to retry"
        );
    }
    let _ = fs::write(&attempt, b"");
    // Does the executable export what the VM looks up with dlsym? (the natives of the JDK libraries)
    for name in [
        c"JNI_CreateJavaVM",
        c"JNI_OnLoad_java",
        c"JNI_OnLoad_nio",
        c"JNI_OnLoad_zip",
        c"Java_java_lang_Object_getClass",
        c"JIMAGE_Open",
    ] {
        // SAFETY: dlsym of our own process.
        let found = unsafe { !libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()).is_null() };
        say!("dlsym {}: {}", name.to_string_lossy(), if found { "found" } else { "MISSING" });
    }
    // The VM looks for its module image under the executable's folder: lib/lib/modules (java.home = <app>/lib).
    let app = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)).unwrap_or_default();
    for rel in ["lib/lib/modules", "lib/modules"] {
        say!("{}: {}", app.join(rel).display(), if app.join(rel).is_file() { "present" } else { "MISSING" });
    }
    // Can the process map one contiguous block as big as the heap?
    say!("1 GiB of contiguous address space: {}", can_map(1 << 30));
    redirect_stdio(&documents.join("java-probe.log"));
    // A System.exit in Java ends the process; this says so in the log.
    // SAFETY: atexit takes a plain function.
    unsafe { libc::atexit(at_exit) };
    let tmp = std::env::temp_dir();
    let options: Vec<String> = vec![
        // The heap (the game runs too) and the smallest collector. No JIT flags: Zero has none.
        "-Xmx1G".into(),
        "-XX:+UseSerialGC".into(),
        // The class space is reserved address space, 1 GiB by default; a refused reservation ends the app.
        "-XX:CompressedClassSpaceSize=256m".into(),
        // No CDS archive in a static build, no perf-data file, no signal handlers for Ctrl-C and the like.
        "-Xshare:off".into(),
        "-XX:-UsePerfData".into(),
        "-Xrs".into(),
        format!("-Djava.io.tmpdir={}", tmp.display()),
        format!("-Duser.home={}", documents.display()),
        "-Djava.awt.headless=true".into(),
        format!("-Djava.class.path={}", jar.display()),
        "-DbundlerMainClass=net.minecraft.data.Main".into(),
        format!("-DbundlerRepoDir={}", work.display()),
    ];
    say!("JVM options: {}", options.join(" "));
    say!("memory left before the JVM: {} MB", left_mb());
    let started = Instant::now();
    let created = match create_vm(&options, false) {
        // -6: an option this JVM build doesn't know. Try again without refusing them.
        Err(error) if error.contains("-6") => {
            say!("{error}; trying again with unknown options ignored");
            create_vm(&options, true)
        }
        other => other,
    };
    let env = match created {
        Ok(env) => env,
        Err(error) => {
            let _ = fs::remove_file(&attempt);
            return say!("JVM failed: {error}");
        }
    };
    VM_UP.store(true, Ordering::Relaxed);
    say!(
        "JVM created in {:.2} s, memory left {} MB",
        started.elapsed().as_secs_f64(),
        left_mb()
    );
    for key in [
        "java.version",
        "java.vm.name",
        "java.vm.version",
        "java.vm.info",
        "java.home",
        "sun.boot.library.path",
    ] {
        // SAFETY: `env` is this thread's live JNI environment.
        say!("{key} = {:?}", unsafe { property(env, key) });
    }

    // Step 4: the data generator, as horizon-prepare runs it, through the bundler in the server jar.
    let out = work.join("out");
    let _ = fs::remove_dir_all(&out);
    say!(
        "running net.minecraft.bundler.Main --reports --output {} (it may call System.exit and end the app)",
        out.display()
    );
    let started = Instant::now();
    let blocks = out.join("reports/blocks.json");
    *DATAGEN.lock().unwrap() = Some((started, blocks.clone()));
    // SAFETY: `env` is this thread's live JNI environment.
    let result = unsafe {
        call_main(
            env,
            c"net/minecraft/bundler/Main",
            &["--reports", "--output", &out.to_string_lossy()],
        )
    };
    say!(
        "bundler main returned in {:.1} s: {result:?}",
        started.elapsed().as_secs_f64()
    );
    // The bundler runs the data generator on its own non-daemon thread, "ServerMain", and returns;
    // `java -jar` waits for such threads when it exits, so this does too.
    if result.is_ok() {
        // SAFETY: `env` is this thread's live JNI environment.
        match unsafe { join_thread(env, "ServerMain") } {
            Ok(true) => say!("the data generator thread ended"),
            Ok(false) => {
                say!("no ServerMain thread: the data generator ran inside main or is done")
            }
            Err(error) => say!("waiting for the data generator failed: {error}"),
        }
    }
    say!(
        "data generator took {:.1} s, memory left {} MB, {}",
        started.elapsed().as_secs_f64(),
        left_mb(),
        blocks_status(&blocks)
    );

    // Step 5. No DestroyJavaVM: a process gets one JVM and the datagen's threads may still run.
    let _ = fs::remove_file(&attempt);
    say!("probe done in {:.1} s", begun.elapsed().as_secs_f64());
}

/// Runs when the process exits: Java's System.exit (the data generator may end with one), or the app closing.
extern "C" fn at_exit() {
    let datagen = DATAGEN.try_lock().ok().and_then(|guard| guard.clone());
    match datagen {
        Some((since, blocks)) => say!(
            "process exit {:.1} s after the data generator started, {}",
            since.elapsed().as_secs_f64(),
            blocks_status(&blocks)
        ),
        None => say!("process exit"),
    }
}

fn blocks_status(blocks: &Path) -> String {
    match fs::metadata(blocks) {
        Ok(meta) => format!("reports/blocks.json is {} bytes", meta.len()),
        Err(error) => format!("reports/blocks.json: {error}"),
    }
}

/// Megabytes this app may still allocate before iOS ends it.
fn left_mb() -> usize {
    // SAFETY: a plain libSystem call with no arguments.
    unsafe { os_proc_available_memory() >> 20 }
}

// ---- Mojang's server jar ----

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(60))
        .build()
}

fn sha1_file(path: &Path) -> Option<String> {
    use sha1::{Digest, Sha1};
    let mut file = File::open(path).ok()?;
    let mut hash = Sha1::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        match file.read(&mut buffer).ok()? {
            0 => return Some(hex(&hash.finalize())),
            n => hash.update(&buffer[..n]),
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `dir/server.jar`, downloaded from Mojang unless it is there with the pinned sha1.
fn server_jar(dir: &Path) -> Result<PathBuf, String> {
    let lock: serde_json::Value = serde_json::from_str(LOCK).map_err(|e| e.to_string())?;
    let pin = |key: &str| lock["minecraft"][key].as_str().map(String::from);
    let (version, manifest, server) = (pin("version"), pin("manifest_sha1"), pin("server_sha1"));
    let (Some(version), Some(manifest), Some(server)) = (version, manifest, server) else {
        return Err("research-lock.json has no version or pins".into());
    };
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let jar = dir.join("server.jar");
    if sha1_file(&jar).as_deref() == Some(&server) {
        say!("server.jar {version} is already here ({server})");
        return Ok(jar);
    }
    let agent = agent();
    let started = Instant::now();
    let url = format!("https://piston-meta.mojang.com/v1/packages/{manifest}/{version}.json");
    let mut body = Vec::new();
    agent
        .get(&url)
        .call()
        .map_err(|e| format!("{url}: {e}"))?
        .into_reader()
        .take(MAX_JSON)
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    {
        use sha1::{Digest, Sha1};
        let actual = hex(&Sha1::digest(&body));
        if actual != manifest {
            return Err(format!(
                "the {version} version file has sha1 {actual}, not the pinned {manifest}"
            ));
        }
    }
    let listed: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let jar_url = listed["downloads"]["server"]["url"]
        .as_str()
        .ok_or("the version file lists no server jar")?;
    if listed["downloads"]["server"]["sha1"].as_str() != Some(&server) {
        return Err("the version file's server jar is not the pinned one".into());
    }
    say!("downloading {jar_url}");
    let part = dir.join("server.jar.part");
    let mut file = File::create(&part).map_err(|e| e.to_string())?;
    let bytes = std::io::copy(
        &mut agent
            .get(jar_url)
            .call()
            .map_err(|e| format!("{jar_url}: {e}"))?
            .into_reader(),
        &mut file,
    )
    .map_err(|e| e.to_string())?;
    drop(file);
    let actual = sha1_file(&part);
    if actual.as_deref() != Some(&server) {
        return Err(format!(
            "the server jar has sha1 {actual:?}, not the pinned {server}"
        ));
    }
    fs::rename(&part, &jar).map_err(|e| e.to_string())?;
    say!(
        "server.jar downloaded and verified: {bytes} bytes in {:.1} s",
        started.elapsed().as_secs_f64()
    );
    Ok(jar)
}

// ---- the JVM ----

unsafe extern "C" {
    // From libjvm.a, linked into this executable (build.rs).
    fn JNI_CreateJavaVM(vm: *mut *mut JavaVM, env: *mut *mut c_void, args: *mut c_void) -> jint;
}

/// Creates the VM on this thread; the returned environment is this thread's.
fn create_vm(options: &[String], ignore_unknown: bool) -> Result<*mut JNIEnv, String> {
    // SAFETY: JNI_CreateJavaVM has the signature above, and the option strings outlive the call.
    unsafe {
        let strings: Vec<CString> = options
            .iter()
            .map(|o| CString::new(o.as_str()).map_err(|e| e.to_string()))
            .collect::<Result<_, _>>()?;
        let mut raw: Vec<JavaVMOption> = strings
            .iter()
            .map(|s| JavaVMOption {
                optionString: s.as_ptr().cast_mut(),
                extraInfo: std::ptr::null_mut(),
            })
            .collect();
        let mut args = JavaVMInitArgs {
            version: jni_sys::JNI_VERSION_1_8,
            nOptions: raw.len() as jint,
            options: raw.as_mut_ptr(),
            ignoreUnrecognized: u8::from(ignore_unknown),
        };
        let (mut vm, mut env): (*mut JavaVM, *mut c_void) =
            (std::ptr::null_mut(), std::ptr::null_mut());
        match JNI_CreateJavaVM(&mut vm, &mut env, std::ptr::from_mut(&mut args).cast()) {
            0 => Ok(env.cast()),
            code => Err(format!("JNI_CreateJavaVM returned {code}")),
        }
    }
}

macro_rules! jni {
    ($env:expr, $function:ident $(, $arg:expr)*) => {{
        let env: *mut JNIEnv = $env;
        ((**env).$function.expect(stringify!($function)))(env $(, $arg)*)
    }};
}

/// Turns a pending Java exception into an `Err`, describing it into the log (stderr) first.
///
/// # Safety
/// `env` is the calling thread's live JNI environment.
unsafe fn check(env: *mut JNIEnv, what: &str) -> Result<(), String> {
    // SAFETY: the caller's contract.
    unsafe {
        if jni!(env, ExceptionCheck) != 0 {
            jni!(env, ExceptionDescribe);
            jni!(env, ExceptionClear);
            Err(format!("Java exception in {what}"))
        } else {
            Ok(())
        }
    }
}

/// The text of a Java string; `None` for null.
///
/// # Safety
/// `env` is the calling thread's live JNI environment and `value` a string or null.
unsafe fn text(env: *mut JNIEnv, value: jstring) -> Option<String> {
    if value.is_null() {
        return None;
    }
    // SAFETY: the caller's contract.
    unsafe {
        let chars = jni!(env, GetStringUTFChars, value, std::ptr::null_mut());
        let text = CStr::from_ptr(chars).to_string_lossy().into_owned();
        jni!(env, ReleaseStringUTFChars, value, chars);
        Some(text)
    }
}

/// `System.getProperty(key)`.
///
/// # Safety
/// `env` is the calling thread's live JNI environment.
unsafe fn property(env: *mut JNIEnv, key: &str) -> Option<String> {
    // SAFETY: the caller's contract.
    unsafe {
        let system = jni!(env, FindClass, c"java/lang/System".as_ptr());
        let method = jni!(
            env,
            GetStaticMethodID,
            system,
            c"getProperty".as_ptr(),
            c"(Ljava/lang/String;)Ljava/lang/String;".as_ptr()
        );
        let key = CString::new(key).ok()?;
        let arg = [jvalue {
            l: jni!(env, NewStringUTF, key.as_ptr()),
        }];
        let value: jstring = jni!(env, CallStaticObjectMethodA, system, method, arg.as_ptr());
        let found = text(env, value);
        if found.is_none() {
            jni!(env, ExceptionClear);
        }
        found
    }
}

/// `class.main(args)`; a Java exception is described into the log (stderr) and returned as `Err`.
///
/// # Safety
/// `env` is the calling thread's live JNI environment.
unsafe fn call_main(env: *mut JNIEnv, class: &CStr, args: &[&str]) -> Result<(), String> {
    // SAFETY: the caller's contract.
    unsafe {
        let main: jclass = jni!(env, FindClass, class.as_ptr());
        check(env, "FindClass")?;
        let method = jni!(
            env,
            GetStaticMethodID,
            main,
            c"main".as_ptr(),
            c"([Ljava/lang/String;)V".as_ptr()
        );
        check(env, "GetStaticMethodID")?;
        let string = jni!(env, FindClass, c"java/lang/String".as_ptr());
        let array = jni!(
            env,
            NewObjectArray,
            args.len() as jint,
            string,
            std::ptr::null_mut()
        );
        for (i, arg) in args.iter().enumerate() {
            let arg = CString::new(*arg).map_err(|e| e.to_string())?;
            let text = jni!(env, NewStringUTF, arg.as_ptr());
            jni!(env, SetObjectArrayElement, array, i as jint, text);
        }
        jni!(
            env,
            CallStaticVoidMethodA,
            main,
            method,
            [jvalue { l: array }].as_ptr()
        );
        check(env, "main")
    }
}

/// Waits until the Java thread named `name` ends. `false` when no live thread has that name (its
/// names are then logged).
///
/// # Safety
/// `env` is the calling thread's live JNI environment.
unsafe fn join_thread(env: *mut JNIEnv, name: &str) -> Result<bool, String> {
    // SAFETY: the caller's contract; every method is looked up with its own signature.
    unsafe {
        let none: [jvalue; 0] = [];
        let thread = jni!(env, FindClass, c"java/lang/Thread".as_ptr());
        let all = jni!(
            env,
            GetStaticMethodID,
            thread,
            c"getAllStackTraces".as_ptr(),
            c"()Ljava/util/Map;".as_ptr()
        );
        let get_name = jni!(
            env,
            GetMethodID,
            thread,
            c"getName".as_ptr(),
            c"()Ljava/lang/String;".as_ptr()
        );
        let join = jni!(env, GetMethodID, thread, c"join".as_ptr(), c"()V".as_ptr());
        let map_class = jni!(env, FindClass, c"java/util/Map".as_ptr());
        let key_set = jni!(
            env,
            GetMethodID,
            map_class,
            c"keySet".as_ptr(),
            c"()Ljava/util/Set;".as_ptr()
        );
        let collection = jni!(env, FindClass, c"java/util/Collection".as_ptr());
        let to_array = jni!(
            env,
            GetMethodID,
            collection,
            c"toArray".as_ptr(),
            c"()[Ljava/lang/Object;".as_ptr()
        );
        check(env, "thread lookups")?;
        let map = jni!(env, CallStaticObjectMethodA, thread, all, none.as_ptr());
        let keys = jni!(env, CallObjectMethodA, map, key_set, none.as_ptr());
        let threads = jni!(env, CallObjectMethodA, keys, to_array, none.as_ptr());
        check(env, "the thread list")?;
        let mut names = Vec::new();
        for i in 0..jni!(env, GetArrayLength, threads) {
            let thread = jni!(env, GetObjectArrayElement, threads, i);
            let found = jni!(env, CallObjectMethodA, thread, get_name, none.as_ptr());
            let found = text(env, found).unwrap_or_default();
            if found == name {
                jni!(env, CallVoidMethodA, thread, join, none.as_ptr());
                check(env, "join")?;
                return Ok(true);
            }
            names.push(found);
        }
        say!("live Java threads: {}", names.join(", "));
        Ok(false)
    }
}

// ---- the device ----

unsafe extern "C" {
    fn os_proc_available_memory() -> usize;
}

fn sysctl_string(name: &CStr) -> String {
    let mut buffer = [0u8; 64];
    let mut len = buffer.len();
    // SAFETY: sysctlbyname writes at most `len` bytes into `buffer`.
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return "?".into();
    }
    String::from_utf8_lossy(&buffer[..len])
        .trim_end_matches('\0')
        .to_string()
}

fn sysctl_u64(name: &CStr) -> u64 {
    let (mut value, mut len) = (0u64, size_of::<u64>());
    // SAFETY: sysctlbyname writes at most `len` bytes into `value`.
    unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::from_mut(&mut value).cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        );
    }
    value
}

fn can_map(bytes: usize) -> bool {
    // SAFETY: an anonymous mapping of our own, unmapped again.
    unsafe {
        let map = libc::mmap(
            std::ptr::null_mut(),
            bytes,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_ANON | libc::MAP_PRIVATE,
            -1,
            0,
        );
        map != libc::MAP_FAILED && libc::munmap(map, bytes) == 0
    }
}

/// Java's System.out and System.err are file descriptors 1 and 2: send them to the log.
fn redirect_stdio(log_path: &Path) {
    let Ok(file) = OpenOptions::new().append(true).create(true).open(log_path) else {
        return;
    };
    // SAFETY: duplicating an open descriptor onto 1 and 2.
    unsafe {
        libc::dup2(file.as_raw_fd(), 1);
        libc::dup2(file.as_raw_fd(), 2);
    }
}

// ponytail: stand-ins for os::_jit_exec_enabled, os::thread_wx_enable_write_impl and DefaultWXWriteMode, which
// openjdk/mobile's Zero VM references on iOS but never defines. Nothing uses them at run time (no JIT).
std::arch::global_asm!(
    ".text",
    ".globl __ZN2os27thread_wx_enable_write_implEv",
    ".p2align 2",
    "__ZN2os27thread_wx_enable_write_implEv:",
    "ret",
    ".data",
    ".globl _DefaultWXWriteMode",
    ".p2align 2",
    "_DefaultWXWriteMode:",
    ".long 0",
    ".section __DATA,__thread_vars,thread_local_variables",
    ".globl __ZN2os17_jit_exec_enabledE",
    "__ZN2os17_jit_exec_enabledE:",
    ".quad __tlv_bootstrap",
    ".quad 0",
    ".quad __ZN2os17_jit_exec_enabledE$tlv$init",
    ".tbss __ZN2os17_jit_exec_enabledE$tlv$init, 1",
);
