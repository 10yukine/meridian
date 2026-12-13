//! Meridian's iOS platform parts: the calls `horizon-client` (which forbids unsafe code) cannot
//! make itself. Each is a safe function over one UIKit or libc call. On other targets this
//! library is empty.
#![cfg(target_os = "ios")]

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{class, msg_send, msg_send_id};
use objc2_foundation::{CGRect, NSString};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};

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
/// error:&error]`). iOS deactivates it for a trip to the background or an interruption, and cpal's
/// iOS host never activates it again, so the reopened output stream stays silent. A refusal comes
/// back as the NSError's domain and code (iOS refuses while another app holds the audio, or before
/// the app is active again).
pub fn activate_audio_session() -> Result<(), String> {
    let Some(class) = AnyClass::get("AVAudioSession") else {
        return Ok(());
    };
    // SAFETY: plain AVFAudio and Foundation messages: `sharedInstance` takes no arguments,
    // `setActive:error:` takes a BOOL and a pointer for the NSError it may set (an autoreleased
    // object that lives through the reads below), `domain` and `code` are NSError's own.
    unsafe {
        let session: Option<Retained<AnyObject>> = msg_send_id![class, sharedInstance];
        let Some(session) = session else {
            return Ok(());
        };
        let mut error: *mut AnyObject = std::ptr::null_mut();
        let active: Bool = msg_send![
            &*session,
            setActive: Bool::YES,
            error: std::ptr::addr_of_mut!(error)
        ];
        if active.as_bool() {
            return Ok(());
        }
        let Some(error) = error.as_ref() else {
            return Err("setActive: refused without an error".into());
        };
        let domain: Option<Retained<NSString>> = msg_send_id![error, domain];
        let code: isize = msg_send![error, code];
        Err(format!(
            "{} {code}",
            domain.map_or_else(String::new, |domain| domain.to_string())
        ))
    }
}

/// Whether the app is in the foreground and active (`UIApplication.applicationState` is
/// `UIApplicationStateActive`, 0). It is not while the app goes to the background, is in it, or
/// has a system sheet over it; iOS refuses an audio session then. True when it can't be asked
/// (not the main thread).
pub fn app_active() -> bool {
    let Some(app) = application() else {
        return true;
    };
    // SAFETY: a plain UIKit message that returns an integer.
    let state: isize = unsafe { msg_send![&*app, applicationState] };
    state == 0
}

/// Ends the process at once, without running C++ destructors against the JVM's live threads (as
/// Android's `exit_process_now` does).
pub fn exit_now() -> ! {
    let _ = std::io::Write::flush(&mut std::io::stdout());
    let _ = std::io::Write::flush(&mut std::io::stderr());
    // SAFETY: ends the process; nothing runs after it.
    unsafe { libc::_exit(0) }
}

/// How far the on-screen keyboard covers the screen, in pixels; 0 while it's away.
static KEYBOARD_PIXELS: AtomicU32 = AtomicU32::new(0);

/// How far the on-screen keyboard covers the screen now, in pixels (what Android's
/// `MeridianActivity.imeHeight` gives): the game lifts the chat by it. Kept by [`observe_keyboard`].
pub fn ime_height() -> u32 {
    KEYBOARD_PIXELS.load(Ordering::Relaxed)
}

/// Starts keeping [`ime_height`] current from UIKit's keyboard notifications. Call once.
pub fn observe_keyboard() {
    // SAFETY: plain Foundation messages with objects that live through the calls. The blocks run
    // on the thread that posts the notification (UIKit's main thread) and only read the
    // notification they are given.
    unsafe {
        let center: Retained<AnyObject> = msg_send_id![class!(NSNotificationCenter), defaultCenter];
        // Will-change-frame covers the keyboard coming, moving and going; will-hide is the same
        // news for a keyboard that leaves without a frame change.
        for name in [
            "UIKeyboardWillChangeFrameNotification",
            "UIKeyboardWillHideNotification",
        ] {
            let block = RcBlock::new(|note: NonNull<AnyObject>| {
                KEYBOARD_PIXELS.store(keyboard_pixels(note.as_ref()), Ordering::Relaxed);
            });
            let name = NSString::from_str(name);
            let observer: Retained<AnyObject> = msg_send_id![
                &*center,
                addObserverForName: &*name,
                object: std::ptr::null::<AnyObject>(),
                queue: std::ptr::null::<AnyObject>(),
                usingBlock: &*block
            ];
            // Watching lasts as long as the process does.
            std::mem::forget(observer);
        }
    }
}

/// The keyboard's height in pixels from a keyboard notification: its end frame (in points)
/// times the screen's scale, 0 when that frame is below the screen.
///
/// # Safety
/// `note` is a live `NSNotification`.
unsafe fn keyboard_pixels(note: &AnyObject) -> u32 {
    // SAFETY: the caller's contract; the other objects are Foundation and UIKit's own.
    unsafe {
        let info: Option<Retained<AnyObject>> = msg_send_id![note, userInfo];
        let Some(info) = info else { return 0 };
        let key = NSString::from_str("UIKeyboardFrameEndUserInfoKey");
        let value: Option<Retained<AnyObject>> = msg_send_id![&*info, objectForKey: &*key];
        let Some(value) = value else { return 0 };
        let frame: CGRect = msg_send![&*value, CGRectValue];
        let screen: Retained<AnyObject> = msg_send_id![class!(UIScreen), mainScreen];
        let bounds: CGRect = msg_send![&*screen, bounds];
        let scale: f64 = msg_send![&*screen, scale];
        if frame.origin.y >= bounds.size.height {
            return 0;
        }
        (frame.size.height * scale).max(0.0).ceil() as u32
    }
}
