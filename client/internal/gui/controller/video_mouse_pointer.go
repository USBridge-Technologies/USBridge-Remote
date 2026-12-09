package controller

import (
	"sync/atomic"
	"time"

	"fyne.io/fyne/v2"
)

// A real mouse on a phone or tablet (Samsung DeX, a Bluetooth mouse): the
// Android Fyne driver (third_party/fyne, USBridge patch) hands hover, wheel
// and, through PrefersMouseEvents, presses on the video to the desktop
// handlers above (MouseIn/MouseMoved/MouseDown/MouseUp/Scrolled). Fingers
// still come as touches and keep their own modes.

// PrefersMouseEvents tells the Android driver to deliver a mouse press on
// the video as MouseDown/MouseUp instead of a touch, in the modes whose
// host side is an absolute pointer: the remote cursor then sits exactly
// under the local one. Before this the press was a touch: in Virtual
// cursor mode a relative trackpad move, and the remote cursor drifted away
// from the DeX pointer until part of the screen was out of reach. Touchpad
// mode keeps the touch path, its host side is relative.
func (t *TouchpadWrapper) PrefersMouseEvents() bool {
	return t.mouseAbsolute()
}

// mouseAbsolute reports whether mouse input drives the remote pointer
// absolutely: Absolute mode, and on a phone or tablet also Virtual cursor
// and Gyro, which send absolute positions too (see mouseTransportType).
// Desktop never has those two modes, so nothing changes there.
func (t *TouchpadWrapper) mouseAbsolute() bool {
	if t.videoWidget.IsAbsoluteLikeInputMode() {
		return true
	}
	return fyne.CurrentDevice().IsMobile() && isVirtualCursorLikeMode(t.videoWidget.GetMouseInputMode())
}

// syncVirtualCursorToMouse puts the local virtual cursor under the mouse
// pointer, so it does not sit somewhere else as a second cursor, and a
// finger picks up from where the mouse left it.
func (t *TouchpadWrapper) syncVirtualCursorToMouse(pos fyne.Position) {
	vw := t.videoWidget
	if !isVirtualCursorLikeMode(vw.GetMouseInputMode()) {
		return
	}
	vw.vcMu.Lock()
	cw, ch := vw.contentRectW, vw.contentRectH
	if cw <= 0 || ch <= 0 {
		vw.vcMu.Unlock()
		return
	}
	frameX, frameY, frameW, frameH := vw.getFrameContentRect()
	vw.virtualCursorU = clampFloat((pos.X-vw.contentRectX)/cw, frameX, frameX+frameW)
	vw.virtualCursorV = clampFloat((pos.Y-vw.contentRectY)/ch, frameY, frameY+frameH)
	vw.vcMu.Unlock()
	if !vw.mousePointerActive.Swap(true) {
		vw.updateNativeViewportAndCursor() // hide the virtual cursor
	}
}

// fingerTouched shows the virtual cursor again after mouse use.
func (vw *VideoWidget) fingerTouched() {
	if vw.mousePointerActive.Swap(false) {
		vw.updateNativeViewportAndCursor()
	}
}

// checkMouseConnectedAsync starts the mouse-connected check a mouse event
// found missing, as TouchDown does for a finger. On a phone nothing else
// runs it before the first touch: a DeX mouse moved over the video did
// nothing until the screen was tapped once. Desktop runs it from its own
// overlay events, so this is mobile only.
func (t *TouchpadWrapper) checkMouseConnectedAsync() {
	if !fyne.CurrentDevice().IsMobile() {
		return
	}
	// Hover comes many times a second and each check asks the device over
	// the network: once a second is enough when the mouse really is gone.
	now := time.Now().UnixNano()
	if last := lastMouseEventCheck.Load(); now-last < int64(time.Second) || !lastMouseEventCheck.CompareAndSwap(last, now) {
		return
	}
	if atomic.CompareAndSwapInt32(&touchMouseCheckPending, 0, 1) {
		go func() {
			t.videoWidget.checkMouseConnected()
			atomic.StoreInt32(&touchMouseCheckPending, 0)
		}()
	}
}

var lastMouseEventCheck atomic.Int64

// hardwareKeyCanvas is the Android Fyne canvas (third_party/fyne, USBridge
// patch): physical keyboard keys while no widget is focused.
type hardwareKeyCanvas interface {
	SetOnHardwareKey(down, up func(*fyne.KeyEvent))
}

// attachHardwareKeyboard sends a physical keyboard (DeX, Bluetooth) on a
// phone or tablet to the session as on desktop. Desktop focuses the video
// view and gets KeyDown/KeyUp/TypedRune through it; a phone never focuses
// it (that would fight the soft keyboard), so the keys went nowhere:
// letters typed nothing on the host. Fyne Entries that have focus (dialogs)
// still get their keys first.
func (vw *VideoWidget) attachHardwareKeyboard(window fyne.Window) {
	if window == nil || !fyne.CurrentDevice().IsMobile() {
		return
	}
	c := window.Canvas()
	hk, ok := c.(hardwareKeyCanvas)
	if !ok {
		return
	}
	hk.SetOnHardwareKey(vw.handlePhysicalKeyDown, vw.handlePhysicalKeyUp)
	// Characters (Characters mode, the client's layout -- Alt+Shift on the
	// phone switches it) come as TypedRune; soft-keyboard runes are already
	// ignored there while the sticky IME owns typing.
	c.SetOnTypedRune(vw.handlePhysicalRunePress)
}
