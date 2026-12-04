//go:build ios

package controller

import (
	"fmt"
	"image"
	"math"
	"time"

	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/gui/view"
	"usbridge-client/internal/service"

	"fyne.io/fyne/v2"
	"github.com/sirupsen/logrus"
)

func (vw *VideoWidget) isNativeVideoActive() bool {
	return service.MetalVideoIsActive()
}

// HandleAppBackgrounded / HandleAppForegrounded: unverified on a real iOS
// device, but the same underlying race is plausible here too -- see
// video_widget_android.go's HandleAppBackgrounded doc comment for the full
// reasoning (iOS's Metal overlay is likewise attached directly to the
// UIWindow, independent of whichever Fyne screen is showing underneath,
// and iOS background execution is throttled similarly to Android's Doze
// without the right entitlements/background modes).
func (vw *VideoWidget) HandleAppBackgrounded() {
	// A hardware keyboard's keys held while the app goes to the background
	// (iPad Cmd+Tab, Android Alt+Tab) never get their KeyUp here: release
	// them on the host, as the desktop version does.
	vw.releaseAllMoonlightKeys()
	if service.MetalVideoIsActive() {
		service.MetalVideoSetHidden(true)
	}
}

func (vw *VideoWidget) HandleAppForegrounded() {
	vw.scheduleVideoReconcile("app-resumed")
	if service.MetalVideoIsActive() {
		fyne.Do(vw.syncMetalOcclusion)
	}
}

// getNativeFPS returns the current Metal render FPS.
func (vw *VideoWidget) getNativeFPS() float64 {
	return service.MetalVideoLastFPS()
}

// getMetalLastFrame is a no-op on iOS (no pause-snapshot path needed).
func (vw *VideoWidget) getMetalLastFrame() *image.RGBA { return nil }

// ensureNativeOverlayOnTop is a no-op on iOS (CALayer z-order is stable).
func (vw *VideoWidget) ensureNativeOverlayOnTop() {}

// startMetalVideoOnWindow creates the Metal CALayer overlay on the key UIWindow.
// On iOS the UIWindow is found internally in C code — no RunNative needed.
func (vw *VideoWidget) startMetalVideoOnWindow(window fyne.Window, fullscreen bool) {
	// Fyne menus no longer hide the video: syncMetalOcclusion cuts their
	// rects out of the Metal overlay instead (see view.OverlayHoleRects).
	view.OnOverlayShow = vw.scheduleMetalOcclusionSync
	view.OnOverlayHide = vw.scheduleMetalOcclusionSync

	var x, y, w, h float32
	if !fullscreen {
		// Get the canvas frame on the main thread where layout is computed.
		// Retry up to 500 ms if layout isn't ready yet (same pattern as Android).
		for attempt := 0; attempt < 5; attempt++ {
			if attempt > 0 {
				time.Sleep(100 * time.Millisecond)
			}
			done := make(chan struct{})
			fyne.Do(func() {
				x, y, w, h = vw.videoCanvasFrame()
				close(done)
			})
			<-done
			if w > 0 && h > 0 {
				break
			}
			logrus.Infof("📱 [Metal/iOS] layout not ready (attempt %d), waiting...", attempt+1)
		}
		logrus.Infof("📱 [Metal/iOS] videoCanvas frame x=%.0f y=%.0f w=%.0f h=%.0f", x, y, w, h)
		if w <= 0 || h <= 0 {
			// Layout not ready yet — create full-window overlay (w=0,h=0 signals
			// full-window in C). updateMetalVideoFrame repositions it once layout
			// is computed in the next render-ticker cycle.
			logrus.Info("📱 [Metal/iOS] layout not ready — creating full-window overlay")
			x, y, w, h = 0, 0, 0, 0
		}
	}

	logrus.Infof("📱 [Metal/iOS] creating overlay (fullscreen=%v)", fullscreen)
	// w=0, h=0 passed to C when fullscreen=true signals full-window mode.
	if !service.MetalVideoCreate(0, x, y, w, h) {
		logrus.Warn("📱 [Metal/iOS] failed to create overlay — Fyne canvas fallback")
		view.OnOverlayShow = nil
		view.OnOverlayHide = nil
		return
	}

	logrus.Info("📱 [Metal/iOS] overlay active")
	service.SetStreamingActive(true) // keep CPU at full performance while streaming
	// A Fyne overlay (popup/menu) already open when Metal starts gets its
	// hole right away so the UI stays on top.
	fyne.Do(func() {
		metalOcclusion.reset()
		vw.syncMetalOcclusion()
	})

	// Upload the arrow cursor image (3× upscaled so it looks sharp on retina).
	go func() {
		pix, cw, ch := iosCursorImagePixels()
		if pix != nil {
			service.MetalVideoSetCursorImage(pix, cw, ch)
		}
	}()

	// Clear the Fyne canvas — Metal overlay now handles rendering.
	fyne.Do(func() {
		if vw.videoCanvas != nil {
			vw.videoCanvas.Image = nil
			vw.videoCanvas.Translucency = 0
			vw.videoCanvas.Refresh()
		}
		if cb := vw.onNativeReady; cb != nil {
			vw.onNativeReady = nil
			cb()
		}
	})
}

// stopMetalVideo destroys the Metal overlay.
func (vw *VideoWidget) stopMetalVideo() {
	vw.onNativeReady = nil
	view.OnOverlayShow = nil
	view.OnOverlayHide = nil
	suspendTouchOverlay(touchSuspendOccluded, true)
	service.MetalVideoDestroy()
	service.SetStreamingActive(false) // restore idle timer
	vw.metalFPSWarned.Store(false)
	vw.wifiHintShown.Store(false)
}

var (
	// Clip rect = widget (touchpad) bounds. Content rect = zoomed/panned video rect.
	lastMetalClipX, lastMetalClipY     float32
	lastMetalClipW, lastMetalClipH     float32
	lastMetalFrameX, lastMetalFrameY   float32
	lastMetalFrameW, lastMetalFrameH   float32
	lastMetalCursorVis                 bool
	lastMetalCursorX, lastMetalCursorY float32
)

// metalVideoTop is the window-absolute Y of the touchpad's top edge, shared
// by the clip (videoWidgetFrame) and the content rect (videoCanvasFrame).
// Both must use the same origin: contentRectY is touchpad-relative, so if the
// clip starts at safeTop+keysH but content at safeTop+pos.Y, content shifts by
// the difference. AbsolutePositionForObject reports ~0 on iOS while the
// keyboard stack is open, which slid the picture up under the special keys
// and left a keysH-tall black strip above the IME.
func (vw *VideoWidget) metalVideoTop() float32 {
	// Metal is on UIWindow (absolute). Fyne canvas Y is InteractiveArea-
	// relative; add safe-top so we do not paint under the notch / over keys.
	safeTop := canvasInteractiveOrigin(vw.parentWindow.Canvas()).Y
	// Mobile keyboard stack: keys live in mainHeaderHost, directly above the
	// touchpad, so their height is the reliable offset.
	if keysH := vw.specialKeysTopInsetDp(); keysH > 0 {
		return safeTop + keysH
	}
	return safeTop + vw.videoContainerOrigin().Y
}

// videoWidgetFrame returns the touchpad widget bounds in window-local dp coordinates.
// This is the visible area the Metal overlay must not overflow.
func (vw *VideoWidget) videoWidgetFrame() (x, y, w, h float32) {
	if vw.container == nil || vw.touchpadWrapper == nil || vw.parentWindow == nil {
		return
	}
	szMain := vw.container.Size()
	canvasH := vw.parentWindow.Canvas().Size().Height
	topOffset := vw.metalVideoTop()
	service.Syslog(fmt.Sprintf("M:cH=%.0f,sH=%.0f,tO=%.0f,ch=%.0f", canvasH, szMain.Height, topOffset, videoChromeBelow()))

	szVideo := vw.touchpadWrapper.Size()
	width := szVideo.Width
	if width <= 0 {
		width = szMain.Width
	}

	if szVideo.Height > 0 {
		return 0, topOffset, width, szVideo.Height
	}

	// Fallback if layout hasn't settled
	clipH := videoClipHeightFromCanvas(topOffset, szVideo.Height, canvasH)
	return 0, topOffset, width, clipH
}

// updateMetalVideoFrame repositions the Metal overlay:
//
//	clip rect   = widget (touchpad) bounds — constrains the visible area.
//	content rect = zoomed/panned video content — may extend outside clip when zoomed.
//
// The Metal C layer uses clipsToBounds on the clip container so the video never
// bleeds over the toolbar or button panel regardless of zoom level.
func (vw *VideoWidget) updateMetalVideoFrame() {
	if !service.MetalVideoIsActive() {
		return
	}
	vw.syncMetalOcclusion()
	vw.maybeShowWiFiInterferenceHint()

	var clipX, clipY, clipW, clipH float32
	var contentX, contentY, contentW, contentH float32

	if vw.isMetalFullscreen.Load() {
		// Fullscreen: clip = entire canvas; content = zoom/pan rect or full canvas.
		// Do NOT use videoWidgetFrame() — it adds a topOffset for the tab bar which
		// shifts the video down and breaks landscape rotation.
		if vw.parentWindow == nil {
			return
		}
		cs := vw.parentWindow.Canvas().Size()
		clipW, clipH = cs.Width, cs.Height
		if clipW <= 0 || clipH <= 0 {
			return
		}
		if vw.contentRectW > 0 && vw.contentRectH > 0 {
			// Zoom/pan active: apply content rect without any topOffset.
			contentX, contentY = vw.contentRectX, vw.contentRectY
			contentW, contentH = vw.contentRectW, vw.contentRectH
		} else {
			contentX, contentY, contentW, contentH = 0, 0, clipW, clipH
		}
	} else {
		// Normal mode: clip = widget bounds, content = zoomed/panned rect.
		// Note: keyboard-height capping is handled in C (metal_video_update_layout)
		// using direct UIKit window coordinates.
		clipX, clipY, clipW, clipH = vw.videoWidgetFrame()
		if clipW <= 0 || clipH <= 0 {
			return
		}
		contentX, contentY, contentW, contentH = vw.videoCanvasFrame()
		if contentW <= 0 || contentH <= 0 {
			contentX, contentY, contentW, contentH = clipX, clipY, clipW, clipH
		}
	}

	updateTouchOverlayRect(int(math.Round(float64(clipX))), int(math.Round(float64(clipY))),
		int(math.Round(float64(clipW))), int(math.Round(float64(clipH))))

	// DIAGNOSTIC (temporary): exact rects handed to Metal, every call (not
	// gated by the change-detection cache below) -- clipBottom vs
	// contentBottom is the direct test for the black-strip-above-keyboard
	// bug: a gap means contentBottom < clipBottom while the keyboard is up.
	service.Syslog(fmt.Sprintf("GEO:clip=(%.0f,%.0f,%.0f,%.0f)b=%.0f content=(%.0f,%.0f,%.0f,%.0f)b=%.0f zoom=%.2f pan=(%.0f,%.0f) anchor=%v lift=%v base=(%.0f,%.0f)",
		clipX, clipY, clipW, clipH, clipY+clipH,
		contentX, contentY, contentW, contentH, contentY+contentH,
		vw.zoomScale, vw.panOffsetX, vw.panOffsetY,
		vw.bottomAnchorContentVertically, vw.keyboardViewportLift,
		vw.baseContentRectW, vw.baseContentRectH))

	// Cursor position: use virtualCursorU/V (persistent across touch events) so
	// the arrow stays where the user left it rather than jumping to the finger tip.
	cursorVisible := isVirtualCursorLikeMode(vw.GetMouseInputMode()) && !touchOverlayHidesCursor()
	var uc, vc float32
	if cursorVisible {
		cw := vw.contentRectW
		ch := vw.contentRectH
		if cw > 0 && ch > 0 {
			vw.vcMu.Lock()
			u := vw.virtualCursorU
			v := vw.virtualCursorV
			vw.vcMu.Unlock()
			uc = u * cw
			vc = v * ch
		} else {
			uc = contentW / 2
			vc = contentH / 2
		}
		// Clamp to content rect dimensions.
		uc = clampFloat(uc, 0, contentW)
		vc = clampFloat(vc, 0, contentH)
	}

	if clipX == lastMetalClipX && clipY == lastMetalClipY && clipW == lastMetalClipW && clipH == lastMetalClipH &&
		contentX == lastMetalFrameX && contentY == lastMetalFrameY && contentW == lastMetalFrameW && contentH == lastMetalFrameH &&
		cursorVisible == lastMetalCursorVis && uc == lastMetalCursorX && vc == lastMetalCursorY {
		return // Nothing changed — avoid spamming the CGO/main-queue 60×/s.
	}
	lastMetalClipX, lastMetalClipY, lastMetalClipW, lastMetalClipH = clipX, clipY, clipW, clipH
	lastMetalFrameX, lastMetalFrameY, lastMetalFrameW, lastMetalFrameH = contentX, contentY, contentW, contentH
	lastMetalCursorVis, lastMetalCursorX, lastMetalCursorY = cursorVisible, uc, vc

	service.MetalVideoUpdateLayout(clipX, clipY, clipW, clipH, contentX, contentY, contentW, contentH)
	// Cursor is on win.layer (window-absolute coords): content origin + UV offset.
	service.MetalVideoUpdateCursor(contentX+uc, contentY+vc, cursorVisible)
}

// maybeShowWiFiInterferenceHint tells the user, once per stream, how to stop
// the AWDL-driven stutter the present thread detected -- iOS gives apps no
// way to read or change AirDrop/Handoff, so the hint fires on the symptom
// (see MetalVideoWiFiInterference). Fyne main goroutine only.
func (vw *VideoWidget) maybeShowWiFiInterferenceHint() {
	if vw.wifiHintShown.Load() || !service.MetalVideoWiFiInterference() {
		return
	}
	vw.wifiHintShown.Store(true)
	logrus.Warn("📶 [Metal/iOS] bursty frame arrival (AWDL) -- showing Wi-Fi interference hint")
	view.ShowHintToast(i18n.Current.WiFiInterferenceTitle, i18n.Current.WiFiInterferenceHint, 12*time.Second, vw.parentWindow)
}

// metalOcclusion holds the holes pushed to the Metal overlay's mask.
var metalOcclusion = overlayOcclusion[[5]float32]{
	setHidden: service.MetalVideoSetHidden,
	setHoles:  service.MetalVideoSetHoles,
}

func (vw *VideoWidget) scheduleMetalOcclusionSync() {
	scheduleOcclusionSync(vw.syncMetalOcclusion)
}

// syncMetalOcclusion cuts open menus out of the Metal overlay, which sits
// above Fyne's view on the UIWindow, as rounded holes in its mask (the
// cursor hides inside them; see overlayOcclusion). Touches already reach
// Fyne (the overlay does not take them). Fyne main goroutine only.
func (vw *VideoWidget) syncMetalOcclusion() {
	if !service.MetalVideoIsActive() {
		return
	}
	var c fyne.Canvas
	if vw.parentWindow != nil {
		c = vw.parentWindow.Canvas()
	}
	popups := 0
	shown, _ := metalOcclusion.sync(c, func(rects []view.OverlayRect) [][5]float32 {
		popups = len(rects)
		// Overlay positions are InteractiveArea-relative; the overlay lives
		// on the UIWindow (see metalVideoTop), whose points Fyne units match.
		inset := canvasInteractiveOrigin(c)
		holes := make([][5]float32, 0, len(rects))
		for _, r := range rects {
			holes = append(holes, [5]float32{r.X + inset.X, r.Y + inset.Y, r.W, r.H, r.R})
		}
		return holes
	})
	// The game overlay view would cover a popup's hole: step aside.
	suspendTouchOverlay(touchSuspendOccluded, !shown || popups > 0)
	if !shown && lastMetalCursorVis {
		// The cursor is its own layer on the UIWindow, outside the Metal
		// overlay's mask: hiding the video (Devices tab, a modal) left it
		// floating over the UI. Clearing the cache makes
		// updateMetalVideoFrame show it again once the video is back.
		lastMetalCursorVis = false
		service.MetalVideoUpdateCursor(0, 0, false)
	}
}

// updateNativeViewportAndCursor implements the iOS equivalent of Android's
// updateNativeViewportAndCursor: in virtual cursor mode it pans the viewport
// to keep the cursor centred on screen, then repositions the Metal overlay.
func (vw *VideoWidget) updateNativeViewportAndCursor() {
	if isVirtualCursorLikeMode(vw.GetMouseInputMode()) {
		if !vw.multiTouchActive && !vw.viewportManualControl {
			vw.vcMu.Lock()
			targetU := vw.virtualCursorU
			targetV := vw.virtualCursorV
			vw.vcMu.Unlock()

			vw.centerViewportOnVirtualCursor(targetU, targetV)

			// Recompute contentRect after the pan change.
			if tw := vw.activeViewportWrapper(); tw != nil {
				vw.UpdateTouchpadAndContentRect(vw.touchpadSizeW, vw.touchpadSizeH, nil)
			}
		}
	}
	vw.updateMetalVideoFrame()
}

// centerViewportOnVirtualCursor pans the viewport so the virtual cursor is
// centred on screen (RustDesk-style follow). Only effective when zoom > 1.
func (vw *VideoWidget) centerViewportOnVirtualCursor(u, v float32) {
	if vw.zoomScale <= 1.001 {
		return
	}
	cw := vw.baseContentRectW * vw.zoomScale
	ch := vw.baseContentRectH * vw.zoomScale

	// X: cursor-centering pan.
	if cw > vw.touchpadSizeW {
		idealPanX := cw * (0.5 - u)
		maxPanX := (cw - vw.touchpadSizeW) / 2
		zoneX := vw.touchpadSizeW * 0.15
		vw.panOffsetX = iosSoftClamp(idealPanX, -maxPanX, maxPanX, zoneX)
	} else {
		vw.panOffsetX = 0
	}

	// Y: cursor-centering pan. Same "delta from centered" convention as
	// the X pan above and as recalculateViewport's own default -- see
	// that function's doc comment on why this can't be an independent
	// [0, maxPanY] range biased toward the bottom edge.
	availH := vw.touchpadSizeH - vw.bottomInset
	if ch > availH {
		focusY := float32(0.5)
		extraUp := float32(0)
		if vw.keyboardViewportLift {
			focusY = keyboardFocusYFrac
			extraUp = float32(0)
		}
		idealPanY := availH*(focusY-0.5) + ch*(0.5-v)
		maxPanY := (ch - availH) / 2
		zoneY := availH * 0.15
		extraDown := float32(0)
		vw.panOffsetY = iosSoftClamp(idealPanY, -maxPanY-extraUp, maxPanY+extraDown, zoneY)
	} else {
		vw.panOffsetY = 0
	}

	vw.recalculateViewport()
}

// iosSoftClamp is the smoothstep edge-pan clamp used by centerViewportOnVirtualCursor.
// Identical to softClampEdgePan in video_widget_android.go.
func iosSoftClamp(val, lo, hi, zone float32) float32 {
	if val <= lo {
		return lo
	}
	if val >= hi {
		return hi
	}
	if halfRange := (hi - lo) / 2; zone > halfRange {
		zone = halfRange
	}
	if zone <= 0 {
		return val
	}
	if val < lo+zone {
		t := (lo + zone - val) / zone
		t = t * t * (3 - 2*t)
		return val*(1-t) + lo*t
	}
	if val > hi-zone {
		t := (val - (hi - zone)) / zone
		t = t * t * (3 - 2*t)
		return val*(1-t) + hi*t
	}
	return val
}

// metalVideoEnterFullscreen recreates the overlay in full-window mode.
func (vw *VideoWidget) metalVideoEnterFullscreen(_ fyne.Window) {
	vw.isMetalFullscreen.Store(true)
	// Reset cached frame so updateMetalVideoFrame sends a fresh layout immediately.
	lastMetalClipX, lastMetalClipY, lastMetalClipW, lastMetalClipH = -1, -1, -1, -1
	lastMetalFrameX, lastMetalFrameY, lastMetalFrameW, lastMetalFrameH = -1, -1, -1, -1
	service.MetalVideoDestroy()
	vw.startMetalVideoOnWindow(nil, true)
}

// metalVideoExitFullscreen restores the overlay at the video widget bounds.
func (vw *VideoWidget) metalVideoExitFullscreen() {
	vw.isMetalFullscreen.Store(false)
	lastMetalClipX, lastMetalClipY, lastMetalClipW, lastMetalClipH = -1, -1, -1, -1
	lastMetalFrameX, lastMetalFrameY, lastMetalFrameW, lastMetalFrameH = -1, -1, -1, -1
	service.MetalVideoDestroy()
	vw.startMetalVideoOnWindow(vw.parentWindow, false)
}

// videoCanvasFrame returns the video container bounds in window-local dp coordinates.
func (vw *VideoWidget) videoCanvasFrame() (x, y, w, h float32) {
	if vw.container == nil || vw.touchpadWrapper == nil || vw.parentWindow == nil {
		return
	}
	szMain := vw.container.Size()
	canvasH := vw.parentWindow.Canvas().Size().Height
	topOffset := vw.metalVideoTop()
	service.Syslog(fmt.Sprintf("MC:cH=%.0f,sH=%.0f,ime=%.0f,tO=%.0f,ch=%.0f", canvasH, szMain.Height, getImeExpandHeightDp(), topOffset, videoChromeBelow()))

	// Apply zoom and pan coordinates directly to the native overlay frame!
	// This naturally zooms and crops the CALayer.
	if vw.contentRectW > 0 && vw.contentRectH > 0 {
		return vw.contentRectX, topOffset + vw.contentRectY, vw.contentRectW, vw.contentRectH
	}

	szVideo := vw.touchpadWrapper.Size()
	if szVideo.Height > 0 {
		return 0, topOffset, szVideo.Width, szVideo.Height
	}
	clipH := videoClipHeightFromCanvas(topOffset, szVideo.Height, canvasH)
	return 0, topOffset, szVideo.Width, clipH
}

// ─────────────────────────────────────────────────────────────────────────────
// Stubs for Android-specific APIs (no-ops on iOS).
// ─────────────────────────────────────────────────────────────────────────────

func (vw *VideoWidget) androidCursorScale() int      { return 1 }
func (vw *VideoWidget) initAndroidCursorScale(_ int) {}
func triggerRmbHaptic()                              {}

// onIMEHeightChanged is called when the iOS software keyboard appears/disappears.
// Keyboard height is also tracked directly in C (UIKeyboardWillChangeFrameNotification)
// and queried each frame via MetalVideoGetKeyboardHeight, so the next updateMetalVideoFrame
// call will automatically pick up the change.  We only need to invalidate the
// last-frame cache here so the update happens in the very next tick (not next change).
func (vw *VideoWidget) onIMEHeightChanged(imeHeightDp float32) {
	const minRealIMEDp = 100
	imeOpen := imeHeightDp > minRealIMEDp
	if imeOpen && imeCropsVideoOverlay() {
		setImeExpandHeightDp(imeHeightDp)
	} else {
		setImeExpandHeightDp(0)
	}
	// Fyne already shrinks the iOS canvas for the soft keyboard — do not also
	// inflate bottomInset (that double-counted the IME and made pan/zoom jump).
	vw.bottomInset = 0
	vw.keyboardViewportLift = false
	lastMetalClipH = 0 // force cache miss → immediate layout update
	vw.forceCanvasRefresh.Store(true)
	if imeOpen && imeCropsVideoOverlay() && (vw.IsVirtualKeyboardVisible() || vw.IsSystemIMESticky()) {
		vw.focusViewportOnVirtualCursorForKeyboard()
		// keyboard_ime_ios.m now delivers this after Fyne's own canvas
		// resize for the keyboard, but that resize can still straddle a
		// render tick under load. Re-run once more shortly after so the
		// content rect catches up with whatever size Fyne actually
		// settled on, instead of leaving a stale gap above the keyboard.
		time.AfterFunc(80*time.Millisecond, func() {
			fyne.Do(func() {
				if vw.IsVirtualKeyboardVisible() || vw.IsSystemIMESticky() {
					vw.focusViewportOnVirtualCursorForKeyboard()
				}
			})
		})
	}
}

// iosCursorImagePixels rasterizes cursor-pointer.svg at 3× (54×72 px) —
// the same green arrow used by Android/Vulkan, displayed at 18×24 dp.
func iosCursorImagePixels() ([]byte, int, int) {
	return cursorSVGPixels(3)
}

func (vw *VideoWidget) prepareNativeVideoBeforeConnect() {}
