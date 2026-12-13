//! Meridian's iOS platform parts: the calls `horizon-client` (which forbids unsafe code) cannot
//! make itself. Each is a safe function over one UIKit or libc call. On other targets this
//! library is empty.
#![cfg(target_os = "ios")]

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{class, msg_send, msg_send_id};
use objc2_foundation::NSString;

/// Raises the open-file limit (iOS starts apps at 256; a JVM over many jars and the game's
/// resources need more) and returns what it is now. The hard limit is "unlimited", which Darwin
/// refuses as a soft one, so 10240 (`OPEN_MAX`) is tried, then 4096.
pub fn raise_nofile() -> Option<u64> {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is a live rlimit for the call to fill.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return None;
    }
    for soft in [limit.rlim_max.min(10240), 4096] {
        if soft <= limit.rlim_cur {
            return Some(limit.rlim_cur);
        }
        let wanted = libc::rlimit {
            rlim_cur: soft,
            rlim_max: limit.rlim_max,
        };
        // SAFETY: `wanted` is a live rlimit the call reads.
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &wanted) } == 0 {
            return Some(soft);
        }
    }
    Some(limit.rlim_cur)
}

/// Sets an environment variable for the game that starts next. Call it before any other thread
/// of ours runs (the game's start reads the environment on its own thread, later).
pub fn set_env(key: &str, value: impl AsRef<std::ffi::OsStr>) {
    // SAFETY: the caller's contract above: no thread reads the environment yet.
    unsafe { std::env::set_var(key, value) };
}

/// Whether this is the main thread, the only one UIKit may be called from.
fn on_main_thread() -> bool {
    // SAFETY: pthread_main_np only reads the calling thread's identity.
    unsafe { libc::pthread_main_np() != 0 }
}

/// The application object, on the main thread.
fn application() -> Option<Retained<AnyObject>> {
    if !on_main_thread() {
        return None;
    }
    // SAFETY: UIKit is linked in by the window system; `sharedApplication` takes no arguments.
    unsafe { msg_send_id![class!(UIApplication), sharedApplication] }
}

/// Opens `url` in the system browser (the Microsoft sign-in page). False when it can't be
/// asked to: not on the main thread, or the address is not a URL.
pub fn open_link(url: &str) -> bool {
    let Some(app) = application() else {
        return false;
    };
    // SAFETY: plain Foundation and UIKit messages with objects that live through the calls; the
    // completion handler is a nil block.
    unsafe {
        let text = NSString::from_str(url);
        let Some(target): Option<Retained<AnyObject>> =
            msg_send_id![class!(NSURL), URLWithString: &*text]
        else {
            return false;
        };
        let options: Retained<AnyObject> = msg_send_id![class!(NSDictionary), dictionary];
        let _: () = msg_send![
            &*app,
            openURL: &*target,
            options: &*options,
            completionHandler: std::ptr::null::<AnyObject>()
        ];
    }
    true
}

/// Puts `text` on the clipboard (the sign-in code).
pub fn copy_text(text: &str) {
    if !on_main_thread() {
        return;
    }
    // SAFETY: plain Foundation and UIKit messages with objects that live through the calls.
    unsafe {
        let board: Retained<AnyObject> = msg_send_id![class!(UIPasteboard), generalPasteboard];
        let text = NSString::from_str(text);
        let _: () = msg_send![&*board, setString: &*text];
    }
}

/// Keeps the screen on (no auto-lock) while `on`: a preparation that takes minutes. Only from the
/// main thread, as UIKit asks.
pub fn keep_awake(on: bool) {
    if let Some(app) = application() {
        // SAFETY: a plain UIKit message with one BOOL.
        unsafe {
            let _: () = msg_send![&*app, setIdleTimerDisabled: Bool::new(on)];
        }
    }
}

// AVAudioSession lives in AVFAudio, which AVFoundation brings in; nothing else here links it.
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {}

/// Makes the app's audio session active again (`[[AVAudioSession sharedInstance] setActive:YES
/// error:nil]`). iOS deactivates it for a trip to the background or an interruption, and cpal's
/// iOS host never activates it again, so the reopened output stream stays silent.
pub fn activate_audio_session() {
    let Some(class) = AnyClass::get("AVAudioSession") else {
        return;
    };
    // SAFETY: plain AVFAudio messages: `sharedInstance` takes no arguments, `setActive:error:`
    // takes a BOOL and a nil error pointer.
    unsafe {
        let session: Option<Retained<AnyObject>> = msg_send_id![class, sharedInstance];
        if let Some(session) = session {
            let _: Bool = msg_send![
                &*session,
                setActive: Bool::YES,
                error: std::ptr::null_mut::<*mut AnyObject>()
            ];
        }
    }
}

/// Ends the process at once, without running C++ destructors against the JVM's live threads (as
/// Android's `exit_process_now` does).
pub fn exit_now() -> ! {
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let _ = std::io::Write::flush(&mut std::io::stderr());
    // SAFETY: ends the process; nothing runs after it.
    unsafe { libc::_exit(0) }
}
