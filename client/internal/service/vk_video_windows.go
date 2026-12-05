//go:build windows && cgo

package service

/*
// vulkan-1.dll is the loader the GPU driver installs, never bundled: linked
// -Bdynamic against its import library while the rest of the exe is -static.
#cgo LDFLAGS: -Wl,-Bdynamic -lvulkan-1 -Wl,-Bstatic -lgdi32 -luser32

#include <stdint.h>

// Implemented in vk_video_impl_windows.c.
extern int  vk_video_is_active(void);
extern int  vk_video_try_submit(uint8_t *rgba, int width, int height, int stride);
extern int  vk_video_create(uintptr_t parent_hwnd, int x, int y, int w, int h, int vsync);
extern void vk_video_update_frame(int x, int y, int w, int h);
extern void vk_video_destroy(void);
extern void vk_video_get_stats(long long *rendered, long long *submitted,
                               float *fps, int *fps_ready,
                               int *first_frame, int *fw, int *fh,
                               float *max_gap_ms);
extern void vk_video_clear_pending_stats(void);
extern void vk_video_get_diag(long long *hb, int *stage);
extern void vk_video_get_gpu_name(char *out, int out_len);
extern void vk_video_set_hidden(int hidden);
extern void vk_video_set_hide_cursor(int hide);
extern void vk_video_set_holes(const int *xywhr, int n);
extern void vk_video_bring_to_top(void);
extern void vk_video_reregister_raw_input(void);
extern int  vk_video_next_event(int *type_out, int *x_out, int *y_out, int *btn_out);
extern int  vk_video_create_standalone(uintptr_t hint_hwnd, int vsync);
extern int  vk_video_next_key_event(int *type_out, int *vk_out);
extern void vk_video_get_dst_size(int *w, int *h);
extern void vk_video_get_video_dest(int *dx, int *dy, int *dw, int *dh, int *sw, int *sh);

extern void goVKLog(char *msg, int level);
*/
import "C"

import (
	"unsafe"

	"github.com/sirupsen/logrus"
)

//export goVKLog
func goVKLog(msg *C.char, level C.int) {
	text := C.GoString(msg)
	switch int(level) {
	case 1:
		logrus.Warnf("[Vulkan/Win] %s", text)
	case 2:
		logrus.Errorf("[Vulkan/Win] %s", text)
	default:
		logrus.Infof("[Vulkan/Win] %s", text)
	}
}

func VKVideoIsActive() bool {
	return C.vk_video_is_active() != 0
}

// VKVideoTrySubmit submits an RGBA frame to the Vulkan render thread.
func VKVideoTrySubmit(rgba []byte, width, height, stride int) bool {
	if len(rgba) == 0 {
		return false
	}
	return C.vk_video_try_submit(
		(*C.uint8_t)(unsafe.Pointer(&rgba[0])),
		C.int(width), C.int(height), C.int(stride),
	) != 0
}

// VKVideoCreate initialises the Vulkan child-window renderer.
// vsync selects the swapchain present mode: true prefers MAILBOX/FIFO_RELAXED/FIFO
// (tear-free, still non-blocking so it can't deadlock Fyne's message pump the way
// FIFO alone historically did), false prefers IMMEDIATE (lowest latency, may tear).
// Returns false if Vulkan is unavailable; caller should fall back to GDI.
func VKVideoCreate(hwnd uintptr, x, y, w, h int, vsync bool) bool {
	v := C.int(0)
	if vsync {
		v = 1
	}
	return C.vk_video_create(C.uintptr_t(hwnd), C.int(x), C.int(y), C.int(w), C.int(h), v) != 0
}

var vkOverlayLastX, vkOverlayLastY, vkOverlayLastW, vkOverlayLastH int

// VKVideoUpdateFrame repositions the child HWND overlay.
func VKVideoUpdateFrame(x, y, w, h int) {
	if x == vkOverlayLastX && y == vkOverlayLastY && w == vkOverlayLastW && h == vkOverlayLastH {
		return
	}
	vkOverlayLastX, vkOverlayLastY, vkOverlayLastW, vkOverlayLastH = x, y, w, h
	C.vk_video_update_frame(C.int(x), C.int(y), C.int(w), C.int(h))
}

func VKVideoResetLastFrame() {
	vkOverlayLastX, vkOverlayLastY, vkOverlayLastW, vkOverlayLastH = 0, 0, 0, 0
}

func VKVideoDestroy() {
	C.vk_video_destroy()
}

// VKVideoStats mirrors GLVideoStats for the Vulkan render thread.
type VKVideoStats struct {
	Rendered   int64
	Submitted  int64
	FPS        float32
	FPSReady   bool
	FirstFrame bool
	FW, FH     int
	MaxGapMs   float32
}

func VKVideoGetStats() VKVideoStats {
	var r, s C.longlong
	var fp, mgap C.float
	var fpsr, ff, fw, fh C.int
	C.vk_video_get_stats(&r, &s, &fp, &fpsr, &ff, &fw, &fh, &mgap)
	return VKVideoStats{
		Rendered:   int64(r),
		Submitted:  int64(s),
		FPS:        float32(fp),
		FPSReady:   fpsr != 0,
		FirstFrame: ff != 0,
		FW:         int(fw),
		FH:         int(fh),
		MaxGapMs:   float32(mgap),
	}
}

func VKVideoClearPendingStats() {
	C.vk_video_clear_pending_stats()
}

// VKVideoGetDiag returns the render-thread heartbeat counter and current stage code.
// Stage codes: 0=idle 1=got-frame 2=staging 3=acquire 4=fence-wait 5=queue-submit 6=present 7=recreate
func VKVideoGetDiag() (hb int64, stage int) {
	var h C.longlong
	var s C.int
	C.vk_video_get_diag(&h, &s)
	return int64(h), int(s)
}

// VKVideoGetGPUName returns the active Vulkan physical device's name (e.g.
// "NVIDIA GeForce RTX 4080"), for Net Graph's GPU line. ok is false before
// any device has been selected (no stream started this session yet).
func VKVideoGetGPUName() (string, bool) {
	buf := make([]C.char, 256)
	C.vk_video_get_gpu_name(&buf[0], C.int(len(buf)))
	name := C.GoString(&buf[0])
	return name, name != ""
}

// VKVideoBringToTop re-asserts HWND_TOPMOST on the Vulkan overlay window.
// Must be called after any RequestFocus/glfwFocusWindow that can promote the Fyne
// window above the overlay inside the TOPMOST Z-order layer.
func VKVideoBringToTop() {
	C.vk_video_bring_to_top()
}

// VKVideoReregisterRawInput restores the overlay's Raw Input mouse registration
// after Capture mode's own registration was removed (see the C comment).
func VKVideoReregisterRawInput() {
	C.vk_video_reregister_raw_input()
}

// VKVideoSetHidden hides (hidden=true) or shows (hidden=false) the overlay without
// destroying it. Called when a Fyne menu/popup opens or closes so the native overlay
// doesn't paint over Fyne's own UI — mirrors macOS MetalVideoSetHidden.
func VKVideoSetHidden(hidden bool) {
	h := C.int(0)
	if hidden {
		h = 1
	}
	C.vk_video_set_hidden(h)
}

// SetNativeVideoHideCursor hides or shows the local OS cursor over the Windows
// video overlay (used on hardware KVMs when Show Mouse is toggled off).
func SetNativeVideoHideCursor(hide bool) {
	h := C.int(0)
	if hide {
		h = 1
	}
	C.vk_video_set_hide_cursor(h)
}

// VKVideoSetHoles cuts rounded rects (overlay-window pixels, [x,y,w,h,radius]
// each) out of the Vulkan overlay window so Fyne menus underneath show through
// while the rest of the video keeps playing. nil/empty clears every hole.
func VKVideoSetHoles(holes [][5]int) {
	if len(holes) == 0 {
		C.vk_video_set_holes(nil, 0)
		return
	}
	flat := make([]C.int, 0, len(holes)*5)
	for _, h := range holes {
		flat = append(flat, C.int(h[0]), C.int(h[1]), C.int(h[2]), C.int(h[3]), C.int(h[4]))
	}
	C.vk_video_set_holes(&flat[0], C.int(len(holes)))
}

// VKVideoCreateStandalone creates a standalone fullscreen Vulkan window covering
// the monitor nearest to hintHWND (the client window). hintHWND may be 0, in
// which case the primary monitor is used. The window captures keyboard focus
// directly. Use this instead of VKVideoCreate when entering fullscreen without
// a Fyne window. See VKVideoCreate's doc comment for what vsync selects.
func VKVideoCreateStandalone(hintHWND uintptr, vsync bool) bool {
	v := C.int(0)
	if vsync {
		v = 1
	}
	return C.vk_video_create_standalone(C.uintptr_t(hintHWND), v) != 0
}

// VKVideoNextKeyEvent drains one pending keyboard event from the standalone VK window.
// Returns (type, vkCode, ok). type: 1=keydown, 2=keyup. vkCode is a Win32 Virtual Key.
// Safe to call from any goroutine.
func VKVideoNextKeyEvent() (typ, vkCode int, ok bool) {
	var t, v C.int
	r := C.vk_video_next_key_event(&t, &v)
	return int(t), int(v), r != 0
}

// VKVideoGetDstSize returns the current VK window dimensions in physical pixels.
// In standalone mode this equals the chosen monitor's resolution.
func VKVideoGetDstSize() (w, h int) {
	var cw, ch C.int
	C.vk_video_get_dst_size(&cw, &ch)
	return int(cw), int(ch)
}

func nativeVideoDestRect() (NativeVideoDest, bool) {
	var dx, dy, dw, dh, sw, sh C.int
	C.vk_video_get_video_dest(&dx, &dy, &dw, &dh, &sw, &sh)
	if int(dw) <= 0 || int(dh) <= 0 {
		return NativeVideoDest{}, false
	}
	return NativeVideoDest{DX: int(dx), DY: int(dy), DW: int(dw), DH: int(dh), SW: int(sw), SH: int(sh)}, true
}

// VKVideoNextEvent drains one pending pointer event from the Vulkan overlay window.
// Returns (type, x, y, button, ok). Types: 1=motion 2=button-press 3=button-release.
// Buttons: 1=left 2=middle 3=right 4=wheel-up 5=wheel-down.
// Safe to call from any goroutine.
func VKVideoNextEvent() (typ, x, y, button int, ok bool) {
	var t, ex, ey, btn C.int
	r := C.vk_video_next_event(&t, &ex, &ey, &btn)
	return int(t), int(ex), int(ey), int(btn), r != 0
}
