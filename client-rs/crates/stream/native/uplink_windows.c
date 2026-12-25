// The microphone of the Go client (uplink_mic_windows.go) with names that Rust
// can link to; the camera is a C file of its own.
#include "mic_preamble.h"

char *us_mic_list(void) { return win_mic_list(); }
void us_mic_want(const char *id) { win_mic_set_want(id); }
int us_mic_read(mic_ring *mic, int16_t *pcm, int samples, int timeout_ms) { return mic_ring_pop(mic, pcm, samples, timeout_ms); }
void us_free(void *text) { free(text); }
