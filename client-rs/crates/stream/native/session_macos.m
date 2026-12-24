// Gives the session code of the Go client, which is all `static`, names that
// Rust can link to.
#include <stdio.h>
#include <stdlib.h>
#include "session_preamble.h"

int us_start(const char *address, const char *app_version, const char *gfe_version, const char *rtsp_url,
             int codec_support, int video_format, int width, int height, int fps, int bitrate_kbps,
             const unsigned char *key, int key_id, int playout_buffer) {
    // VideoDepacketizer.c reads it at every start, as the Go client sets it.
    char level[16];
    snprintf(level, sizeof level, "%d", playout_buffer);
    setenv("USBRIDGE_PLAYOUT_BUFFER", level, 1);
    return do_li_start(address, app_version, gfe_version, rtsp_url, codec_support, video_format,
                       width, height, fps, bitrate_kbps, key, key_id, -1);
}
void us_stop(void) { do_li_stop(); }
void us_interrupt(void) { do_li_interrupt(); }
void us_set_muted(int muted) { set_audio_muted(muted); }

int us_supports_pad_extensions(void) { return do_host_supports_controller_ext(); }
int us_supports_raw_hid(void) { return do_host_supports_raw_hid(); }
