package view

import (
	"fmt"
	"image/color"

	"usbridge-client/internal/gui/design"
	"usbridge-client/internal/gui/i18n"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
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
	case "usbaudio", "midi", "microphone":
		return color.NRGBA{R: 0xb3, G: 0x9d, B: 0xff, A: 0xff} // violet
	case "drive", "mtp":
		return color.NRGBA{R: 0x6c, G: 0xb6, B: 0xff, A: 0xff} // blue
	default:
		return color.NRGBA{R: 0xa0, G: 0xa0, B: 0xa0, A: 0xff}
	}
}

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
	r.bg = canvas.NewRectangle(color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x08})
	r.bg.CornerRadius = 8
	r.rebuild()
	return r
}

const (
	endpointCellW   = float32(18)
	endpointCellH   = float32(8)
	endpointCellGap = float32(3)
	endpointPadX    = float32(12)
	endpointPadY    = float32(8)
	endpointRowGap  = float32(6)
	endpointTextSz  = float32(10)
	endpointSmallSz = float32(9)
)

type endpointMeterRenderer struct {
	m  *DeviceDashboardEndpointMeter
	bg *canvas.Rectangle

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
	usedIn, usedOut := 0, 0
	for _, u := range m.uses {
		usedIn += u.In
		usedOut += u.Out
	}
	r.title = canvas.NewText(strs.DevicesUSBEndpoints, design.ColorTextLight)
	r.title.TextSize = endpointTextSz
	r.title.TextStyle = fyne.TextStyle{Bold: true}
	freeIn, freeOut := m.budgetIn-usedIn, m.budgetOut-usedOut
	summaryCol := color.Color(design.ColorStatusBarIndicatorText)
	if freeIn <= 0 || freeOut <= 0 {
		summaryCol = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0xff} // amber: one direction is full
	}
	if freeIn < 0 || freeOut < 0 {
		freeIn, freeOut = max(freeIn, 0), max(freeOut, 0)
	}
	r.summary = canvas.NewText(fmt.Sprintf(strs.DevicesUSBEndpointsFree, freeIn, freeOut), summaryCol)
	r.summary.TextSize = endpointSmallSz

	r.inLbl = canvas.NewText(fmt.Sprintf("IN %d/%d", usedIn, m.budgetIn), design.ColorTextMuted)
	r.inLbl.TextSize = endpointSmallSz
	r.outLbl = canvas.NewText(fmt.Sprintf("OUT %d/%d", usedOut, m.budgetOut), design.ColorTextMuted)
	r.outLbl.TextSize = endpointSmallSz

	mk := func(c color.Color, last, over bool) *canvas.Rectangle {
		rect := canvas.NewRectangle(color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x14})
		if c != nil {
			rect.FillColor = c
		}
		if last && over {
			rect.FillColor = color.NRGBA{R: 0xff, G: 0x5c, B: 0x5c, A: 0xff}
		}
		rect.CornerRadius = 2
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
		dot.CornerRadius = 2
		t := canvas.NewText(fmt.Sprintf("%s  %d·%d", u.Label, u.In, u.Out), design.ColorTextMuted)
		t.TextSize = endpointSmallSz
		r.legendDots = append(r.legendDots, dot)
		r.legendTexts = append(r.legendTexts, t)
	}

	r.objects = []fyne.CanvasObject{r.bg, r.title, r.summary, r.inLbl, r.outLbl}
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

func (r *endpointMeterRenderer) cellsWidth(n int) float32 {
	if n <= 0 {
		return 0
	}
	return float32(n)*endpointCellW + float32(n-1)*endpointCellGap
}

// legendRows lays the legend out in rows no wider than width: the start
// position of each entry.
func (r *endpointMeterRenderer) legendRows(width float32) (pos []fyne.Position, height float32) {
	x, y := float32(0), float32(0)
	lineH := float32(0)
	for i, t := range r.legendTexts {
		w := endpointCellH + 5 + t.MinSize().Width
		if x > 0 && x+w > width {
			x = 0
			y += lineH + 3
		}
		pos = append(pos, fyne.NewPos(x, y))
		x += w + 14
		if h := t.MinSize().Height; h > lineH {
			lineH = h
		}
		_ = i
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
	ss := r.summary.MinSize()
	r.summary.Move(fyne.NewPos(size.Width-endpointPadX-ss.Width, y+(ts.Height-ss.Height)/2))
	r.summary.Resize(ss)
	y += ts.Height + endpointRowGap

	// IN and OUT side by side: "IN 4/4 ■■■■   OUT 2/4 ■■□□".
	rowH := r.inLbl.MinSize().Height
	place := func(lbl *canvas.Text, cells []*canvas.Rectangle, x float32) float32 {
		ls := lbl.MinSize()
		lbl.Move(fyne.NewPos(x, y))
		lbl.Resize(ls)
		x += ls.Width + 8
		cy := y + (rowH-endpointCellH)/2
		for _, c := range cells {
			c.Move(fyne.NewPos(x, cy))
			c.Resize(fyne.NewSize(endpointCellW, endpointCellH))
			x += endpointCellW + endpointCellGap
		}
		return x
	}
	x = place(r.inLbl, r.inCells, x)
	place(r.outLbl, r.outCells, x+18)
	y += rowH + endpointRowGap

	pos, _ := r.legendRows(size.Width - 2*endpointPadX)
	for i, p := range pos {
		t := r.legendTexts[i]
		th := t.MinSize().Height
		r.legendDots[i].Move(fyne.NewPos(endpointPadX+p.X, y+p.Y+(th-endpointCellH)/2))
		r.legendDots[i].Resize(fyne.NewSize(endpointCellH, endpointCellH))
		t.Move(fyne.NewPos(endpointPadX+p.X+endpointCellH+5, y+p.Y))
		t.Resize(t.MinSize())
	}
}

func (r *endpointMeterRenderer) MinSize() fyne.Size {
	if !r.m.Visible() {
		return fyne.NewSize(0, 0)
	}
	ts := r.title.MinSize()
	rowH := r.inLbl.MinSize().Height
	cellsW := r.inLbl.MinSize().Width + 8 + r.cellsWidth(len(r.inCells)) + 18 + r.outLbl.MinSize().Width + 8 + r.cellsWidth(len(r.outCells))
	w := cellsW
	if tw := ts.Width + 24 + r.summary.MinSize().Width; tw > w {
		w = tw
	}
	_, legendH := r.legendRows(w)
	h := endpointPadY + ts.Height + endpointRowGap + rowH
	if legendH > 0 {
		h += endpointRowGap + legendH
	}
	return fyne.NewSize(w+2*endpointPadX, h+endpointPadY)
}

func (r *endpointMeterRenderer) Refresh() {
	r.rebuild()
	r.Layout(r.m.Size())
	canvas.Refresh(r.m)
}

func (r *endpointMeterRenderer) Objects() []fyne.CanvasObject { return r.objects }
func (r *endpointMeterRenderer) Destroy()                     {}
