// Adapted from Starling (https://github.com/starling-client/starling, 5432370d5736,
// `crates/horizon-client/src/android.rs` and `crates/horizon-client/src/android_lib.rs`), written by
// Vasysik and the Starling contributors. Copyright (c) 2026 Ludovic Marie and the Horizon
// contributors, under the same MIT license as Horizon (LICENSE at the repository root).
// SPDX-License-Identifier: MIT

//! Android entry forwarding for custom native-mod `libmeridian.so` builds.

use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;

/// `NativeActivity` entry point (`android.app.func_name = "meridian_on_create"`).
///
/// When `MERIDIAN_GAME_LIBRARY` is set by `MeridianActivity` (having already `System.load`ed the
/// validated custom `.so`), this resolves that library's `ANativeActivity_onCreate` via
/// `dlopen`/`dlsym` and hands control to it; `MERIDIAN_ENGINE_LIBRARY` (the APK's engine for the
/// other Minecraft version) likewise. Otherwise it starts the APK's bundled game.
///
/// # Safety
///
/// Must be called only by Android's `NativeActivity` loader with valid `ANativeActivity` and
/// saved-state pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn meridian_on_create(
    activity: *mut libc::c_void,
    saved_state: *mut libc::c_void,
    saved_state_size: libc::size_t,
) {
    unsafe extern "C" {
        fn ANativeActivity_onCreate(
            activity: *mut libc::c_void,
            saved_state: *mut libc::c_void,
            saved_state_size: libc::size_t,
        );
    }

    let own: OnCreateFn = ANativeActivity_onCreate;

    if let Some(path) = std::env::var_os("MERIDIAN_GAME_LIBRARY")
        && !path.is_empty()
    {
        if let Some(target) = forward_target(&path, own) {
            // SAFETY: see above; pointer was resolved from `ANativeActivity_onCreate` in another DSO.
            unsafe { target(activity, saved_state, saved_state_size) };
            return;
        }
        eprintln!(
            "Meridian: MERIDIAN_GAME_LIBRARY lacked ANativeActivity_onCreate; refusing custom startup"
        );
        std::process::exit(1);
    }

    // The other Minecraft version's engine. Unlike a custom build, one that fails falls through to
    // the bundled game, which takes `launch.json` and tells the player: exiting here would leave
    // the file, and every start would fail the same way.
    if let Some(path) = std::env::var_os("MERIDIAN_ENGINE_LIBRARY")
        && !path.is_empty()
    {
        if let Some(target) = forward_target(&path, own) {
            // SAFETY: as above.
            unsafe { target(activity, saved_state, saved_state_size) };
            return;
        }
        eprintln!("Meridian: MERIDIAN_ENGINE_LIBRARY lacked ANativeActivity_onCreate");
    }

    // SAFETY: NativeActivity arguments passed directly through to bundled `ANativeActivity_onCreate`.
    unsafe { own(activity, saved_state, saved_state_size) };
}

type OnCreateFn = unsafe extern "C" fn(*mut libc::c_void, *mut libc::c_void, libc::size_t);

/// `path`'s `ANativeActivity_onCreate`, if it is another library's than `own`.
fn forward_target(path: &std::ffi::OsStr, own: OnCreateFn) -> Option<OnCreateFn> {
    let c_path = CString::new(path.as_bytes()).ok()?;
    // SAFETY: `c_path` is NUL-terminated; `ANativeActivity_onCreate` matches the C NDK
    // NativeActivity signature inside the `libmeridian` library MeridianActivity loaded.
    unsafe {
        let handle = libc::dlopen(c_path.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL);
        if handle.is_null() {
            return None;
        }
        let symbol = libc::dlsym(handle, c"ANativeActivity_onCreate".as_ptr());
        (!symbol.is_null() && symbol != own as *mut libc::c_void)
            .then(|| std::mem::transmute::<*mut libc::c_void, OnCreateFn>(symbol))
    }
}
