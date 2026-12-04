//go:build ios

package controller

/*
#cgo CFLAGS: -x objective-c
#cgo LDFLAGS: -framework UIKit -framework QuartzCore
#include <stdlib.h>

void touchOverlayIOSShow(const char *json, float x, float y, float w, float h);
void touchOverlayIOSSetLayout(const char *json);
void touchOverlayIOSSetRect(float x, float y, float w, float h);
void touchOverlayIOSHide(void);
*/
import "C"

import "unsafe"

const touchOverlayNativeSupported = true

//export touchOverlayEventFromObjC
func touchOverlayEventFromObjC(id, phase C.int, x, y C.float, ctl C.int, viewW, viewH C.float) {
	deliverTouchOverlayEvent(int(id), int(phase), float64(x), float64(y), int(ctl), float64(viewW), float64(viewH))
}

//export touchOverlayMenuFromObjC
func touchOverlayMenuFromObjC() { requestTouchOverlayMenu() }

// The rect is in UIWindow points (Fyne dp), like the Metal overlay's clip.

func touchOverlayNativeShow(json string, x, y, w, h int) {
	cj := C.CString(json)
	defer C.free(unsafe.Pointer(cj))
	C.touchOverlayIOSShow(cj, C.float(x), C.float(y), C.float(w), C.float(h))
}

func touchOverlayNativeSetLayout(json string) {
	cj := C.CString(json)
	defer C.free(unsafe.Pointer(cj))
	C.touchOverlayIOSSetLayout(cj)
}

func touchOverlayNativeSetRect(x, y, w, h int) {
	C.touchOverlayIOSSetRect(C.float(x), C.float(y), C.float(w), C.float(h))
}

func touchOverlayNativeHide() { C.touchOverlayIOSHide() }
