package view

import (
	"fmt"
	"image/color"

	"usbridge-client/internal/gui/design"
	"usbridge-client/internal/gui/i18n"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/driver/desktop"
	"fyne.io/fyne/v2/widget"
)

// EndpointUse is one gadget function in the USB endpoint meter: what it is
// (Kind picks its colour), its label and the endpoints it takes.
type EndpointUse struct {
	Kind  string
	Label string
	In    int
	Out   int
}

// EndpointKindColor is the colour a function kind has in the meter: the
// accent of the dashboard card the device lives in (HID teal, Network
// lime, ...).
func EndpointKindColor(kind string) color.Color {
	switch kind {
	case "keyboard", "mouse_relative", "mouse_absolute", "gamepad":
		return DeviceDashboardAccentTeal
	case "rndis", "setup_net":
		return DeviceDashboardAccentLime
	case "usbaudio", "midi", "microphone", "uvc":
		return color.NRGBA{R: 0xb3, G: 0x9d, B: 0xff, A: 0xff} // violet
	case "drive", "mtp":
		return color.NRGBA{R: 0x6c, G: 0xb6, B: 0xff, A: 0xff} // blue
	default:
		return color.NRGBA{R: 0xa0, G: 0xa0, B: 0xa0, A: 0xff}
	}
}

// endpointHelpBadge is a small "?" pill that opens a tooltip explaining
// hardware USB endpoints on hover or tap.
type endpointHelpBadge struct {
	widget.BaseWidget
	tipOverlay *tooltipHoverOverlay
}

func newEndpointHelpBadge() *endpointHelpBadge {
	b := &endpointHelpBadge{}
	b.ExtendBaseWidget(b)
	return b
}

func (b *endpointHelpBadge) CreateRenderer() fyne.WidgetRenderer {
	bg := canvas.NewRectangle(color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x10})
	bg.CornerRadius = 7
	bg.StrokeWidth = 1
	bg.StrokeColor = color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x24}
	lbl := canvas.NewText("?", design.ColorTextMuted)
	lbl.TextSize = 9
	lbl.TextStyle = fyne.TextStyle{Bold: true}
	return &endpointHelpBadgeRenderer{bg: bg, lbl: lbl}
}

type endpointHelpBadgeRenderer struct {
	bg  *canvas.Rectangle
	lbl *canvas.Text
}

func (r *endpointHelpBadgeRenderer) Layout(size fyne.Size) {
	r.bg.Resize(size)
	ls := r.lbl.MinSize()
	r.lbl.Move(fyne.NewPos((size.Width-ls.Width)/2, (size.Height-ls.Height)/2))
	r.lbl.Resize(ls)
}

func (r *endpointHelpBadgeRenderer) MinSize() fyne.Size { return fyne.NewSize(15, 15) }
func (r *endpointHelpBadgeRenderer) Refresh()           { r.bg.Refresh(); r.lbl.Refresh() }
func (r *endpointHelpBadgeRenderer) Objects() []fyne.CanvasObject {
	return []fyne.CanvasObject{r.bg, r.lbl}
}
func (r *endpointHelpBadgeRenderer) Destroy() {}

// newStyledTooltipBox wraps tooltip copy in an opaque dark card matching the
// client's panel style so widget.NewPopUp never renders text over underlying UI.
func newStyledTooltipBox(tip string, maxW float32) fyne.CanvasObject {
	if maxW < 120 {
		maxW = 120
	}
	padX := float32(10)
	padY := float32(8)
	textW := fyne.MeasureText(tip, 11, fyne.TextStyle{}).Width + 6
	wrapW := maxW - padX*2
	if textW < wrapW {
		wrapW = textW
	}
	if wrapW < 80 {
		wrapW = 80
	}
	body := newVideoDialogWrapText(wrapW, 11, false, videoDialogWrapSpan{
		Text:  tip,
		Color: color.NRGBA{R: 0xe6, G: 0xe9, B: 0xdc, A: 0xff},
	})
	bg := canvas.NewRectangle(design.ColorGray900)
	bg.CornerRadius = 8
	bg.StrokeColor = design.ColorBorder
	bg.StrokeWidth = 1
	bg.SetMinSize(fyne.NewSize(wrapW+padX*2, body.MinSize().Height+padY*2))
	return container.NewStack(bg, NewInset(body, padX, padX, padY, padY))
}

// tooltipHoverOverlay sits on cnv.Overlays() to display a styled tooltip card
// without flickering. Fyne's overlay stack intercepts mouse events from the
// main canvas, which would otherwise immediately fire MouseOut on the anchor
// widget the moment the tooltip opens. Instead, this overlay tracks the
// anchor's absolute rect and dismisses itself only once the cursor actually
// leaves the anchor (or the window, or on tap).
type tooltipHoverOverlay struct {
	widget.BaseWidget
	cnv        fyne.Canvas
	box        fyne.CanvasObject
	boxPos     fyne.Position
	boxSize    fyne.Size
	anchorMinX float32
	anchorMinY float32
	anchorMaxX float32
	anchorMaxY float32
	onDismiss  func()
	dismissed  bool
}

func (o *tooltipHoverOverlay) dismiss() {
	if o.dismissed {
		return
	}
	o.dismissed = true
	if o.cnv != nil {
		o.cnv.Overlays().Remove(o)
	}
	if o.onDismiss != nil {
		o.onDismiss()
	}
}

func (o *tooltipHoverOverlay) inAnchor(p fyne.Position) bool {
	return p.X >= o.anchorMinX && p.X <= o.anchorMaxX &&
		p.Y >= o.anchorMinY && p.Y <= o.anchorMaxY
}

func (o *tooltipHoverOverlay) MouseIn(ev *desktop.MouseEvent) {
	if ev != nil && !o.inAnchor(ev.Position) {
		o.dismiss()
	}
}

func (o *tooltipHoverOverlay) MouseMoved(ev *desktop.MouseEvent) {
	if ev != nil && !o.inAnchor(ev.Position) {
		o.dismiss()
	}
}

func (o *tooltipHoverOverlay) MouseOut()               { o.dismiss() }
func (o *tooltipHoverOverlay) Tapped(*fyne.PointEvent) { o.dismiss() }

func (o *tooltipHoverOverlay) CreateRenderer() fyne.WidgetRenderer {
	return &tooltipHoverOverlayRenderer{o: o}
}

type tooltipHoverOverlayRenderer struct {
	o *tooltipHoverOverlay
}

func (r *tooltipHoverOverlayRenderer) Layout(fyne.Size) {
	r.o.box.Resize(r.o.boxSize)
	r.o.box.Move(r.o.boxPos)
}

func (r *tooltipHoverOverlayRenderer) MinSize() fyne.Size {
	if r.o.cnv != nil {
		return r.o.cnv.Size()
	}
	return r.o.boxSize
}

func (r *tooltipHoverOverlayRenderer) Refresh() {
	r.o.box.Resize(r.o.boxSize)
	r.o.box.Move(r.o.boxPos)
	r.o.box.Refresh()
}

func (r *tooltipHoverOverlayRenderer) Objects() []fyne.CanvasObject {
	return []fyne.CanvasObject{r.o.box}
}
func (r *tooltipHoverOverlayRenderer) Destroy() {}

// showStyledTooltipOverlay adds a hover-tracked styled tooltip card to the
// canvas overlay stack at a clamped position near anchor.
func showStyledTooltipOverlay(cnv fyne.Canvas, anchor fyne.CanvasObject, tip string, maxW float32, alignRight bool, onDismiss func()) *tooltipHoverOverlay {
	if cnv == nil || anchor == nil || tip == "" {
		return nil
	}
	if cw := cnv.Size().Width - 24; cw > 0 && maxW > cw {
		maxW = cw
	}
	box := newStyledTooltipBox(tip, maxW)
	ps := box.MinSize()
	pos := fyne.CurrentApp().Driver().AbsolutePositionForObject(anchor)
	as := anchor.Size()
	x := pos.X
	if alignRight {
		x = pos.X + as.Width - ps.Width
	}
	if x+ps.Width > cnv.Size().Width-8 {
		x = cnv.Size().Width - ps.Width - 8
	}
	if x < 4 {
		x = 4
	}
	y := pos.Y + as.Height + 4
	if y+ps.Height > cnv.Size().Height-4 {
		y = pos.Y - ps.Height - 4
	}
	if y < 4 {
		y = 4
	}
	o := &tooltipHoverOverlay{
		cnv:        cnv,
		box:        box,
		boxPos:     fyne.NewPos(x, y),
		boxSize:    ps,
		anchorMinX: pos.X - 2,
		anchorMinY: pos.Y - 2,
		anchorMaxX: pos.X + as.Width + 2,
		anchorMaxY: pos.Y + as.Height + 2,
		onDismiss:  onDismiss,
	}
	o.ExtendBaseWidget(o)
	cnv.Overlays().Add(o)
	return o
}

func (b *endpointHelpBadge) showTip() {
	if b.tipOverlay != nil || i18n.Current == nil || i18n.Current.DevicesUSBEndpointsHelp == "" {
		return
	}
	cnv := fyne.CurrentApp().Driver().CanvasForObject(b)
	if cnv == nil {
		return
	}
	b.tipOverlay = showStyledTooltipOverlay(cnv, b, i18n.Current.DevicesUSBEndpointsHelp, 340, false, func() {
		b.tipOverlay = nil
	})
}

func (b *endpointHelpBadge) hideTip() {
	if b.tipOverlay != nil {
		b.tipOverlay.dismiss()
		b.tipOverlay = nil
	}
}

func (b *endpointHelpBadge) MouseIn(*desktop.MouseEvent)    { b.showTip() }
func (b *endpointHelpBadge) MouseMoved(*desktop.MouseEvent) {}
func (b *endpointHelpBadge) MouseOut()                      {}
func (b *endpointHelpBadge) Tapped(*fyne.PointEvent) {
	if b.tipOverlay != nil {
		b.hideTip()
		return
	}
	b.showTip()
}
func (b *endpointHelpBadge) Cursor() desktop.Cursor { return desktop.PointerCursor }

// DeviceDashboardEndpointMeter shows a USBridge KVM's USB endpoint budget
// above the Devices dashboard: one cell per IN and per OUT endpoint, each
// taken cell in the colour of the function holding it, the free ones
// empty, and a legend of the functions with what each takes. Hidden while
// the KVM reports no budget (nothing limited).
type DeviceDashboardEndpointMeter struct {
	widget.BaseWidget

	budgetIn, budgetOut int
	uses                []EndpointUse
}

// NewDeviceDashboardEndpointMeter returns a hidden meter.
func NewDeviceDashboardEndpointMeter() *DeviceDashboardEndpointMeter {
	m := &DeviceDashboardEndpointMeter{}
	m.ExtendBaseWidget(m)
	m.Hide()
	return m
}

// Set shows budgetIn/budgetOut cells filled by uses in order; a zero
// budget hides the meter.
func (m *DeviceDashboardEndpointMeter) Set(budgetIn, budgetOut int, uses []EndpointUse) {
	m.budgetIn, m.budgetOut = budgetIn, budgetOut
	m.uses = append(m.uses[:0], uses...)
	if budgetIn <= 0 || budgetOut <= 0 {
		m.Hide()
	} else {
		m.Show()
	}
	m.Refresh()
}

func (m *DeviceDashboardEndpointMeter) CreateRenderer() fyne.WidgetRenderer {
	r := &endpointMeterRenderer{m: m}
	r.bg = canvas.NewRectangle(design.ColorGray900)
	r.bg.CornerRadius = 10
	r.bg.StrokeWidth = 1
	r.bg.StrokeColor = deviceDashboardCardSep
	r.helpBtn = newEndpointHelpBadge()
	r.summaryBg = canvas.NewRectangle(color.NRGBA{R: 0x2d, G: 0xd4, B: 0xbf, A: 0x1a})
	r.summaryBg.CornerRadius = 6
	r.summaryBg.StrokeWidth = 1
	r.rebuild()
	return r
}

const (
	endpointCellW   = float32(20)
	endpointCellH   = float32(10)
	endpointCellGap = float32(4)
	endpointPadX    = float32(14)
	endpointPadY    = float32(10)
	endpointRowGap  = float32(8)
	endpointTextSz  = float32(11)
	endpointSmallSz = float32(9)
)

type endpointMeterRenderer struct {
	m         *DeviceDashboardEndpointMeter
	bg        *canvas.Rectangle
	helpBtn   *endpointHelpBadge
	summaryBg *canvas.Rectangle

	title, summary *canvas.Text
	inLbl, outLbl  *canvas.Text
	inCells        []*canvas.Rectangle
	outCells       []*canvas.Rectangle
	legendDots     []*canvas.Rectangle
	legendTexts    []*canvas.Text
	objects        []fyne.CanvasObject
}

// cellColors lays the uses out over n cells of one direction (in: IN
// endpoints, else OUT): the colour of each taken cell, nil for free ones;
// more taken than there are cells shows the overflow in red on the last.
func cellColors(uses []EndpointUse, n int, in bool) ([]color.Color, bool) {
	cols := make([]color.Color, 0, n)
	over := false
	for _, u := range uses {
		k := u.Out
		if in {
			k = u.In
		}
		for i := 0; i < k; i++ {
			if len(cols) < n {
				cols = append(cols, EndpointKindColor(u.Kind))
			} else {
				over = true
			}
		}
	}
	for len(cols) < n {
		cols = append(cols, nil)
	}
	return cols, over
}

func (r *endpointMeterRenderer) rebuild() {
	m := r.m
	strs := i18n.Current
	if strs == nil {
		strs = i18n.EN()
	}
	usedIn, usedOut := 0, 0
	for _, u := range m.uses {
		usedIn += u.In
		usedOut += u.Out
	}
	r.title = canvas.NewText(strs.DevicesUSBEndpoints, design.ColorTextLight)
	r.title.TextSize = endpointTextSz
	r.title.TextStyle = fyne.TextStyle{Bold: true}

	freeIn, freeOut := m.budgetIn-usedIn, m.budgetOut-usedOut
	overBudget := freeIn < 0 || freeOut < 0
	dirFull := freeIn <= 0 || freeOut <= 0
	summaryCol := color.Color(DeviceDashboardAccentTeal)
	r.summaryBg.FillColor = color.NRGBA{R: 0x2d, G: 0xd4, B: 0xbf, A: 0x16}
	r.summaryBg.StrokeColor = color.NRGBA{R: 0x2d, G: 0xd4, B: 0xbf, A: 0x44}
	if overBudget {
		summaryCol = color.NRGBA{R: 0xff, G: 0x6b, B: 0x6b, A: 0xff}
		r.summaryBg.FillColor = color.NRGBA{R: 0xff, G: 0x5c, B: 0x5c, A: 0x1e}
		r.summaryBg.StrokeColor = color.NRGBA{R: 0xff, G: 0x5c, B: 0x5c, A: 0x55}
	} else if dirFull {
		summaryCol = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0xff}
		r.summaryBg.FillColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x1a}
		r.summaryBg.StrokeColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x50}
	}
	if freeIn < 0 {
		freeIn = 0
	}
	if freeOut < 0 {
		freeOut = 0
	}
	summaryStr := fmt.Sprintf(strs.DevicesUSBEndpointsFree, freeIn, freeOut)
	if dirFull && strs.DevicesUSBEndpointsFull != "" {
		summaryStr = fmt.Sprintf("%s · %s", strs.DevicesUSBEndpointsFull, summaryStr)
	}
	r.summary = canvas.NewText(summaryStr, summaryCol)
	r.summary.TextSize = endpointSmallSz
	r.summary.TextStyle = fyne.TextStyle{Bold: true}

	r.inLbl = canvas.NewText(fmt.Sprintf("IN %d/%d", usedIn, m.budgetIn), design.ColorTextLight)
	r.inLbl.TextSize = endpointSmallSz
	r.inLbl.TextStyle = fyne.TextStyle{Monospace: true}
	r.outLbl = canvas.NewText(fmt.Sprintf("OUT %d/%d", usedOut, m.budgetOut), design.ColorTextLight)
	r.outLbl.TextSize = endpointSmallSz
	r.outLbl.TextStyle = fyne.TextStyle{Monospace: true}

	mk := func(c color.Color, last, over bool) *canvas.Rectangle {
		rect := canvas.NewRectangle(color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x12})
		rect.StrokeWidth = 1
		rect.StrokeColor = color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x1a}
		if c != nil {
			rect.FillColor = c
			rect.StrokeColor = color.Transparent
		}
		if last && over {
			rect.FillColor = color.NRGBA{R: 0xff, G: 0x5c, B: 0x5c, A: 0xff}
			rect.StrokeColor = color.Transparent
		}
		rect.CornerRadius = 3
		return rect
	}
	inCols, inOver := cellColors(m.uses, m.budgetIn, true)
	outCols, outOver := cellColors(m.uses, m.budgetOut, false)
	r.inCells = r.inCells[:0]
	for i, c := range inCols {
		r.inCells = append(r.inCells, mk(c, i == len(inCols)-1, inOver))
	}
	r.outCells = r.outCells[:0]
	for i, c := range outCols {
		r.outCells = append(r.outCells, mk(c, i == len(outCols)-1, outOver))
	}

	r.legendDots, r.legendTexts = r.legendDots[:0], r.legendTexts[:0]
	for _, u := range m.uses {
		if u.In == 0 && u.Out == 0 {
			continue
		}
		dot := canvas.NewRectangle(EndpointKindColor(u.Kind))
		dot.CornerRadius = 3
		t := canvas.NewText(fmt.Sprintf("%s (%s)", u.Label, EndpointChipText(u.In, u.Out)), design.ColorTextMuted)
		t.TextSize = endpointSmallSz
		r.legendDots = append(r.legendDots, dot)
		r.legendTexts = append(r.legendTexts, t)
	}

	r.objects = []fyne.CanvasObject{r.bg, r.title, r.helpBtn, r.summaryBg, r.summary, r.inLbl, r.outLbl}
	for _, c := range r.inCells {
		r.objects = append(r.objects, c)
	}
	for _, c := range r.outCells {
		r.objects = append(r.objects, c)
	}
	for i := range r.legendDots {
		r.objects = append(r.objects, r.legendDots[i], r.legendTexts[i])
	}
}

func (r *endpointMeterRenderer) cellsWidth(n int, cellW float32) float32 {
	if n <= 0 {
		return 0
	}
	return float32(n)*cellW + float32(n-1)*endpointCellGap
}

// legendRows lays the legend out in rows no wider than width: the start
// position of each entry.
func (r *endpointMeterRenderer) legendRows(width float32) (pos []fyne.Position, height float32) {
	if width <= 0 {
		width = 300
	}
	x, y := float32(0), float32(0)
	lineH := float32(0)
	for _, t := range r.legendTexts {
		w := float32(8) + 5 + t.MinSize().Width
		if x > 0 && x+w > width {
			x = 0
			y += lineH + 4
		}
		pos = append(pos, fyne.NewPos(x, y))
		x += w + 14
		if h := t.MinSize().Height; h > lineH {
			lineH = h
		}
	}
	if len(pos) > 0 {
		height = y + lineH
	}
	return pos, height
}

func (r *endpointMeterRenderer) Layout(size fyne.Size) {
	r.bg.Resize(size)
	r.bg.Move(fyne.NewPos(0, 0))
	x, y := endpointPadX, endpointPadY

	ts := r.title.MinSize()
	r.title.Move(fyne.NewPos(x, y))
	r.title.Resize(ts)

	hs := r.helpBtn.MinSize()
	r.helpBtn.Move(fyne.NewPos(x+ts.Width+6, y+(ts.Height-hs.Height)/2))
	r.helpBtn.Resize(hs)

	ss := r.summary.MinSize()
	pillW, pillH := ss.Width+12, ss.Height+4
	pillX := size.Width - endpointPadX - pillW
	pillY := y + (ts.Height-pillH)/2
	r.summaryBg.Move(fyne.NewPos(pillX, pillY))
	r.summaryBg.Resize(fyne.NewSize(pillW, pillH))
	r.summary.Move(fyne.NewPos(pillX+6, pillY+2))
	r.summary.Resize(ss)
	y += ts.Height + endpointRowGap

	// Responsive cell width so 9+5 endpoints never overflow narrow windows.
	availW := size.Width - 2*endpointPadX
	cellW := endpointCellW
	inLblW := r.inLbl.MinSize().Width
	outLblW := r.outLbl.MinSize().Width
	totalCells := len(r.inCells) + len(r.outCells)
	sideBySideFixed := inLblW + 8 + outLblW + 8 + 20 + float32(max(len(r.inCells)-1, 0)+max(len(r.outCells)-1, 0))*endpointCellGap
	stackBars := IsMobile() || (availW > 0 && sideBySideFixed+float32(totalCells)*10 > availW)
	if !stackBars && totalCells > 0 && availW > 0 {
		if fit := (availW - sideBySideFixed) / float32(totalCells); fit < cellW {
			cellW = fit
		}
		if cellW < 10 {
			cellW = 10
		}
	}

	rowH := r.inLbl.MinSize().Height
	if endpointCellH > rowH {
		rowH = endpointCellH
	}
	place := func(lbl *canvas.Text, cells []*canvas.Rectangle, startX, rowY float32) float32 {
		ls := lbl.MinSize()
		lbl.Move(fyne.NewPos(startX, rowY+(rowH-ls.Height)/2))
		lbl.Resize(ls)
		cx := startX + ls.Width + 8
		cy := rowY + (rowH-endpointCellH)/2
		for _, c := range cells {
			c.Move(fyne.NewPos(cx, cy))
			c.Resize(fyne.NewSize(cellW, endpointCellH))
			cx += cellW + endpointCellGap
		}
		return cx
	}

	if stackBars {
		place(r.inLbl, r.inCells, endpointPadX, y)
		y += rowH + 4
		place(r.outLbl, r.outCells, endpointPadX, y)
		y += rowH + endpointRowGap
	} else {
		endX := place(r.inLbl, r.inCells, endpointPadX, y)
		place(r.outLbl, r.outCells, endX+18, y)
		y += rowH + endpointRowGap
	}

	pos, _ := r.legendRows(availW)
	for i, p := range pos {
		t := r.legendTexts[i]
		th := t.MinSize().Height
		r.legendDots[i].Move(fyne.NewPos(endpointPadX+p.X, y+p.Y+(th-8)/2))
		r.legendDots[i].Resize(fyne.NewSize(8, 8))
		t.Move(fyne.NewPos(endpointPadX+p.X+13, y+p.Y))
		t.Resize(t.MinSize())
	}
}

func (r *endpointMeterRenderer) MinSize() fyne.Size {
	if !r.m.Visible() {
		return fyne.NewSize(0, 0)
	}
	ts := r.title.MinSize()
	rowH := r.inLbl.MinSize().Height
	if endpointCellH > rowH {
		rowH = endpointCellH
	}
	w := r.m.Size().Width - 2*endpointPadX
	if w <= 0 {
		w = 420
	}
	_, legendH := r.legendRows(w)
	barsH := rowH
	if IsMobile() {
		barsH = rowH*2 + 4
	}
	h := endpointPadY + ts.Height + endpointRowGap + barsH
	if legendH > 0 {
		h += endpointRowGap + legendH
	}
	minW := ts.Width + 6 + r.helpBtn.MinSize().Width + 24 + r.summary.MinSize().Width + 12 + 2*endpointPadX
	if IsMobile() {
		minW = 1
	}
	return fyne.NewSize(minW, h+endpointPadY)
}

func (r *endpointMeterRenderer) Refresh() {
	r.rebuild()
	r.Layout(r.m.Size())
	canvas.Refresh(r.m)
}

func (r *endpointMeterRenderer) Objects() []fyne.CanvasObject { return r.objects }
func (r *endpointMeterRenderer) Destroy()                     {}
