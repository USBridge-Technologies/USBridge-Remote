package view

import (
	"image/color"
	"runtime"
	"time"

	"usbridge-client/internal/gui/design"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/theme"
	"fyne.io/fyne/v2/widget"
)

// KeyboardHeight returns the current on-screen IME keyboard height in Fyne units.
// Set this from platform-specific code (Android) to enable keyboard-aware popups.
// Returns 0 if unset (desktop or no keyboard visible).
var KeyboardHeight func() float32

type OverlayPopupSpec struct {
	Panel     fyne.CanvasObject
	Footer    fyne.CanvasObject // optional; placed below the panel, uses full canvas coords
	DimColor  color.Color
	PanelSize func(canvasSize fyne.Size, panel fyne.CanvasObject) fyne.Size
	PanelPos  func(canvasSize fyne.Size, panelSize fyne.Size) fyne.Position
	// KeyboardOverlap keeps the panel's natural height when the IME opens
	// and lets its bottom (typically the footer buttons) slide under the
	// keyboard. Without this flag the overlay shrinks the panel to fit
	// above the keyboard.
	KeyboardOverlap bool
	// KeyboardShift, with KeyboardOverlap, nudges the panel up a little
	// when the IME opens. Leave it false to keep the rest position (the
	// mobile edit card: plenty of gap above the keyboard, so a lift just
	// jitters the panel).
	KeyboardShift bool
	// OnOutsideTap runs when the dim (not the card) is tapped. The overlay
	// fills the window, so Fyne's own "click outside popup" never fires.
	OnOutsideTap func()
}

type overlayPopupLayout struct {
	panelSize       func(canvasSize fyne.Size, panel fyne.CanvasObject) fyne.Size
	panelPos        func(canvasSize fyne.Size, panelSize fyne.Size) fyne.Position
	keyboardOverlap bool
	keyboardShift   bool
}

func (l *overlayPopupLayout) Layout(objects []fyne.CanvasObject, size fyne.Size) {
	if len(objects) < 2 {
		return
	}

	dim := objects[0]
	panel := objects[1]

	// widget.PopUp insets its content by theme.InnerPadding() on each side.
	// Extend the dim rectangle beyond the layout area to cover that border so
	// the popup widget's own background color is never visible on Android.
	innerPad := theme.InnerPadding()
	dim.Move(fyne.NewPos(-innerPad/2, -innerPad/2))
	dim.Resize(fyne.NewSize(size.Width+innerPad, size.Height+innerPad))

	// Effective area excludes the on-screen keyboard (IME) if any.
	// On Android the canvas size does not shrink when the IME opens (edge-to-edge),
	// so we subtract the keyboard height explicitly.
	keyboardH := float32(0)
	if KeyboardHeight != nil {
		keyboardH = KeyboardHeight()
		if keyboardH < 0 {
			keyboardH = 0
		}
	}
	bottomInset := keyboardH
	// Reserve space for Android's bottom system navigation bar on edge-to-edge windows.
	if runtime.GOOS == "android" && bottomInset < 52 {
		bottomInset = 52
	}
	effective := size
	if bottomInset > 0 {
		effective.Height -= bottomInset
		if effective.Height < 0 {
			effective.Height = 0
		}
	}

	// KeyboardOverlap sizes the panel against the full canvas so it does
	// not compress when the IME opens; the visible-area clamp below is
	// skipped for height/Y so the footer can sit under the keyboard.
	sizeForPanel := effective
	if l.keyboardOverlap {
		sizeForPanel = size
	}

	panelSize := defaultOverlayPanelSize(sizeForPanel, panel)
	if l.panelSize != nil {
		panelSize = l.panelSize(sizeForPanel, panel)
	}

	if panelSize.Width > size.Width {
		panelSize.Width = size.Width
	}
	if l.keyboardOverlap {
		if panelSize.Height > size.Height {
			panelSize.Height = size.Height
		}
	} else if panelSize.Height > effective.Height {
		panelSize.Height = effective.Height
	}
	if panelSize.Width < 0 {
		panelSize.Width = 0
	}
	if panelSize.Height < 0 {
		panelSize.Height = 0
	}

	panelPos := fyne.NewPos((sizeForPanel.Width-panelSize.Width)/2, (sizeForPanel.Height-panelSize.Height)/2)
	if l.panelPos != nil {
		panelPos = l.panelPos(sizeForPanel, panelSize)
	}
	if l.keyboardOverlap && l.keyboardShift && keyboardH > 0 {
		// A short lift — not the old jump to Y=12. The Tailscale row at
		// the bottom of Add Connection can sit under the keyboard; the
		// Name/LAN/Token fields stay in view without pinning the panel
		// against the header.
		minTop := float32(48)
		maxLift := float32(36)
		if panelPos.Y > minTop {
			lift := keyboardH * 0.22
			if lift > maxLift {
				lift = maxLift
			}
			if room := panelPos.Y - minTop; lift > room {
				lift = room
			}
			panelPos.Y -= lift
		}
	}
	if panelPos.X < 0 {
		panelPos.X = 0
	}
	if panelPos.Y < 0 {
		panelPos.Y = 0
	}
	maxX := size.Width - panelSize.Width
	if panelPos.X > maxX {
		panelPos.X = maxX
	}
	if !l.keyboardOverlap {
		maxY := effective.Height - panelSize.Height
		if panelPos.Y > maxY {
			panelPos.Y = maxY
		}
	}

	panel.Move(panelPos)
	panel.Resize(panelSize)

	// Footer: centered in the free space below the panel using full canvas
	// coordinates, so it stays fixed regardless of IME keyboard state.
	if len(objects) >= 3 && objects[2] != nil {
		footer := objects[2]
		footerMin := footer.MinSize()
		panelBottom := panelPos.Y + panelSize.Height
		spaceBelow := effective.Height - panelBottom
		footerY := panelBottom + (spaceBelow-footerMin.Height)/2
		if footerY < panelBottom+14 {
			footerY = panelBottom + 14
		}
		footer.Move(fyne.NewPos(panelPos.X, footerY))
		footer.Resize(fyne.NewSize(panelSize.Width, footerMin.Height))
	}
}

func (l *overlayPopupLayout) MinSize([]fyne.CanvasObject) fyne.Size {
	return fyne.NewSize(0, 0)
}

func NewOverlayPopup(parent fyne.Window, spec OverlayPopupSpec) *widget.PopUp {
	if parent == nil || spec.Panel == nil {
		return nil
	}

	dimColor := spec.DimColor
	if dimColor == nil {
		dimColor = color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0x72}
	}

	dim := canvas.NewRectangle(dimColor)
	// Wrap the panel in a ThemeOverride so all child widgets (entries, buttons,
	// labels) reliably use BrandTheme inside the overlay on Android where the
	// popup's rendering context may not propagate the app theme correctly.
	themedPanel := container.NewThemeOverride(spec.Panel, design.NewBrandTheme())
	var dimObj fyne.CanvasObject = dim
	var panelObj fyne.CanvasObject = themedPanel
	if spec.OnOutsideTap != nil {
		onOutside := spec.OnOutsideTap
		dimObj = newOverlayTapCatcher(dim, onOutside)
		// Swallow taps on the card so they don't fall through to the dim.
		panelObj = newOverlayTapCatcher(themedPanel, nil)
	}
	contentObjs := []fyne.CanvasObject{dimObj, panelObj}
	if spec.Footer != nil {
		contentObjs = append(contentObjs, spec.Footer)
	}
	content := container.New(&overlayPopupLayout{
		panelSize:       spec.PanelSize,
		panelPos:        spec.PanelPos,
		keyboardOverlap: spec.KeyboardOverlap,
		keyboardShift:   spec.KeyboardShift,
	}, contentObjs...)
	popup := widget.NewPopUp(content, parent.Canvas())
	popup.Move(fyne.NewPos(0, 0))
	popup.Resize(overlayCanvasSize(parent.Canvas()))
	watchOverlayPopupHooks(parent, popup, true)
	return popup
}

func ShowOverlayPopup(parent fyne.Window, spec OverlayPopupSpec) *widget.PopUp {
	popup := NewOverlayPopup(parent, spec)
	if popup != nil {
		popup.Show()
	}
	return popup
}

func ShowDimOverlay(parent fyne.Window, dimColor color.Color) *widget.PopUp {
	if parent == nil {
		return nil
	}
	if dimColor == nil {
		dimColor = color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0x72}
	}

	dim := canvas.NewRectangle(dimColor)
	popup := widget.NewPopUp(dim, parent.Canvas())
	popup.Move(fyne.NewPos(0, 0))
	popup.Resize(overlayCanvasSize(parent.Canvas()))
	watchOverlayPopup(parent, popup)
	popup.Show()
	return popup
}

func watchOverlayPopup(parent fyne.Window, popup *widget.PopUp) {
	watchOverlayPopupHooks(parent, popup, false)
}

func watchOverlayPopupHooks(parent fyne.Window, popup *widget.PopUp, fireHooks bool) {
	if parent == nil || popup == nil {
		return
	}

	go func() {
		var lastSize fyne.Size
		var lastKeyboardH float32
		syncDone := make(chan struct{})
		fyne.Do(func() {
			if parent.Canvas() != nil {
				lastSize = overlayCanvasSize(parent.Canvas())
			}
			close(syncDone)
		})
		<-syncDone

		wasShown := false
		hideMisses := 0

		for {
			var currentVisible bool
			var currentSize fyne.Size
			var hasCanvas bool

			syncDone = make(chan struct{})
			fyne.Do(func() {
				if popup != nil {
					currentVisible = popup.Visible()
				}
				if parent != nil && parent.Canvas() != nil {
					currentSize = overlayCanvasSize(parent.Canvas())
					hasCanvas = true
				}
				close(syncDone)
			})
			<-syncDone

			if currentVisible {
				hideMisses = 0
				if !wasShown {
					wasShown = true
					if fireHooks {
						overlayShow()
					}
				}
			} else if wasShown {
				// A connected video stream refreshes the Fyne canvas; PopUp.Visible()
				// can drop for a tick without the dialog actually closing. Treating
				// that as dismiss unhides the native overlay on top of the dialog
				// and the window starts flashing.
				hideMisses++
				if hideMisses < 4 {
					time.Sleep(120 * time.Millisecond)
					continue
				}
				if fireHooks {
					overlayHide()
				}
				return
			}

			currentKeyboardH := float32(0)
			if KeyboardHeight != nil {
				currentKeyboardH = KeyboardHeight()
			}

			sizeChanged := hasCanvas && currentSize != lastSize
			kbDelta := currentKeyboardH - lastKeyboardH
			if kbDelta < 0 {
				kbDelta = -kbDelta
			}
			kbChanged := kbDelta >= 8
			if sizeChanged || kbChanged {
				lastSize = currentSize
				lastKeyboardH = currentKeyboardH
				fyne.Do(func() {
					if popup == nil || !popup.Visible() {
						return
					}
					popup.Move(fyne.NewPos(0, 0))
					popup.Resize(currentSize)
				})
			}

			time.Sleep(120 * time.Millisecond)
		}
	}()
}

// overlayCanvasSize returns the overlay container's interactive area size
// (excluding OS safe-area insets such as Android's status bar) so resizing a
// PopUp does not push its bottom past the screen edge.
func overlayCanvasSize(c fyne.Canvas) fyne.Size {
	if c == nil {
		return fyne.Size{}
	}
	if _, safeSize := c.InteractiveArea(); !safeSize.IsZero() {
		return safeSize
	}
	return c.Size()
}

func defaultOverlayPanelSize(canvasSize fyne.Size, panel fyne.CanvasObject) fyne.Size {
	if panel == nil {
		return fyne.NewSize(0, 0)
	}

	panelMin := panel.MinSize()
	if panelMin.Width > canvasSize.Width {
		panelMin.Width = canvasSize.Width
	}
	if panelMin.Height > canvasSize.Height {
		panelMin.Height = canvasSize.Height
	}
	return panelMin
}

// CompactOverlayTopMargin is the phone/compact overlay inset below the
// app header -- same 10%/80-110 band Add Connection already used, so
// stacked dialogs sit just under the chrome instead of on top of it.
func CompactOverlayTopMargin(canvasSize fyne.Size) float32 {
	return clampFloat32(canvasSize.Height*0.10, 80, 110)
}

// MobileEditOverlayTopMargin sits the phone connection-edit card further
// below the header than Add Connection, so it doesn't read as glued to
// the chrome.
func MobileEditOverlayTopMargin(canvasSize fyne.Size) float32 {
	return clampFloat32(canvasSize.Height*0.16, 128, 168)
}

// overlayTapCatcher is a full-size tappable wrap so a dimmed overlay can
// dismiss on outside tap. The overlay PopUp fills the window, so Fyne never
// sees a click "outside" the popup itself.
type overlayTapCatcher struct {
	widget.BaseWidget
	inner fyne.CanvasObject
	onTap func()
}

func newOverlayTapCatcher(inner fyne.CanvasObject, onTap func()) *overlayTapCatcher {
	c := &overlayTapCatcher{inner: inner, onTap: onTap}
	c.ExtendBaseWidget(c)
	return c
}

func (c *overlayTapCatcher) CreateRenderer() fyne.WidgetRenderer {
	return widget.NewSimpleRenderer(c.inner)
}

func (c *overlayTapCatcher) Tapped(*fyne.PointEvent) {
	if c.onTap != nil {
		c.onTap()
	}
}

// TappedSecondary: on a phone Fyne turns a tap whose up event the busy UI
// goroutine reaches after 300ms into a secondary tap; it is a tap there.
func (c *overlayTapCatcher) TappedSecondary(ev *fyne.PointEvent) {
	if IsMobile() {
		c.Tapped(ev)
	}
}

var _ fyne.Tappable = (*overlayTapCatcher)(nil)

// overlayIsPopup reports whether overlay o is popup: since Fyne 2.8 the
// stack holds the OverlayContainer wrapping a PopUp, not the PopUp itself.
func overlayIsPopup(o fyne.CanvasObject, popup *widget.PopUp) bool {
	if o == nil || popup == nil {
		return false
	}
	if p, ok := o.(*widget.PopUp); ok {
		return p == popup
	}
	p, ok := overlayContent(o).(*widget.PopUp)
	return ok && p == popup
}

// OverlayPopUp returns the PopUp an overlay-stack entry shows (itself, or
// the one inside Fyne 2.8's OverlayContainer).
func OverlayPopUp(o fyne.CanvasObject) (*widget.PopUp, bool) {
	if p, ok := o.(*widget.PopUp); ok {
		return p, true
	}
	p, ok := overlayContent(o).(*widget.PopUp)
	return p, ok && p != nil
}

// HideOverlayPopup hides popup without taking the overlays above it down with
// it: Fyne's OverlayStack.Remove drops every overlay above the removed one, so
// a toast closing under a dialog opened after it (the virtual display offer
// over "Connecting to…") silently took the dialog away too. Fyne goroutine only.
func HideOverlayPopup(popup *widget.PopUp) {
	if popup == nil {
		return
	}
	if popup.Canvas == nil {
		popup.Hide()
		return
	}
	overlays := popup.Canvas.Overlays()
	var above []fyne.CanvasObject
	list := overlays.List()
	for i, o := range list {
		if overlayIsPopup(o, popup) {
			// Copied: Remove clears the stack's backing array.
			above = append(above, list[i+1:]...)
			break
		}
	}
	popup.Hide()
	for _, o := range above {
		overlays.Add(o)
	}
}
