// Package touchctl is the on-screen game controls overlay: layouts of
// virtual sticks and buttons that turn touches into keyboard, mouse and
// gamepad input for the host. The native layer (Android View, iOS UIView)
// only draws the layout and reports touches; all behaviour lives here.
package touchctl

import (
	"encoding/json"
	"fmt"
	"strings"
)

// Control types.
const (
	TypeJoystick  = "joystick"   // 4 keys (8-way)
	TypeButton    = "button"     // key / combo / mouse button
	TypeLookpad   = "lookpad"    // rect where dragging moves the mouse
	TypePadStick  = "pad_stick"  // virtual XInput stick
	TypePadButton = "pad_button" // virtual XInput button / trigger
	TypeMenu      = "menu"       // overlay system button (handled natively + by the host UI)
)

// Button modes.
const (
	ModeHold   = "hold"   // down while the finger is down
	ModeTap    = "tap"    // a full press on touch down
	ModeToggle = "toggle" // tap latches down, next tap releases
	ModeTurbo  = "turbo"  // repeats a press every Rate ms while held
)

// Free-area (touches that miss every control) modes.
const (
	FreeNone      = "none"
	FreePointer   = "pointer"         // tap = LMB at point, long press = RMB, drag = LMB drag
	FreeRMBDrag   = "pointer_rmbdrag" // tap = LMB at point, drag = RMB held + relative mouse (MMO camera)
	FreeMouseLook = "mouselook"       // relative mouse, tap = LMB (shooter camera)
)

// Layout is one saved arrangement of controls. Positions are normalized
// to the video rect (0..1, control centre); sizes are in dp so a layout
// keeps finger-sized buttons across phones and tablets.
type Layout struct {
	ID       string    `json:"id"`
	Name     string    `json:"name"`
	Game     string    `json:"game,omitempty"`
	Opacity  float64   `json:"opacity"`          // 0..1 for the whole layer
	GapMs    int       `json:"gap_ms,omitempty"` // pause between combo steps
	Free     FreeArea  `json:"free"`
	Controls []Control `json:"controls"`
}

type FreeArea struct {
	Mode string  `json:"mode"`
	Sens float64 `json:"sens,omitempty"` // mouse counts per dp for relative modes
}

type Control struct {
	ID    string  `json:"id"`
	Type  string  `json:"type"`
	X     float64 `json:"x"`
	Y     float64 `json:"y"`
	Size  float64 `json:"size"`        // diameter (dp) for round controls
	W     float64 `json:"w,omitempty"` // lookpad rect (dp)
	H     float64 `json:"h,omitempty"`
	Label string  `json:"label,omitempty"`

	// button
	Bind     []string `json:"bind,omitempty"` // up to 3 inputs, modifiers first
	Mode     string   `json:"mode,omitempty"`
	RateMs   int      `json:"rate_ms,omitempty"`   // turbo period
	Lock2Tap bool     `json:"lock2tap,omitempty"`  // double tap latches a hold/turbo button
	Look     bool     `json:"look,omitempty"`      // dragging the held button also moves the mouse
	Sens     float64  `json:"sens,omitempty"`      // look / lookpad sensitivity
	HoldBind string   `json:"hold_bind,omitempty"` // lookpad: input held while dragging (e.g. RMB)

	// joystick
	Keys     []string `json:"keys,omitempty"` // up, left, down, right
	Diag     bool     `json:"diag,omitempty"`
	Floating bool     `json:"floating,omitempty"` // re-centres on touch down
	Dead     float64  `json:"dead,omitempty"`     // 0..1 of the radius
	Outer    string   `json:"outer,omitempty"`    // extra key held past OuterAt (sprint)
	OuterAt  float64  `json:"outer_at,omitempty"`

	// pad_stick / pad_button
	Stick string `json:"stick,omitempty"` // "L" or "R"
	Pad   string `json:"pad,omitempty"`   // A/B/X/Y/LB/RB/LT/RT/...
}

const (
	defaultGapMs   = 30
	defaultRateMs  = 100
	defaultDead    = 0.25
	defaultOuterAt = 0.9
	defaultSens    = 1.5
	maxBind        = 3
)

// Normalize fills defaults and drops what can't work, so the engine and
// the native renderer never see a half-valid control.
func (l *Layout) Normalize() {
	if l.Opacity <= 0 || l.Opacity > 1 {
		l.Opacity = 0.6
	}
	if l.GapMs <= 0 {
		l.GapMs = defaultGapMs
	}
	switch l.Free.Mode {
	case FreeNone, FreePointer, FreeRMBDrag, FreeMouseLook:
	default:
		l.Free.Mode = FreePointer
	}
	if l.Free.Sens <= 0 {
		l.Free.Sens = defaultSens
	}
	out := l.Controls[:0]
	seen := map[string]bool{}
	for i, c := range l.Controls {
		c.X = clamp01(c.X)
		c.Y = clamp01(c.Y)
		if c.Size <= 0 {
			c.Size = 64
		}
		if c.ID == "" || seen[c.ID] {
			c.ID = fmt.Sprintf("c%d", i)
		}
		seen[c.ID] = true
		ok := true
		switch c.Type {
		case TypeButton:
			if len(c.Bind) > maxBind {
				c.Bind = c.Bind[:maxBind]
			}
			if len(parseBind(c.Bind)) == 0 {
				ok = false
			}
			switch c.Mode {
			case ModeHold, ModeTap, ModeToggle, ModeTurbo:
			default:
				c.Mode = ModeHold
			}
			if c.RateMs <= 0 {
				c.RateMs = defaultRateMs
			}
			if c.Look && c.Sens <= 0 {
				c.Sens = defaultSens
			}
		case TypeJoystick:
			if len(c.Keys) != 4 {
				c.Keys = []string{"W", "A", "S", "D"}
			}
			if c.Dead <= 0 || c.Dead >= 1 {
				c.Dead = defaultDead
			}
			if c.OuterAt <= 0 || c.OuterAt > 1 {
				c.OuterAt = defaultOuterAt
			}
		case TypeLookpad:
			if c.W <= 0 {
				c.W = 200
			}
			if c.H <= 0 {
				c.H = 200
			}
			if c.Sens <= 0 {
				c.Sens = defaultSens
			}
		case TypePadStick:
			if c.Stick != "R" {
				c.Stick = "L"
			}
			if c.Dead <= 0 || c.Dead >= 1 {
				c.Dead = 0.1
			}
		case TypePadButton:
			c.Pad = strings.ToUpper(c.Pad)
			if _, known := PadButtons[c.Pad]; !known && c.Pad != padLT && c.Pad != padRT {
				ok = false
			}
		case TypeMenu:
		default:
			ok = false
		}
		if ok {
			out = append(out, c)
		}
	}
	l.Controls = out
}

// Label returns what the renderer prints on a control.
func (c *Control) DisplayLabel() string {
	if c.Label != "" {
		return c.Label
	}
	switch c.Type {
	case TypeButton:
		return strings.Join(c.Bind, "+")
	case TypePadButton:
		return c.Pad
	case TypePadStick:
		return c.Stick + "S"
	case TypeMenu:
		return "☰"
	}
	return ""
}

func parseBind(names []string) []Input {
	var out []Input
	for _, n := range names {
		if in, ok := ParseInput(n); ok {
			out = append(out, in)
		}
	}
	return out
}

func clamp01(v float64) float64 {
	if v < 0 {
		return 0
	}
	if v > 1 {
		return 1
	}
	return v
}

// Clone deep-copies a layout (the editor mutates its own copy).
func (l Layout) Clone() Layout {
	b, _ := json.Marshal(l)
	var out Layout
	_ = json.Unmarshal(b, &out)
	return out
}

// RenderJSON is the layout as the native renderer consumes it: normalized,
// with display labels filled in.
func (l Layout) RenderJSON() string {
	c := l.Clone()
	c.Normalize()
	for i := range c.Controls {
		c.Controls[i].Label = c.Controls[i].DisplayLabel()
	}
	b, _ := json.Marshal(c)
	return string(b)
}
