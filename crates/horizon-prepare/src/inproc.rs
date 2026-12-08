//! Java inside this process, for a platform that cannot spawn one (iOS). One JVM per process,
//! created on the first call and never destroyed (HotSpot cannot make a second one). It runs what
//! a `java` process would: a one-shot `main` (the data generator, the exporter checks) and a
//! worker (`PrepareWorker`, many tasks on one booted vanilla), each in a class loader of its own.
//!
//! Every Java call goes through [`call`]: it takes one global lock, runs the JNI work on a helper
//! thread, and waits for it on a channel. The caller never sits inside JNI, because a
//! `System.exit` in Java makes the VM thread park inside the `exit` hook (see [`on_exit`]) and
//! every JNI call then blocks for good; the hook wakes the waiting caller with an error instead.

use jni::errors::Error;
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::{sys, JNIEnv, JavaVM};
use std::ffi::{c_char, c_void, CString};
use std::fs;
use std::io::Read;
use std::os::fd::{IntoRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

/// How long one Java call may take, as a process would: [`crate::java::TIMEOUT`].
const TIMEOUT: Duration = Duration::from_secs(3600);
/// Java runs on these threads (Zero's interpreter and vanilla's deep calls want a big stack; iOS
/// gives a secondary thread 512 KiB).
const STACK: usize = 16 << 20;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- the JVM ----

static OPTIONS: Mutex<Option<Vec<String>>> = Mutex::new(None);
static USER_DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The JavaVM pointer (as a number, so it is Send), or why the VM did not start.
static VM: OnceLock<Result<usize, String>> = OnceLock::new();
/// The code of a `System.exit` that happened: the JVM is stuck for good, every call fails.
static EXITED: Mutex<Option<i32>> = Mutex::new(None);
/// Wakes the call that is waiting, when Java exits.
type OnExit = Box<dyn FnOnce(i32) + Send>;
static WAITING: Mutex<Option<OnExit>> = Mutex::new(None);
/// One Java call at a time. `System.setOut`/`setErr` are process-wide, so two exporters could not
/// log to their own files at once anyway.
// ponytail: one exporter at a time; per-loader output streams if the time matters.
static CALL: Mutex<()> = Mutex::new(());

/// Held by a step that logs the free memory around its Java call, so that "before" and "after"
/// belong to that call and not to another lane's.
static TURN: Mutex<()> = Mutex::new(());

pub(crate) fn turn() -> MutexGuard<'static, ()> {
    locked(&TURN)
}

/// The JVM's options, to be set before the first Java call (iOS passes its heap, class space and
/// the like). Without them: a heap of 5 GB, the serial collector, no signal handlers.
pub fn set_jvm_options(options: Vec<String>) {
    *locked(&OPTIONS) = Some(options);
}

/// The folder vanilla's relative paths (`logs/`) resolve against: `-Duser.dir`, which a JVM reads
/// only when it starts, so it cannot follow each run's working directory. Unless the options name
/// one, the first preparation's scratch folder.
pub fn set_user_dir(dir: &Path) {
    locked(&USER_DIR).get_or_insert_with(|| dir.to_path_buf());
}

fn options() -> Vec<String> {
    let mut options = locked(&OPTIONS).clone().unwrap_or_else(|| {
        ["-Xmx5g", "-XX:+UseSerialGC", "-XX:-UsePerfData", "-Xrs"]
            .map(String::from)
            .into()
    });
    if !options.iter().any(|o| o.starts_with("-Duser.dir=")) {
        let dir = locked(&USER_DIR)
            .clone()
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        options.push(format!("-Duser.dir={}", dir.display()));
    }
    options
}

/// Why the in-process JVM can't be used any more, if so: it called `System.exit`, or it never
/// started. Neither can be undone in this process (HotSpot makes one VM only), so a retry would
/// fail the same way until the app is opened again.
pub fn broken() -> Option<String> {
    if let Some(code) = *locked(&EXITED) {
        return Some(exited(code));
    }
    match VM.get() {
        Some(Err(why)) => Some(why.clone()),
        _ => None,
    }
}

/// Whether this process has tried to create the JVM (HotSpot makes one VM only, and its heap
/// stays for the life of the process).
pub fn started() -> bool {
    VM.get().is_some()
}

fn exited(code: i32) -> String {
    format!("Java called System.exit({code}); the in-process JVM cannot go on")
}

/// The VM's `exit` hook: runs on the VM thread, inside the operation that shuts the VM down. It
/// must not return (the VM would exit the process), so it tells the waiting call and parks.
extern "system" fn on_exit(code: i32) {
    *locked(&EXITED) = Some(code);
    if let Some(wake) = locked(&WAITING).take() {
        wake(code);
    }
    loop {
        std::thread::park();
    }
}

/// The VM's `abort` hook: the VM aborts the process right after it, so only say so.
extern "system" fn on_abort() {
    eprintln!("the in-process JVM is aborting");
}

fn vm() -> Result<*mut sys::JavaVM, String> {
    VM.get_or_init(create_vm)
        .clone()
        .map(|vm| vm as *mut sys::JavaVM)
}

/// Creates the VM on a thread of its own that stays attached for good (the VM's main thread).
fn create_vm() -> Result<usize, String> {
    let options = options();
    let (send, reply) = mpsc::channel();
    std::thread::Builder::new()
        .name("jvm".into())
        .stack_size(STACK)
        .spawn(move || {
            let created = start(&options);
            let up = created.is_ok();
            let _ = send.send(created);
            while up {
                std::thread::park();
            }
        })
        .map_err(|e| e.to_string())?;
    reply.recv().map_err(|e| e.to_string())?
}

fn start(options: &[String]) -> Result<usize, String> {
    let strings: Vec<CString> = options
        .iter()
        .map(|o| CString::new(o.as_str()).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let option = |text: *const c_char, hook: usize| sys::JavaVMOption {
        optionString: text.cast_mut(),
        extraInfo: hook as *mut c_void,
    };
    let mut raw: Vec<sys::JavaVMOption> = strings.iter().map(|s| option(s.as_ptr(), 0)).collect();
    raw.push(option(c"exit".as_ptr(), on_exit as *const () as usize));
    raw.push(option(c"abort".as_ptr(), on_abort as *const () as usize));
    let mut args = sys::JavaVMInitArgs {
        version: sys::JNI_VERSION_1_8,
        nOptions: raw.len() as sys::jint,
        options: raw.as_mut_ptr(),
        ignoreUnrecognized: 0,
    };
    let (mut vm, mut env): (*mut sys::JavaVM, *mut c_void) =
        (std::ptr::null_mut(), std::ptr::null_mut());
    // SAFETY: the option strings and `raw` outlive the call; the arguments are JNI's.
    match unsafe { sys::JNI_CreateJavaVM(&mut vm, &mut env, std::ptr::from_mut(&mut args).cast()) }
    {
        0 => Ok(vm as usize),
        code => Err(format!(
            "JNI_CreateJavaVM returned {code} (options: {})",
            options.join(" ")
        )),
    }
}

// ---- one Java call at a time ----

/// Runs `work` (JNI calls, on a helper thread) with the global lock held, and waits for it. A
/// `System.exit` in Java ends the wait with an error, and every later call fails at once.
fn call<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let _one_at_a_time = locked(&CALL);
    if let Some(code) = *locked(&EXITED) {
        return Err(exited(code));
    }
    let (send, reply) = mpsc::channel();
    let wake = send.clone();
    *locked(&WAITING) = Some(Box::new(move |code| {
        let _ = wake.send(Err(exited(code)));
    }));
    // Java may have exited between the check and the hook being waited for.
    if let Some(code) = *locked(&EXITED) {
        return Err(exited(code));
    }
    let started = std::thread::Builder::new()
        .name("java".into())
        .stack_size(STACK)
        .spawn(move || {
            let _ = send.send(work());
        });
    let result = match started {
        Ok(_) => reply
            .recv_timeout(TIMEOUT + Duration::from_secs(30))
            .unwrap_or_else(|_| Err("Java took over an hour and was given up on".into())),
        Err(e) => Err(e.to_string()),
    };
    *locked(&WAITING) = None;
    result
}

/// `f` with this thread attached to the VM (and detached when the thread ends).
fn attached<T>(f: impl FnOnce(&mut JNIEnv) -> Result<T, String>) -> Result<T, String> {
    // SAFETY: the pointer came from JNI_CreateJavaVM.
    let vm = unsafe { JavaVM::from_raw(vm()?) }.map_err(|e| e.to_string())?;
    let mut env = vm
        .attach_current_thread_permanently()
        .map_err(|e| e.to_string())?;
    f(&mut env)
}

/// Turns what `env` says went wrong into text: a thrown exception is described to Java's System.err
/// (the run's log) and its `toString` is the message. Leaves no exception pending.
fn caught(env: &mut JNIEnv, error: Error) -> String {
    if !matches!(error, Error::JavaException) {
        let _ = env.exception_clear();
        return error.to_string();
    }
    let thrown = env.exception_occurred();
    let _ = env.exception_clear();
    let Ok(thrown) = thrown else {
        return "a Java exception".into();
    };
    let _ = env.call_method(&thrown, "printStackTrace", "()V", &[]);
    let _ = env.exception_clear();
    let text = env
        .call_method(&thrown, "toString", "()Ljava/lang/String;", &[])
        .and_then(|text| text.l());
    let _ = env.exception_clear();
    text.ok()
        .and_then(|text| string(env, text))
        .unwrap_or_else(|| "a Java exception".into())
}

/// `j!(env, jni call)`: the value, or a `return Err` with the Java exception's text.
macro_rules! j {
    ($env:expr, $call:expr) => {
        match $call {
            Ok(value) => value,
            Err(error) => return Err(caught($env, error)),
        }
    };
}

fn string(env: &mut JNIEnv, text: JObject) -> Option<String> {
    env.get_string(&JString::from(text)).ok().map(String::from)
}

// ---- class loaders ----

/// A `URLClassLoader` over `paths` (folders and jars), its parent the platform loader: what a
/// `java -cp` process has, minus the app loader, which has no classpath here.
fn class_loader<'l>(env: &mut JNIEnv<'l>, paths: &[String]) -> jni::errors::Result<JObject<'l>> {
    let urls = env.new_object_array(paths.len() as i32, "java/net/URL", JObject::null())?;
    for (i, path) in paths.iter().enumerate() {
        env.with_local_frame(8, |env| {
            let path = env.new_string(path)?;
            let file =
                env.new_object("java/io/File", "(Ljava/lang/String;)V", &[(&path).into()])?;
            let uri = env
                .call_method(&file, "toURI", "()Ljava/net/URI;", &[])?
                .l()?;
            let url = env
                .call_method(&uri, "toURL", "()Ljava/net/URL;", &[])?
                .l()?;
            env.set_object_array_element(&urls, i as i32, &url)
        })?;
    }
    let parent = env
        .call_static_method(
            "java/lang/ClassLoader",
            "getPlatformClassLoader",
            "()Ljava/lang/ClassLoader;",
            &[],
        )?
        .l()?;
    env.new_object(
        "java/net/URLClassLoader",
        "([Ljava/net/URL;Ljava/lang/ClassLoader;)V",
        &[(&urls).into(), (&parent).into()],
    )
}

/// The current thread's context class loader, which log4j and netty find their plugins through.
fn set_context_loader(env: &mut JNIEnv, loader: &JObject) -> jni::errors::Result<()> {
    let thread = env
        .call_static_method(
            "java/lang/Thread",
            "currentThread",
            "()Ljava/lang/Thread;",
            &[],
        )?
        .l()?;
    env.call_method(
        &thread,
        "setContextClassLoader",
        "(Ljava/lang/ClassLoader;)V",
        &[loader.into()],
    )?;
    Ok(())
}

fn string_array<'l>(env: &mut JNIEnv<'l>, items: &[String]) -> jni::errors::Result<JObject<'l>> {
    let array = env.new_object_array(items.len() as i32, "java/lang/String", JObject::null())?;
    for (i, item) in items.iter().enumerate() {
        let item = env.new_string(item)?;
        env.set_object_array_element(&array, i as i32, &item)?;
        env.delete_local_ref(item)?;
    }
    Ok(array.into())
}

/// Closes a loader so its jars stop holding file descriptors (iOS allows 256).
fn close_loader(env: &mut JNIEnv, loader: &JObject) {
    let _ = env.call_method(loader, "close", "()V", &[]);
    let _ = env.exception_clear();
}

// ---- a one-shot `java` run ----

/// What `java <options> <main> <args>` says, as far as a run needs it.
#[derive(Debug, PartialEq)]
struct Job {
    props: Vec<(String, String)>,
    classpath: Vec<String>,
    main: String,
    args: Vec<String>,
}

impl Job {
    /// `-Dname=value`, `-cp`/`-classpath`, `-jar` and the main class; every `-X` option is the
    /// heap and the compiler of a JVM that is already running, and is dropped.
    fn parse(args: &[String]) -> Result<Self, String> {
        let separator = if cfg!(windows) { ';' } else { ':' };
        let (mut props, mut classpath, mut jar) = (Vec::new(), Vec::new(), None);
        let mut rest = args.iter();
        let mut main = None;
        while let Some(arg) = rest.next() {
            match arg.as_str() {
                "-cp" | "-classpath" | "--class-path" => {
                    let value = rest.next().ok_or("-cp needs a classpath")?;
                    classpath = value.split(separator).map(String::from).collect();
                }
                "-jar" => {
                    jar = Some(rest.next().ok_or("-jar needs a jar")?.clone());
                    break;
                }
                option if option.starts_with("-D") => {
                    let (name, value) = option[2..].split_once('=').unwrap_or((&option[2..], ""));
                    props.push((name.to_string(), value.to_string()));
                }
                option if option.starts_with("-X") => {}
                option if option.starts_with('-') => {
                    return Err(format!("in-process Java does not support {option}"));
                }
                class => {
                    main = Some(class.to_string());
                    break;
                }
            }
        }
        if let Some(jar) = jar {
            main = Some(manifest_main(Path::new(&jar))?);
            classpath = vec![jar];
        }
        Ok(Self {
            props,
            classpath,
            main: main.ok_or("no main class")?,
            args: rest.cloned().collect(),
        })
    }
}

/// `Main-Class` of a jar's manifest, which `java -jar` runs.
fn manifest_main(jar: &Path) -> Result<String, String> {
    let fail = |e: String| format!("{}: {e}", jar.display());
    let mut zip = zip::ZipArchive::new(fs::File::open(jar).map_err(|e| fail(e.to_string()))?)
        .map_err(|e| fail(e.to_string()))?;
    let mut text = String::new();
    zip.by_name("META-INF/MANIFEST.MF")
        .map_err(|e| fail(e.to_string()))?
        .read_to_string(&mut text)
        .map_err(|e| fail(e.to_string()))?;
    text.lines()
        .find_map(|line| line.strip_prefix("Main-Class:"))
        .map(|class| class.trim().to_string())
        .ok_or_else(|| fail("no Main-Class in its manifest".into()))
}

/// `java <args>` in this process: `main` runs on a thread of its own in a thread group of its own,
/// with its class loader as the context loader, and the call returns once that group has no live
/// non-daemon thread left, as a `java` process lasts until its last one. A thrown exception is the
/// error, its stack trace in `log`, which gets the run's `System.out` and `System.err`.
///
/// Relative paths resolve against the JVM's `user.dir`, not `cwd`: the callers pass absolute ones.
pub(crate) fn run_main(args: &[String], _cwd: Option<&Path>, log: &fs::File) -> Result<(), String> {
    let job = Job::parse(args)?;
    let log: OwnedFd = log.try_clone().map_err(|e| e.to_string())?.into();
    call(move || one_shot(job, log))
}

fn one_shot(job: Job, log: OwnedFd) -> Result<(), String> {
    attached(|env| {
        let vm = vm()? as usize;
        // Java's own stream over a copy of the log's descriptor.
        let (out, previous_out, previous_err) = j!(env, redirect(env, log.into_raw_fd()));
        let before: Vec<(String, Option<String>)> = job
            .props
            .iter()
            .map(|(name, value)| {
                let old = property(env, name);
                let _ = set_property(env, name, Some(value));
                (name.clone(), old)
            })
            .collect();
        let loader = j!(env, class_loader(env, &job.classpath));
        let loader = j!(env, env.new_global_ref(loader));
        let group = j!(env, new_group(env));
        let group = j!(env, env.new_global_ref(group));
        let (main, argv) = (job.main.clone(), job.args.clone());
        let thread = std::thread::Builder::new()
            .name("java-main".into())
            .stack_size(STACK)
            .spawn({
                let (group, loader) = (group.clone(), loader.clone());
                move || main_thread(vm, &group, &loader, &main, &argv)
            })
            .map_err(|e| e.to_string())?;
        let result = thread
            .join()
            .unwrap_or_else(|_| Err("the main thread panicked".into()));
        let waited = wait_for_group(env, &group);
        // Back to how it was: the next run's loader and properties start clean.
        let _ = env.call_method(&out, "flush", "()V", &[]);
        let _ = set_streams(env, &previous_out, &previous_err);
        for (name, old) in before {
            let _ = set_property(env, &name, old.as_deref());
        }
        close_loader(env, &loader);
        result.and(waited)
    })
}

/// The log as `System.out` and `System.err`: returns the stream and the ones it replaced.
fn redirect<'l>(
    env: &mut JNIEnv<'l>,
    fd: i32,
) -> jni::errors::Result<(JObject<'l>, JObject<'l>, JObject<'l>)> {
    let descriptor = env.new_object("java/io/FileDescriptor", "()V", &[])?;
    // The JNI ignores `private`: the descriptor wraps the number, which FileOutputStream writes to.
    env.set_field(&descriptor, "fd", "I", JValue::Int(fd))?;
    let file = env.new_object(
        "java/io/FileOutputStream",
        "(Ljava/io/FileDescriptor;)V",
        &[(&descriptor).into()],
    )?;
    let out = env.new_object(
        "java/io/PrintStream",
        "(Ljava/io/OutputStream;Z)V",
        &[(&file).into(), JValue::Bool(1)],
    )?;
    let stream = "Ljava/io/PrintStream;";
    let previous_out = env
        .get_static_field("java/lang/System", "out", stream)?
        .l()?;
    let previous_err = env
        .get_static_field("java/lang/System", "err", stream)?
        .l()?;
    set_streams(env, &out, &out)?;
    Ok((out, previous_out, previous_err))
}

fn set_streams(env: &mut JNIEnv, out: &JObject, err: &JObject) -> jni::errors::Result<()> {
    let set = "(Ljava/io/PrintStream;)V";
    env.call_static_method("java/lang/System", "setOut", set, &[out.into()])?;
    env.call_static_method("java/lang/System", "setErr", set, &[err.into()])?;
    Ok(())
}

fn property(env: &mut JNIEnv, name: &str) -> Option<String> {
    let result = env.with_local_frame(8, |env| -> jni::errors::Result<Option<String>> {
        let name = env.new_string(name)?;
        let value = env
            .call_static_method(
                "java/lang/System",
                "getProperty",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[(&name).into()],
            )?
            .l()?;
        Ok((!value.is_null()).then(|| string(env, value)).flatten())
    });
    result.unwrap_or(None)
}

/// `System.setProperty`, or `clearProperty` for None.
fn set_property(env: &mut JNIEnv, name: &str, value: Option<&str>) -> jni::errors::Result<()> {
    env.with_local_frame(8, |env| {
        let name = env.new_string(name)?;
        match value {
            Some(value) => {
                let value = env.new_string(value)?;
                env.call_static_method(
                    "java/lang/System",
                    "setProperty",
                    "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                    &[(&name).into(), (&value).into()],
                )?;
            }
            None => {
                env.call_static_method(
                    "java/lang/System",
                    "clearProperty",
                    "(Ljava/lang/String;)Ljava/lang/String;",
                    &[(&name).into()],
                )?;
            }
        }
        Ok(())
    })
}

fn new_group<'l>(env: &mut JNIEnv<'l>) -> jni::errors::Result<JObject<'l>> {
    let name = env.new_string("horizon-prepare-java")?;
    env.new_object(
        "java/lang/ThreadGroup",
        "(Ljava/lang/String;)V",
        &[(&name).into()],
    )
}

/// The names of the group's live non-daemon threads.
fn live_threads(env: &mut JNIEnv, group: &JObject) -> jni::errors::Result<Vec<String>> {
    env.with_local_frame(1024, |env| {
        let list = env.new_object_array(256, "java/lang/Thread", JObject::null())?;
        let count = env
            .call_method(
                group,
                "enumerate",
                "([Ljava/lang/Thread;Z)I",
                &[(&list).into(), JValue::Bool(1)],
            )?
            .i()?;
        let mut names = Vec::new();
        for i in 0..count.min(256) {
            let thread = env.get_object_array_element(&list, i)?;
            let alive = env.call_method(&thread, "isAlive", "()Z", &[])?.z()?;
            let daemon = env.call_method(&thread, "isDaemon", "()Z", &[])?.z()?;
            if alive && !daemon {
                let name = env
                    .call_method(&thread, "getName", "()Ljava/lang/String;", &[])?
                    .l()?;
                names.push(string(env, name).unwrap_or_default());
            }
            env.delete_local_ref(thread)?;
        }
        Ok(names)
    })
}

/// Waits until the group has no live non-daemon thread.
fn wait_for_group(env: &mut JNIEnv, group: &GlobalRef) -> Result<(), String> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let names = j!(env, live_threads(env, group.as_obj()));
        if names.is_empty() {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(format!(
                "Java took over an hour; its threads still running: {}",
                names.join(", ")
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Runs `main` of `class` on the calling thread, which is attached into `group`, with `loader` as
/// its context class loader. A thrown exception is the error (its trace went to System.err).
fn main_thread(
    vm: usize,
    group: &GlobalRef,
    loader: &GlobalRef,
    class: &str,
    argv: &[String],
) -> Result<(), String> {
    let vm = vm as *mut sys::JavaVM;
    let name = CString::new("main").unwrap();
    let mut attach = sys::JavaVMAttachArgs {
        version: sys::JNI_VERSION_1_8,
        name: name.as_ptr().cast_mut(),
        group: group.as_obj().as_raw(),
    };
    let mut env: *mut c_void = std::ptr::null_mut();
    // SAFETY: `vm` is the live JavaVM; the arguments outlive the call. The thread detaches below.
    let attached = unsafe {
        let attach_thread = (**vm).AttachCurrentThread.ok_or("no AttachCurrentThread")?;
        attach_thread(vm, &mut env, std::ptr::from_mut(&mut attach).cast())
    };
    if attached != 0 {
        return Err(format!("AttachCurrentThread returned {attached}"));
    }
    // SAFETY: the pointer is this thread's environment, just attached.
    let mut env = unsafe { JNIEnv::from_raw(env.cast()) }.map_err(|e| e.to_string())?;
    let result = (|| -> Result<(), String> {
        let env = &mut env;
        j!(env, set_context_loader(env, loader.as_obj()));
        let name = j!(env, env.new_string(class));
        let class = j!(
            env,
            env.call_static_method(
                "java/lang/Class",
                "forName",
                "(Ljava/lang/String;ZLjava/lang/ClassLoader;)Ljava/lang/Class;",
                &[(&name).into(), JValue::Bool(1), loader.as_obj().into()],
            )
        );
        let class = JClass::from(j!(env, class.l()));
        let argv = j!(env, string_array(env, argv));
        j!(
            env,
            env.call_static_method(&class, "main", "([Ljava/lang/String;)V", &[(&argv).into()])
        );
        Ok(())
    })();
    // SAFETY: attached above. A thread that exits while attached would block the VM's exit.
    unsafe {
        if let Some(detach) = (**vm).DetachCurrentThread {
            detach(vm);
        }
    }
    result
}

// ---- a worker: PrepareWorker, many tasks on one booted vanilla ----

/// What a `PrepareWorker` JVM is, in this one: a class loader over the exporter classes and the
/// pinned jars, and its `PrepareWorker` class, booted once by `init()`.
pub(crate) struct Worker {
    /// (the loader, its `PrepareWorker`); None once dropped.
    refs: Option<(GlobalRef, GlobalRef)>,
}

impl Worker {
    pub(crate) fn new(classes: &Path, cp: &str) -> Result<Self, String> {
        let separator = if cfg!(windows) { ';' } else { ':' };
        let paths: Vec<String> = std::iter::once(classes.display().to_string())
            .chain(cp.split(separator).map(String::from))
            .collect();
        call(move || {
            attached(|env| {
                let loader = j!(env, class_loader(env, &paths));
                j!(env, set_context_loader(env, &loader));
                let name = j!(env, env.new_string("dev.horizonlab.parity.PrepareWorker"));
                let class = j!(
                    env,
                    env.call_static_method(
                        "java/lang/Class",
                        "forName",
                        "(Ljava/lang/String;ZLjava/lang/ClassLoader;)Ljava/lang/Class;",
                        &[(&name).into(), JValue::Bool(1), (&loader).into()],
                    )
                );
                let class = JClass::from(j!(env, class.l()));
                j!(env, env.call_static_method(&class, "init", "()V", &[]));
                Ok(Self {
                    refs: Some((
                        j!(env, env.new_global_ref(&loader)),
                        j!(env, env.new_global_ref(&class)),
                    )),
                })
            })
        })
    }

    /// One task: the exporter class `main` with `args`, its output appended to `log`.
    pub(crate) fn run(&mut self, main: &str, args: &[String], log: &Path) -> Result<(), String> {
        let (loader, class) = self.refs.clone().ok_or("the worker was closed")?;
        let (main, args, log) = (main.to_string(), args.to_vec(), log.display().to_string());
        call(move || {
            attached(|env| {
                j!(env, set_context_loader(env, loader.as_obj()));
                let reply = j!(
                    env,
                    env.with_local_frame(64, |env| {
                        let log = env.new_string(&log)?;
                        let main = env.new_string(&main)?;
                        let argv = string_array(env, &args)?;
                        let class = JClass::from(env.new_local_ref(class.as_obj())?);
                        let reply = env
                            .call_static_method(
                                &class,
                                "task",
                                "(Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;)Ljava/lang/String;",
                                &[(&log).into(), (&main).into(), (&argv).into()],
                            )?
                            .l()?;
                        Ok(string(env, reply).unwrap_or_default())
                    })
                );
                if reply.is_empty() {
                    Ok(())
                } else {
                    Err(format!("Exporter {main} failed: {reply}"))
                }
            })
        })
    }
}

impl Drop for Worker {
    /// Closes the loader (its jars' file descriptors) and drops the references, so the classes can
    /// be collected. After a `System.exit` the VM is stuck and dropping a reference would block:
    /// they are left alone.
    fn drop(&mut self) {
        let Some(refs) = self.refs.take() else { return };
        if locked(&EXITED).is_some() {
            std::mem::forget(refs);
            return;
        }
        let _ = call(move || {
            attached(|env| {
                close_loader(env, refs.0.as_obj());
                Ok(())
            })
        });
    }
}

// ---- free memory ----

/// Megabytes this process may still allocate: what iOS allows before it ends the app, else what
/// Linux says is available.
pub(crate) fn available_mb() -> Option<u64> {
    #[cfg(target_os = "ios")]
    {
        unsafe extern "C" {
            fn os_proc_available_memory() -> usize;
        }
        // SAFETY: a plain libSystem call with no arguments.
        Some((unsafe { os_proc_available_memory() } >> 20) as u64)
    }
    #[cfg(not(target_os = "ios"))]
    {
        let meminfo = fs::read_to_string("/proc/meminfo").ok()?;
        let kb = meminfo
            .lines()
            .find_map(|line| line.strip_prefix("MemAvailable:"))?
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?;
        Some(kb >> 10)
    }
}

// ponytail: stand-ins for os::_jit_exec_enabled, os::thread_wx_enable_write_impl and DefaultWXWriteMode, which
// openjdk/mobile's Zero VM references on iOS but never defines. Nothing uses them at run time (no JIT).
#[cfg(target_os = "ios")]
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

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split(' ').map(String::from).collect()
    }

    #[test]
    fn a_java_command_line_is_split_into_what_a_run_needs() {
        let job = Job::parse(&args(
            "-XX:TieredStopAtLevel=1 -XX:+UseSerialGC -Xmx1G -DbundlerMainClass=a.B -Dflag -cp x.jar:y/ \
             dev.Main --reports --output out",
        ))
        .unwrap();
        assert_eq!(
            job,
            Job {
                props: vec![
                    ("bundlerMainClass".into(), "a.B".into()),
                    ("flag".into(), "".into())
                ],
                classpath: vec!["x.jar".into(), "y/".into()],
                main: "dev.Main".into(),
                args: args("--reports --output out"),
            }
        );
        assert!(Job::parse(&args("-Xmx1G -cp x")).is_err(), "no main class");
        assert!(Job::parse(&args("--add-opens a/b=c dev.Main")).is_err());
    }
}
