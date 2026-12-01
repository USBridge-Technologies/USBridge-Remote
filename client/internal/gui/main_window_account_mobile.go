package gui

import (
	"image/color"

	"usbridge-client/internal/gui/design"
	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/gui/view"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/widget"
)

func accountDialogMobile() bool {
	return view.UseMobileConnections()
}

func accountDialogTitleInset() (left, right, top, bottom float32) {
	if accountDialogMobile() {
		return 14, 40, 8, 4
	}
	return 21, 44, 9, 4
}

func accountDialogFooterInset() (left, right, top, bottom float32) {
	if accountDialogMobile() {
		return 14, 14, 10, 12
	}
	return 21, 21, 14, 18
}

func accountDialogCardInset() (left, right, top, bottom float32) {
	if accountDialogMobile() {
		return 12, 12, 10, 10
	}
	return 14, 14, 12, 12
}

func accountDialogScrollMetrics(loggedIn, hasSyncKey, loginProgress bool) (left, right, top, bottom, minH float32) {
	switch {
	case loggedIn:
		left, right, top, bottom = 21, 21, 14, 18
		minH = 180
		if !hasSyncKey {
			minH = 200
		}
		if accountDialogMobile() {
			left, right, top, bottom = 14, 14, 8, 8
			minH = 0
		}
	case loginProgress:
		left, right, top, bottom, minH = 21, 21, 2, 6, 110
		if accountDialogMobile() {
			left, right = 14, 14
			minH = 96
		}
	default:
		// Floor only: License Manager strip + intro + Google login need
		// more than the old 110px chrome. Real height comes from content
		// below (applyAccountDialogScroll grows to inset.MinSize).
		left, right, top, bottom, minH = 21, 21, 2, 12, 180
		if accountDialogMobile() {
			left, right = 14, 14
			// Compact license row keeps login short; a high floor left
			// empty space and an unnecessary scrollbar.
			minH = 0
		}
	}
	return
}

func accountDialogLayoutWidth(mw *MainWindow) float32 {
	if mw == nil || mw.window == nil || mw.window.Canvas() == nil {
		return 0
	}
	return accountDialogPanelWidth(mw.window.Canvas().Size())
}

func accountDialogPanelWidth(canvasSize fyne.Size) float32 {
	margin := clampFloat32(minFloat32(canvasSize.Width, canvasSize.Height)*0.04, 20, 32)
	if accountDialogMobile() {
		margin = 14
	}
	maxWidth := canvasSize.Width - margin*2
	if maxWidth <= 0 {
		maxWidth = canvasSize.Width
	}
	if accountDialogMobile() {
		return maxWidth
	}
	return minFloat32(420, maxWidth)
}

func applyAccountDialogScroll(scroll *container.Scroll, body fyne.CanvasObject, loggedIn, hasSyncKey, loginProgress bool, layoutWidth float32) {
	if scroll == nil {
		return
	}
	l, r, t, b, minH := accountDialogScrollMetrics(loggedIn, hasSyncKey, loginProgress)
	inset := view.NewInset(body, l, r, t, b)
	scroll.Content = inset
	if layoutWidth > 1 {
		inner := layoutWidth - l - r
		if inner < 1 {
			inner = layoutWidth
		}
		if body != nil {
			body.Resize(fyne.NewSize(inner, 4000))
		}
		inset.Resize(fyne.NewSize(layoutWidth, 4000))
	}
	if h := inset.MinSize().Height; h > minH {
		minH = h
	}
	scroll.SetMinSize(fyne.NewSize(0, minH))
	if !accountDialogMobile() || !loggedIn {
		scroll.Direction = container.ScrollNone
	} else {
		scroll.Direction = container.ScrollVerticalOnly
	}
	scroll.Refresh()
}

func accountDialogPanelSize(panel fyne.CanvasObject, canvasSize fyne.Size) fyne.Size {
	margin := clampFloat32(minFloat32(canvasSize.Width, canvasSize.Height)*0.04, 20, 32)
	if accountDialogMobile() {
		margin = 14
	}
	maxHeight := canvasSize.Height - margin*2
	if maxHeight <= 0 {
		maxHeight = canvasSize.Height
	}

	panelWidth := accountDialogPanelWidth(canvasSize)
	panelMin := panel.MinSize()
	panelHeight := minFloat32(panelMin.Height, maxHeight)
	return fyne.NewSize(panelWidth, panelHeight)
}

func accountDialogPanelPos(canvasSize fyne.Size, panelSize fyne.Size) fyne.Position {
	x := (canvasSize.Width - panelSize.Width) / 2
	if view.UseCompactLayout(canvasSize.Width) || accountDialogMobile() {
		return fyne.NewPos(x, view.CompactOverlayTopMargin(canvasSize))
	}
	return fyne.NewPos(x, (canvasSize.Height-panelSize.Height)/2)
}

func newAccountEmailText(email string) fyne.CanvasObject {
	t := canvas.NewText(email, design.ColorTextLight)
	t.TextSize = 13
	t.TextStyle = fyne.TextStyle{Bold: true}
	return t
}

func newAccountSyncOnDescription() fyne.CanvasObject {
	text := i18n.Current.AccountSyncOnDesc
	muted := color.NRGBA{R: 0x8f, G: 0x93, B: 0x81, A: 0xff}
	if !accountDialogMobile() {
		desc := canvas.NewText(text, muted)
		desc.TextSize = 8
		return desc
	}
	lbl := widget.NewLabel(text)
	lbl.Wrapping = fyne.TextWrapWord
	lineH := fyne.MeasureText("Ag", 8, fyne.TextStyle{}).Height
	if lineH < 1 {
		lineH = 12
	}
	lock := canvas.NewRectangle(color.Transparent)
	lock.SetMinSize(fyne.NewSize(0, lineH*2))
	return container.NewStack(lock, wrapAccountField(lbl, 8, muted))
}
