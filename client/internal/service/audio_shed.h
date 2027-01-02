/*
 * audio_shed.h — how much decoded audio a platform output keeps queued: when
 * it starts playing (audio_prebuffer_ms) and when it drops a decoded frame
 * instead of queueing it (audio_should_shed). Shared by every platform's
 * audio path (AAudio, WASAPI, PulseAudio, CoreAudio); each one only reports
 * how much it has queued.
 *
 * The host's capture card clocks its audio a little off 48 kHz, and a network
 * burst delivers several frames at once. Either way the device queue only ever
 * grows -- a blocking write then pins it full (Android sat at ~160 ms of lag,
 * the surplus coming out as "write short" glitches). Dropping the newest frame
 * while the queue holds more than the bound keeps the lag bounded: at a
 * typical drift of a few hundred ppm that's one 10 ms frame every few tens of
 * seconds.
 *
 * Both follow the video latency/smoothness slider (g_audio_smooth_level, set
 * with service.SetPlayoutBufferLevel): a Wi-Fi stall longer than what's
 * queued is an underrun, heard as crackle, so the smoother levels queue more.
 */

#pragma once

#include <stdint.h>

// 0 (off) .. 4 (smoothest), see audio_level.c.
extern int g_audio_smooth_level;

// Queued before (re)starting playback, per slider level; the shed bound sits
// AUDIO_SHED_HEADROOM_MS above it, room for a burst to land.
static const int AUDIO_PREBUFFER_MS[5] = { 40, 40, 60, 80, 120 };
#define AUDIO_SHED_HEADROOM_MS 40
// The largest bound any level asks for -- device buffers must hold it.
#define AUDIO_QUEUE_MAX_MS (120 + AUDIO_SHED_HEADROOM_MS)

static inline int audio_prebuffer_ms(void) {
    int level = g_audio_smooth_level;
    if (level < 0) level = 0;
    if (level > 4) level = 4;
    return AUDIO_PREBUFFER_MS[level];
}

// queued_frames: what the device still has to play; floor_frames: the least
// the device itself needs queued (e.g. two hardware bursts), if that's more.
static inline int audio_should_shed(int64_t queued_frames, int sample_rate, int64_t floor_frames) {
    int64_t high = (int64_t)sample_rate * (audio_prebuffer_ms() + AUDIO_SHED_HEADROOM_MS) / 1000;
    if (floor_frames > high) high = floor_frames;
    return queued_frames > high;
}

// How many of `samples` to play while more than `target_frames` are queued:
// 0.5 % fewer, or 1 % when that is over 20 ms too much. Nobody hears it, where a
// frame left out is a click. It takes back what a drifting clock adds, and
// 5 to 10 ms a second after a burst.
static inline int audio_squeezed(int64_t queued_frames, int64_t target_frames, int sample_rate, int samples) {
    if (queued_frames <= target_frames || samples < 200) return samples;
    return samples - samples / (queued_frames > target_frames + sample_rate / 50 ? 100 : 200);
}

// What to keep queued from now on, for sound that is as close to the picture as
// the network lets it: 10 ms more after an underrun, and less once `lowest`,
// the least that was queued in a long while, shows that it was never needed.
static inline int audio_next_target(int target, int lowest, int ran_dry, int sample_rate, int least, int most) {
    int spare = lowest - sample_rate * 12 / 1000;
    if (ran_dry) target += sample_rate / 100;
    else if (spare > 0) target -= spare / 2;
    if (target > most) target = most;
    return target < least ? least : target;
}

// Makes `samples` interleaved samples of each channel into `out`, in place.
static inline void audio_squeeze(int16_t *pcm, int samples, int out, int channels) {
    if (out >= samples || out < 2) return;
    for (int i = 0; i < out; i++) {
        int64_t at = (int64_t)i * (samples - 1) * 256 / (out - 1);
        int from = (int)(at / 256), part = (int)(at % 256);
        int next = from + 1 < samples ? from + 1 : from;
        for (int c = 0; c < channels; c++) {
            int a = pcm[from * channels + c], b = pcm[next * channels + c];
            pcm[i * channels + c] = (int16_t)(a + (b - a) * part / 256);
        }
    }
}
