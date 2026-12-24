// Gives the session code of the Go client, which is all `static`, names that
// Rust can link to.
#include "session_preamble.h"

// audio_level.c: the slider sizes the audio queue too (audio_shed.h), as the
// Go client sets it; otherwise a stall longer than the queue crackles.
extern int g_audio_smooth_level;

int us_start(const char *address, const char *app_version, const char *gfe_version, const char *rtsp_url,
             int codec_support, int video_format, int width, int height, int fps, int bitrate_kbps,
             const unsigned char *key, int key_id, int playout_buffer) {
    g_audio_smooth_level = playout_buffer;
    android_vk_set_pacing(playout_buffer);
    int result = do_li_start(address, app_version, gfe_version, rtsp_url, codec_support, video_format,
                             width, height, fps, bitrate_kbps, key, key_id, -1);
    if (result != 0) force_av_shutdown();
    return result;
}
// The library alone sometimes leaves sound and picture running.
void us_stop(void) {
    do_li_force_stop();
    force_av_shutdown();
}
void us_interrupt(void) { do_li_interrupt(); }
void us_set_muted(int muted) { set_audio_muted(muted); }

int us_supports_pad_extensions(void) { return (LiGetHostFeatureFlags() & LI_FF_CONTROLLER_TOUCH_EVENTS) != 0; }
int us_supports_raw_hid(void) { return 0; }
