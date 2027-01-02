//! Limelight.h, the renderers in client/internal/service, and native/.

#[cfg(not(target_os = "ios"))]
use std::ffi::c_longlong;
use std::ffi::{c_char, c_float, c_int, c_uchar, c_uint};
#[cfg(target_os = "linux")]
use std::ffi::c_ulong;
#[cfg(target_os = "android")]
use std::ffi::c_void;

/// bench_frames.h: bench_frame_t.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct BenchFrame {
    pub number: i32,
    pub kind: i32,
    pub bytes: u32,
    pub host_tenths_ms: u16,
    pub _pad: u16,
    pub receive_us: u64,
    pub enqueue_us: u64,
    pub submit_us: u64,
    pub presentation_us: u64,
}

unsafe extern "C" {
    /// Packets of video and of its error correction, then those that were
    /// recovered, failed, came late, were invalid, and invalid corrections.
    pub fn do_get_rtp_video_stats(out: *mut u32);
    pub fn do_get_estimated_rtt_info(out: *mut u32) -> c_int;
    #[cfg(not(target_os = "android"))]
    pub fn do_get_total_video_bytes() -> u64;
    pub fn do_get_playout_jitter_us() -> u64;
    pub fn do_get_playout_applied_delay_us() -> u64;
    pub fn do_get_last_host_latency_tenths_ms() -> u16;

    pub fn bench_frames_enable(on: c_int);
    pub fn bench_frames_drain(out: *mut BenchFrame, max: c_int) -> c_int;
    pub fn bench_now_us() -> u64;
    pub fn bench_wall_us() -> i64;
    pub fn bench_latency_drain(wall_us: *mut i64, bar: *mut u32, max: c_int) -> c_int;

    pub fn us_start(
        address: *const c_char,
        app_version: *const c_char,
        gfe_version: *const c_char,
        rtsp_url: *const c_char,
        codec_support: c_int,
        video_format: c_int,
        width: c_int,
        height: c_int,
        fps: c_int,
        bitrate_kbps: c_int,
        key: *const c_uchar,
        key_id: c_int,
        playout_buffer: c_int,
    ) -> c_int;
    pub fn us_stop();
    pub fn us_interrupt();
    pub fn us_set_muted(muted: c_int);
    pub fn us_supports_pad_extensions() -> c_int;
    pub fn us_supports_raw_hid() -> c_int;

    pub fn LiGetHostFeatureFlags() -> u32;
    pub fn LiSendRawHidEvent(kind: u8, slot: u8, endpoint: u8, total: u16, offset: u16, data: *const u8, length: u16, reliable: bool) -> c_int;
    pub fn LiSendMidiEvent(data: *const u8, length: u16) -> c_int;
    pub fn LiSendMicAudio(number: u16, data: *const u8, length: u16) -> c_int;
    pub fn LiSendCameraFrame(number: u16, flags: u8, data: *const u8, length: u32) -> c_int;
    pub fn LiGetStageName(stage: c_int) -> *const c_char;
    pub fn LiSendKeyboardEvent(key: i16, action: c_char, modifiers: c_char) -> c_int;
    pub fn LiSendUtf8TextEvent(text: *const c_char, length: c_uint) -> c_int;
    pub fn LiSendMouseMoveEvent(dx: i16, dy: i16) -> c_int;
    pub fn LiSendMousePositionEvent(x: i16, y: i16, width: i16, height: i16) -> c_int;
    pub fn LiSendMouseButtonEvent(action: c_char, button: c_int) -> c_int;
    pub fn LiSendHighResScrollEvent(amount: i16) -> c_int;
    pub fn LiSendHighResHScrollEvent(amount: i16) -> c_int;
    pub fn LiSendControllerArrivalEvent(number: u8, active: u16, kind: u8, buttons: u32, capabilities: u16) -> c_int;
    pub fn LiSendMultiControllerEvent(number: i16, active: i16, buttons: c_int, left_trigger: c_uchar, right_trigger: c_uchar, left_x: i16, left_y: i16, right_x: i16, right_y: i16) -> c_int;
}

#[cfg(windows)]
unsafe extern "C" {
    pub fn usbridge_mouse_capture_start(window: usize) -> c_int;
    pub fn usbridge_mouse_capture_stop();
    pub fn win_hdr_output_active() -> c_int;
    pub fn d3dx_hevc_main10_supported() -> c_int;
    pub fn vk_video_reregister_raw_input();
    pub fn vk_video_create(parent: usize, x: c_int, y: c_int, w: c_int, h: c_int, vsync: c_int) -> c_int;
    pub fn vk_video_create_standalone(near: usize, vsync: c_int) -> c_int;
    pub fn vk_video_destroy();
    pub fn vk_video_update_frame(x: c_int, y: c_int, w: c_int, h: c_int);
    pub fn vk_video_set_hidden(hidden: c_int);
    pub fn vk_video_set_hide_cursor(hide: c_int);
    pub fn vk_video_set_holes(xywhr: *const c_int, count: c_int);
    pub fn vk_video_bring_to_top();
    pub fn vk_video_backend() -> c_int;
    pub fn vk_video_try_submit(rgba: *mut u8, width: c_int, height: c_int, stride: c_int) -> c_int;
    pub fn vk_video_next_event(kind: *mut c_int, x: *mut c_int, y: *mut c_int, button: *mut c_int) -> c_int;
    pub fn vk_video_next_key_event(kind: *mut c_int, key: *mut c_int) -> c_int;
    pub fn vk_video_get_gpu_name(out: *mut c_char, length: c_int);
    pub fn win_get_last_decode_ms() -> f64;
    pub fn vk_video_get_stats(
        rendered: *mut c_longlong,
        submitted: *mut c_longlong,
        fps: *mut c_float,
        fps_ready: *mut c_int,
        first_frame: *mut c_int,
        width: *mut c_int,
        height: *mut c_int,
        max_gap_ms: *mut c_float,
    );
    pub fn vk_video_set_concealment_enabled(enabled: c_int);
    pub fn vk_hud_set_pixels(rgba: *const u8, width: c_int, height: c_int) -> c_int;
    pub fn vk_hud_clear();
    pub fn vk_aivision_set_pixels(rgba: *const u8, width: c_int, height: c_int) -> c_int;
    pub fn vk_aivision_clear();
    pub fn vk_hud_set_scale(scale: c_float);
}

#[cfg(target_os = "android")]
unsafe extern "C" {
    pub fn android_vk_set_jvm(vm: *mut c_void, activity: *mut c_void);
    pub fn android_gl_set_jvm(vm: *mut c_void, activity: *mut c_void);
    pub fn android_hdr_display_supported() -> c_int;
    pub fn android_vk_create(x: c_int, y: c_int, w: c_int, h: c_int) -> c_int;
    pub fn android_vk_destroy();
    pub fn android_vk_update_rect(x: c_int, y: c_int, w: c_int, h: c_int);
    pub fn android_vk_set_hidden(hidden: c_int);
    pub fn android_vk_set_viewport_and_cursor(
        u0: c_float,
        v0: c_float,
        u1: c_float,
        v1: c_float,
        cursor_u: c_float,
        cursor_v: c_float,
        cursor_visible: c_int,
        pan_x: c_float,
        pan_y: c_float,
        zoom: c_float,
    );
    pub fn android_vk_set_cursor_pixels(rgba: *const u8, width: c_int, height: c_int);
    pub fn vk_video_set_content_crop(x: c_float, y: c_float, width: c_float, height: c_float);
    pub fn android_vk_set_holes(xywh: *const c_int, count: c_int);
    pub fn android_vk_try_submit(rgba: *mut u8, width: c_int, height: c_int, stride: c_int) -> c_int;
    pub fn android_vk_get_gpu_name(out: *mut c_char, length: c_int);
    pub fn android_vk_get_stats(fps: *mut c_float, fps_ready: *mut c_int, rendered: *mut c_longlong, submitted: *mut c_longlong);
    pub fn vk_hud_set_pixels(rgba: *const u8, width: c_int, height: c_int) -> c_int;
    pub fn vk_hud_clear();
    pub fn vk_aivision_set_pixels(rgba: *const u8, width: c_int, height: c_int) -> c_int;
    pub fn vk_aivision_clear();
    pub fn vk_hud_set_scale(scale: c_float);
    pub fn us_on_vsync(env: *mut c_void, class: *mut c_void, time_ns: i64, period_ns: i64) -> i32;
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    pub fn usbridge_mouse_capture_start(window: usize) -> c_int;
    pub fn usbridge_mouse_capture_stop();
    pub fn us_mac_window_of(view: usize, window: *mut usize) -> c_int;
    pub fn us_mac_video_create(view: usize, x: c_int, y: c_int, w: c_int, h: c_int, fsr_shader: *const c_char) -> c_int;
    pub fn us_mac_video_place(view: usize, x: c_int, y: c_int, w: c_int, h: c_int);
    pub fn us_mac_video_set_holes(xywhr: *const c_int, count: c_int);
    pub fn us_mac_video_next_event(kind: *mut c_int, x: *mut c_int, y: *mut c_int, button: *mut c_int) -> c_int;
    pub fn us_mac_video_stop_events();
    pub fn us_mac_video_show(rgba: *const u8, width: c_int, height: c_int, stride: c_int) -> c_int;
    pub fn metal_video_destroy();
    pub fn metal_video_set_hidden(hidden: c_int);
    pub fn metal_video_set_hide_cursor(hide: c_int);
    pub fn metal_video_rendered_count() -> c_longlong;
    pub fn metal_video_last_decode_ms() -> f64;
    pub fn metal_video_decode_ms_available() -> c_int;
    pub fn metal_video_set_hud_overlay(rgba: *const u8, width: c_int, height: c_int, stride: c_int);
    pub fn metal_video_clear_hud_overlay();
    pub fn metal_video_set_overlay(rgba: *const u8, width: c_int, height: c_int, stride: c_int);
    pub fn metal_video_clear_overlay();
    pub fn metal_video_set_hud_scale(scale: c_float);
    pub fn metal_video_get_gpu_name(out: *mut c_char, length: c_int);
}

#[cfg(target_os = "ios")]
unsafe extern "C" {
    pub fn us_ios_video_create(x: c_int, y: c_int, w: c_int, h: c_int) -> c_int;
    pub fn us_ios_video_place(x: c_int, y: c_int, w: c_int, h: c_int);
    pub fn us_ios_video_cut(x: c_float, y: c_float, w: c_float, h: c_float);
    pub fn us_ios_video_look(zoom: c_float, pan_x: c_float, pan_y: c_float, cursor_x: c_float, cursor_y: c_float, cursor_on: c_int);
    pub fn us_ios_video_hide(hidden: c_int);
    pub fn metal_video_set_cursor_image(rgba: *mut u8, width: c_int, height: c_int);
    pub fn us_ios_video_set_holes(xywhr: *const c_int, count: c_int);
    pub fn us_ios_video_destroy();
    pub fn us_ios_video_rendered() -> i64;
    pub fn us_ios_video_max_gap_ms() -> f64;
    pub fn us_ios_video_show(rgba: *const u8, width: c_int, height: c_int, stride: c_int) -> c_int;
    pub fn us_ios_audio_session();
    pub fn metal_video_last_decode_ms() -> f64;
    pub fn metal_video_set_hud_overlay(rgba: *const u8, width: c_int, height: c_int, stride: c_int);
    pub fn metal_video_clear_hud_overlay();
    pub fn metal_video_set_hud_scale(scale: c_float);
    pub fn metal_video_get_gpu_name(out: *mut c_char, length: c_int);
}

#[cfg(target_os = "linux")]
unsafe extern "C" {
    pub fn usbridge_mouse_capture_start(window: usize) -> c_int;
    pub fn usbridge_mouse_capture_stop();
    pub fn usbridge_mouse_capture_wl_start(display: usize, surface: usize) -> c_int;
    pub fn usbridge_mouse_capture_wl_stop();
    pub fn us_wl_keys_grab(display: usize, surface: usize) -> c_int;
    pub fn us_wl_keys_release();
    // Xlib.
    pub fn XGrabKeyboard(display: usize, window: c_ulong, owner_events: c_int, pointer_mode: c_int, keyboard_mode: c_int, time: c_ulong) -> c_int;
    pub fn XUngrabKeyboard(display: usize, time: c_ulong) -> c_int;
    pub fn XFlush(display: usize) -> c_int;

    pub fn vk_video_hdr_supported() -> c_int;
    pub fn vk_video_create(window: usize, x: c_int, y: c_int, w: c_int, h: c_int) -> c_int;
    pub fn vk_video_create_wayland(display: usize, surface: usize, x: c_int, y: c_int, w: c_int, h: c_int, scale: c_float) -> c_int;
    pub fn vk_video_destroy();
    pub fn vk_video_update_frame(x: c_int, y: c_int, w: c_int, h: c_int);
    pub fn vk_video_set_wl_scale(scale: c_float);
    pub fn vk_video_set_hidden(hidden: c_int);
    pub fn vk_video_set_hide_cursor(hide: c_int);
    pub fn vk_video_set_holes(xywh: *const c_int, count: c_int);
    pub fn vk_video_try_submit(rgba: *mut u8, width: c_int, height: c_int, stride: c_int) -> c_int;
    pub fn vk_video_next_event(kind: *mut c_int, x: *mut c_int, y: *mut c_int, button: *mut c_int) -> c_int;
    pub fn vk_video_get_gpu_name(out: *mut c_char, length: c_int);
    pub fn vk_video_clear_pending_stats();
    pub fn vk_video_get_stats(
        rendered: *mut c_longlong,
        submitted: *mut c_longlong,
        fps: *mut c_float,
        fps_ready: *mut c_int,
        first_frame: *mut c_int,
        width: *mut c_int,
        height: *mut c_int,
        max_gap_ms: *mut c_float,
    );
    pub fn vk_hud_set_pixels(rgba: *const u8, width: c_int, height: c_int) -> c_int;
    pub fn vk_hud_clear();
    pub fn vk_hud_set_scale(scale: c_float);
    pub fn vk_aivision_set_pixels(rgba: *const u8, width: c_int, height: c_int) -> c_int;
    pub fn vk_aivision_clear();

    pub fn gl_video_create(window: usize, x: c_int, y: c_int, w: c_int, h: c_int, vsync: c_int) -> c_int;
    pub fn gl_video_create_wayland(display: usize, surface: usize, x: c_int, y: c_int, w: c_int, h: c_int, scale: c_float, vsync: c_int) -> c_int;
    pub fn gl_video_destroy();
    pub fn gl_video_update_frame(x: c_int, y: c_int, w: c_int, h: c_int);
    pub fn gl_video_set_wl_scale(scale: c_float);
    pub fn gl_video_set_hidden(hidden: c_int);
    pub fn gl_video_set_holes(xywh: *const c_int, count: c_int);
    pub fn gl_video_try_submit(rgba: *mut u8, width: c_int, height: c_int, stride: c_int) -> c_int;
    pub fn gl_video_get_stats(rendered: *mut c_longlong, submitted: *mut c_longlong, fps: *mut c_float, fps_ready: *mut c_int, first_frame: *mut c_int, width: *mut c_int, height: *mut c_int);
    pub fn gl_video_hud_set_pixels(rgba: *const u8, width: c_int, height: c_int, scale: c_float);
    pub fn gl_video_hud_clear();
    pub fn gl_video_marks_set_pixels(rgba: *const u8, width: c_int, height: c_int) -> c_int;
    pub fn gl_video_marks_clear();
}
