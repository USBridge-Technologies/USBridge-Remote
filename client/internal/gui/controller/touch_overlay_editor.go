package controller

import (
	"fmt"
	"image/color"
	"math"
	"strconv"
	"strings"

	"usbridge-client/internal/gui/design"
	"usbridge-client/internal/gui/graphics"
	"usbridge-client/internal/gui/i18n"
	"usbridge-client/internal/gui/touchctl"
	"usbridge-client/internal/gui/view"

	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/canvas"
	"fyne.io/fyne/v2/container"
	"fyne.io/fyne/v2/driver/desktop"
	"fyne.io/fyne/v2/layout"
	"fyne.io/fyne/v2/widget"
)

// The layout editor is plain Fyne: while it is open the native video and
// the native controls layer are both hidden (the stream keeps running), so
// one editor serves Android and iOS alike. Controls are placed on a board
// with the video rect's size and position (or the whole screen in
// fullscreen mode), so what the user arranges here lands in the same spot
// over the game.

type touchEditor struct {
	vw     *VideoWidget
	win    fyne.Window
	layout touchctl.Layout
	sel    int
	closed bool

	// fullscreen arranges on the whole screen, as the overlay lies over a
	// fullscreen stream; panelsHidden folds the bars away to reach the
	// controls under them.
	fullscreen   bool
	panelsHidden bool

	topBox       *fyne.Container
	topLandscape bool

	// The toolbar floats: placed in a free band of the board on open and
	// on rotation, then wherever its ⠿ handle drags it. toolbarY < 0 =
	// not placed yet.
	toolbarY float32

	board  *layoutBoard
	props  *fyne.Container
	top    fyne.CanvasObject
	bottom fyne.CanvasObject
	pill   fyne.CanvasObject
	root   *editorRoot
	body   *fyne.Container
	name   *widget.Entry
}

// OpenTouchOverlayEditor edits the active layout full screen.
func (vw *VideoWidget) OpenTouchOverlayEditor() {
	if vw.parentWindow == nil {
		return
	}
	ed := &touchEditor{vw: vw, win: vw.parentWindow, layout: vw.TouchOverlayLayout(), sel: -1, toolbarY: -1}
	ed.layout.Normalize()
	if touchctl.IsPreset(ed.layout.ID) {
		// Saving a preset makes a copy; say so in the name.
		ed.layout.Name += " *"
	}
	ed.fullscreen = vw.fullscreenDialog != nil && vw.fullscreenDialog.IsFullscreen()
	suspendTouchOverlay(touchSuspendEditor, true)
	view.SetModalVideoHidden(true)
	ed.build()
	ed.win.Canvas().Overlays().Add(ed.root)
}

func (ed *touchEditor) close(save bool) {
	if ed.closed {
		return
	}
	ed.closed = true
	if save {
		ed.layout.Name = strings.TrimSpace(ed.name.Text)
		if ed.layout.Name == "" {
			ed.layout.Name = "Layout"
		}
		ed.vw.SaveTouchOverlayLayout(ed.layout)
	}
	ed.win.Canvas().Overlays().Remove(ed.root)
	view.SetModalVideoHidden(false)
	suspendTouchOverlay(touchSuspendEditor, false)
}

// editorRoot is the overlay object. Android's Back hides the top overlay
// (handleAndroidSystemBack); for the editor that must mean Cancel, or it
// would linger invisible on the overlay stack eating every tap with the
// video still hidden.
type editorRoot struct {
	widget.BaseWidget
	ed      *touchEditor
	content fyne.CanvasObject
}

func (r *editorRoot) CreateRenderer() fyne.WidgetRenderer {
	return widget.NewSimpleRenderer(r.content)
}

func (r *editorRoot) Hide() {
	if !r.ed.closed {
		fyne.Do(func() { r.ed.close(false) })
	}
	r.BaseWidget.Hide()
}

func (ed *touchEditor) build() {
	s := i18n.Current
	bg := canvas.NewRectangle(color.NRGBA{R: 14, G: 14, B: 18, A: 255})
	var frame fyne.CanvasObject = canvas.NewRectangle(color.NRGBA{R: 30, G: 32, B: 38, A: 255})
	if img := ed.vw.GetCurrentFrame(); img != nil {
		ci := canvas.NewImageFromImage(img)
		ci.FillMode = canvas.ImageFillStretch
		ci.Translucency = 0.35
		frame = ci
	}
	ed.board = newLayoutBoard(ed)

	ed.name = widget.NewEntry()
	ed.name.SetText(ed.layout.Name)
	ed.name.SetPlaceHolder(s.TouchOverlayName)

	ed.topBox = container.NewPadded()
	barBG := canvas.NewRectangle(color.NRGBA{R: 0x10, G: 0x12, B: 0x14, A: 0xf0})
	barBG.CornerRadius = 12
	barBG.StrokeColor = design.ColorStatusBarBorder
	barBG.StrokeWidth = 1
	ed.top = container.NewStack(barBG, ed.topBox)
	ed.buildTop(ed.isLandscape())

	ed.props = container.NewVBox()
	ed.bottom = container.NewStack(
		canvas.NewRectangle(color.NRGBA{R: 0, G: 0, B: 0, A: 215}),
		container.NewVScroll(container.NewPadded(ed.props)),
	)
	ed.refreshProps()

	unfold := newChip("▾", func() { ed.setPanelsHidden(false) })
	ed.pill = unfold
	ed.pill.Hide()

	ed.body = container.New(&editorLayout{ed: ed}, bg, frame, ed.board, ed.top, ed.bottom, ed.pill)
	ed.root = &editorRoot{ed: ed, content: ed.body}
	ed.root.ExtendBaseWidget(ed.root)
}

func (ed *touchEditor) isLandscape() bool {
	cs := ed.win.Canvas().Size()
	return cs.Width > cs.Height
}

// buildTop fills the top bar, one row in both orientations: the four
// "add" kinds sit behind a single ＋ menu so the row fits a phone in
// portrait. Rebuilt on rotation by editorLayout.
func (ed *touchEditor) buildTop(landscape bool) {
	s := i18n.Current
	ed.topLandscape = landscape
	add := func(label string, mk func() touchctl.Control) view.StyledMenuItem {
		return view.StyledMenuItem{Label: label, OnTap: func() {
			c := mk()
			c.ID = fmt.Sprintf("c%d", len(ed.layout.Controls)+1)
			c.X, c.Y = 0.5, 0.5
			ed.layout.Controls = append(ed.layout.Controls, c)
			ed.layout.Normalize()
			ed.selectCtl(len(ed.layout.Controls) - 1)
		}}
	}
	addItems := []view.StyledMenuItem{
		add(s.TouchOverlayAddButton, func() touchctl.Control {
			return touchctl.Control{Type: touchctl.TypeButton, Size: 64, Bind: []string{"SPACE"}, Mode: touchctl.ModeHold}
		}),
		add(s.TouchOverlayAddStick, func() touchctl.Control {
			return touchctl.Control{Type: touchctl.TypeJoystick, Size: 150, Keys: []string{"W", "A", "S", "D"}, Diag: true}
		}),
		add(s.TouchOverlayAddLook, func() touchctl.Control {
			return touchctl.Control{Type: touchctl.TypeLookpad, W: 220, H: 160}
		}),
		add(s.TouchOverlayAddPad, func() touchctl.Control {
			return touchctl.Control{Type: touchctl.TypePadButton, Size: 60, Pad: "A"}
		}),
	}
	var plus *chipButton
	plus = newChip("＋", func() { view.ShowMobileStyledMenu(plus, addItems) })
	plus.SetActive(true)

	cancel := newChip("✕", func() { ed.close(false) })
	save := newChip("✓ "+s.TouchOverlaySave, func() { ed.close(true) })
	save.primary = true
	settings := newChip("⚙", ed.showLayoutSettings)
	var full *chipButton
	full = newChip("⛶", func() {
		ed.fullscreen = !ed.fullscreen
		full.SetActive(ed.fullscreen)
		ed.body.Refresh()
	})
	full.SetActive(ed.fullscreen)
	fold := newChip("▴", func() { ed.setPanelsHidden(true) })

	handle := newDragHandle(func(dy float32) {
		ed.toolbarY += dy
		ed.body.Refresh()
	})
	var bar fyne.CanvasObject
	if landscape {
		// One compact row; a fixed-width name keeps the floating bar narrow.
		name := container.NewGridWrap(fyne.NewSize(220, ed.name.MinSize().Height), ed.name)
		right := container.NewHBox(plus, settings, full, fold, save)
		bar = container.NewBorder(nil, nil, container.NewHBox(handle, cancel), right, name)
	} else {
		// Portrait is too narrow for one row: name with ✕ / Save on top,
		// the tools spread below.
		row1 := container.NewBorder(nil, nil, container.NewHBox(handle, cancel), save, ed.name)
		bar = container.NewVBox(row1, container.NewGridWithColumns(4, plus, settings, full, fold))
	}
	ed.topBox.Objects = []fyne.CanvasObject{bar}
	ed.topBox.Refresh()
}

// showLayoutSettings edits the layout-wide settings: what touches outside
// the controls do, and the overlay's opacity.
func (ed *touchEditor) showLayoutSettings() {
	s := i18n.Current
	freeOpts := []string{s.TouchOverlayFreePointer, s.TouchOverlayFreeRMBDrag, s.TouchOverlayFreeMouseLook, s.TouchOverlayFreeNone}
	freeModes := []string{touchctl.FreePointer, touchctl.FreeRMBDrag, touchctl.FreeMouseLook, touchctl.FreeNone}
	free := newUpSelect(freeOpts, func(v string) {
		for i, o := range freeOpts {
			if o == v {
				ed.layout.Free.Mode = freeModes[i]
			}
		}
	})
	for i, m := range freeModes {
		if m == ed.layout.Free.Mode {
			free.SetSelected(freeOpts[i])
		}
	}
	opacity := widget.NewSlider(0.15, 1)
	opacity.Step = 0.05
	opacity.SetValue(ed.layout.Opacity)
	opacity.OnChanged = func(v float64) {
		ed.layout.Opacity = v
		ed.board.Refresh()
	}
	content := container.NewVBox(
		widget.NewLabel(s.TouchOverlayEditorHint),
		field(s.TouchOverlayFreeArea, free),
		field(s.TouchOverlayOpacity, opacity),
	)
	showEditorSheet(ed.win, s.TouchOverlayTitle, content, 420, 0, nil)
}

func (ed *touchEditor) setPanelsHidden(hidden bool) {
	ed.panelsHidden = hidden
	if hidden {
		ed.top.Hide()
		ed.bottom.Hide()
		ed.pill.Show()
	} else {
		ed.top.Show()
		ed.pill.Hide()
		ed.syncBottom()
	}
	ed.body.Refresh()
}

// syncBottom shows the property panel only while a control is selected.
func (ed *touchEditor) syncBottom() {
	if ed.bottom == nil {
		return
	}
	if ed.panelsHidden || ed.sel < 0 || ed.sel >= len(ed.layout.Controls) {
		ed.bottom.Hide()
	} else {
		ed.bottom.Show()
	}
}

func (ed *touchEditor) selectCtl(i int) {
	ed.sel = i
	ed.board.Refresh()
	ed.refreshProps()
}

// propColumns fits the property grid to the screen: 2 on a phone in
// portrait, more on wider screens.
func (ed *touchEditor) propColumns() int {
	w := ed.win.Canvas().Size().Width
	return int(math.Max(2, math.Min(4, float64(w/190))))
}

// field is one captioned property cell.
func field(caption string, w fyne.CanvasObject) fyne.CanvasObject {
	t := canvas.NewText(caption, color.NRGBA{R: 190, G: 190, B: 200, A: 255})
	t.TextSize = 11
	return container.NewVBox(t, w)
}

func (ed *touchEditor) refreshProps() {
	s := i18n.Current
	ed.props.Objects = nil
	var cells []fyne.CanvasObject
	grid := func() {
		if len(cells) > 0 {
			ed.props.Add(container.NewGridWithColumns(ed.propColumns(), cells...))
		}
		cells = nil
		ed.props.Refresh()
		if ed.body != nil {
			ed.body.Refresh()
		}
	}
	ed.syncBottom()
	if ed.sel < 0 || ed.sel >= len(ed.layout.Controls) {
		// Nothing selected: no panel (layout-wide settings are behind ⚙).
		grid()
		return
	}
	c := &ed.layout.Controls[ed.sel]
	changed := func() {
		ed.layout.Normalize()
		ed.board.Refresh()
	}

	size := widget.NewSlider(28, 240)
	size.SetValue(c.Size)
	size.OnChanged = func(v float64) { c.Size = v; ed.board.Refresh() }
	remove := newChip("🗑 "+s.TouchOverlayRemove, func() {
		ed.layout.Controls = append(ed.layout.Controls[:ed.sel], ed.layout.Controls[ed.sel+1:]...)
		ed.selectCtl(-1)
	})
	remove.danger = true
	noneOr := func(opts []string, cur string, set func(string)) *upSelect {
		sel := newUpSelect(opts, func(v string) {
			if v == s.TouchOverlayNone {
				set("")
			} else {
				set(v)
			}
		})
		if cur == "" {
			sel.SetSelected(s.TouchOverlayNone)
		} else {
			sel.SetSelected(cur)
		}
		return sel
	}

	switch c.Type {
	case touchctl.TypeButton:
		var change *chipButton
		change = newChip(strings.Join(c.Bind, " + "), nil)
		change.onTap = func() {
			showKeyPicker(ed.win, c.Bind, func(b []string) {
				c.Bind = b
				change.SetText(strings.Join(b, " + "))
				changed()
			})
		}
		modes := []string{touchctl.ModeHold, touchctl.ModeTap, touchctl.ModeToggle, touchctl.ModeTurbo}
		modeNames := []string{s.TouchOverlayModeHold, s.TouchOverlayModeTap, s.TouchOverlayModeToggle, s.TouchOverlayModeTurbo}
		rate := widget.NewEntry()
		rate.SetText(strconv.Itoa(c.RateMs))
		rate.OnChanged = func(v string) {
			if n, err := strconv.Atoi(v); err == nil && n >= 20 && n <= 2000 {
				c.RateMs = n
			}
		}
		rateCell := field(s.TouchOverlayTurboRate, rate)
		showRate := func() {
			if c.Mode == touchctl.ModeTurbo {
				rateCell.Show()
			} else {
				rateCell.Hide()
			}
		}
		showRate()
		mode := newUpSelect(modeNames, nil)
		for i, m := range modes {
			if m == c.Mode {
				mode.SetSelected(modeNames[i])
			}
		}
		mode.OnChanged = func(v string) {
			for i, n := range modeNames {
				if n == v {
					c.Mode = modes[i]
				}
			}
			showRate()
			ed.props.Refresh()
		}
		lock := widget.NewCheck(s.TouchOverlayLock2Tap, func(b bool) { c.Lock2Tap = b })
		lock.SetChecked(c.Lock2Tap)
		look := widget.NewCheck(s.TouchOverlayLook, func(b bool) { c.Look = b; changed() })
		look.SetChecked(c.Look)
		label := widget.NewEntry()
		label.SetText(c.Label)
		label.SetPlaceHolder(strings.Join(c.Bind, "+"))
		label.OnChanged = func(v string) { c.Label = v; ed.board.Refresh() }
		cells = append(cells,
			field(s.TouchOverlayKey, change), field(s.TouchOverlayMode, mode),
			field(s.TouchOverlayLabel, label), rateCell, lock, look)
	case touchctl.TypeJoystick:
		sets := [][]string{{"W", "A", "S", "D"}, {"UP", "LEFT", "DOWN", "RIGHT"}, {"I", "J", "K", "L"}, {"NUM8", "NUM4", "NUM2", "NUM6"}}
		setNames := []string{"WASD", "← ↑ → ↓", "IJKL", "Num 8456"}
		keys := newUpSelect(setNames, func(v string) {
			for i, n := range setNames {
				if n == v {
					c.Keys = append([]string(nil), sets[i]...)
				}
			}
		})
		for i, set := range sets {
			if strings.Join(set, ",") == strings.Join(c.Keys, ",") {
				keys.SetSelected(setNames[i])
			}
		}
		diag := widget.NewCheck(s.TouchOverlayDiagonals, func(b bool) { c.Diag = b })
		diag.SetChecked(c.Diag)
		float := widget.NewCheck(s.TouchOverlayFloating, func(b bool) { c.Floating = b })
		float.SetChecked(c.Floating)
		outer := noneOr([]string{s.TouchOverlayNone, "SHIFT", "CTRL", "ALT"}, c.Outer, func(v string) { c.Outer = v })
		cells = append(cells, field(s.TouchOverlayStick, ed.stickOutput(c)), field(s.TouchOverlayKeys, keys),
			field(s.TouchOverlaySprint, outer), diag, float)
	case touchctl.TypeLookpad:
		sens := widget.NewSlider(0.3, 6)
		sens.Step = 0.1
		sens.SetValue(c.Sens)
		sens.OnChanged = func(v float64) { c.Sens = v }
		hold := noneOr([]string{s.TouchOverlayNone, "LMB", "RMB", "MMB"}, c.HoldBind, func(v string) { c.HoldBind = v })
		w := widget.NewSlider(80, 600)
		w.SetValue(c.W)
		w.OnChanged = func(v float64) { c.W = v; ed.board.Refresh() }
		h := widget.NewSlider(80, 400)
		h.SetValue(c.H)
		h.OnChanged = func(v float64) { c.H = v; ed.board.Refresh() }
		cells = append(cells, field(s.TouchOverlaySensitivity, sens), field(s.TouchOverlayHoldWhileDrag, hold),
			field("W", w), field("H", h), remove)
		grid()
		return
	case touchctl.TypePadStick:
		float := widget.NewCheck(s.TouchOverlayFloating, func(b bool) { c.Floating = b })
		float.SetChecked(c.Floating)
		cells = append(cells, field(s.TouchOverlayStick, ed.stickOutput(c)), float)
	case touchctl.TypePadButton:
		names := []string{"A", "B", "X", "Y", "LB", "RB", "LT", "RT", "BACK", "START", "LS", "RS", "UP", "DOWN", "LEFT", "RIGHT", "GUIDE"}
		pad := newUpSelect(names, func(v string) { c.Pad = v; ed.board.Refresh() })
		pad.SetSelected(c.Pad)
		cells = append(cells, field(s.TouchOverlayPadButton, pad))
	}
	cells = append(cells, field(s.TouchOverlaySize, size), remove)
	grid()
}

// stickOutput switches a stick between keys (joystick) and the virtual
// pad's left / right stick.
func (ed *touchEditor) stickOutput(c *touchctl.Control) fyne.CanvasObject {
	s := i18n.Current
	opts := []string{s.TouchOverlayKeys, "Gamepad L", "Gamepad R"}
	sel := newUpSelect(opts, nil)
	switch {
	case c.Type == touchctl.TypeJoystick:
		sel.SetSelected(opts[0])
	case c.Stick == "R":
		sel.SetSelected(opts[2])
	default:
		sel.SetSelected(opts[1])
	}
	sel.OnChanged = func(v string) {
		switch v {
		case opts[0]:
			c.Type = touchctl.TypeJoystick
		case opts[1]:
			c.Type, c.Stick = touchctl.TypePadStick, "L"
		case opts[2]:
			c.Type, c.Stick = touchctl.TypePadStick, "R"
		}
		c.Dead = 0 // Normalize picks the type's default
		ed.layout.Normalize()
		ed.board.Refresh()
		fyne.Do(ed.refreshProps)
	}
	return sel
}

// editorLayout: the background spans the canvas; the frame and the board
// sit on the video rect (the whole canvas in fullscreen mode); the bars
// stay inside the safe area, clear of the status bar, cutout and the
// system navigation buttons.
type editorLayout struct{ ed *touchEditor }

func (l *editorLayout) MinSize([]fyne.CanvasObject) fyne.Size { return fyne.NewSize(100, 100) }

func (l *editorLayout) Layout(objs []fyne.CanvasObject, size fyne.Size) {
	bg, frame, board, top, bottom, pill := objs[0], objs[1], objs[2], objs[3], objs[4], objs[5]
	bg.Resize(size)
	bg.Move(fyne.NewPos(0, 0))

	// Fyne lays overlays out from the safe area's top-left, but sizes them
	// to the whole canvas: the safe area is (0,0)+InteractiveArea, and the
	// video rect (canvas coordinates) is shifted by the area's origin.
	var origin fyne.Position
	sw, sh := size.Width, size.Height
	full := size
	if c := l.ed.win.Canvas(); c != nil {
		pos, area := c.InteractiveArea()
		if area.Width > 0 && area.Height > 0 && area.Width <= size.Width && area.Height <= size.Height {
			origin, sw, sh = pos, area.Width, area.Height
		}
		full = c.Size()
	}
	// Android reports the navigation bar (and an open IME) only through
	// the IME margin, not InteractiveArea: keep the bars above it.
	if ime := graphics.GetLastIMEH(); ime > 0 {
		if limit := full.Height - origin.Y - ime; limit > 100 && limit < sh {
			sh = limit
		}
	}

	x, y, w, h := l.ed.vw.videoCanvasFrame()
	x, y = x-origin.X, y-origin.Y
	if l.ed.fullscreen || w <= 0 || h <= 0 {
		// A fullscreen stream covers the whole display.
		x, y, w, h = -origin.X, -origin.Y, full.Width, full.Height
	}
	for _, o := range []fyne.CanvasObject{frame, board} {
		o.Move(fyne.NewPos(x, y))
		o.Resize(fyne.NewSize(w, h))
	}
	sx, sy := float32(0), float32(0)

	if land := size.Width > size.Height; land != l.ed.topLandscape {
		l.ed.topLandscape = land
		l.ed.toolbarY = -1 // re-place for the new shape
		fyne.Do(func() { l.ed.buildTop(land); l.ed.body.Refresh() })
	}
	// Floating toolbar: as wide as its content (the screen in portrait),
	// placed where no control sits so it never hides one.
	tsz := top.MinSize()
	tw, th := tsz.Width, tsz.Height
	if tw > sw || size.Width <= size.Height {
		tw = sw
	}
	tx := sx + (sw-tw)/2
	if l.ed.toolbarY < 0 {
		l.ed.toolbarY = l.freeBand(fyne.NewPos(x, y), fyne.NewSize(w, h), tx, tw, th, sy, sh)
	}
	l.ed.toolbarY = float32(math.Max(float64(sy), math.Min(float64(l.ed.toolbarY), float64(sy+sh-th))))
	top.Move(fyne.NewPos(tx, l.ed.toolbarY))
	top.Resize(fyne.NewSize(tw, th))

	// The property panel scrolls past ~40% of the screen so the board
	// stays reachable.
	bh := l.ed.props.MinSize().Height + 2*8
	limit := sh * 0.4
	if size.Width > size.Height {
		limit = sh * 0.45 // landscape: wider grid, fewer rows
	}
	if bh > limit {
		bh = limit
	}
	// Keep the panel off the control being edited: a control in the lower
	// half gets the panel at the top.
	by := sy + sh - bh
	if sel := l.ed.sel; sel >= 0 && sel < len(l.ed.layout.Controls) && l.ed.layout.Controls[sel].Y > 0.5 {
		by = sy
	}
	bottom.Move(fyne.NewPos(sx, by))
	bottom.Resize(fyne.NewSize(sw, bh))

	ps := pill.MinSize()
	pill.Move(fyne.NewPos(sx+(sw-ps.Width)/2, sy))
	pill.Resize(ps)
}

// freeBand finds the topmost y where a bar (tx, tw x th) overlaps no
// control on the board (board at bpos/bsize), scanning the safe area; the
// top edge when there is none.
func (l *editorLayout) freeBand(bpos fyne.Position, bsize fyne.Size, tx, tw, th, sy, sh float32) float32 {
	type rect struct{ x0, y0, x1, y1 float32 }
	var rs []rect
	for _, c := range l.ed.layout.Controls {
		cx, cy := bpos.X+float32(c.X)*bsize.Width, bpos.Y+float32(c.Y)*bsize.Height
		hw, hh := float32(c.Size)/2, float32(c.Size)/2
		if c.Type == touchctl.TypeLookpad {
			hw, hh = float32(c.W)/2, float32(c.H)/2
		}
		rs = append(rs, rect{cx - hw, cy - hh, cx + hw, cy + hh})
	}
	const margin = 6
	for y := sy; y+th <= sy+sh; y += 8 {
		free := true
		for _, r := range rs {
			if tx < r.x1+margin && tx+tw > r.x0-margin && y < r.y1+margin && y+th > r.y0-margin {
				free = false
				break
			}
		}
		if free {
			return y
		}
	}
	return sy
}

// dragHandle is the ⠿ grip that moves the floating toolbar up and down.
type dragHandle struct {
	widget.BaseWidget
	onDrag func(dy float32)
}

func newDragHandle(onDrag func(dy float32)) *dragHandle {
	h := &dragHandle{onDrag: onDrag}
	h.ExtendBaseWidget(h)
	return h
}

func (h *dragHandle) Dragged(ev *fyne.DragEvent) { h.onDrag(ev.Dragged.DY) }
func (h *dragHandle) DragEnd()                   {}

func (h *dragHandle) CreateRenderer() fyne.WidgetRenderer {
	t := canvas.NewText("⠿", design.ColorTextLight)
	t.TextSize = 22
	return &dragHandleRenderer{t: t}
}

type dragHandleRenderer struct{ t *canvas.Text }

func (r *dragHandleRenderer) Layout(size fyne.Size) {
	ts := r.t.MinSize()
	r.t.Move(fyne.NewPos((size.Width-ts.Width)/2, (size.Height-ts.Height)/2))
}
func (r *dragHandleRenderer) MinSize() fyne.Size           { return fyne.NewSize(30, 38) }
func (r *dragHandleRenderer) Refresh()                     { r.t.Refresh() }
func (r *dragHandleRenderer) Objects() []fyne.CanvasObject { return []fyne.CanvasObject{r.t} }
func (r *dragHandleRenderer) Destroy()                     {}

// layoutBoard draws the controls and lets them be selected and dragged.
type layoutBoard struct {
	widget.BaseWidget
	ed      *touchEditor
	dragIdx int
}

func newLayoutBoard(ed *touchEditor) *layoutBoard {
	b := &layoutBoard{ed: ed, dragIdx: -1}
	b.ExtendBaseWidget(b)
	return b
}

func (b *layoutBoard) hit(p fyne.Position) int {
	sz := b.Size()
	ctls := b.ed.layout.Controls
	for i := len(ctls) - 1; i >= 0; i-- {
		c := ctls[i]
		cx, cy := float32(c.X)*sz.Width, float32(c.Y)*sz.Height
		if c.Type == touchctl.TypeLookpad {
			if math.Abs(float64(p.X-cx)) <= c.W/2 && math.Abs(float64(p.Y-cy)) <= c.H/2 {
				return i
			}
			continue
		}
		if math.Hypot(float64(p.X-cx), float64(p.Y-cy)) <= math.Max(c.Size/2, 22) {
			return i
		}
	}
	return -1
}

func (b *layoutBoard) Tapped(ev *fyne.PointEvent) { b.ed.selectCtl(b.hit(ev.Position)) }

func (b *layoutBoard) Dragged(ev *fyne.DragEvent) {
	if b.dragIdx < 0 {
		start := fyne.NewPos(ev.Position.X-ev.Dragged.DX, ev.Position.Y-ev.Dragged.DY)
		b.dragIdx = b.hit(start)
		if b.dragIdx < 0 {
			return
		}
		if b.ed.sel != b.dragIdx {
			b.ed.selectCtl(b.dragIdx)
		}
	}
	sz := b.Size()
	if sz.Width <= 0 || sz.Height <= 0 {
		return
	}
	c := &b.ed.layout.Controls[b.dragIdx]
	c.X = clampF64(c.X+float64(ev.Dragged.DX/sz.Width), 0, 1)
	c.Y = clampF64(c.Y+float64(ev.Dragged.DY/sz.Height), 0, 1)
	b.Refresh()
}

func (b *layoutBoard) DragEnd() { b.dragIdx = -1 }

func clampF64(v, lo, hi float64) float64 { return math.Max(lo, math.Min(hi, v)) }

func (b *layoutBoard) CreateRenderer() fyne.WidgetRenderer {
	r := &layoutBoardRenderer{b: b}
	r.rebuild()
	return r
}

type layoutBoardRenderer struct {
	b    *layoutBoard
	objs []fyne.CanvasObject
}

func (r *layoutBoardRenderer) rebuild() {
	ed := r.b.ed
	sz := r.b.Size()
	alpha := uint8(math.Round(ed.layout.Opacity * 255))
	r.objs = r.objs[:0]
	for i, c := range ed.layout.Controls {
		cx, cy := float32(c.X)*sz.Width, float32(c.Y)*sz.Height
		selected := i == ed.sel
		fillC := color.NRGBA{R: 20, G: 20, B: 24, A: alpha * 3 / 5}
		strokeC := color.NRGBA{R: 255, G: 255, B: 255, A: alpha}
		if selected {
			fillC = color.NRGBA{R: 70, G: 140, B: 255, A: 200}
			strokeC = color.NRGBA{R: 255, G: 210, B: 70, A: 255}
		}
		var shape fyne.CanvasObject
		var w, h float32
		if c.Type == touchctl.TypeLookpad {
			w, h = float32(c.W), float32(c.H)
			rc := canvas.NewRectangle(fillC)
			rc.StrokeColor, rc.StrokeWidth, rc.CornerRadius = strokeC, 2, 16
			shape = rc
		} else {
			w, h = float32(c.Size), float32(c.Size)
			ci := canvas.NewCircle(fillC)
			ci.StrokeColor, ci.StrokeWidth = strokeC, 2
			shape = ci
		}
		shape.Move(fyne.NewPos(cx-w/2, cy-h/2))
		shape.Resize(fyne.NewSize(w, h))
		r.objs = append(r.objs, shape)

		label := c.DisplayLabel()
		if c.Type == touchctl.TypeLookpad && label == "" {
			label = "◎"
		}
		t := canvas.NewText(label, color.White)
		t.TextStyle.Bold = true
		t.TextSize = float32(math.Max(10, math.Min(float64(h)*0.32, 22)))
		ts := t.MinSize()
		if ts.Width > w*0.9 && ts.Width > 0 {
			t.TextSize *= w * 0.9 / ts.Width
			ts = t.MinSize()
		}
		t.Move(fyne.NewPos(cx-ts.Width/2, cy-ts.Height/2))
		r.objs = append(r.objs, t)
	}
}

func (r *layoutBoardRenderer) Layout(fyne.Size)             { r.rebuild() }
func (r *layoutBoardRenderer) MinSize() fyne.Size           { return fyne.NewSize(50, 50) }
func (r *layoutBoardRenderer) Refresh()                     { r.rebuild(); canvas.Refresh(r.b) }
func (r *layoutBoardRenderer) Objects() []fyne.CanvasObject { return r.objs }
func (r *layoutBoardRenderer) Destroy()                     {}

// showKeyPicker lets the user build a binding: up to two modifiers plus one
// key or mouse button (3 inputs at most, the engine's combo limit).
func showKeyPicker(win fyne.Window, current []string, onPick func([]string)) {
	s := i18n.Current
	mods := map[string]bool{}
	main := ""
	for _, n := range current {
		in, ok := touchctl.ParseInput(n)
		if ok && touchctl.IsModifier(in) && len(current) > 1 && main == "" && n != current[len(current)-1] {
			mods[strings.ToUpper(n)] = true
		} else {
			main = strings.ToUpper(n)
		}
	}
	preview := widget.NewLabel("")
	preview.TextStyle.Bold = true
	compose := func() []string {
		var out []string
		for _, m := range []string{"CTRL", "SHIFT", "ALT", "WIN"} {
			if mods[m] && m != main && len(out) < 2 {
				out = append(out, m)
			}
		}
		if main != "" {
			out = append(out, main)
		}
		return out
	}
	update := func() { preview.SetText(strings.Join(compose(), " + ")) }

	var modChecks []fyne.CanvasObject
	for _, m := range []string{"CTRL", "SHIFT", "ALT", "WIN"} {
		m := m
		ck := widget.NewCheck(m, func(b bool) { mods[m] = b; update() })
		ck.SetChecked(mods[m])
		modChecks = append(modChecks, ck)
	}

	groups := [][]string{
		{"SPACE", "ENTER", "ESC", "TAB", "BACKSPACE", "SHIFT", "CTRL", "ALT", "`"},
		{"1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "="},
		{"Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]"},
		{"A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'", "\\"},
		{"Z", "X", "C", "V", "B", "N", "M", ",", ".", "/"},
		{"F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"},
		{"UP", "DOWN", "LEFT", "RIGHT", "HOME", "END", "PGUP", "PGDN", "INS", "DEL"},
		{"LMB", "RMB", "MMB", "WHEELUP", "WHEELDOWN"},
	}
	var rows []fyne.CanvasObject
	var keyBtns []*chipButton
	for _, g := range groups {
		var btns []fyne.CanvasObject
		for _, k := range g {
			k := k
			var btn *chipButton
			btn = newChip(k, func() {
				main = k
				for _, o := range keyBtns {
					o.SetActive(false)
				}
				btn.SetActive(true)
				update()
			})
			btn.SetActive(k == main)
			keyBtns = append(keyBtns, btn)
			btns = append(btns, btn)
		}
		rows = append(rows, container.NewGridWrap(fyne.NewSize(58, 38), btns...))
	}
	update()
	content := container.NewBorder(
		container.NewVBox(container.NewHBox(modChecks...), preview), nil, nil, nil,
		container.NewVScroll(container.NewVBox(rows...)),
	)
	showEditorSheet(win, s.TouchOverlayPickKey, content, 0, 0.85, func() {
		if main != "" {
			onPick(compose())
		}
	})
}

// showEditorSheet shows content on an opaque panel centred on win (the
// translucent Fyne dialog let the board show through). It closes on a tap
// outside, on ✕, on Back (handleAndroidSystemBack hides the top popup) and
// on the lime button, which also runs onApply when given.
// maxW 0 = 92% of the width; heightFrac 0 = the content's own height.
func showEditorSheet(win fyne.Window, title string, content fyne.CanvasObject, maxW float32, heightFrac float32, onApply func()) *widget.PopUp {
	return showSheet(win, title, content, maxW, heightFrac, true, onApply)
}

// showSheet is showEditorSheet with the ✓ button optional (a menu-like
// sheet acts on tap and only needs ✕).
func showSheet(win fyne.Window, title string, content fyne.CanvasObject, maxW float32, heightFrac float32, withOK bool, onApply func()) *widget.PopUp {
	s := i18n.Current
	c := win.Canvas()
	var pop *widget.PopUp
	closeBtn := newChip("✕", func() { pop.Hide() })
	ok := newChip("✓ "+s.OK, func() {
		pop.Hide()
		if onApply != nil {
			onApply()
		}
	})
	ok.primary = true
	heading := canvas.NewText(title, design.ColorTextLight)
	heading.TextSize = 16
	heading.TextStyle.Bold = true
	header := container.NewBorder(nil, nil, nil, closeBtn, container.NewCenter(heading))
	var footer fyne.CanvasObject
	if withOK {
		footer = container.NewHBox(layout.NewSpacer(), ok)
	}
	panelBG := canvas.NewRectangle(color.NRGBA{R: 0x18, G: 0x1c, B: 0x1f, A: 0xfa})
	panelBG.CornerRadius = 12
	panelBG.StrokeColor = design.ColorStatusBarBorder
	panelBG.StrokeWidth = 1
	panel := container.NewStack(panelBG, container.NewPadded(container.NewBorder(header, footer, nil, nil, content)))

	cs := c.Size()
	w := cs.Width * 0.92
	if maxW > 0 && w > maxW {
		w = maxW
	}
	// The navigation bar is inside the canvas on Android: keep clear of it.
	usableH := cs.Height - 2*graphics.GetLastIMEH()
	h := panel.MinSize().Height
	if heightFrac > 0 {
		h = usableH * heightFrac
	}
	if h > usableH*0.95 {
		h = usableH * 0.95
	}
	pop = widget.NewPopUp(panel, c)
	pop.Resize(fyne.NewSize(w, h))
	pop.Move(fyne.NewPos((cs.Width-w)/2, (usableH-h)/2))
	pop.Show()
	return pop
}

// upSelect is a select that opens the app's styled menu ABOVE itself:
// Fyne's Select drops down, and in the editor's bottom panel that lands
// under Android's navigation buttons (the canvas runs edge to edge).
type upSelect struct {
	chipButton
	opts      []string
	selected  string
	OnChanged func(string)
}

func newUpSelect(opts []string, onChanged func(string)) *upSelect {
	u := &upSelect{opts: opts, OnChanged: onChanged}
	u.ExtendBaseWidget(u)
	u.leading = true
	u.onTap = u.open
	u.SetSelected("")
	return u
}

// SetSelected shows v without firing OnChanged.
func (u *upSelect) SetSelected(v string) {
	u.selected = v
	if v == "" {
		u.SetText("▾")
		return
	}
	// The grid sizes columns by their widest cell: a long option would push
	// the panel past the screen edge. The menu shows it in full.
	if r := []rune(v); len(r) > 16 {
		v = string(r[:15]) + "…"
	}
	u.SetText(v + "  ▾")
}

func (u *upSelect) open() {
	items := make([]view.StyledMenuItem, 0, len(u.opts))
	for _, o := range u.opts {
		o := o
		items = append(items, view.StyledMenuItem{Label: o, Selected: o == u.selected, OnTap: func() {
			u.SetSelected(o)
			if u.OnChanged != nil {
				u.OnChanged(o)
			}
		}})
	}
	view.ShowMobileStyledMenuAbove(u, items)
}

// chipButton is the editor's button, in the Control footer's look: a dark
// rounded chip with a hairline border; active = teal tint, primary = the
// accent lime of the stream dialogs' main action, danger = red text.
type chipButton struct {
	widget.BaseWidget
	icons   []fyne.Resource // drawn before the text
	text    string
	onTap   func()
	active  bool
	primary bool
	danger  bool
	leading bool
	pressed bool
}

func newChip(text string, onTap func()) *chipButton {
	b := &chipButton{text: text, onTap: onTap}
	b.ExtendBaseWidget(b)
	return b
}

func (b *chipButton) SetText(t string)  { b.text = t; b.Refresh() }
func (b *chipButton) SetActive(on bool) { b.active = on; b.Refresh() }
func (b *chipButton) Tapped(*fyne.PointEvent) {
	if b.onTap != nil {
		b.onTap()
	}
}

// Touch feedback while the finger is down.
func (b *chipButton) MouseDown(*desktop.MouseEvent) { b.pressed = true; b.Refresh() }
func (b *chipButton) MouseUp(*desktop.MouseEvent)   { b.pressed = false; b.Refresh() }

var chipLime = color.NRGBA{R: 0xc4, G: 0xe7, B: 0x7a, A: 0xff}

func (b *chipButton) CreateRenderer() fyne.WidgetRenderer {
	bg := canvas.NewRectangle(design.ColorGray900)
	bg.CornerRadius = 8
	bg.StrokeWidth = 1
	label := canvas.NewText("", design.ColorTextLight)
	label.TextSize = 14
	label.TextStyle.Bold = true
	r := &chipRenderer{b: b, bg: bg, label: label}
	for _, ic := range b.icons {
		img := canvas.NewImageFromResource(ic)
		img.FillMode = canvas.ImageFillContain
		r.imgs = append(r.imgs, img)
	}
	r.Refresh()
	return r
}

type chipRenderer struct {
	b     *chipButton
	bg    *canvas.Rectangle
	label *canvas.Text
	imgs  []*canvas.Image
}

const chipIcon, chipGap = 18, 4

func (r *chipRenderer) contentWidth() float32 {
	w := float32(len(r.imgs)) * (chipIcon + chipGap)
	if r.label.Text != "" {
		w += r.label.MinSize().Width
	} else if w > 0 {
		w -= chipGap
	}
	return w
}

func (r *chipRenderer) Layout(size fyne.Size) {
	r.bg.Resize(size)
	x := (size.Width - r.contentWidth()) / 2
	if r.b.leading {
		x = 12
	}
	for _, img := range r.imgs {
		img.Resize(fyne.NewSize(chipIcon, chipIcon))
		img.Move(fyne.NewPos(x, (size.Height-chipIcon)/2))
		x += chipIcon + chipGap
	}
	ts := r.label.MinSize()
	r.label.Move(fyne.NewPos(x, (size.Height-ts.Height)/2))
}

func (r *chipRenderer) MinSize() fyne.Size {
	return fyne.NewSize(fyne.Max(40, r.contentWidth()+24), 38)
}

func (r *chipRenderer) Refresh() {
	b := r.b
	r.label.Text = b.text
	fill, stroke, text := color.Color(design.ColorGray900), color.Color(design.ColorStatusBarBorder), color.Color(design.ColorTextLight)
	switch {
	case b.primary:
		fill, stroke, text = chipLime, chipLime, design.ColorGray900
	case b.active:
		fill, stroke, text = color.NRGBA{R: 0x41, G: 0xe0, B: 0xc3, A: 0x33}, design.ColorConnectionBadgeText, design.ColorConnectionBadgeText
	}
	if b.danger {
		text = color.NRGBA{R: 0xff, G: 0x6b, B: 0x6b, A: 0xff}
	}
	if b.pressed {
		if b.primary {
			fill = color.NRGBA{R: 0xd6, G: 0xf2, B: 0x9a, A: 0xff}
		} else {
			fill = design.ColorAlphaWhite12
		}
	}
	r.bg.FillColor, r.bg.StrokeColor, r.label.Color = fill, stroke, text
	r.Layout(b.Size())
	r.bg.Refresh()
	r.label.Refresh()
}

func (r *chipRenderer) Objects() []fyne.CanvasObject {
	objs := []fyne.CanvasObject{r.bg}
	for _, img := range r.imgs {
		objs = append(objs, img)
	}
	return append(objs, r.label)
}
func (r *chipRenderer) Destroy()                     {}
