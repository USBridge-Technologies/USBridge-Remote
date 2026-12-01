package view

import (
	"image/color"
	"strings"

	"usbridge-client/internal/gui/design"
	"usbridge-client/internal/gui/i18n"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/driver/desktop"
	"fyne.io/fyne/v2/widget"
)

// ProfileOption describes one selectable sub-profile inside the High Emulate
// dropdown block.
type ProfileOption struct {
	ID          string
	Title       string
	Description string
	Available   []string
	Active      bool
}

// DeviceProfileBarState is the full display state rendered by
// DeviceDashboardProfileBar.
type DeviceProfileBarState struct {
	// ActiveGroup is "full", "high_emulate", or "custom".
	ActiveGroup string
	// ActiveID is the concrete profile ID ("full", "custom",
	// "high_emulate_kbm", "high_emulate_tablet", "high_emulate_kbm_audio").
	ActiveID string
	// Expanded controls whether the High Emulate dropdown panel is open.
	Expanded bool
	// Disabled greys out interactive controls while an operation is in flight.
	Disabled bool
	// Description is the one-line summary of the active preset.
	Description string
	// Available lists the device capabilities active in the current preset.
	Available []string
	// Warning is shown in an amber banner when the active preset locks out
	// audio, RNDIS, storage, MTP backups, or snapshots.
	Warning string
	// ExtraHint is an optional muted note inside the High Emulate panel
	// (e.g. Linux kernel driver note for Wacom/Huion tablet VIDs).
	ExtraHint string
	// HighEmulateOptions are the corporate sub-variants shown when Expanded.
	HighEmulateOptions []ProfileOption
	// USBIdentityPicker and EDIDPicker are optional KVM hardware identity
	// dropdowns embedded inside the High Emulate block.
	USBIdentityPicker fyne.CanvasObject
	EDIDPicker        fyne.CanvasObject
}

// DeviceDashboardProfileBar sits at the top of the Devices tab alongside the
// USB endpoints meter: game-style preset tabs (Full / High Emulate / Custom),
// an expandable corporate High Emulate panel with sub-profiles and USB/EDID
// identity pickers, available-device chips, and a warning banner when
// features are locked out.
type DeviceDashboardProfileBar struct {
	widget.BaseWidget

	state               DeviceProfileBarState
	onSelectFull        func()
	onToggleHighEmulate func()
	onSelectSubProfile  func(id string)

	root *fyne.Container
}

// NewDeviceDashboardProfileBar returns a hidden profile bar until SetState
// makes it visible on USBridge hardware KVMs.
func NewDeviceDashboardProfileBar(
	onSelectFull func(),
	onToggleHighEmulate func(),
	onSelectSubProfile func(id string),
) *DeviceDashboardProfileBar {
	b := &DeviceDashboardProfileBar{
		onSelectFull:        onSelectFull,
		onToggleHighEmulate: onToggleHighEmulate,
		onSelectSubProfile:  onSelectSubProfile,
		root:                container.NewMax(),
	}
	b.ExtendBaseWidget(b)
	b.Hide()
	return b
}

// SetState updates the profile bar's state and rebuilds its visual tree.
func (b *DeviceDashboardProfileBar) SetState(st DeviceProfileBarState) {
	b.state = st
	b.rebuild()
	b.Refresh()
}

func (b *DeviceDashboardProfileBar) CreateRenderer() fyne.WidgetRenderer {
	return widget.NewSimpleRenderer(b.root)
}

// profilePillButton is a compact clickable pill button for the top preset
// switcher ("Full", "High Emulate ▾", "Custom").
type profilePillButton struct {
	widget.BaseWidget

	label    string
	active   bool
	amber    bool
	disabled bool
	hovered  bool
	onTap    func()
}

func newProfilePillButton(label string, active, amber, disabled bool, onTap func()) *profilePillButton {
	p := &profilePillButton{
		label:    label,
		active:   active,
		amber:    amber,
		disabled: disabled,
		onTap:    onTap,
	}
	p.ExtendBaseWidget(p)
	return p
}

func (p *profilePillButton) Tapped(*fyne.PointEvent) {
	if !p.disabled && p.onTap != nil {
		p.onTap()
	}
}

func (p *profilePillButton) MouseIn(*desktop.MouseEvent) {
	if !p.disabled {
		p.hovered = true
		p.Refresh()
	}
}

func (p *profilePillButton) MouseMoved(*desktop.MouseEvent) {}

func (p *profilePillButton) MouseOut() {
	if p.hovered {
		p.hovered = false
		p.Refresh()
	}
}

func (p *profilePillButton) Cursor() desktop.Cursor {
	if p.disabled {
		return desktop.DefaultCursor
	}
	return desktop.PointerCursor
}

func (p *profilePillButton) CreateRenderer() fyne.WidgetRenderer {
	bg := canvas.NewRectangle(color.Transparent)
	bg.CornerRadius = 7
	bg.StrokeWidth = 1
	txt := canvas.NewText(p.label, design.ColorTextLight)
	txt.TextSize = 10
	txt.TextStyle = fyne.TextStyle{Bold: true}
	r := &profilePillRenderer{p: p, bg: bg, txt: txt}
	r.Refresh()
	return r
}

type profilePillRenderer struct {
	p   *profilePillButton
	bg  *canvas.Rectangle
	txt *canvas.Text
}

func (r *profilePillRenderer) Layout(size fyne.Size) {
	r.bg.Resize(size)
	ts := r.txt.MinSize()
	r.txt.Move(fyne.NewPos((size.Width-ts.Width)/2, (size.Height-ts.Height)/2))
	r.txt.Resize(ts)
}

func (r *profilePillRenderer) MinSize() fyne.Size {
	ts := r.txt.MinSize()
	return fyne.NewSize(ts.Width+20, ts.Height+10)
}

func (r *profilePillRenderer) Refresh() {
	r.txt.Text = r.p.label
	switch {
	case r.p.active && r.p.amber:
		r.bg.FillColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x26}
		r.bg.StrokeColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0xaa}
		r.txt.Color = color.NRGBA{R: 0xff, G: 0xd0, B: 0x8a, A: 0xff}
	case r.p.active:
		r.bg.FillColor = color.NRGBA{R: 0x2d, G: 0xd4, B: 0xbf, A: 0x22}
		r.bg.StrokeColor = DeviceDashboardAccentTeal
		r.txt.Color = DeviceDashboardAccentTeal
	case r.p.hovered:
		r.bg.FillColor = color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x10}
		r.bg.StrokeColor = color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x2c}
		r.txt.Color = design.ColorTextLight
	default:
		r.bg.FillColor = color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x06}
		r.bg.StrokeColor = color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x18}
		r.txt.Color = design.ColorTextMuted
	}
	if r.p.disabled {
		r.txt.Color = color.NRGBA{R: 0x70, G: 0x74, B: 0x70, A: 0xff}
	}
	r.bg.Refresh()
	r.txt.Refresh()
}

func (r *profilePillRenderer) Objects() []fyne.CanvasObject {
	return []fyne.CanvasObject{r.bg, r.txt}
}
func (r *profilePillRenderer) Destroy() {}

// profileSubCard is one clickable corporate sub-profile option inside the
// High Emulate dropdown panel.
type profileSubCard struct {
	widget.BaseWidget

	opt      ProfileOption
	disabled bool
	hovered  bool
	onTap    func()
	bg       *canvas.Rectangle
	body     fyne.CanvasObject
}

func newProfileSubCard(opt ProfileOption, disabled bool, onTap func()) *profileSubCard {
	c := &profileSubCard{
		opt:      opt,
		disabled: disabled,
		onTap:    onTap,
	}
	c.bg = canvas.NewRectangle(color.Transparent)
	c.bg.CornerRadius = 8
	c.bg.StrokeWidth = 1

	dotColor := color.NRGBA{R: 0x60, G: 0x64, B: 0x60, A: 0xff}
	titleColor := design.ColorTextLight
	if opt.Active {
		dotColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0xff}
		titleColor = color.NRGBA{R: 0xff, G: 0xd0, B: 0x8a, A: 0xff}
	}
	dot := canvas.NewRectangle(dotColor)
	dot.CornerRadius = 4
	dot.SetMinSize(fyne.NewSize(8, 8))

	title := canvas.NewText(opt.Title, titleColor)
	title.TextSize = 10
	title.TextStyle = fyne.TextStyle{Bold: true}
	titleRow := container.New(&DeviceRowControlsLayout{Gap: 6}, dot, title)

	wrapW := float32(230)
	if IsMobile() {
		wrapW = 280
	}
	desc := newVideoDialogWrapText(wrapW, 10, false, videoDialogWrapSpan{
		Text:  opt.Description,
		Color: design.ColorTextMuted,
	})

	var stack []fyne.CanvasObject
	stack = append(stack, titleRow, desc)
	if len(opt.Available) > 0 {
		availColor := color.Color(DeviceDashboardAccentTeal)
		if opt.Active {
			availColor = color.NRGBA{R: 0xff, G: 0xd0, B: 0x8a, A: 0xff}
		}
		avail := newVideoDialogWrapText(wrapW, 9, false, videoDialogWrapSpan{
			Text:  strings.Join(opt.Available, " · "),
			Color: availColor,
		})
		stack = append(stack, avail)
	}
	c.body = container.NewMax(c.bg, NewInset(container.NewVBox(stack...), 10, 10, 8, 8))
	c.syncColors()
	c.ExtendBaseWidget(c)
	return c
}

func (c *profileSubCard) syncColors() {
	switch {
	case c.opt.Active:
		c.bg.FillColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x16}
		c.bg.StrokeColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x99}
	case c.hovered && !c.disabled:
		c.bg.FillColor = color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x0c}
		c.bg.StrokeColor = color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x30}
	default:
		c.bg.FillColor = color.NRGBA{R: 0xff, G: 0xff, B: 0xff, A: 0x05}
		c.bg.StrokeColor = deviceDashboardCardSep
	}
	c.bg.Refresh()
}

func (c *profileSubCard) Tapped(*fyne.PointEvent) {
	if !c.disabled && c.onTap != nil {
		c.onTap()
	}
}

func (c *profileSubCard) MouseIn(*desktop.MouseEvent) {
	if !c.disabled {
		c.hovered = true
		c.syncColors()
	}
}

func (c *profileSubCard) MouseMoved(*desktop.MouseEvent) {}

func (c *profileSubCard) MouseOut() {
	if c.hovered {
		c.hovered = false
		c.syncColors()
	}
}

func (c *profileSubCard) Cursor() desktop.Cursor {
	if c.disabled {
		return desktop.DefaultCursor
	}
	return desktop.PointerCursor
}

func (c *profileSubCard) CreateRenderer() fyne.WidgetRenderer {
	return widget.NewSimpleRenderer(c.body)
}

func newProfileAvailChip(text string, accent bool) fyne.CanvasObject {
	bg := canvas.NewRectangle(color.NRGBA{R: 0x2d, G: 0xd4, B: 0xbf, A: 0x14})
	bg.CornerRadius = 4
	bg.StrokeWidth = 1
	bg.StrokeColor = color.NRGBA{R: 0x2d, G: 0xd4, B: 0xbf, A: 0x40}
	txtCol := color.Color(DeviceDashboardAccentTeal)
	if accent {
		bg.FillColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x18}
		bg.StrokeColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x55}
		txtCol = color.NRGBA{R: 0xff, G: 0xd0, B: 0x8a, A: 0xff}
	}
	lbl := canvas.NewText(text, txtCol)
	lbl.TextSize = 8
	lbl.TextStyle = fyne.TextStyle{Bold: true}
	return container.NewMax(bg, NewInset(lbl, 6, 6, 2, 2))
}

// profileWrapLayout places small chips horizontally, wrapping onto new lines.
type profileWrapLayout struct {
	GapX, GapY float32
}

func (l *profileWrapLayout) Layout(objects []fyne.CanvasObject, size fyne.Size) {
	x, y, lineH := float32(0), float32(0), float32(0)
	for _, obj := range objects {
		if !obj.Visible() {
			continue
		}
		ms := obj.MinSize()
		if x > 0 && size.Width > 0 && x+ms.Width > size.Width {
			x = 0
			y += lineH + l.GapY
			lineH = 0
		}
		obj.Move(fyne.NewPos(x, y))
		obj.Resize(ms)
		x += ms.Width + l.GapX
		if ms.Height > lineH {
			lineH = ms.Height
		}
	}
}

func (l *profileWrapLayout) MinSize(objects []fyne.CanvasObject) fyne.Size {
	w, h := float32(0), float32(0)
	for i, obj := range objects {
		if !obj.Visible() {
			continue
		}
		ms := obj.MinSize()
		if i > 0 {
			w += l.GapX
		}
		w += ms.Width
		if ms.Height > h {
			h = ms.Height
		}
	}
	if IsMobile() {
		return fyne.NewSize(1, h)
	}
	return fyne.NewSize(w, h)
}

func (b *DeviceDashboardProfileBar) rebuild() {
	st := b.state
	strs := i18n.Current
	if strs == nil {
		strs = i18n.EN()
	}

	bg := canvas.NewRectangle(design.ColorGray900)
	bg.CornerRadius = 10
	bg.StrokeWidth = 1
	bg.StrokeColor = deviceDashboardCardSep
	if st.ActiveGroup == "high_emulate" {
		bg.StrokeColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x66}
	}

	title := canvas.NewText(strs.DevicesProfileTitle, design.ColorTextLight)
	title.TextSize = 11
	title.TextStyle = fyne.TextStyle{Bold: true}

	highLabel := strs.DevicesProfileHighEmulate + " ▾"
	if st.Expanded {
		highLabel = strs.DevicesProfileHighEmulate + " ▴"
	}
	fullBtn := newProfilePillButton(strs.DevicesProfileFull, st.ActiveGroup == "full", false, st.Disabled, b.onSelectFull)
	highBtn := newProfilePillButton(highLabel, st.ActiveGroup == "high_emulate", true, st.Disabled, b.onToggleHighEmulate)

	pills := container.New(&DeviceRowControlsLayout{Gap: 6}, fullBtn, highBtn)
	var header fyne.CanvasObject
	if IsMobile() {
		header = container.NewVBox(title, pills)
	} else {
		header = container.NewBorder(nil, nil, title, pills)
	}

	var rows []fyne.CanvasObject
	rows = append(rows, header)

	bodyWrapW := float32(720)
	if IsMobile() {
		bodyWrapW = 300
	}

	if strings.TrimSpace(st.Description) != "" {
		desc := newVideoDialogWrapText(bodyWrapW, 10, false, videoDialogWrapSpan{
			Text:  st.Description,
			Color: design.ColorTextMuted,
		})
		rows = append(rows, desc)
	}

	if len(st.Available) > 0 {
		if IsMobile() {
			availColor := color.Color(DeviceDashboardAccentTeal)
			if st.ActiveGroup == "high_emulate" {
				availColor = color.NRGBA{R: 0xff, G: 0xd0, B: 0x8a, A: 0xff}
			}
			avail := newVideoDialogWrapText(bodyWrapW, 10, false,
				videoDialogWrapSpan{Text: strs.DevicesProfileAvailable + " ", Color: design.ColorTextMuted},
				videoDialogWrapSpan{Text: strings.Join(st.Available, " · "), Color: availColor},
			)
			rows = append(rows, avail)
		} else {
			availLbl := canvas.NewText(strs.DevicesProfileAvailable, design.ColorTextMuted)
			availLbl.TextSize = 9
			availLbl.TextStyle = fyne.TextStyle{Bold: true}
			items := make([]fyne.CanvasObject, 0, 1+len(st.Available))
			items = append(items, availLbl)
			for _, a := range st.Available {
				items = append(items, newProfileAvailChip(a, st.ActiveGroup == "high_emulate"))
			}
			rows = append(rows, container.New(&profileWrapLayout{GapX: 6, GapY: 4}, items...))
		}
	}

	if strings.TrimSpace(st.Warning) != "" {
		warnBg := canvas.NewRectangle(color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x16})
		warnBg.CornerRadius = 6
		warnBg.StrokeWidth = 1
		warnBg.StrokeColor = color.NRGBA{R: 0xff, G: 0xb4, B: 0x5c, A: 0x50}
		warnWrapW := bodyWrapW - 20
		if warnWrapW < 200 {
			warnWrapW = 200
		}
		warnLbl := newVideoDialogWrapText(warnWrapW, 10, false, videoDialogWrapSpan{
			Text:  "⚠ " + st.Warning,
			Color: color.NRGBA{R: 0xff, G: 0xd0, B: 0x8a, A: 0xff},
		})
		rows = append(rows, container.NewMax(warnBg, NewInset(warnLbl, 10, 10, 6, 6)))
	}

	if st.Expanded && len(st.HighEmulateOptions) > 0 {
		sep := canvas.NewRectangle(deviceDashboardCardSep)
		sep.SetMinSize(fyne.NewSize(0, 1))
		rows = append(rows, sep)

		// USB Identity & Monitor EDID pickers placed above the sub-profile cards
		// so dropdown popups and clicks never collide with card bounds.
		var idControls []fyne.CanvasObject
		if st.USBIdentityPicker != nil {
			lbl := canvas.NewText(strs.DevicesProfileUSBIdentityLabel+":", design.ColorTextMuted)
			lbl.TextSize = 9
			lbl.TextStyle = fyne.TextStyle{Bold: true}
			if IsMobile() {
				idControls = append(idControls, container.NewBorder(nil, nil, lbl, st.USBIdentityPicker))
			} else {
				idControls = append(idControls, container.New(&DeviceRowControlsLayout{Gap: 6}, lbl, st.USBIdentityPicker))
			}
		}
		if st.EDIDPicker != nil {
			lbl := canvas.NewText(strs.DevicesProfileEDIDLabel+":", design.ColorTextMuted)
			lbl.TextSize = 9
			lbl.TextStyle = fyne.TextStyle{Bold: true}
			if IsMobile() {
				idControls = append(idControls, container.NewBorder(nil, nil, lbl, st.EDIDPicker))
			} else {
				idControls = append(idControls, container.New(&DeviceRowControlsLayout{Gap: 6}, lbl, st.EDIDPicker))
			}
		}
		if len(idControls) > 0 {
			if IsMobile() {
				rows = append(rows, container.NewVBox(idControls...))
			} else {
				rows = append(rows, container.New(&DeviceRowControlsLayout{Gap: 16}, idControls...))
			}
		}

		subCards := make([]fyne.CanvasObject, 0, len(st.HighEmulateOptions))
		for _, opt := range st.HighEmulateOptions {
			id := opt.ID
			subCards = append(subCards, newProfileSubCard(opt, st.Disabled, func() {
				if b.onSelectSubProfile != nil {
					b.onSelectSubProfile(id)
				}
			}))
		}
		rows = append(rows, container.New(&DeviceDashboardPairLayout{Gap: 10}, subCards...))

		if strings.TrimSpace(st.ExtraHint) != "" {
			hint := newVideoDialogWrapText(bodyWrapW, 10, false, videoDialogWrapSpan{
				Text:  st.ExtraHint,
				Color: design.ColorTextMuted,
			})
			rows = append(rows, hint)
		}
	}

	card := container.NewMax(bg, NewInset(container.NewVBox(rows...), 14, 14, 10, 10))
	b.root.Objects = []fyne.CanvasObject{card}
	b.root.Refresh()
}
