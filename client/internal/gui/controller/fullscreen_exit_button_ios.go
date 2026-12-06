//go:build ios

package controller

/*
#cgo CFLAGS: -x objective-c
#cgo LDFLAGS: -framework UIKit

extern void usbridgeFullscreenExitButton(int on);
*/
import "C"

// setNativeFullscreenExitButton shows or hides a UIKit exit button over
// everything while fullscreen is up; iOS has no Back key.
func setNativeFullscreenExitButton(on bool) {
	v := C.int(0)
	if on {
		v = 1
	}
	C.usbridgeFullscreenExitButton(v)
}
