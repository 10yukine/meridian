// Adapted from Starling (https://github.com/starling-client/starling, `v0.9.0`,
// `crates/horizon-client/src/android.rs` & `device_runtime.rs`), written by Vasysik and the
// Starling contributors. Copyright (c) 2026 Ludovic Marie and the Horizon contributors,
// under the same MIT license as Horizon (LICENSE at the repository root).
// SPDX-License-Identifier: MIT
//! Runtime `libandroid.so` lookups for ADPF performance hints, `AThermal` status/headroom,
//! and `ANativeWindow_setFrameRate` (gracefully unavailable below Android 11/13).
#![cfg(target_os = "android")]

use std::{
    ffi::{c_char, c_int, c_void},
    sync::OnceLock,
    time::Duration,
};

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn gettid() -> i32;
}

const RTLD_NOW: c_int = 2;

struct Thermal {
    manager: usize,
    status: Option<unsafe extern "C" fn(usize) -> i32>,
    headroom: Option<unsafe extern "C" fn(usize, i32) -> f32>,
}

fn thermal() -> Option<&'static Thermal> {
    static THERMAL: OnceLock<Option<Thermal>> = OnceLock::new();
    THERMAL
        .get_or_init(|| unsafe {
            let lib = dlopen(c"libandroid.so".as_ptr(), RTLD_NOW);
            if lib.is_null() {
                return None;
            }
            let acquire = dlsym(lib, c"AThermal_acquireManager".as_ptr());
            if acquire.is_null() {
                return None;
            }
            let acquire: unsafe extern "C" fn() -> usize = std::mem::transmute(acquire);
            let manager = acquire();
            if manager == 0 {
                return None;
            }
            let symbol = |name: &std::ffi::CStr| {
                let s = dlsym(lib, name.as_ptr());
                (!s.is_null()).then_some(s)
            };
            Some(Thermal {
                manager,
                status: symbol(c"AThermal_getCurrentThermalStatus").map(|s| std::mem::transmute(s)),
                headroom: symbol(c"AThermal_getThermalHeadroom").map(|s| std::mem::transmute(s)),
            })
        })
        .as_ref()
}

pub(crate) fn thermal_status() -> i32 {
    let Some(t) = thermal() else {
        return 0;
    };
    t.status.map_or(0, |f| unsafe { f(t.manager) }).max(0)
}

pub(crate) fn thermal_headroom() -> Option<f32> {
    let t = thermal()?;
    let forecast = t.headroom.map(|f| unsafe { f(t.manager, 10) })?;
    forecast.is_finite().then_some(forecast)
}

struct FrameHints {
    manager: usize,
    create: Option<unsafe extern "C" fn(usize, *const i32, usize, i64) -> usize>,
    update: Option<unsafe extern "C" fn(usize, i64) -> c_int>,
    report: Option<unsafe extern "C" fn(usize, i64) -> c_int>,
    close: Option<unsafe extern "C" fn(usize)>,
    set_frame_rate: Option<unsafe extern "C" fn(*mut c_void, f32, i8) -> i32>,
}

fn frame_hints() -> &'static FrameHints {
    static HINTS: OnceLock<FrameHints> = OnceLock::new();
    HINTS.get_or_init(|| unsafe {
        let lib = dlopen(c"libandroid.so".as_ptr(), RTLD_NOW);
        let symbol = |name: &std::ffi::CStr| {
            let s = if lib.is_null() {
                std::ptr::null_mut()
            } else {
                dlsym(lib, name.as_ptr())
            };
            (!s.is_null()).then_some(s)
        };
        let manager = symbol(c"APerformanceHint_getManager")
            .map(|f| std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> usize>(f)())
            .unwrap_or(0);
        FrameHints {
            manager,
            create: symbol(c"APerformanceHint_createSession").map(|s| std::mem::transmute(s)),
            update: symbol(c"APerformanceHint_updateTargetWorkDuration")
                .map(|s| std::mem::transmute(s)),
            report: symbol(c"APerformanceHint_reportActualWorkDuration")
                .map(|s| std::mem::transmute(s)),
            close: symbol(c"APerformanceHint_closeSession").map(|s| std::mem::transmute(s)),
            set_frame_rate: symbol(c"ANativeWindow_setFrameRate").map(|s| std::mem::transmute(s)),
        }
    })
}

#[derive(Default)]
struct HintState {
    session: usize,
    session_attempted: bool,
    target_ns: i64,
    window: usize,
    voted: f32,
}

thread_local! {
    static HINT_STATE: std::cell::RefCell<HintState> = std::cell::RefCell::default();
}

fn apply_window_frame_rate(state: &mut HintState, rate: f32) {
    let Some(set_frame_rate) = frame_hints().set_frame_rate else {
        return;
    };
    let Some(app) = horizon_client::ANDROID_APP.get() else {
        return;
    };
    let Some(window) = app.native_window() else {
        return;
    };
    let ptr = window.ptr().as_ptr() as usize;
    if (state.window, state.voted) != (ptr, rate) {
        // SAFETY: native_window keeps the ANativeWindow alive across the call; compatibility = 0
        // (ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_DEFAULT).
        unsafe { set_frame_rate(ptr as *mut c_void, rate, 0) };
        state.window = ptr;
        state.voted = rate;
    }
}

pub(crate) fn set_window_frame_rate(hz: f32) {
    HINT_STATE.with_borrow_mut(|state| apply_window_frame_rate(state, hz.max(0.0)));
}

pub(crate) fn frame_hint(cpu: Duration, fps_limit: i32, preferred_hz: u16) {
    let hints = frame_hints();
    let cap = (fps_limit < 260).then(|| fps_limit.clamp(10, 240));
    let target_ns = 1_000_000_000 / i64::from(cap.unwrap_or(120));
    let rate = if preferred_hz > 0 {
        f32::from(preferred_hz)
    } else {
        cap.map_or_else(super::activity::max_refresh_rate, |c| c as f32)
    };
    HINT_STATE.with_borrow_mut(|state| {
        if !state.session_attempted
            && hints.manager != 0
            && let Some(create) = hints.create
        {
            state.session_attempted = true;
            state.session = unsafe {
                let tid = gettid();
                create(hints.manager, &tid, 1, target_ns)
            };
            state.target_ns = target_ns;
        }
        if state.session != 0 {
            unsafe {
                if state.target_ns != target_ns
                    && let Some(update) = hints.update
                {
                    update(state.session, target_ns);
                    state.target_ns = target_ns;
                }
                if let Some(report) = hints.report {
                    let actual_ns = cpu.as_nanos().min(i64::MAX as u128) as i64;
                    report(state.session, actual_ns.max(1));
                }
            }
        }
        apply_window_frame_rate(state, rate);
    });
}

pub(crate) fn suspend_frame_hint() {
    let hints = frame_hints();
    HINT_STATE.with_borrow_mut(|state| {
        if state.session != 0
            && let Some(close) = hints.close
        {
            unsafe { close(state.session) };
        }
        *state = HintState::default();
    });
}
