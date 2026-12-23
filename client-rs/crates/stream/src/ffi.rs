//! Limelight.h, the renderers in client/internal/service, and native/.

use std::ffi::{c_char, c_float, c_int, c_longlong, c_uchar, c_uint};

unsafe extern "C" {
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

    pub fn LiGetStageName(stage: c_int) -> *const c_char;
    pub fn LiSendKeyboardEvent(key: i16, action: c_char, modifiers: c_char) -> c_int;
    pub fn LiSendUtf8TextEvent(text: *const c_char, length: c_uint) -> c_int;
    pub fn LiSendMouseMoveEvent(dx: i16, dy: i16) -> c_int;
    pub fn LiSendMousePositionEvent(x: i16, y: i16, width: i16, height: i16) -> c_int;
    pub fn LiSendMouseButtonEvent(action: c_char, button: c_int) -> c_int;
    pub fn LiSendHighResScrollEvent(amount: i16) -> c_int;
    pub fn LiSendHighResHScrollEvent(amount: i16) -> c_int;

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
}

