package view

import (
	"fmt"
	"image/color"

	"usbridge-client/internal/gui/design"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/driver/desktop"
	"fyne.io/fyne/v2/theme"
	"fyne.io/fyne/v2/widget"
)

// EndpointChip is the small plaque on a device row telling what the device
// takes from the KVM's USB endpoints ("1 IN · 1 OUT"). Hovering it (tapping
// on touch screens) opens a note with the details: the budget, what is
// free, and -- when the device doesn't fit -- what to switch off.
// NoRoom paints it amber: switching the device on would be refused.
type EndpointChip struct {
	widget.BaseWidget

	In, Out int
	Tip     string
	NoRoom  bool

	popup *widget.PopUp
}

// NewEndpointChip returns the plaque for a device taking in IN and out OUT
// endpoints, with tip as its note.
func NewEndpointChip(in, out int, tip string, noRoom bool) *EndpointChip {
	c := &EndpointChip{In: in, Out: out, Tip: tip, NoRoom: noRoom}
	c.ExtendBaseWidget(c)
	return c
}

// EndpointChipText is the plaque's text: "1 IN · 1 OUT", "2 IN", "1 OUT", "0".
func EndpointChipText(in, out int) string {
	switch {
	case in > 0 && out > 0:
		return fmt.Sprintf("%d IN · %d OUT", in, out)
	case out > 0:
		return fmt.Sprintf("%d OUT", out)
	case in > 0:
		return fmt.Sprintf("%d IN", in)
	}
	return "0 EP"
}

func (c *EndpointChip) accent() color.Color {
	if c.NoRoom {
		return color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0xff}
	}
	return design.ColorTextMuted
}

func (c *EndpointChip) CreateRenderer() fyne.WidgetRenderer {
	border := canvas.NewRectangle(color.Transparent)
	border.CornerRadius = 4
	border.StrokeWidth = 1
	label := canvas.NewText("", color.White)
	label.TextSize = 8
	label.TextStyle = fyne.TextStyle{Monospace: true}
	r := &endpointChipRenderer{c: c, border: border, label: label}
	r.Refresh()
	return r
}

type endpointChipRenderer struct {
	c      *EndpointChip
	border *canvas.Rectangle
	label  *canvas.Text
}

func (r *endpointChipRenderer) Layout(size fyne.Size) {
	r.border.Resize(size)
	ls := r.label.MinSize()
	r.label.Move(fyne.NewPos((size.Width-ls.Width)/2, (size.Height-ls.Height)/2))
	r.label.Resize(ls)
}

func (r *endpointChipRenderer) MinSize() fyne.Size {
	ls := r.label.MinSize()
	return fyne.NewSize(ls.Width+10, ls.Height+2)
}

func (r *endpointChipRenderer) Refresh() {
	a := r.c.accent()
	r.border.StrokeColor = a
	r.label.Color = a
	r.label.Text = EndpointChipText(r.c.In, r.c.Out)
	r.border.Refresh()
	r.label.Refresh()
}

func (r *endpointChipRenderer) Objects() []fyne.CanvasObject {
	return []fyne.CanvasObject{r.border, r.label}
}
func (r *endpointChipRenderer) Destroy() {}

func (c *EndpointChip) showTip() {
	if c.Tip == "" || c.popup != nil {
		return
	}
	cnv := fyne.CurrentApp().Driver().CanvasForObject(c)
	if cnv == nil {
		return
	}
	text := widget.NewLabel(c.Tip)
	text.Wrapping = fyne.TextWrapWord
	// Wrapped at 300 px; a short note is as wide as its text.
	w := fyne.MeasureText(c.Tip, theme.TextSize(), fyne.TextStyle{}).Width + 2*theme.InnerPadding()
	if w > 300 {
		w = 300
	}
	text.Resize(fyne.NewSize(w, 0))
	box := container.NewGridWrap(fyne.NewSize(w, text.MinSize().Height), text)
	c.popup = widget.NewPopUp(box, cnv)
	pos := fyne.CurrentApp().Driver().AbsolutePositionForObject(c)
	ps := c.popup.MinSize()
	x := pos.X + c.Size().Width - ps.Width
	if x < 4 {
		x = 4
	}
	y := pos.Y + c.Size().Height + 4
	if y+ps.Height > cnv.Size().Height {
		y = pos.Y - ps.Height - 4
	}
	c.popup.ShowAtPosition(fyne.NewPos(x, y))
}

func (c *EndpointChip) hideTip() {
	if c.popup != nil {
		c.popup.Hide()
		c.popup = nil
	}
}

// MouseIn opens the note, MouseOut closes it.
func (c *EndpointChip) MouseIn(*desktop.MouseEvent)    { c.showTip() }
func (c *EndpointChip) MouseMoved(*desktop.MouseEvent) {}
func (c *EndpointChip) MouseOut()                      { c.hideTip() }

// Tapped toggles the note (touch screens have no hover).
func (c *EndpointChip) Tapped(*fyne.PointEvent) {
	if c.popup != nil {
		c.hideTip()
		return
	}
	c.showTip()
}

func (c *EndpointChip) Cursor() desktop.Cursor { return desktop.DefaultCursor }
