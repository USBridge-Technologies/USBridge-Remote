package controller

import (
	"sync"
	"sync/atomic"

	"usbridge-client/internal/gui/touchctl"
	"usbridge-client/internal/platform"
	"usbridge-client/internal/service"

	"fyne.io/fyne/v2"
	"github.com/sirupsen/logrus"
)

// The game controls overlay (touchctl) on phones and tablets. The video is
// a native surface above every Fyne object, so the controls are drawn by a
// native layer above it (touch_overlay_android.go / touch_overlay_ios.go),
// which also owns every touch in the video rect while the overlay is on:
// presses on controls and the free area both come back through
// deliverTouchOverlayEvent into the engine. Nothing here touches the
// renderer, so the overlay costs the video path nothing.

const touchOverlayLibraryKey = "touch_overlay_library"

// touchPadID is the overlay's virtual pad in the shared slot table.
const touchPadID = "touch-overlay"

type gameOverlayState struct {
	mu        sync.Mutex
	engine    *touchctl.Engine
	vw        atomic.Pointer[VideoWidget] // read by the sink under the engine lock
	enabled   bool
	suspended uint8 // touchSuspend* reasons the native layer is hidden for
	shown     bool // native layer currently up
	layout    touchctl.Layout
	rect      [4]int
	padSlot   int
	padEpoch  uint64
	padActive bool
}

var gameOverlay gameOverlayState

// TouchOverlaySupported reports whether this build has the native layer.
func TouchOverlaySupported() bool { return touchOverlayNativeSupported }

func loadTouchLibrary() touchctl.Library {
	app := fyne.CurrentApp()
	if app == nil {
		return touchctl.ParseLibrary("")
	}
	return touchctl.ParseLibrary(app.Preferences().String(touchOverlayLibraryKey))
}

func saveTouchLibrary(lib touchctl.Library) {
	if app := fyne.CurrentApp(); app != nil {
		app.Preferences().SetString(touchOverlayLibraryKey, lib.String())
	}
}

// TouchOverlayEnabled reports whether the overlay is switched on.
func (vw *VideoWidget) TouchOverlayEnabled() bool {
	gameOverlay.mu.Lock()
	defer gameOverlay.mu.Unlock()
	return gameOverlay.enabled && gameOverlay.vw.Load() == vw
}

// SetTouchOverlayEnabled shows or hides the game controls for this stream.
func (vw *VideoWidget) SetTouchOverlayEnabled(on bool) {
	g := &gameOverlay
	g.mu.Lock()
	if on {
		if g.engine == nil {
			g.engine = touchctl.NewEngine(&overlaySink{})
		}
		g.vw.Store(vw)
		g.layout = loadTouchLibrary().ActiveFor(videoHostScope())
		g.engine.SetLayout(g.layout)
		g.enabled = true
		logrus.Infof("🎮 [TouchOverlay] on, layout %q", g.layout.Name)
	} else {
		g.enabled = false
		if g.engine != nil {
			g.engine.ReleaseAll()
		}
		g.releasePadSlot()
		logrus.Info("🎮 [TouchOverlay] off")
	}
	g.mu.Unlock()
	g.sync()
	fyne.Do(vw.updateNativeViewportAndCursor) // virtual cursor follows touchOverlayHidesCursor
}

// touchOverlayHidesCursor: the overlay drives the mouse itself (free-area
// modes), so the client's virtual cursor stays hidden while it is on.
func touchOverlayHidesCursor() bool {
	gameOverlay.mu.Lock()
	defer gameOverlay.mu.Unlock()
	return gameOverlay.enabled
}

// TouchOverlayLayout is the layout in use (for the picker / editor).
func (vw *VideoWidget) TouchOverlayLayout() touchctl.Layout {
	gameOverlay.mu.Lock()
	defer gameOverlay.mu.Unlock()
	if gameOverlay.layout.ID == "" {
		return loadTouchLibrary().ActiveFor(videoHostScope())
	}
	return gameOverlay.layout.Clone()
}

// SelectTouchOverlayLayout makes id this host's layout and applies it.
func (vw *VideoWidget) SelectTouchOverlayLayout(id string) {
	lib := loadTouchLibrary()
	l, ok := lib.Find(id)
	if !ok {
		return
	}
	if host := videoHostScope(); host != "" {
		lib.Active[host] = id
		saveTouchLibrary(lib)
	}
	vw.applyTouchOverlayLayout(l)
}

// SaveTouchOverlayLayout stores l (a preset becomes a user copy), selects
// it for this host and returns the saved id.
func (vw *VideoWidget) SaveTouchOverlayLayout(l touchctl.Layout) string {
	lib := loadTouchLibrary()
	id := lib.Save(l)
	if host := videoHostScope(); host != "" {
		lib.Active[host] = id
	}
	saveTouchLibrary(lib)
	if saved, ok := lib.Find(id); ok {
		vw.applyTouchOverlayLayout(saved)
	}
	return id
}

// DeleteTouchOverlayLayout removes a user layout.
func (vw *VideoWidget) DeleteTouchOverlayLayout(id string) {
	lib := loadTouchLibrary()
	lib.Delete(id)
	saveTouchLibrary(lib)
	vw.applyTouchOverlayLayout(lib.ActiveFor(videoHostScope()))
}

// TouchOverlayLayouts lists user layouts then presets.
func TouchOverlayLayouts() []touchctl.Layout { return loadTouchLibrary().All() }

func (vw *VideoWidget) applyTouchOverlayLayout(l touchctl.Layout) {
	g := &gameOverlay
	g.mu.Lock()
	l.Normalize()
	g.layout = l
	if g.engine != nil {
		g.engine.SetLayout(l)
	}
	shown := g.shown
	g.mu.Unlock()
	if shown {
		touchOverlayNativeSetLayout(l.RenderJSON())
	}
}

// Reasons the native layer is hidden while the overlay stays switched on.
const (
	touchSuspendOccluded uint8 = 1 << iota // video hidden, or a Fyne popup over it
	touchSuspendEditor                     // layout editor open
)

// suspendTouchOverlay hides (or re-shows) the native layer for one reason
// without switching the overlay off.
func suspendTouchOverlay(reason uint8, on bool) {
	g := &gameOverlay
	g.mu.Lock()
	next := g.suspended &^ reason
	if on {
		next |= reason
	}
	if next == g.suspended {
		g.mu.Unlock()
		return
	}
	if next != 0 && g.suspended == 0 && g.engine != nil {
		g.engine.ReleaseAll()
	}
	g.suspended = next
	g.mu.Unlock()
	g.sync()
}

// updateTouchOverlayRect follows the video surface (px in the activity /
// root view). Called from the platform's video-frame sync.
func updateTouchOverlayRect(x, y, w, h int) {
	g := &gameOverlay
	g.mu.Lock()
	r := [4]int{x, y, w, h}
	changed := r != g.rect
	g.rect = r
	shown := g.shown
	g.mu.Unlock()
	if changed && shown {
		touchOverlayNativeSetRect(x, y, w, h)
	}
	// Switched on before the video had a rect: show it now.
	g.sync()
}

// sync brings the native layer in line with enabled/suspended.
func (g *gameOverlayState) sync() {
	g.mu.Lock()
	want := g.enabled && g.suspended == 0 && g.rect[2] > 0 && g.rect[3] > 0
	if want == g.shown {
		g.mu.Unlock()
		return
	}
	g.shown = want
	json := g.layout.RenderJSON()
	r := g.rect
	g.mu.Unlock()
	if want {
		touchOverlayNativeShow(json, r[0], r[1], r[2], r[3])
	} else {
		touchOverlayNativeHide()
	}
}

// deliverTouchOverlayEvent is the native layer's touch callback. x/y and
// the view size are dp; ctl is the native hit test on down (-1 = free area).
func deliverTouchOverlayEvent(id, phase int, x, y float64, ctl int, viewW, viewH float64) {
	g := &gameOverlay
	g.mu.Lock()
	e := g.engine
	on := g.enabled
	g.mu.Unlock()
	if e == nil || !on {
		return
	}
	e.SetViewSize(viewW, viewH)
	e.Touch(id, phase, x, y, ctl)
}

// OnTouchOverlayMenu opens the layout menu (pick / edit a profile). The
// main window sets it; the overlay's menu button calls it on a long press.
var OnTouchOverlayMenu func()

func requestTouchOverlayMenu() {
	if cb := OnTouchOverlayMenu; cb != nil {
		fyne.Do(cb)
	}
}

// releaseTouchOverlayInput unsticks everything when the stream stops or
// the app goes to the background.
func releaseTouchOverlayInput() {
	g := &gameOverlay
	g.mu.Lock()
	e := g.engine
	g.mu.Unlock()
	if e != nil {
		e.ReleaseAll()
	}
}

// overlaySink feeds engine output into the active stream through the same
// queue as the keyboard and mouse, so ordering with other input holds.
type overlaySink struct{}

func (overlaySink) target() (*VideoWidget, service.MoonlightInputSender) {
	vw := gameOverlay.vw.Load()
	if vw == nil {
		return nil, nil
	}
	mi := vw.moonlightInput()
	if mi == nil || !mi.IsInputActive() {
		return vw, nil
	}
	return vw, mi
}

func (s overlaySink) Key(vk int16, down bool, mods int8) {
	vw, mi := s.target()
	if mi == nil {
		return
	}
	action := service.LiKeyActionUp
	if down {
		vw.moonlightTrackKeyDown(vk)
		action = service.LiKeyActionDown
	} else {
		vw.moonlightTrackKeyUp(vk)
	}
	vw.enqueueSend(func() { mi.SendMoonlightKey(vk, action, mods) })
}

func (s overlaySink) MouseButton(b touchctl.Mouse, down bool) {
	vw, mi := s.target()
	if mi == nil {
		return
	}
	action := service.LiMouseButtonRelease
	if down {
		action = service.LiMouseButtonPress
	}
	vw.enqueueSend(func() { mi.SendMoonlightMouseButton(action, int(b)) })
}

func (s overlaySink) Scroll(clicks int) {
	if vw, mi := s.target(); mi != nil {
		vw.enqueueMouseScroll(clicks)
	}
}

func (s overlaySink) MouseMove(dx, dy int) {
	vw, mi := s.target()
	if mi == nil {
		return
	}
	x, y := int16(clamp(dx, -32767, 32767)), int16(clamp(dy, -32767, 32767))
	vw.enqueueSend(func() { mi.SendMoonlightMouseMove(x, y) })
}

func (s overlaySink) MouseAbs(nx, ny float64) {
	vw, mi := s.target()
	if mi == nil {
		return
	}
	x, y := vw.PositionToAbsolute(float32(nx)*vw.touchpadSizeW, float32(ny)*vw.touchpadSizeH)
	vw.SendAbsolutePosition(x, y, true)
}

func (s overlaySink) Pad(p touchctl.PadState) {
	vw, mi := s.target()
	if mi == nil {
		return
	}
	g := &gameOverlay
	slots := sharedPadSlots.Load()
	if slots == nil {
		slots = &fallbackPadSlots
	}
	neutral := p == (touchctl.PadState{})
	if !g.padActive {
		if neutral {
			return
		}
		slot, ok := slots.assign(touchPadID)
		if !ok {
			return
		}
		g.padSlot, g.padActive = slot, true
	}
	slot, mask := uint16(g.padSlot), slots.mask()
	if epoch := service.MoonlightStreamEpoch(); g.padEpoch != epoch {
		g.padEpoch = epoch
		vw.enqueueSend(func() {
			mi.SendMoonlightControllerArrival(slot, mask, platform.MoonlightCtypeXbox, 0xFFFF, 0)
		})
	}
	vw.enqueueSend(func() {
		mi.SendMoonlightControllerEvent(slot, mask, p.Buttons, p.LT, p.RT, p.LX, p.LY, p.RX, p.RY)
	})
}

// releasePadSlot frees the virtual pad's controller number (after
// ReleaseAll sent it neutral).
func (g *gameOverlayState) releasePadSlot() {
	if !g.padActive {
		return
	}
	g.padActive = false
	if slots := sharedPadSlots.Load(); slots != nil {
		slots.release(touchPadID)
	}
	fallbackPadSlots.release(touchPadID)
}

// fallbackPadSlots is used before any DiskWidget exists (it owns the
// physical pads' table).
var fallbackPadSlots gamepadSlots
