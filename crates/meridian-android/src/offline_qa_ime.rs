//! Offline QA's read-only IME measurement from stock Android APIs (no activity subclass).
use horizon_client::game::mobile_launcher_host::{QaImeWindow, QaViewFrame};
use jni::{
    JNIEnv, JavaVM,
    errors::Result,
    objects::{JObject, JValue},
};

/// Called by android-activity on the Java main thread; no production hook is registered.
pub(crate) fn read() -> Option<QaImeWindow> {
    let app = horizon_client::ANDROID_APP.get()?;
    // Both borrowed pointers belong to this NativeActivity and remain valid during the callback.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.ok()?;
    let mut env = vm.get_env().ok()?;
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    let result = env.with_local_frame(24, |env| read_window(env, &activity));
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
        return None;
    }
    result.ok().flatten()
}

fn read_window(env: &mut JNIEnv<'_>, activity: &JObject<'_>) -> Result<Option<QaImeWindow>> {
    if env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()? < 30 {
        return Ok(None);
    }
    let actual = env.get_object_class(activity)?;
    let native = env.find_class("android/app/NativeActivity")?;
    if !env.is_same_object(&actual, &native)? {
        return Ok(None);
    }

    let window = env.call_method(activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
    if window.is_null() {
        return Ok(None);
    }
    let decor = env.call_method(&window, "peekDecorView", "()Landroid/view/View;", &[])?.l()?;
    if decor.is_null() {
        return Ok(None);
    }
    let insets = env.call_method(&decor, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[])?.l()?;
    if insets.is_null() {
        return Ok(None);
    }
    let mask = env.call_static_method("android/view/WindowInsets$Type", "ime", "()I", &[])?.i()?;
    let visible = env.call_method(&insets, "isVisible", "(I)Z", &[JValue::Int(mask)])?.z()?;
    let bottom_inset = if visible {
        let typed = env.call_method(
            &insets, "getInsets", "(I)Landroid/graphics/Insets;", &[JValue::Int(mask)],
        )?.l()?;
        env.get_field(&typed, "bottom", "I")?.i()?
    } else {
        0
    };
    // The common hidden/floating case needs neither WindowManager metrics nor a binder query.
    let window_vertical = if bottom_inset > 0 {
        Some(window_vertical(env, &window)?)
    } else {
        None
    };
    let content_id = env.get_static_field("android/R$id", "content", "I")?.i()?;
    let content = env.call_method(
        activity, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(content_id)],
    )?.l()?;
    let content = if content.is_null() { None } else { Some(view_frame(env, &content)?) };
    Ok(Some(QaImeWindow {
        window_vertical,
        decor: view_frame(env, &decor)?,
        content,
        visible,
        bottom_inset,
    }))
}

fn window_vertical(env: &mut JNIEnv<'_>, window: &JObject<'_>) -> Result<[i32; 2]> {
    let manager = env.call_method(
        window, "getWindowManager", "()Landroid/view/WindowManager;", &[],
    )?.l()?;
    let metrics = env.call_method(
        &manager, "getCurrentWindowMetrics", "()Landroid/view/WindowMetrics;", &[],
    )?.l()?;
    let bounds = env.call_method(&metrics, "getBounds", "()Landroid/graphics/Rect;", &[])?.l()?;
    Ok([env.get_field(&bounds, "top", "I")?.i()?, env.get_field(&bounds, "bottom", "I")?.i()?])
}

fn view_frame(env: &mut JNIEnv<'_>, view: &JObject<'_>) -> Result<QaViewFrame> {
    let location = env.new_int_array(2)?;
    env.call_method(view, "getLocationOnScreen", "([I)V", &[JValue::Object(location.as_ref())])?;
    let mut point = [0, 0];
    env.get_int_array_region(&location, 0, &mut point)?;
    let width = env.call_method(view, "getWidth", "()I", &[])?.i()?;
    let height = env.call_method(view, "getHeight", "()I", &[])?.i()?;
    Ok(QaViewFrame { top: point[1], size: [width, height] })
}
