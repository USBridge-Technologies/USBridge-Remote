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

void us_ios_video_place(int x, int y, int w, int h);
void us_ios_video_look(float zoom, float pan_x, float pan_y, float cursor_x, float cursor_y, int cursor_on);
void us_ios_video_hide(int hidden);

// Of the decoder, in moonlight_cgo_apple.go.
extern void vt_set_background(int on);

static void us_watch_background(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
        [center addObserverForName:UIApplicationDidEnterBackgroundNotification object:nil queue:nil usingBlock:^(NSNotification *note) { vt_set_background(1); }];
        [center addObserverForName:UIApplicationWillEnterForegroundNotification object:nil queue:nil usingBlock:^(NSNotification *note) { vt_set_background(0); }];
    });
}

int us_ios_video_create(int x, int y, int w, int h) {
    g_us_scale = us_scale();
    us_watch_background();
    float s = (float)g_us_scale;
    // The screen stays on, and the decoder at full speed, while it streams.
    set_streaming_active(1);
    int ok = metal_video_create(0, x / s, y / s, w / s, h / s);
    us_ios_video_look(1, 0, 0, 0, 0, 0);
    us_ios_video_hide(0);
    us_ios_video_place(x, y, w, h);
    if (!ok) set_streaming_active(0);
    return ok;
}

// What is seen of the picture. Main thread only.
static CGRect  g_us_area;                          // the view, in points of the window
static CGRect  g_us_part = {{0, 0}, {1, 1}};       // of each frame
static CGFloat g_us_zoom = 1;
static CGPoint g_us_pan, g_us_cursor;              // points; parts of the frame
static BOOL    g_us_cursor_on, g_us_hidden;

static void us_look(void) {
    if (!g_view || !g_layer) return;
    CGRect area = g_us_area, part = g_us_part;
    CGSize size = CGSizeMake(area.size.width * g_us_zoom, area.size.height * g_us_zoom);
    CGPoint middle = CGPointMake(CGRectGetMidX(area) + g_us_pan.x, CGRectGetMidY(area) + g_us_pan.y);
    metal_video_update_layout(area.origin.x, area.origin.y, area.size.width, area.size.height, middle.x - size.width / 2, middle.y - size.height / 2, size.width, size.height);
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    g_layer.contentsRect = part;
    [CATransaction commit];

    BOOL shown = g_us_cursor_on && !g_us_hidden;
    CGFloat wide = g_lastW * part.size.width, high = g_lastH * part.size.height;
    if (wide <= 0 || high <= 0) {
        // Where the cursor is depends on the first frame.
        if (shown) dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 100 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{ us_look(); });
        return;
    }
    CGFloat fit = MIN(size.width / wide, size.height / high);
    CGPoint at = CGPointMake(middle.x + ((g_us_cursor.x - part.origin.x) / part.size.width - 0.5) * wide * fit, middle.y + ((g_us_cursor.y - part.origin.y) / part.size.height - 0.5) * high * fit);
    metal_video_update_cursor(at.x, at.y, shown);
}

static void us_on_main(dispatch_block_t block) {
    if ([NSThread isMainThread]) block(); else dispatch_async(dispatch_get_main_queue(), block);
}

void us_ios_video_place(int x, int y, int w, int h) {
    CGFloat s = g_us_scale;
    us_on_main(^{ g_us_area = CGRectMake(x / s, y / s, w / s, h / s); us_look(); });
}

// The part of each frame that is shown.
void us_ios_video_cut(float x, float y, float w, float h) {
    us_on_main(^{ g_us_part = CGRectMake(x, y, w, h); us_look(); });
}

// The pan is in pixels, the cursor in parts of the frame.
void us_ios_video_look(float zoom, float pan_x, float pan_y, float cursor_x, float cursor_y, int cursor_on) {
    CGFloat s = g_us_scale;
    us_on_main(^{
        g_us_zoom = zoom;
        g_us_pan = CGPointMake(pan_x / s, pan_y / s);
        g_us_cursor = CGPointMake(cursor_x, cursor_y);
        g_us_cursor_on = cursor_on != 0;
        us_look();
    });
}

void us_ios_video_hide(int hidden) {
    metal_video_set_hidden(hidden);
    us_on_main(^{ g_us_hidden = hidden != 0; us_look(); });
}

// They are told from the corner of the view; the renderer wants them from the
// corner of the window.
void us_ios_video_set_holes(const int *xywhr, int n) {
    NSData *told = [NSData dataWithBytes:xywhr length:n > 0 ? (size_t)n * 5 * sizeof(int) : 0];
    CGFloat s = g_us_scale;
    us_on_main(^{
        const int *from = told.bytes;
        float *points = calloc(n > 0 ? (size_t)n * 5 : 1, sizeof(float));
        for (int i = 0; i < n * 5; i++) points[i] = from[i] / s;
        for (int i = 0; i < n; i++) {
            points[i * 5] += g_us_area.origin.x;
            points[i * 5 + 1] += g_us_area.origin.y;
        }
        metal_video_set_holes(points, n);
        free(points);
    });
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
