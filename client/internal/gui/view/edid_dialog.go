package view

import (
	"fmt"
	"image/color"
	"strings"

	"usbridge-client/internal/gui/design"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/widget"
)

const edidDialogWidth = float32(450)

func newEDIDSecondaryButton(text string, onTap func()) *videoDialogPillButton {
	b := &videoDialogPillButton{
		text:           text,
		OnTapped:       onTap,
		fillColor:      color.NRGBA{R: 0x26, G: 0x2a, B: 0x26, A: 0xff},
		borderColor:    design.ColorBorder,
		textColor:      design.ColorTextLight,
		hoverFillColor: design.ColorSurfaceLight,
		hoverTextColor: design.ColorTextLight,
		textSize:       12,
		minHeight:      36,
		padX:           18,
		radius:         8,
	}
	b.ExtendBaseWidget(b)
	return b
}

// ShowEDIDConfirmDialog displays a client-styled confirmation popup (dark panel,
// accent bar, lime primary button, neutral cancel button) before flashing EDID.
func ShowEDIDConfirmDialog(parent fyne.Window, title, message, confirmLabel, cancelLabel string, onResult func(ok bool)) *widget.PopUp {
	return ShowEDIDConfirmDialogWithCheck(parent, title, message, "", false, confirmLabel, cancelLabel, func(ok bool, _ bool) {
		if onResult != nil {
			onResult(ok)
		}
	})
}

// ShowEDIDConfirmDialogWithCheck displays the EDID confirmation popup with an
// optional checkbox (when checkLabel is non-empty, e.g. "120 & 240 Hz mode").
func ShowEDIDConfirmDialogWithCheck(parent fyne.Window, title, message, checkLabel string, checkDefault bool, confirmLabel, cancelLabel string, onResult func(ok bool, checked bool)) *widget.PopUp {
	if parent == nil {
		if onResult != nil {
			onResult(false, checkDefault)
		}
		return nil
	}

	var popup *widget.PopUp
	checked := checkDefault
	resolved := false
	finish := func(ok bool) {
		if resolved {
			return
		}
		resolved = true
		if popup != nil {
			popup.Hide()
		}
		if onResult != nil {
			onResult(ok, checked)
		}
	}

	titleText := NewBrandText(title, 13, design.ColorTextLight, true)
	closeBtn := newIconChromeButton(iconChromeButtonSpec{
		NormalFill: color.Transparent,
		HoverFill:  design.ColorSurfaceLight,
		NormalIcon: videoDialogCancelIconSVG,
		HoverIcon:  videoDialogCancelIconSVG,
		IconSize:   fyne.NewSize(18, 18),
		ButtonSize: fyne.NewSize(28, 28),
		OnTapped:   func() { finish(false) },
	})

	sepColor := color.NRGBA{R: 0x30, G: 0x34, B: 0x2e, A: 0xff}
	headerSep := canvas.NewRectangle(sepColor)
	headerSep.SetMinSize(fyne.NewSize(0, 1))
	headerBlock := container.NewVBox(newVideoDialogTopAccentBar(), NewInset(titleText, 21, 44, 9, 4), headerSep)

	bodyColor := color.NRGBA{R: 0xc5, G: 0xc8, B: 0xb5, A: 0xff}
	paragraphs := chromeNoticeParagraphs(message)
	msgObjs := make([]fyne.CanvasObject, 0, len(paragraphs)*2+2)
	for i, p := range paragraphs {
		if i > 0 {
			gap := canvas.NewRectangle(color.Transparent)
			gap.SetMinSize(fyne.NewSize(0, 10))
			msgObjs = append(msgObjs, gap)
		}
		msgObjs = append(msgObjs, newVideoDialogWrapText(
			edidDialogWidth-52,
			12,
			false,
			videoDialogWrapSpan{Text: p, Color: bodyColor},
		))
	}
	if strings.TrimSpace(checkLabel) != "" {
		gap := canvas.NewRectangle(color.Transparent)
		gap.SetMinSize(fyne.NewSize(0, 10))
		chk := widget.NewCheck(checkLabel, func(v bool) { checked = v })
		chk.SetChecked(checkDefault)
		msgObjs = append(msgObjs, gap, chk)
	}
	msg := container.NewVBox(msgObjs...)

	if strings.TrimSpace(confirmLabel) == "" {
		confirmLabel = "Write EDID"
	}
	if strings.TrimSpace(cancelLabel) == "" {
		cancelLabel = "Cancel"
	}
	confirmBtn := newVideoDialogLimeButton(confirmLabel, func() { finish(true) })
	cancelBtn := newEDIDSecondaryButton(cancelLabel, func() { finish(false) })
	footerSep := canvas.NewRectangle(sepColor)
	footerSep.SetMinSize(fyne.NewSize(0, 1))
	footerButtons := container.New(&DeviceRowControlsLayout{Gap: 10}, confirmBtn, cancelBtn)
	footerBlock := container.NewVBox(footerSep, NewInsetExact(container.NewCenter(footerButtons), 12, 18, 10, 4))

	form := container.NewBorder(headerBlock, footerBlock, nil, nil, NewInset(msg, 18, 18, 14, 10))
	bg := canvas.NewRectangle(design.ColorGray900)
	bg.CornerRadius = design.RadiusMD
	border := canvas.NewRectangle(color.Transparent)
	border.CornerRadius = design.RadiusMD
	border.StrokeColor = design.ColorBorder
	border.StrokeWidth = 1
	cornerBtn := container.New(&videoDialogCornerButtonLayout{Top: 12, Right: 12}, closeBtn)
	panel := container.NewStack(bg, NewInsetExact(form, 0, 0, 0, 8), cornerBtn, border)

	popup = ShowOverlayPopup(parent, OverlayPopupSpec{
		Panel:        panel,
		DimColor:     color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0x72},
		OnOutsideTap: func() { finish(false) },
		PanelSize: func(canvasSize fyne.Size, panel fyne.CanvasObject) fyne.Size {
			margin := clampFloat32(minFloat32(canvasSize.Width, canvasSize.Height)*0.04, 20, 28)
			maxWidth := maxFloat32(canvasSize.Width-margin*2, 1)
			maxHeight := maxFloat32(canvasSize.Height-margin*2, 1)
			panelMin := panel.MinSize()
			w := minFloat32(maxFloat32(panelMin.Width, edidDialogWidth), maxWidth)
			h := minFloat32(panelMin.Height, maxHeight)
			return fyne.NewSize(w, h)
		},
	})
	return popup
}

// edidProgressBar is a sleek client-styled rounded progress bar.
type edidProgressBar struct {
	widget.BaseWidget
	frac  float32
	track *canvas.Rectangle
	fill  *canvas.Rectangle
}

func newEDIDProgressBar() *edidProgressBar {
	b := &edidProgressBar{
		track: canvas.NewRectangle(color.NRGBA{R: 0x1e, G: 0x22, B: 0x1e, A: 0xff}),
		fill:  canvas.NewRectangle(design.ColorConnectionAddFill),
	}
	b.track.CornerRadius = 5
	b.track.StrokeColor = design.ColorBorder
	b.track.StrokeWidth = 1
	b.fill.CornerRadius = 5
	b.ExtendBaseWidget(b)
	return b
}

func (b *edidProgressBar) SetPercent(pct int) {
	if pct < 0 {
		pct = 0
	}
	if pct > 100 {
		pct = 100
	}
	b.frac = float32(pct) / 100.0
	b.Refresh()
}

func (b *edidProgressBar) CreateRenderer() fyne.WidgetRenderer {
	return &edidProgressBarRenderer{b: b, objs: []fyne.CanvasObject{b.track, b.fill}}
}

type edidProgressBarRenderer struct {
	b    *edidProgressBar
	objs []fyne.CanvasObject
}

func (r *edidProgressBarRenderer) Layout(size fyne.Size) {
	r.b.track.Move(fyne.NewPos(0, 0))
	r.b.track.Resize(size)
	fw := size.Width * r.b.frac
	if fw < 0 {
		fw = 0
	}
	r.b.fill.Move(fyne.NewPos(0, 0))
	r.b.fill.Resize(fyne.NewSize(fw, size.Height))
}

func (r *edidProgressBarRenderer) MinSize() fyne.Size {
	return fyne.NewSize(260, 10)
}

func (r *edidProgressBarRenderer) Refresh() {
	r.Layout(r.b.Size())
	r.b.track.Refresh()
	r.b.fill.Refresh()
}

func (r *edidProgressBarRenderer) Objects() []fyne.CanvasObject { return r.objs }
func (r *edidProgressBarRenderer) Destroy()                     {}

// EDIDProgressDialog is a non-closable modal popup matching the client's dark
// card chrome that shows live capture-card EDID flashing progress.
type EDIDProgressDialog struct {
	popup     *widget.PopUp
	phaseText *canvas.Text
	pctText   *canvas.Text
	bar       *edidProgressBar
	closed    bool
}

func edidPhaseDescription(phase string) string {
	switch strings.ToLower(strings.TrimSpace(phase)) {
	case "read":
		return "Reading capture card flash..."
	case "write":
		return "Writing EDID to capture card..."
	case "verify":
		return "Verifying written EDID..."
	case "restore":
		return "Restoring backup firmware..."
	case "":
		return "Preparing EDID write..."
	default:
		return fmt.Sprintf("Flashing (%s)...", phase)
	}
}

// ShowEDIDProgressDialog opens a non-closable modal progress dialog while a
// capture card or HDMI chip EDID write is in progress.
func ShowEDIDProgressDialog(parent fyne.Window, title, monitorLabel string) *EDIDProgressDialog {
	if parent == nil {
		return nil
	}
	d := &EDIDProgressDialog{
		phaseText: canvas.NewText(edidPhaseDescription("read"), design.ColorTextLight),
		pctText:   canvas.NewText("0%", design.ColorConnectionBadgeText),
		bar:       newEDIDProgressBar(),
	}
	d.phaseText.TextSize = 11
	d.pctText.TextSize = 11
	d.pctText.TextStyle = fyne.TextStyle{Bold: true, Monospace: true}

	titleText := NewBrandText(title, 13, design.ColorTextLight, true)
	sepColor := color.NRGBA{R: 0x30, G: 0x34, B: 0x2e, A: 0xff}
	headerSep := canvas.NewRectangle(sepColor)
	headerSep.SetMinSize(fyne.NewSize(0, 1))
	headerBlock := container.NewVBox(newVideoDialogTopAccentBar(), NewInset(titleText, 21, 21, 9, 4), headerSep)

	var bodyRows []fyne.CanvasObject
	if strings.TrimSpace(monitorLabel) != "" {
		mon := NewBrandText(monitorLabel, 12, design.ColorTextLight, true)
		bodyRows = append(bodyRows, mon)
	}
	statusRow := container.NewBorder(nil, nil, d.phaseText, d.pctText)
	bodyRows = append(bodyRows, statusRow, d.bar)

	warnBg := canvas.NewRectangle(color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x16})
	warnBg.CornerRadius = 6
	warnBg.StrokeWidth = 1
	warnBg.StrokeColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x50}
	warnText := newVideoDialogWrapText(
		edidDialogWidth-68,
		11,
		false,
		videoDialogWrapSpan{
			Text:  "Do not unplug the capture card or power off the KVM. HID reconfiguration is locked until flashing completes.",
			Color: color.NRGBA{R: 0xff, G: 0xd0, B: 0x8a, A: 0xff},
		},
	)
	bodyRows = append(bodyRows, container.NewStack(warnBg, NewInset(warnText, 10, 10, 8, 8)))

	body := NewInset(container.NewVBox(bodyRows...), 18, 18, 14, 14)
	form := container.NewBorder(headerBlock, nil, nil, nil, body)

	bg := canvas.NewRectangle(design.ColorGray900)
	bg.CornerRadius = design.RadiusMD
	border := canvas.NewRectangle(color.Transparent)
	border.CornerRadius = design.RadiusMD
	border.StrokeColor = design.ColorBorder
	border.StrokeWidth = 1
	panel := container.NewStack(bg, NewInsetExact(form, 0, 0, 0, 8), border)

	// OnOutsideTap is nil: the modal cannot be dismissed while flashing.
	d.popup = ShowOverlayPopup(parent, OverlayPopupSpec{
		Panel:        panel,
		DimColor:     color.NRGBA{R: 0x00, G: 0x00, B: 0x00, A: 0x88},
		OnOutsideTap: nil,
		PanelSize: func(canvasSize fyne.Size, panel fyne.CanvasObject) fyne.Size {
			margin := clampFloat32(minFloat32(canvasSize.Width, canvasSize.Height)*0.04, 20, 28)
			maxWidth := maxFloat32(canvasSize.Width-margin*2, 1)
			maxHeight := maxFloat32(canvasSize.Height-margin*2, 1)
			panelMin := panel.MinSize()
			w := minFloat32(maxFloat32(panelMin.Width, edidDialogWidth), maxWidth)
			h := minFloat32(panelMin.Height, maxHeight)
			return fyne.NewSize(w, h)
		},
	})
	return d
}

// Update updates the phase description and progress bar (0..100). Must be
// called on the Fyne UI thread.
func (d *EDIDProgressDialog) Update(phase string, pct int) {
	if d == nil || d.closed {
		return
	}
	if pct < 0 {
		pct = 0
	}
	if pct > 100 {
		pct = 100
	}
	d.phaseText.Text = edidPhaseDescription(phase)
	d.phaseText.Refresh()
	d.pctText.Text = fmt.Sprintf("%d%%", pct)
	d.pctText.Refresh()
	d.bar.SetPercent(pct)
}

// Close hides the non-closable modal once flashing completes or fails. Must be
// called on the Fyne UI thread.
func (d *EDIDProgressDialog) Close() {
	if d == nil || d.closed {
		return
	}
	d.closed = true
	if d.popup != nil {
		d.popup.Hide()
	}
}
