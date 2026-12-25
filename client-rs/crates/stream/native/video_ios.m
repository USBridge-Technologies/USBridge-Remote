// Puts the Metal renderer of the Go client (metal_video_impl_ios.m) over the
// app's window: a view of its own above winit's, that lets touches through to
// the app. It works in points; Rust works in physical pixels.
//
// Included rather than compiled apart, to read the counts it keeps to itself.
#include "metal_video_impl_ios.m"

static double us_scale(void) {
    __block double scale = 0;
    dispatch_block_t read = ^{
        UIWindow *win = _find_key_window();
        scale = win.screen ? win.screen.scale : UIScreen.mainScreen.scale;
    };
    if ([NSThread isMainThread]) read(); else dispatch_sync(dispatch_get_main_queue(), read);
    return scale > 0 ? scale : 1.0;
}

static double g_us_scale = 1.0;

int us_ios_video_create(int x, int y, int w, int h) {
    g_us_scale = us_scale();
    float s = (float)g_us_scale;
    // The screen stays on, and the decoder at full speed, while it streams.
    set_streaming_active(1);
    int ok = metal_video_create(0, x / s, y / s, w / s, h / s);
    if (!ok) set_streaming_active(0);
    return ok;
}

void us_ios_video_place(int x, int y, int w, int h) {
    float s = (float)g_us_scale;
    metal_video_update_frame(x / s, y / s, w / s, h / s);
}

void us_ios_video_set_holes(const int *xywhr, int n) {
    float s = (float)g_us_scale;
    float *points = calloc(n > 0 ? (size_t)n * 5 : 1, sizeof(float));
    for (int i = 0; i < n * 5; i++) points[i] = xywhr[i] / s;
    metal_video_set_holes(points, n);
    free(points);
}

void us_ios_video_destroy(void) {
    metal_video_destroy();
    set_streaming_active(0);
}

int64_t us_ios_video_rendered(void) { return g_renderCount; }

double us_ios_video_max_gap_ms(void) {
    double gap = g_maxGapMs;
    g_maxGapMs = 0;
    return gap;
}

// A picture that did not come from the decoder: RGBA, copied to an
// IOSurface-backed BGRA buffer, as the renderer takes.
int us_ios_video_show(const uint8_t *rgba, int width, int height, int stride) {
    NSDictionary *attributes = @{ (id)kCVPixelBufferIOSurfacePropertiesKey: @{}, (id)kCVPixelBufferMetalCompatibilityKey: @YES };
    CVPixelBufferRef buffer = NULL;
    if (CVPixelBufferCreate(kCFAllocatorDefault, width, height, kCVPixelFormatType_32BGRA, (__bridge CFDictionaryRef)attributes, &buffer) != kCVReturnSuccess) return 0;
    CVPixelBufferLockBaseAddress(buffer, 0);
    uint8_t *to = CVPixelBufferGetBaseAddress(buffer);
    size_t to_stride = CVPixelBufferGetBytesPerRow(buffer);
    for (int y = 0; y < height; y++) {
        const uint8_t *from = rgba + (size_t)y * stride;
        uint8_t *row = to + (size_t)y * to_stride;
        for (int x = 0; x < width; x++) {
            row[x * 4 + 0] = from[x * 4 + 2];
            row[x * 4 + 1] = from[x * 4 + 1];
            row[x * 4 + 2] = from[x * 4 + 0];
            row[x * 4 + 3] = from[x * 4 + 3];
        }
    }
    CVPixelBufferUnlockBaseAddress(buffer, 0);
    int shown = metal_video_try_submit(buffer);
    CVPixelBufferRelease(buffer);
    return shown;
}

// Playback, so sound plays with the ringer switch off, as other streaming
// apps do, and mixes with nothing.
#import <AVFoundation/AVFoundation.h>
void us_ios_audio_session(void) {
    AVAudioSession *session = [AVAudioSession sharedInstance];
    [session setCategory:AVAudioSessionCategoryPlayback mode:AVAudioSessionModeDefault options:0 error:nil];
    [session setPreferredIOBufferDuration:0.005 error:nil];
    [session setActive:YES error:nil];
}
