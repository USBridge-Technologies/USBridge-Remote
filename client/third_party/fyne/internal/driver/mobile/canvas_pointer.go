package mobile

import (
	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/driver/desktop"
	"fyne.io/fyne/v2/internal/driver/mobile/event/key"
)

// USBridge patch: what a mouse or touchpad adds to touch on Android (Samsung
// DeX, a Bluetooth mouse): hover, wheel and the right button. The glfw
// driver does the same for desktop; see its window.processMouseMoved.

type pointerState struct {
	hovered fyne.CanvasObject // the desktop.Hoverable under the pointer

	secondary   bool // a right button press is in progress
	secondaryID int

	// A press handed to a mouseReceiver as MouseDown, not as a touch.
	mouseTarget fyne.CanvasObject
	mouseID     int
	mouseButton desktop.MouseButton
	mouseOrigin fyne.Position // canvas position of mouseTarget at the press
}

// mouseReceiver is a desktop.Mouseable that wants a mouse press as
// MouseDown / MouseMoved / MouseUp, as on desktop, and not as touch: the
// USBridge video view, which then drives the remote pointer absolutely.
// Every other widget keeps getting a mouse press as a touch.
type mouseReceiver interface {
	desktop.Mouseable
	PrefersMouseEvents() bool
}

// mouseDown starts a mouse press at pos. It reports false, for the touch
// path, unless the object there is a mouseReceiver that wants it.
func (c *canvas) mouseDown(pos fyne.Position, id int, secondary bool) bool {
	co, objPos, _ := c.findObjectAtPositionMatching(pos, func(object fyne.CanvasObject) bool {
		_, ok := object.(mouseReceiver)
		return ok
	})
	recv, ok := co.(mouseReceiver)
	if !ok || !recv.PrefersMouseEvents() {
		return false
	}
	button := desktop.MouseButtonPrimary
	if secondary {
		button = desktop.MouseButtonSecondary
	}
	c.pointer.mouseTarget = co
	c.pointer.mouseID = id
	c.pointer.mouseButton = button
	c.pointer.mouseOrigin = pos.Subtract(objPos)
	if c.heldModifiers != nil {
		c.flushModifiers() // Shift/Ctrl+click on the host
	}
	ev := &desktop.MouseEvent{Button: button}
	ev.Position = objPos
	ev.AbsolutePosition = pos
	recv.MouseDown(ev)
	return true
}

// mouseMove moves a press mouseDown took: MouseMoved with the button held,
// as the glfw driver sends it. It reports false for any other press.
func (c *canvas) mouseMove(pos fyne.Position, id int) bool {
	if c.pointer.mouseTarget == nil || c.pointer.mouseID != id {
		return false
	}
	if h, ok := c.pointer.mouseTarget.(desktop.Hoverable); ok {
		ev := &desktop.MouseEvent{Button: c.pointer.mouseButton}
		ev.Position = pos.Subtract(c.pointer.mouseOrigin)
		ev.AbsolutePosition = pos
		h.MouseMoved(ev)
	}
	return true
}

// mouseUp ends a press mouseDown took with MouseUp, wherever the pointer is
// (implicit capture, as on desktop). It reports false for any other press.
func (c *canvas) mouseUp(pos fyne.Position, id int) bool {
	if c.pointer.mouseTarget == nil || c.pointer.mouseID != id {
		return false
	}
	target := c.pointer.mouseTarget.(mouseReceiver)
	ev := &desktop.MouseEvent{Button: c.pointer.mouseButton}
	ev.Position = pos.Subtract(c.pointer.mouseOrigin)
	ev.AbsolutePosition = pos
	c.pointer.mouseTarget = nil
	c.pointer.secondary = false
	target.MouseUp(ev)
	return true
}

// hover moves the mouse pointer, with no button pressed, to pos: MouseIn,
// MouseMoved and MouseOut as on desktop.
func (c *canvas) hover(pos fyne.Position) {
	co, objPos, _ := c.findObjectAtPositionMatching(pos, func(object fyne.CanvasObject) bool {
		_, ok := object.(desktop.Hoverable)
		return ok
	})
	ev := &desktop.MouseEvent{}
	ev.Position = objPos
	ev.AbsolutePosition = pos

	if co == nil {
		c.hoverExit()
		return
	}
	if co == c.pointer.hovered {
		co.(desktop.Hoverable).MouseMoved(ev)
		return
	}
	c.hoverExit()
	c.pointer.hovered = co
	co.(desktop.Hoverable).MouseIn(ev)
}

// hoverExit ends the hover: the pointer left the window, or a button went
// down (Android ends hovering for the press and starts it again after).
func (c *canvas) hoverExit() {
	if h, ok := c.pointer.hovered.(desktop.Hoverable); ok {
		h.MouseOut()
	}
	c.pointer.hovered = nil
}

// scroll hands a wheel step to the innermost fyne.Scrollable under pos.
func (c *canvas) scroll(pos fyne.Position, delta fyne.Delta) {
	co, objPos, _ := c.findObjectAtPositionMatching(pos, func(object fyne.CanvasObject) bool {
		_, ok := object.(fyne.Scrollable)
		return ok
	})
	wid, ok := co.(fyne.Scrollable)
	if !ok {
		return
	}
	ev := &fyne.ScrollEvent{Scrolled: delta}
	ev.Position = objPos
	ev.AbsolutePosition = pos
	wid.Scrolled(ev)
}

// secondaryDown starts a right button press. The press does not drag, and
// its release is a secondary tap.
func (c *canvas) secondaryDown(pos fyne.Position, id int) {
	c.pointer.secondary = true
	c.pointer.secondaryID = id
	c.lastTapDownPos[id] = pos
}

// secondaryPressed reports whether events of sequence id belong to a right
// button press.
func (c *canvas) secondaryPressed(id int) bool {
	return c.pointer.secondary && c.pointer.secondaryID == id
}

// secondaryUp ends a right button press with a secondary tap where the
// pointer is, as a right click on desktop. It reports false when id is not
// a right button press, for the normal touch path.
func (c *canvas) secondaryUp(pos fyne.Position, id int) bool {
	if !c.secondaryPressed(id) {
		return false
	}
	c.pointer.secondary = false

	co, objPos, _ := c.findObjectAtPositionMatching(pos, func(object fyne.CanvasObject) bool {
		_, ok := object.(fyne.SecondaryTappable)
		return ok
	})
	if wid, ok := co.(fyne.SecondaryTappable); ok {
		ev := &fyne.PointEvent{Position: objPos, AbsolutePosition: pos}
		wid.TappedSecondary(ev)
	}
	return true
}

// SetOnHardwareKey sets what gets physical keyboard presses and releases
// (as desktop.Keyable KeyDown / KeyUp) while no widget is focused: the
// client's video view, which a phone never focuses. USBridge patch.
func (c *canvas) SetOnHardwareKey(down, up func(*fyne.KeyEvent)) {
	c.onHardwareKeyDown = down
	c.onHardwareKeyUp = up
}

// hardwareKeyNames names the physical keys keyCodeMap leaves out, which
// only KeyDown / KeyUp carry: the modifiers.
var hardwareKeyNames = map[key.Code]fyne.KeyName{
	key.CodeLeftShift:    desktop.KeyShiftLeft,
	key.CodeRightShift:   desktop.KeyShiftRight,
	key.CodeLeftControl:  desktop.KeyControlLeft,
	key.CodeRightControl: desktop.KeyControlRight,
	key.CodeLeftAlt:      desktop.KeyAltLeft,
	key.CodeRightAlt:     desktop.KeyAltRight,
	key.CodeLeftGUI:      desktop.KeySuperLeft,
	key.CodeRightGUI:     desktop.KeySuperRight,
}

// hardwareKey sends a physical keyboard key as KeyDown / KeyUp, as the glfw
// driver does on desktop: to the focused desktop.Keyable, or with nothing
// focused to SetOnHardwareKey's handlers. TypedKey / TypedRune still come
// from typeDownCanvas.
func (c *canvas) hardwareKey(e key.Event) {
	if c.heldModifiers == nil {
		c.heldModifiers = make(map[key.Code]bool)
		c.sentModifiers = make(map[key.Code]bool)
	}
	down := e.Direction != key.DirRelease
	c.releaseLostModifiers(e)
	if _, ok := modifierBits[e.Code]; ok {
		if down {
			c.heldModifiers[e.Code] = true // sent with the next key or click
			return
		}
		delete(c.heldModifiers, e.Code)
		if c.sentModifiers[e.Code] {
			delete(c.sentModifiers, e.Code)
			c.deliverHardwareKey(e.Code, e.ScanCode, false)
		}
		return
	}
	if down {
		c.flushModifiers()
	}
	c.deliverHardwareKey(e.Code, e.ScanCode, down)
}

// modifierBits is the meta-state bit of each modifier key.
var modifierBits = map[key.Code]key.Modifiers{
	key.CodeLeftShift: key.ModShift, key.CodeRightShift: key.ModShift,
	key.CodeLeftControl: key.ModControl, key.CodeRightControl: key.ModControl,
	key.CodeLeftAlt: key.ModAlt, key.CodeRightAlt: key.ModAlt,
	key.CodeLeftGUI: key.ModMeta, key.CodeRightGUI: key.ModMeta,
}

// Modifiers go out lazily: a modifier press is sent only with the next key
// or mouse press, its release only if the press went. Alt+Shift, which
// switches the phone's keyboard layout, then never reaches the host: there
// it switched the host's layout too, and a lone Alt opened the menu bar of
// the focused Windows program, so the letters after it went to the menu.

// flushModifiers sends the KeyDown of the modifiers held but not yet sent.
func (c *canvas) flushModifiers() {
	for code := range c.heldModifiers {
		if !c.sentModifiers[code] {
			c.sentModifiers[code] = true
			c.deliverHardwareKey(code, 0, true)
		}
	}
}

// releaseLostModifiers forgets the modifiers Android no longer reports
// down, sending the KeyUp of those already sent. Android keeps some key
// events for itself (the layout switch swallows a release); each key event
// carries the real modifier state. Before this the modifier stayed held on
// our side and every letter after it went out as Alt+letter, no text.
func (c *canvas) releaseLostModifiers(e key.Event) {
	for code := range c.heldModifiers {
		if code == e.Code || e.Modifiers&modifierBits[code] != 0 {
			continue
		}
		delete(c.heldModifiers, code)
		if c.sentModifiers[code] {
			delete(c.sentModifiers, code)
			c.deliverHardwareKey(code, 0, false)
		}
	}
}

func (c *canvas) deliverHardwareKey(code key.Code, scanCode int, down bool) {
	name := keyToName(code)
	if name == "" {
		name = hardwareKeyNames[code]
	}
	if name == "" {
		return
	}
	ev := &fyne.KeyEvent{Name: name, Physical: fyne.HardwareKey{ScanCode: scanCode}}
	if focused := c.Focused(); focused != nil {
		if k, ok := focused.(desktop.Keyable); ok {
			if down {
				k.KeyDown(ev)
			} else {
				k.KeyUp(ev)
			}
		}
		return
	}
	if down && c.onHardwareKeyDown != nil {
		c.onHardwareKeyDown(ev)
	} else if !down && c.onHardwareKeyUp != nil {
		c.onHardwareKeyUp(ev)
	}
}
