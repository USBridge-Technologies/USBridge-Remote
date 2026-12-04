package touchctl

import (
	"math"
	"sync"
	"time"
)

// Sink receives the input the engine produces. Calls are made with the
// engine lock held, so implementations must not block (queue and return).
type Sink interface {
	Key(vk int16, down bool, mods int8)
	MouseButton(btn Mouse, down bool)
	Scroll(clicks int)
	MouseMove(dx, dy int)
	MouseAbs(nx, ny float64) // 0..1 in the video rect
	Pad(p PadState)
}

// PadState is one virtual XInput report (Moonlight controller event).
type PadState struct {
	Buttons        uint32
	LT, RT         uint8
	LX, LY, RX, RY int16
}

// Scheduler runs f after d; the returned func cancels it. Swappable in tests.
type Scheduler interface {
	AfterFunc(d time.Duration, f func()) (stop func())
}

type realScheduler struct{}

func (realScheduler) AfterFunc(d time.Duration, f func()) func() {
	t := time.AfterFunc(d, f)
	return func() { t.Stop() }
}

// Touch phases reported by the native layer.
const (
	PhaseDown   = 0
	PhaseMove   = 1
	PhaseUp     = 2
	PhaseCancel = 3
)

const (
	doubleTapWindow = 300 * time.Millisecond
	longPressDelay  = 500 * time.Millisecond
	tapMaxDuration  = 250 * time.Millisecond
	tapSlopDp       = 10.0
)

// Joystick direction bits, in Control.Keys order.
const (
	dirUp = 1 << iota
	dirLeft
	dirDown
	dirRight
)

type pointer struct {
	ctl         int // control index, -1 = free area
	startX      float64
	startY      float64
	lastX       float64
	lastY       float64
	cx, cy      float64 // joystick centre (dp)
	downAt      time.Time
	moved       bool
	consumed    bool // long press already acted
	dirs        int
	outer       bool
	accX, accY  float64
	stopLong    func()
	heldFreeBtn Mouse
	freePrimary bool
}

type ctlState struct {
	holders   int
	latched   bool
	ignoreUp  int
	lastDown  time.Time
	stopTurbo func()
	queue     []func()
	running   bool
}

// Engine turns overlay touches into host input for the active layout.
type Engine struct {
	mu    sync.Mutex
	sink  Sink
	sched Scheduler
	now   func() time.Time

	layout Layout
	viewW  float64
	viewH  float64

	gen      int
	pointers map[int]*pointer
	ctls     []ctlState
	keyRef   map[int16]int
	mouseRef map[Mouse]int
	padRef   map[string]int
	pad      PadState
	padSent  PadState
	freeOwn  int // pointer id driving the cursor in pointer modes, -1 none
}

func NewEngine(sink Sink) *Engine {
	return newEngine(sink, realScheduler{}, time.Now)
}

func newEngine(sink Sink, sched Scheduler, now func() time.Time) *Engine {
	return &Engine{
		sink:     sink,
		sched:    sched,
		now:      now,
		pointers: map[int]*pointer{},
		keyRef:   map[int16]int{},
		mouseRef: map[Mouse]int{},
		padRef:   map[string]int{},
		freeOwn:  -1,
	}
}

// SetLayout swaps the active layout, releasing everything held first.
func (e *Engine) SetLayout(l Layout) {
	l = l.Clone()
	l.Normalize()
	e.mu.Lock()
	defer e.mu.Unlock()
	e.releaseAllLocked()
	e.layout = l
	e.ctls = make([]ctlState, len(l.Controls))
}

// SetViewSize gives the overlay size in dp (the coordinate space of touches).
func (e *Engine) SetViewSize(w, h float64) {
	e.mu.Lock()
	e.viewW, e.viewH = w, h
	e.mu.Unlock()
}

// ReleaseAll lets go of every key, button, latch and pad input. Call when
// the overlay hides, the stream stops or the app loses focus.
func (e *Engine) ReleaseAll() {
	e.mu.Lock()
	defer e.mu.Unlock()
	e.releaseAllLocked()
}

func (e *Engine) releaseAllLocked() {
	e.gen++
	for _, p := range e.pointers {
		if p.stopLong != nil {
			p.stopLong()
		}
	}
	e.pointers = map[int]*pointer{}
	for i := range e.ctls {
		if e.ctls[i].stopTurbo != nil {
			e.ctls[i].stopTurbo()
		}
		e.ctls[i] = ctlState{}
	}
	mods := e.modsLocked()
	for vk, n := range e.keyRef {
		if n > 0 {
			e.sink.Key(vk, false, mods)
		}
	}
	e.keyRef = map[int16]int{}
	for m, n := range e.mouseRef {
		if n > 0 {
			e.sink.MouseButton(m, false)
		}
	}
	e.mouseRef = map[Mouse]int{}
	e.padRef = map[string]int{}
	e.pad = PadState{}
	if e.padSent != (PadState{}) {
		e.padSent = PadState{}
		e.sink.Pad(e.padSent)
	}
	e.freeOwn = -1
}

// Touch handles one pointer event. x/y are dp in the overlay; ctl is the
// control index the native hit test found on PhaseDown (-1 for none) and
// is ignored for later phases (the pointer stays with its control).
func (e *Engine) Touch(id, phase int, x, y float64, ctl int) {
	e.mu.Lock()
	defer e.mu.Unlock()
	switch phase {
	case PhaseDown:
		if old, ok := e.pointers[id]; ok {
			e.upLocked(id, old, true)
		}
		if ctl >= len(e.layout.Controls) {
			ctl = -1
		}
		p := &pointer{ctl: ctl, startX: x, startY: y, lastX: x, lastY: y, downAt: e.now()}
		e.pointers[id] = p
		if ctl >= 0 {
			e.ctlDownLocked(id, p)
		} else {
			e.freeDownLocked(id, p)
		}
	case PhaseMove:
		p, ok := e.pointers[id]
		if !ok {
			return
		}
		e.moveLocked(id, p, x, y)
		p.lastX, p.lastY = x, y
	case PhaseUp, PhaseCancel:
		p, ok := e.pointers[id]
		if !ok {
			return
		}
		e.moveLocked(id, p, x, y)
		e.upLocked(id, p, phase == PhaseCancel)
	}
}

// ---- inputs (refcounted so overlapping controls don't fight) ----

func (e *Engine) modsLocked() int8 {
	var m int8
	for vk, n := range e.keyRef {
		if n > 0 {
			m |= modifierBit(vk)
		}
	}
	return m
}

func (e *Engine) inputDownLocked(in Input) {
	switch in.Mouse {
	case MouseNone:
		e.keyRef[in.VK]++
		if e.keyRef[in.VK] == 1 {
			e.sink.Key(in.VK, true, e.modsLocked())
		}
	case MouseWheelUp:
		e.sink.Scroll(1)
	case MouseWheelDown:
		e.sink.Scroll(-1)
	default:
		e.mouseRef[in.Mouse]++
		if e.mouseRef[in.Mouse] == 1 {
			e.sink.MouseButton(in.Mouse, true)
		}
	}
}

func (e *Engine) inputUpLocked(in Input) {
	switch in.Mouse {
	case MouseNone:
		if e.keyRef[in.VK] <= 0 {
			return
		}
		e.keyRef[in.VK]--
		if e.keyRef[in.VK] == 0 {
			delete(e.keyRef, in.VK)
			e.sink.Key(in.VK, false, e.modsLocked())
		}
	case MouseWheelUp, MouseWheelDown:
	default:
		if e.mouseRef[in.Mouse] <= 0 {
			return
		}
		e.mouseRef[in.Mouse]--
		if e.mouseRef[in.Mouse] == 0 {
			delete(e.mouseRef, in.Mouse)
			e.sink.MouseButton(in.Mouse, false)
		}
	}
}

// ---- per-control step queue: keeps combo order and the gap between steps ----

func (e *Engine) pushSteps(ci int, gap bool, steps ...func()) {
	st := &e.ctls[ci]
	if gap {
		st.queue = append(st.queue, steps...)
	} else if !st.running && len(st.queue) == 0 {
		for _, s := range steps {
			s()
		}
		return
	} else {
		st.queue = append(st.queue, steps...)
	}
	if !st.running {
		e.runQueueLocked(ci)
	}
}

func (e *Engine) runQueueLocked(ci int) {
	st := &e.ctls[ci]
	if len(st.queue) == 0 {
		st.running = false
		return
	}
	step := st.queue[0]
	st.queue = st.queue[1:]
	step()
	if len(st.queue) == 0 {
		st.running = false
		return
	}
	st.running = true
	gen := e.gen
	e.sched.AfterFunc(time.Duration(e.layout.GapMs)*time.Millisecond, func() {
		e.mu.Lock()
		defer e.mu.Unlock()
		if e.gen != gen || ci >= len(e.ctls) {
			return
		}
		e.runQueueLocked(ci)
	})
}

func (e *Engine) pressSteps(ins []Input) []func() {
	out := make([]func(), 0, len(ins))
	for _, in := range ins {
		in := in
		out = append(out, func() { e.inputDownLocked(in) })
	}
	return out
}

func (e *Engine) releaseSteps(ins []Input) []func() {
	out := make([]func(), 0, len(ins))
	for i := len(ins) - 1; i >= 0; i-- {
		in := ins[i]
		out = append(out, func() { e.inputUpLocked(in) })
	}
	return out
}

// ---- buttons ----

func (e *Engine) activateLocked(ci int, c *Control) {
	ins := parseBind(c.Bind)
	if c.Mode == ModeTurbo {
		e.turboTickLocked(ci, ins, e.gen)
		return
	}
	e.pushSteps(ci, len(ins) > 1, e.pressSteps(ins)...)
}

func (e *Engine) deactivateLocked(ci int, c *Control) {
	ins := parseBind(c.Bind)
	st := &e.ctls[ci]
	if c.Mode == ModeTurbo {
		if st.stopTurbo != nil {
			st.stopTurbo()
			st.stopTurbo = nil
		}
		return
	}
	e.pushSteps(ci, len(ins) > 1, e.releaseSteps(ins)...)
}

func (e *Engine) tapLocked(ci int, ins []Input) {
	steps := append(e.pressSteps(ins), e.releaseSteps(ins)...)
	e.pushSteps(ci, true, steps...)
}

func (e *Engine) turboTickLocked(ci int, ins []Input, gen int) {
	if e.gen != gen {
		return
	}
	e.tapLocked(ci, ins)
	c := &e.layout.Controls[ci]
	e.ctls[ci].stopTurbo = e.sched.AfterFunc(time.Duration(c.RateMs)*time.Millisecond, func() {
		e.mu.Lock()
		defer e.mu.Unlock()
		if e.gen != gen || e.ctls[ci].stopTurbo == nil {
			return
		}
		e.turboTickLocked(ci, ins, gen)
	})
}

func (e *Engine) buttonDownLocked(ci int) {
	c := &e.layout.Controls[ci]
	st := &e.ctls[ci]
	now := e.now()
	switch c.Mode {
	case ModeTap:
		e.tapLocked(ci, parseBind(c.Bind))
		return
	case ModeToggle:
		if st.latched {
			st.latched = false
			e.deactivateLocked(ci, c)
		} else {
			st.latched = true
			e.activateLocked(ci, c)
		}
		return
	}
	// hold / turbo
	if st.latched {
		st.latched = false
		st.ignoreUp++
		e.deactivateLocked(ci, c)
		return
	}
	doubleTap := c.Lock2Tap && !st.lastDown.IsZero() && now.Sub(st.lastDown) < doubleTapWindow
	st.lastDown = now
	st.holders++
	if st.holders == 1 {
		e.activateLocked(ci, c)
	}
	if doubleTap {
		st.latched = true
		st.lastDown = time.Time{}
	}
}

func (e *Engine) buttonUpLocked(ci int) {
	c := &e.layout.Controls[ci]
	st := &e.ctls[ci]
	if c.Mode == ModeTap || c.Mode == ModeToggle {
		return
	}
	if st.ignoreUp > 0 {
		st.ignoreUp--
		return
	}
	if st.holders > 0 {
		st.holders--
	}
	if st.holders == 0 && !st.latched {
		e.deactivateLocked(ci, c)
	}
}

// ---- control dispatch ----

func (e *Engine) centerLocked(c *Control) (float64, float64) {
	return c.X * e.viewW, c.Y * e.viewH
}

func (e *Engine) ctlDownLocked(id int, p *pointer) {
	c := &e.layout.Controls[p.ctl]
	switch c.Type {
	case TypeButton:
		e.buttonDownLocked(p.ctl)
	case TypeJoystick, TypePadStick:
		if c.Floating {
			p.cx, p.cy = p.startX, p.startY
		} else {
			p.cx, p.cy = e.centerLocked(c)
		}
		e.stickLocked(p, c, p.startX, p.startY)
	case TypeLookpad:
		if in, ok := ParseInput(c.HoldBind); ok {
			e.inputDownLocked(in)
		}
	case TypePadButton:
		e.padRef[c.Pad]++
		e.syncPadLocked()
	}
}

func (e *Engine) moveLocked(id int, p *pointer, x, y float64) {
	dx, dy := x-p.lastX, y-p.lastY
	if !p.moved && math.Hypot(x-p.startX, y-p.startY) > tapSlopDp {
		p.moved = true
		if p.stopLong != nil {
			p.stopLong()
			p.stopLong = nil
		}
		if p.ctl < 0 {
			e.freeDragStartLocked(id, p)
		}
	}
	if p.ctl < 0 {
		e.freeMoveLocked(id, p, x, y, dx, dy)
		return
	}
	c := &e.layout.Controls[p.ctl]
	switch c.Type {
	case TypeJoystick, TypePadStick:
		e.stickLocked(p, c, x, y)
	case TypeLookpad:
		e.relMoveLocked(p, dx, dy, c.Sens)
	case TypeButton:
		if c.Look {
			e.relMoveLocked(p, dx, dy, c.Sens)
		}
	}
}

func (e *Engine) upLocked(id int, p *pointer, cancel bool) {
	delete(e.pointers, id)
	if p.stopLong != nil {
		p.stopLong()
	}
	if p.ctl < 0 {
		e.freeUpLocked(id, p, cancel)
		return
	}
	c := &e.layout.Controls[p.ctl]
	switch c.Type {
	case TypeButton:
		e.buttonUpLocked(p.ctl)
	case TypeJoystick:
		e.setDirsLocked(p, c, 0, false)
	case TypePadStick:
		e.setStickLocked(c.Stick, 0, 0)
	case TypeLookpad:
		if in, ok := ParseInput(c.HoldBind); ok {
			e.inputUpLocked(in)
		}
	case TypePadButton:
		if e.padRef[c.Pad] > 0 {
			e.padRef[c.Pad]--
		}
		e.syncPadLocked()
	}
}

func (e *Engine) relMoveLocked(p *pointer, dx, dy, sens float64) {
	p.accX += dx * sens
	p.accY += dy * sens
	ix, iy := int(p.accX), int(p.accY)
	if ix == 0 && iy == 0 {
		return
	}
	p.accX -= float64(ix)
	p.accY -= float64(iy)
	e.sink.MouseMove(ix, iy)
}

// ---- sticks ----

// stickVector returns the offset from the stick centre as a fraction of
// the radius, clamped to the unit circle.
func stickVector(p *pointer, c *Control, x, y float64) (float64, float64, float64) {
	r := c.Size / 2
	if r <= 0 {
		return 0, 0, 0
	}
	vx, vy := (x-p.cx)/r, (y-p.cy)/r
	mag := math.Hypot(vx, vy)
	if mag > 1 {
		vx, vy, mag = vx/mag, vy/mag, 1
	}
	return vx, vy, mag
}

func (e *Engine) stickLocked(p *pointer, c *Control, x, y float64) {
	vx, vy, mag := stickVector(p, c, x, y)
	if c.Type == TypePadStick {
		if mag < c.Dead {
			e.setStickLocked(c.Stick, 0, 0)
			return
		}
		// Rescale past the dead zone so the pad still reaches full deflection.
		k := (mag - c.Dead) / (1 - c.Dead) / mag
		e.setStickLocked(c.Stick, vx*k, -vy*k)
		return
	}
	dirs := 0
	if mag >= c.Dead {
		dirs = joystickDirs(vx, vy, c.Diag)
	}
	e.setDirsLocked(p, c, dirs, dirs != 0 && c.Outer != "" && mag >= c.OuterAt)
}

// joystickDirs maps a stick vector (screen coords, y down) to direction
// bits: 8 sectors of 45° with diagonals, else the nearest axis.
func joystickDirs(vx, vy float64, diag bool) int {
	ang := math.Atan2(-vy, vx) * 180 / math.Pi // 0 = right, 90 = up
	if ang < 0 {
		ang += 360
	}
	if !diag {
		switch {
		case ang < 45 || ang >= 315:
			return dirRight
		case ang < 135:
			return dirUp
		case ang < 225:
			return dirLeft
		default:
			return dirDown
		}
	}
	sector := int((ang+22.5)/45) % 8
	return [8]int{
		dirRight, dirRight | dirUp, dirUp, dirUp | dirLeft,
		dirLeft, dirLeft | dirDown, dirDown, dirDown | dirRight,
	}[sector]
}

func (e *Engine) setDirsLocked(p *pointer, c *Control, dirs int, outer bool) {
	keys := parseBind(c.Keys)
	if len(keys) != 4 {
		return
	}
	// Release first so a direction flip never holds opposite keys together.
	for i := 0; i < 4; i++ {
		bit := 1 << i
		if p.dirs&bit != 0 && dirs&bit == 0 {
			e.inputUpLocked(keys[i])
		}
	}
	if p.outer && !outer {
		if in, ok := ParseInput(c.Outer); ok {
			e.inputUpLocked(in)
		}
	}
	if !p.outer && outer {
		if in, ok := ParseInput(c.Outer); ok {
			e.inputDownLocked(in)
		}
	}
	for i := 0; i < 4; i++ {
		bit := 1 << i
		if dirs&bit != 0 && p.dirs&bit == 0 {
			e.inputDownLocked(keys[i])
		}
	}
	p.dirs, p.outer = dirs, outer
}

func (e *Engine) setStickLocked(stick string, x, y float64) {
	ax, ay := int16(clampUnit(x)*32767), int16(clampUnit(y)*32767)
	if stick == "R" {
		e.pad.RX, e.pad.RY = ax, ay
	} else {
		e.pad.LX, e.pad.LY = ax, ay
	}
	e.syncPadLocked()
}

func clampUnit(v float64) float64 {
	if v < -1 {
		return -1
	}
	if v > 1 {
		return 1
	}
	return v
}

func (e *Engine) syncPadLocked() {
	var buttons uint32
	var lt, rt uint8
	for name, n := range e.padRef {
		if n <= 0 {
			continue
		}
		switch name {
		case padLT:
			lt = 255
		case padRT:
			rt = 255
		default:
			buttons |= PadButtons[name]
		}
	}
	e.pad.Buttons, e.pad.LT, e.pad.RT = buttons, lt, rt
	if e.pad != e.padSent {
		e.padSent = e.pad
		e.sink.Pad(e.pad)
	}
}

// ---- free area ----

func (e *Engine) norm(x, y float64) (float64, float64) {
	if e.viewW <= 0 || e.viewH <= 0 {
		return 0, 0
	}
	return clamp01(x / e.viewW), clamp01(y / e.viewH)
}

func (e *Engine) freeDownLocked(id int, p *pointer) {
	switch e.layout.Free.Mode {
	case FreePointer, FreeRMBDrag:
		if e.freeOwn >= 0 {
			return // one cursor: extra fingers in the free area are ignored
		}
		e.freeOwn = id
		p.freePrimary = true
		e.sink.MouseAbs(e.norm(p.startX, p.startY))
		if e.layout.Free.Mode == FreePointer {
			gen := e.gen
			p.stopLong = e.sched.AfterFunc(longPressDelay, func() {
				e.mu.Lock()
				defer e.mu.Unlock()
				if e.gen != gen || e.pointers[id] != p || p.moved {
					return
				}
				p.consumed = true
				e.clickLocked(MouseRight)
			})
		}
	}
}

func (e *Engine) freeDragStartLocked(id int, p *pointer) {
	if !p.freePrimary {
		return
	}
	switch e.layout.Free.Mode {
	case FreePointer:
		if !p.consumed {
			p.heldFreeBtn = MouseLeft
		}
	case FreeRMBDrag:
		p.heldFreeBtn = MouseRight
	}
	if p.heldFreeBtn != MouseNone {
		e.inputDownLocked(Input{Mouse: p.heldFreeBtn})
	}
}

func (e *Engine) freeMoveLocked(id int, p *pointer, x, y, dx, dy float64) {
	switch e.layout.Free.Mode {
	case FreePointer:
		if p.freePrimary && p.moved {
			e.sink.MouseAbs(e.norm(x, y))
		}
	case FreeRMBDrag:
		if p.freePrimary && p.moved {
			e.relMoveLocked(p, dx, dy, e.layout.Free.Sens)
		}
	case FreeMouseLook:
		e.relMoveLocked(p, dx, dy, e.layout.Free.Sens)
	}
}

func (e *Engine) freeUpLocked(id int, p *pointer, cancel bool) {
	if p.freePrimary {
		e.freeOwn = -1
	}
	if p.heldFreeBtn != MouseNone {
		e.inputUpLocked(Input{Mouse: p.heldFreeBtn})
		return
	}
	if cancel || p.moved || p.consumed {
		return
	}
	switch e.layout.Free.Mode {
	case FreePointer, FreeRMBDrag:
		if p.freePrimary {
			e.clickLocked(MouseLeft)
		}
	case FreeMouseLook:
		if e.now().Sub(p.downAt) < tapMaxDuration {
			e.clickLocked(MouseLeft)
		}
	}
}

func (e *Engine) clickLocked(m Mouse) {
	e.inputDownLocked(Input{Mouse: m})
	e.inputUpLocked(Input{Mouse: m})
}
