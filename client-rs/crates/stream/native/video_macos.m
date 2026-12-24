// Puts the Metal renderer of the Go client (metal_video_impl_darwin.m) in a
// winit window. It works in points with a top-left origin, as Fyne does; Rust
// works in physical pixels. Pointer events it reports wait in a queue Rust
// polls, as on Windows.
#import <AppKit/AppKit.h>
#import <CoreVideo/CoreVideo.h>
#include <pthread.h>
#include <stdint.h>

extern int  metal_video_create(uintptr_t window, float x, float y, float w, float h);
extern void metal_video_update_frame(float x, float y, float w, float h);
extern void metal_video_set_holes(const float *xywhr, int n);
extern void metal_video_set_mouse_callback(void (*cb)(int typ, float x, float y, int btn));
extern void metal_fsr_set_shader_source(const char *src);

static double g_scale = 1.0;

static double scale_of(NSView *view) {
    double scale = view.window ? view.window.backingScaleFactor : NSScreen.mainScreen.backingScaleFactor;
    return scale > 0 ? scale : 1.0;
}

static void on_main(dispatch_block_t block) {
    if ([NSThread isMainThread]) block(); else dispatch_sync(dispatch_get_main_queue(), block);
}

// The renderer flips y for an unflipped content view, as GLFW's is; winit's
// is flipped, so the flip is undone first. Points in, points out.
static float renderer_y(NSView *view, float y, float h) {
    NSView *content = view.window.contentView ?: view;
    return content.isFlipped ? (float)content.bounds.size.height - y - h : y;
}

#define QUEUE 512
typedef struct { int kind, x, y, button; } us_mouse_event;
static us_mouse_event g_queue[QUEUE];
static int g_head, g_tail;
static pthread_mutex_t g_lock = PTHREAD_MUTEX_INITIALIZER;

// 1 moved, 2 pressed, 3 released; buttons as on Windows.
static void on_mouse(int kind, float x, float y, int button) {
    us_mouse_event e = { kind, (int)(x * g_scale), (int)(y * g_scale), button };
    pthread_mutex_lock(&g_lock);
    int next = (g_tail + 1) % QUEUE;
    if (next != g_head) {
        g_queue[g_tail] = e;
        g_tail = next;
    }
    pthread_mutex_unlock(&g_lock);
    // The renderer has no release for the wheel; Rust expects one.
    if (kind == 2 && button >= 4 && button <= 7) on_mouse(3, x, y, button);
}

int us_mac_video_next_event(int *kind, int *x, int *y, int *button) {
    pthread_mutex_lock(&g_lock);
    int found = g_head != g_tail;
    if (found) {
        us_mouse_event e = g_queue[g_head];
        g_head = (g_head + 1) % QUEUE;
        *kind = e.kind; *x = e.x; *y = e.y; *button = e.button;
    }
    pthread_mutex_unlock(&g_lock);
    return found;
}

int us_mac_video_create(uintptr_t ns_view, int x, int y, int w, int h, const char *fsr_shader) {
    if (!ns_view) return 0;
    metal_fsr_set_shader_source(fsr_shader);
    __block uintptr_t window = 0;
    __block float top = 0;
    on_main(^{
        NSView *view = (__bridge NSView *)(void *)ns_view;
        window = (uintptr_t)(__bridge void *)view.window;
        g_scale = scale_of(view);
        top = renderer_y(view, y / (float)g_scale, h / (float)g_scale);
    });
    if (!window) return 0;
    pthread_mutex_lock(&g_lock);
    g_head = g_tail = 0;
    pthread_mutex_unlock(&g_lock);
    metal_video_set_mouse_callback(on_mouse);
    float s = (float)g_scale;
    return metal_video_create(window, x / s, top, w / s, h / s);
}

void us_mac_video_place(uintptr_t ns_view, int x, int y, int w, int h) {
    // On the main thread, so the height it reads is the one the renderer uses.
    on_main(^{
        NSView *view = (__bridge NSView *)(void *)ns_view;
        g_scale = scale_of(view);
        float s = (float)g_scale;
        metal_video_update_frame(x / s, renderer_y(view, y / s, h / s), w / s, h / s);
    });
}

void us_mac_video_set_holes(const int *xywhr, int n) {
    float s = (float)g_scale;
    float *points = calloc(n > 0 ? (size_t)n * 5 : 1, sizeof(float));
    for (int i = 0; i < n * 5; i++) points[i] = xywhr[i] / s;
    metal_video_set_holes(points, n);
    free(points);
}

void us_mac_video_stop_events(void) {
    metal_video_set_mouse_callback(NULL);
}

int us_mac_window_of(uintptr_t ns_view, uintptr_t *window) {
    __block uintptr_t found = 0;
    on_main(^{ found = (uintptr_t)(__bridge void *)((__bridge NSView *)(void *)ns_view).window; });
    *window = found;
    return found != 0;
}

extern int metal_video_try_submit(CVImageBufferRef img);

// A picture that did not come from the decoder: RGBA, copied to an
// IOSurface-backed BGRA buffer, as the renderer takes.
int us_mac_video_show(const uint8_t *rgba, int width, int height, int stride) {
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
