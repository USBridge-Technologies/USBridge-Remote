package touchctl

import (
	"embed"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"sort"
	"strings"
	"time"
)

//go:embed presets/*.json
var presetFS embed.FS

// Presets returns the built-in layouts, sorted by name. Their IDs start
// with "preset-"; editing one saves a copy into the library.
func Presets() []Layout {
	entries, _ := presetFS.ReadDir("presets")
	var out []Layout
	for _, e := range entries {
		b, err := presetFS.ReadFile("presets/" + e.Name())
		if err != nil {
			continue
		}
		var l Layout
		if json.Unmarshal(b, &l) != nil {
			continue
		}
		l.Normalize()
		out = append(out, l)
	}
	sort.Slice(out, func(i, j int) bool { return out[i].Name < out[j].Name })
	return out
}

func IsPreset(id string) bool { return strings.HasPrefix(id, "preset-") }

// Library is everything persisted: the user's layouts and which layout
// each host uses.
type Library struct {
	Layouts []Layout          `json:"layouts"`
	Active  map[string]string `json:"active,omitempty"` // host key -> layout id
}

func ParseLibrary(raw string) Library {
	var lib Library
	if raw != "" {
		_ = json.Unmarshal([]byte(raw), &lib)
	}
	if lib.Active == nil {
		lib.Active = map[string]string{}
	}
	return lib
}

func (lib Library) String() string {
	b, _ := json.Marshal(lib)
	return string(b)
}

// All is the user's layouts followed by the presets.
func (lib Library) All() []Layout {
	return append(append([]Layout(nil), lib.Layouts...), Presets()...)
}

// Find looks a layout up by id among user layouts and presets.
func (lib Library) Find(id string) (Layout, bool) {
	for _, l := range lib.All() {
		if l.ID == id {
			return l, true
		}
	}
	return Layout{}, false
}

// ActiveFor returns the layout chosen for host, defaulting to the first
// preset when nothing (or a deleted layout) is selected.
func (lib Library) ActiveFor(host string) Layout {
	if id, ok := lib.Active[host]; ok {
		if l, ok := lib.Find(id); ok {
			return l
		}
	}
	if l, ok := lib.Find("preset-wasd"); ok {
		return l
	}
	return Presets()[0]
}

// Save stores l, giving presets and new layouts a fresh user id, and
// returns the id it was saved under.
func (lib *Library) Save(l Layout) string {
	l.Normalize()
	if l.ID == "" || IsPreset(l.ID) {
		l.ID = fmt.Sprintf("user-%d", time.Now().UnixNano())
	}
	for i := range lib.Layouts {
		if lib.Layouts[i].ID == l.ID {
			lib.Layouts[i] = l
			return l.ID
		}
	}
	lib.Layouts = append(lib.Layouts, l)
	return l.ID
}

func (lib *Library) Delete(id string) {
	out := lib.Layouts[:0]
	for _, l := range lib.Layouts {
		if l.ID != id {
			out = append(out, l)
		}
	}
	lib.Layouts = out
	for h, a := range lib.Active {
		if a == id {
			delete(lib.Active, h)
		}
	}
}

const shareCodePrefix = "USBRIDGE-PAD1:"

// ShareCode encodes a layout as a single line to paste into a chat.
func ShareCode(l Layout) string {
	l.ID = ""
	b, _ := json.Marshal(l)
	return shareCodePrefix + base64.RawURLEncoding.EncodeToString(b)
}

// ParseShareCode decodes ShareCode output (raw layout JSON is accepted too).
func ParseShareCode(code string) (Layout, error) {
	code = strings.TrimSpace(code)
	var b []byte
	if strings.HasPrefix(code, shareCodePrefix) {
		var err error
		b, err = base64.RawURLEncoding.DecodeString(strings.TrimPrefix(code, shareCodePrefix))
		if err != nil {
			return Layout{}, err
		}
	} else {
		b = []byte(code)
	}
	var l Layout
	if err := json.Unmarshal(b, &l); err != nil {
		return Layout{}, err
	}
	l.Normalize()
	if len(l.Controls) == 0 {
		return Layout{}, errors.New("layout has no controls")
	}
	l.ID = ""
	return l, nil
}

// UsesPad reports whether a layout drives the virtual gamepad.
func UsesPad(l Layout) bool {
	for _, c := range l.Controls {
		if c.Type == TypePadStick || c.Type == TypePadButton {
			return true
		}
	}
	return false
}

// Group is one menu entry: a game's preset variants (keyboard+mouse
// first, then gamepad), or a single user layout.
type Group struct {
	Name     string
	Variants []Layout
}

// GroupLayouts folds presets that differ only by variant ("GTA V
// (геймпад)", "GTA V (клавиатура+мышь)") into one group named after the
// game; user layouts stay one group each, in order.
func GroupLayouts(all []Layout) []Group {
	var out []Group
	index := map[string]int{}
	for _, l := range all {
		if !IsPreset(l.ID) {
			out = append(out, Group{Name: l.Name, Variants: []Layout{l}})
			continue
		}
		base := l.Name
		if i := strings.LastIndex(base, " ("); i > 0 && strings.HasSuffix(base, ")") {
			base = base[:i]
		}
		i, ok := index[base]
		if !ok {
			i = len(out)
			index[base] = i
			out = append(out, Group{Name: base})
		}
		g := &out[i]
		if UsesPad(l) {
			g.Variants = append(g.Variants, l)
		} else {
			g.Variants = append([]Layout{l}, g.Variants...)
		}
	}
	return out
}
