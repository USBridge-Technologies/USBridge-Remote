package view

import (
	"sync/atomic"

	"fyne.io/fyne/v2"

	"usbridge-client/internal/platform"
)

// CompactLayoutWidth is the canvas-width breakpoint below which the app
// switches to its compact/mobile layout (narrower dialogs, top-anchored
// popups, footer QR row, etc.) regardless of what device it thinks it's
// running on. Matches common small-viewport breakpoints (Material Design's
// "compact" window class cuts off at 600dp).
const CompactLayoutWidth float32 = 600

// IsMobile is true on a real phone/tablet, or when ForceMobileDesign is on
// so the desktop build can preview the mobile layout. A phone in desktop
// mode (Samsung DeX) gets the desktop layout: see ApplyDesktopMode.
func IsMobile() bool {
	return ForceMobileDesign || (fyne.CurrentDevice().IsMobile() && !desktopLayout.Load())
}

// desktopLayout is the desktop mode the current UI was built for. It
// follows platform.DesktopMode only through ApplyDesktopMode, so a screen
// never mixes the two layouts.
var desktopLayout atomic.Bool

// ApplyDesktopMode takes the phone's current desktop mode (DeX) or a wide
// window for the layout, to be followed by building the UI. It reports
// whether that changed the layout.
func ApplyDesktopMode() bool {
	on := WantsDesktopLayout()
	return desktopLayout.Swap(on) != on
}

// WantsDesktopLayout reports whether a phone or tablet should show the
// desktop layout now: in DeX, or in a window wide enough for it (a tablet,
// a resized window). A phone, even in landscape, stays below the width.
func WantsDesktopLayout() bool {
	return platform.DesktopMode() || wideWindow.Load()
}

// Window width, in Fyne units, from which a phone or tablet gets the
// desktop layout, and below which it goes back (apart, so a window resized
// around the edge does not flip back and forth).
const (
	desktopLayoutMinWidth  float32 = 1000
	desktopLayoutExitWidth float32 = 900
)

var wideWindow atomic.Bool

// NoteWindowWidth records the window width for WantsDesktopLayout on a
// phone or tablet. It reports whether the wide-window bit changed.
func NoteWindowWidth(width float32) bool {
	if !fyne.CurrentDevice().IsMobile() || width <= 0 {
		return false
	}
	wide := wideWindow.Load()
	switch {
	case !wide && width >= desktopLayoutMinWidth:
		wide = true
	case wide && width < desktopLayoutExitWidth:
		wide = false
	default:
		return false
	}
	wideWindow.Store(wide)
	return true
}

// landscapeCanvas is 1 when the last noted window canvas is wider than tall.
// Updated from MainWindow's resize guard so connected chrome can reflow
// without a full UI reload.
var landscapeCanvas atomic.Bool

// IsLandscape is true when the window canvas is wider than it is tall
// (phone rotated, or a landscape phone-preview frame).
func IsLandscape() bool {
	return landscapeCanvas.Load()
}

// NoteCanvasSize records the latest window/canvas size for IsLandscape.
// Returns whether the landscape bit changed.
func NoteCanvasSize(size fyne.Size) (changed bool) {
	next := size.Width > size.Height && size.Width > 0 && size.Height > 0
	prev := landscapeCanvas.Swap(next)
	return prev != next
}

// UseCompactLayout reports whether the UI should use its compact/mobile
// layout: ForceMobileDesign, a real mobile device, or a narrow canvas
// (below CompactLayoutWidth). Canvas width still matters for a desktop
// browser resized small, where Fyne's wasm IsMobile() is a one-time
// user-agent sniff and never updates.
func UseCompactLayout(canvasWidth float32) bool {
	return IsMobile() || canvasWidth < CompactLayoutWidth
}
