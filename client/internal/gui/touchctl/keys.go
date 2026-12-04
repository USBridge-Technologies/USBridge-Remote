package touchctl

import "strings"

// Input is one bindable thing: a keyboard key (Windows VK, the code the
// Moonlight key path carries) or a mouse button / wheel notch.
type Input struct {
	VK    int16 // 0 when Mouse is set
	Mouse Mouse
}

// Mouse identifies a mouse input. Values for buttons match Moonlight's
// BUTTON_* (service.LiMouseButton*) so the sink can pass them through.
type Mouse int

const (
	MouseNone      Mouse = 0
	MouseLeft      Mouse = 1
	MouseMiddle    Mouse = 2
	MouseRight     Mouse = 3
	MouseWheelUp   Mouse = 100
	MouseWheelDown Mouse = 101
)

// Moonlight modifier bits (MODIFIER_* in Limelight.h).
const (
	modShift int8 = 0x01
	modCtrl  int8 = 0x02
	modAlt   int8 = 0x04
	modMeta  int8 = 0x08
)

var mouseNames = map[string]Mouse{
	"LMB":       MouseLeft,
	"MMB":       MouseMiddle,
	"RMB":       MouseRight,
	"WHEELUP":   MouseWheelUp,
	"WHEELDOWN": MouseWheelDown,
}

// keyNames maps the names stored in layouts to Windows VK codes. Modifiers
// are the left-hand variants, matching hidKeyToVK in the video widget.
var keyNames = map[string]int16{
	"SPACE": 0x20, "ENTER": 0x0D, "ESC": 0x1B, "TAB": 0x09, "BACKSPACE": 0x08,
	"CAPS": 0x14, "SHIFT": 0xA0, "CTRL": 0xA2, "ALT": 0xA4, "WIN": 0x5B,
	"RSHIFT": 0xA1, "RCTRL": 0xA3, "RALT": 0xA5,
	"UP": 0x26, "DOWN": 0x28, "LEFT": 0x25, "RIGHT": 0x27,
	"HOME": 0x24, "END": 0x23, "PGUP": 0x21, "PGDN": 0x22, "INS": 0x2D, "DEL": 0x2E,
	"`": 0xC0, "-": 0xBD, "=": 0xBB, "[": 0xDB, "]": 0xDD, "\\": 0xDC,
	";": 0xBA, "'": 0xDE, ",": 0xBC, ".": 0xBE, "/": 0xBF,
	"NUM0": 0x60, "NUM1": 0x61, "NUM2": 0x62, "NUM3": 0x63, "NUM4": 0x64,
	"NUM5": 0x65, "NUM6": 0x66, "NUM7": 0x67, "NUM8": 0x68, "NUM9": 0x69,
	"NUM*": 0x6A, "NUM+": 0x6B, "NUM-": 0x6D, "NUM.": 0x6E, "NUM/": 0x6F,
	"PRTSC": 0x2C, "PAUSE": 0x13,
}

var vkNames = func() map[int16]string {
	m := make(map[int16]string, len(keyNames)+48)
	for n, vk := range keyNames {
		m[vk] = n
	}
	for c := 'A'; c <= 'Z'; c++ {
		m[int16(c)] = string(c)
	}
	for c := '0'; c <= '9'; c++ {
		m[int16(c)] = string(c)
	}
	for i := 1; i <= 24; i++ {
		m[int16(0x70+i-1)] = "F" + itoa(i)
	}
	return m
}()

func itoa(i int) string {
	if i < 10 {
		return string(rune('0' + i))
	}
	return string(rune('0'+i/10)) + string(rune('0'+i%10))
}

// ParseInput resolves a layout name ("W", "F5", "CTRL", "LMB", ...).
func ParseInput(name string) (Input, bool) {
	n := strings.ToUpper(strings.TrimSpace(name))
	if n == "" {
		return Input{}, false
	}
	if m, ok := mouseNames[n]; ok {
		return Input{Mouse: m}, true
	}
	if vk, ok := keyNames[n]; ok {
		return Input{VK: vk}, true
	}
	if len(n) == 1 && ((n[0] >= 'A' && n[0] <= 'Z') || (n[0] >= '0' && n[0] <= '9')) {
		return Input{VK: int16(n[0])}, true
	}
	if len(n) >= 2 && n[0] == 'F' {
		num := 0
		for _, c := range n[1:] {
			if c < '0' || c > '9' {
				return Input{}, false
			}
			num = num*10 + int(c-'0')
		}
		if num >= 1 && num <= 24 {
			return Input{VK: int16(0x70 + num - 1)}, true
		}
	}
	return Input{}, false
}

// InputName is the inverse of ParseInput.
func InputName(in Input) string {
	if in.Mouse != MouseNone {
		for n, m := range mouseNames {
			if m == in.Mouse {
				return n
			}
		}
		return ""
	}
	return vkNames[in.VK]
}

// modifierBit returns the Moonlight modifier bit a VK holds down, or 0.
func modifierBit(vk int16) int8 {
	switch vk {
	case 0xA0, 0xA1, 0x10:
		return modShift
	case 0xA2, 0xA3, 0x11:
		return modCtrl
	case 0xA4, 0xA5, 0x12:
		return modAlt
	case 0x5B, 0x5C:
		return modMeta
	}
	return 0
}

// IsModifier reports whether the input is Ctrl/Shift/Alt/Win.
func IsModifier(in Input) bool { return in.Mouse == MouseNone && modifierBit(in.VK) != 0 }

// PadButtons maps layout names to Moonlight gamepad button flags
// (service.LiGamepad*), plus the two analog triggers.
var PadButtons = map[string]uint32{
	"UP": 0x0001, "DOWN": 0x0002, "LEFT": 0x0004, "RIGHT": 0x0008,
	"START": 0x0010, "BACK": 0x0020, "LS": 0x0040, "RS": 0x0080,
	"LB": 0x0100, "RB": 0x0200, "GUIDE": 0x0400,
	"A": 0x1000, "B": 0x2000, "X": 0x4000, "Y": 0x8000,
}

const (
	padLT = "LT"
	padRT = "RT"
)
