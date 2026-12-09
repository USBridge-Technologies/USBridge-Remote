package mobile

import (
	"fyne.io/fyne/v2"
	"fyne.io/fyne/v2/driver/desktop"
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
