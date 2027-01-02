//! Asks the activity, `MainActivity.kt`.

use std::{io, sync::OnceLock};

use jni::{Env, EnvUnowned, JavaVM, errors::LogErrorAndDefault, jni_sig, jni_str, objects::{JClass, JFloatArray, JObject, JString, JValue}, refs::Global};
use usbridge_core::game::{Mark, Phase};

use super::WindowEvent;
use crate::ui::AppWindow;

static ACTIVITY: OnceLock<Global<JObject<'static>>> = OnceLock::new();

/// Once, before anything else here.
///
/// # Safety
/// `vm` is a `JavaVM*`, `activity` a reference to the activity.
pub unsafe fn attach(vm: *mut std::ffi::c_void, activity: *mut std::ffi::c_void) -> Result<(), jni::errors::Error> {
    // SAFETY: as promised by the caller.
    let vm = unsafe { JavaVM::from_raw(vm.cast()) };
    let raw = activity.cast();
    vm.attach_current_thread(|env| {
        // SAFETY: as above; the reference stays the caller's.
        let local = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
        let _ = ACTIVITY.set(env.new_global_ref(local.as_ref())?);
        Ok::<_, jni::errors::Error>(())
    })?;
    // SAFETY: as promised by the caller.
    unsafe { usbridge_stream::video::android::attach(vm.get_raw().cast(), activity) };
    Ok(())
}

fn ask<T>(question: impl FnOnce(&mut Env, &JObject) -> Result<T, jni::errors::Error>) -> Result<T, String> {
    let activity = ACTIVITY.get().ok_or("The app has no activity.")?;
    let vm = JavaVM::singleton().map_err(|e| e.to_string())?;
    vm.attach_current_thread(|env| question(env, activity.as_ref())).map_err(|e| e.to_string())
}

/// Null is `None`.
fn text(env: &mut Env, object: JObject) -> Result<Option<String>, jni::errors::Error> {
    if object.is_null() {
        return Ok(None);
    }
    let text = env.cast_local::<JString>(object)?;
    text.try_to_string(env).map(Some)
}

pub fn copy_text(value: String) -> Result<(), String> {
    ask(|env, activity| {
        let value = env.new_string(value)?;
        env.call_method(activity, jni_str!("copyText"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&value)])?;
        Ok(())
    })
}

pub fn read_text() -> Option<String> {
    ask(|env, activity| {
        let answer = env.call_method(activity, jni_str!("readText"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        text(env, answer)
    })
    .ok()?
}

/// When it was copied.
pub(super) fn clipboard_stamp() -> io::Result<u64> {
    let stamp = ask(|env, activity| env.call_method(activity, jni_str!("clipboardStamp"), jni_sig!("()J"), &[])?.j());
    stamp.map(i64::cast_unsigned).map_err(io::Error::other)
}

pub fn open_url(url: &str) -> Result<(), String> {
    let opened = ask(|env, activity| {
        let url = env.new_string(url)?;
        env.call_method(activity, jni_str!("openUrl"), jni_sig!("(Ljava/lang/String;)Z"), &[JValue::Object(&url)])?.z()
    })?;
    opened.then_some(()).ok_or_else(|| "No app opens links.".into())
}

/// Opens it over the app, which `come_back` shows again.
pub fn open_sign_in(url: &str) -> Result<(), String> {
    ask(|env, activity| {
        let url = env.new_string(url)?;
        env.call_method(activity, jni_str!("openSignIn"), jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(&url)]).map(drop)
    })
}

/// The user signed in on that page.
pub fn come_back() {
    if let Err(error) = ask(|env, activity| env.call_method(activity, jni_str!("comeBack"), jni_sig!("()V"), &[]).map(drop)) {
        tracing::warn!(target: "app", error, "could not come back from the browser");
    }
}

/// The system lets the app run while another one is on the screen.
pub fn keep_streaming(on: bool) {
    if let Err(error) = ask(|env, activity| env.call_method(activity, jni_str!("keepStreaming"), jni_sig!("(Z)V"), &[JValue::Bool(on)]).map(drop)) {
        tracing::warn!(target: "app", error, "the system may end the stream in the background");
    }
}

pub fn save_download(name: &str, content: &[u8]) -> Result<String, String> {
    let place = ask(|env, activity| {
        let (name, content) = (env.new_string(name)?, env.byte_array_from_slice(content)?);
        let arguments = [JValue::Object(&name), JValue::Object(&content)];
        let answer = env.call_method(activity, jni_str!("saveDownload"), jni_sig!("(Ljava/lang/String;[B)Ljava/lang/String;"), &arguments)?.l()?;
        text(env, answer)
    })?;
    place.ok_or_else(|| "The downloads folder cannot be written to.".into())
}

/// Can read QR codes with a camera.
pub const SCANS_QR: bool = true;

/// Waits until a code is scanned; `None` if the user changed their mind.
pub fn scan_qr(_show: impl Fn(&super::Picture) -> bool) -> Result<Option<String>, String> {
    let found = ask(|env, activity| {
        let answer = env.call_method(activity, jni_str!("scanQr"), jni_sig!("()Ljava/lang/String;"), &[])?.l()?;
        text(env, answer)
    })?;
    match found {
        Some(text) if text.is_empty() => Err("Allow the camera for USBridge in the phone's settings.".into()),
        found => Ok(found),
    }
}

/// Turns the phone with the picture.
pub fn fullscreen_changed(on: bool) {
    let result = ask(|env, activity| env.call_method(activity, jni_str!("setLandscape"), jni_sig!("(Z)V"), &[JValue::Bool(on)]).map(drop));
    if let Err(error) = result {
        tracing::warn!(target: "app", error, "could not turn the screen");
    }
}

/// A finger feels it.
pub fn buzz() {
    if let Err(error) = ask(|env, activity| env.call_method(activity, jni_str!("buzz"), jni_sig!("()V"), &[]).map(drop)) {
        tracing::debug!(target: "input", error, "nothing was felt");
    }
}

/// A layer of the system lies over the picture. It draws the game controls,
/// if there are any, and tells of every finger: the UI toolkit knows of one
/// at a time.
pub const GAME_LAYER: bool = true;

/// The picture can be zoomed, and has a cursor that a finger moves.
pub const TOUCH_CURSOR: bool = true;

type OnTouch = Box<dyn Fn(i32, Phase, (f32, f32)) -> Vec<Mark> + Send + Sync>;
static ON_TOUCH: OnceLock<OnTouch> = OnceLock::new();

pub fn on_controls_touched(listener: impl Fn(i32, Phase, (f32, f32)) -> Vec<Mark> + Send + Sync + 'static) {
    let _ = ON_TOUCH.set(Box::new(listener));
}

/// `GameControls.touch`. Fills `marks` with five numbers for each control:
/// whether it is lit, where its knob is, and where its middle went.
#[unsafe(no_mangle)]
extern "system" fn Java_io_usbridge_client_GameControls_touch<'a>(mut env: EnvUnowned<'a>, _class: JClass<'a>, finger: i32, phase: i32, x: f32, y: f32, marks: JFloatArray<'a>) {
    let Some(listener) = ON_TOUCH.get() else { return };
    let phase = match phase {
        0 => Phase::Down,
        1 => Phase::Moved,
        2 => Phase::Up,
        _ => Phase::Lost,
    };
    let mut numbers: Vec<f32> = listener(finger, phase, (x, y)).into_iter().flat_map(|m| [f32::from(u8::from(m.lit)), m.knob.0, m.knob.1, m.base.0, m.base.1]).collect();
    env.with_env(|env| {
        // The layout may just have changed.
        numbers.truncate(marks.len(env)?);
        marks.set_region(env, 0, &numbers)
    })
    .resolve::<LogErrorAndDefault>();
}

/// `area` is in pixels of the window.
pub fn show_controls([x, y, width, height]: [i32; 4], layout: &str) {
    let result = ask(|env, activity| {
        let layout = env.new_string(layout)?;
        let arguments = [JValue::Object(&layout), JValue::Int(x), JValue::Int(y), JValue::Int(width), JValue::Int(height)];
        env.call_method(activity, jni_str!("showControls"), jni_sig!("(Ljava/lang/String;IIII)V"), &arguments).map(drop)
    });
    if let Err(error) = result {
        tracing::warn!(target: "input", error, "the game controls cannot be shown");
    }
}

pub fn hide_controls() {
    if let Err(error) = ask(|env, activity| env.call_method(activity, jni_str!("hideControls"), jni_sig!("()V"), &[]).map(drop)) {
        tracing::warn!(target: "input", error, "the game controls cannot be hidden");
    }
}

/// The activity is the only window.
pub fn window_handle(_window: &AppWindow) -> Option<usize> {
    Some(0)
}

pub fn on_window_event(_window: &AppWindow, _listener: impl Fn(WindowEvent) -> bool + 'static) {}
