package touchctl

import (
	"fmt"
	"sort"
	"strings"
	"testing"
	"time"
)

type recSink struct{ ev []string }

func (s *recSink) Key(vk int16, down bool, mods int8) {
	s.ev = append(s.ev, fmt.Sprintf("key %s %s m%d", InputName(Input{VK: vk}), upDown(down), mods))
}
func (s *recSink) MouseButton(b Mouse, down bool) {
	s.ev = append(s.ev, fmt.Sprintf("mouse %s %s", InputName(Input{Mouse: b}), upDown(down)))
}
func (s *recSink) Scroll(c int)          { s.ev = append(s.ev, fmt.Sprintf("scroll %d", c)) }
func (s *recSink) MouseMove(dx, dy int)  { s.ev = append(s.ev, fmt.Sprintf("move %d %d", dx, dy)) }
func (s *recSink) MouseAbs(x, y float64) { s.ev = append(s.ev, fmt.Sprintf("abs %.2f %.2f", x, y)) }
func (s *recSink) Pad(p PadState) {
	s.ev = append(s.ev, fmt.Sprintf("pad %x %d %d", p.Buttons, p.LX, p.LY))
}
func (s *recSink) take() []string { e := s.ev; s.ev = nil; return e }
func upDown(d bool) string {
	if d {
		return "down"
	}
	return "up"
}

// fakeClock drives both Engine.now and the scheduler.
type fakeClock struct {
	t     time.Time
	tasks []*task
}

type task struct {
	at   time.Time
	f    func()
	dead bool
}

func (c *fakeClock) now() time.Time { return c.t }

func (c *fakeClock) AfterFunc(d time.Duration, f func()) func() {
	t := &task{at: c.t.Add(d), f: f}
	c.tasks = append(c.tasks, t)
	return func() { t.dead = true }
}

func (c *fakeClock) advance(d time.Duration) {
	end := c.t.Add(d)
	for {
		sort.SliceStable(c.tasks, func(i, j int) bool { return c.tasks[i].at.Before(c.tasks[j].at) })
		if len(c.tasks) == 0 || c.tasks[0].at.After(end) {
			break
		}
		t := c.tasks[0]
		c.tasks = c.tasks[1:]
		c.t = t.at
		if !t.dead {
			t.f()
		}
	}
	c.t = end
}

func setup(t *testing.T, l Layout) (*Engine, *recSink, *fakeClock) {
	t.Helper()
	sink := &recSink{}
	clk := &fakeClock{t: time.Unix(1000, 0)}
	e := newEngine(sink, clk, clk.now)
	e.SetLayout(l)
	e.SetViewSize(1000, 500)
	return e, sink, clk
}

func eq(t *testing.T, got []string, want ...string) {
	t.Helper()
	if strings.Join(got, "|") != strings.Join(want, "|") {
		t.Fatalf("events:\n got  %q\n want %q", got, want)
	}
}

func btn(bind []string, mode string) Layout {
	return Layout{Controls: []Control{{ID: "b", Type: TypeButton, X: 0.5, Y: 0.5, Size: 60, Bind: bind, Mode: mode}}}
}

func TestHoldFollowsFinger(t *testing.T) {
	e, s, _ := setup(t, btn([]string{"SPACE"}, ModeHold))
	e.Touch(1, PhaseDown, 500, 250, 0)
	eq(t, s.take(), "key SPACE down m0")
	e.Touch(1, PhaseUp, 500, 250, 0)
	eq(t, s.take(), "key SPACE up m0")
}

func TestComboOrderAndGaps(t *testing.T) {
	e, s, clk := setup(t, btn([]string{"CTRL", "G"}, ModeTap))
	e.Touch(1, PhaseDown, 500, 250, 0)
	eq(t, s.take(), "key CTRL down m2")
	clk.advance(29 * time.Millisecond)
	eq(t, s.take())
	clk.advance(time.Millisecond)
	eq(t, s.take(), "key G down m2")
	e.Touch(1, PhaseUp, 500, 250, 0)
	clk.advance(100 * time.Millisecond)
	eq(t, s.take(), "key G up m2", "key CTRL up m0")
}

func TestHoldComboReleasedEarlyKeepsOrder(t *testing.T) {
	e, s, clk := setup(t, btn([]string{"ALT", "TAB"}, ModeHold))
	e.Touch(1, PhaseDown, 500, 250, 0)
	e.Touch(1, PhaseUp, 500, 250, 0) // before TAB went down
	clk.advance(time.Second)
	eq(t, s.take(), "key ALT down m4", "key TAB down m4", "key TAB up m4", "key ALT up m0")
}

func TestToggle(t *testing.T) {
	e, s, _ := setup(t, btn([]string{"RMB"}, ModeToggle))
	e.Touch(1, PhaseDown, 500, 250, 0)
	e.Touch(1, PhaseUp, 500, 250, 0)
	eq(t, s.take(), "mouse RMB down")
	e.Touch(1, PhaseDown, 500, 250, 0)
	e.Touch(1, PhaseUp, 500, 250, 0)
	eq(t, s.take(), "mouse RMB up")
}

func TestDoubleTapLocksHold(t *testing.T) {
	l := btn([]string{"SPACE"}, ModeHold)
	l.Controls[0].Lock2Tap = true
	e, s, clk := setup(t, l)
	e.Touch(1, PhaseDown, 500, 250, 0)
	e.Touch(1, PhaseUp, 500, 250, 0)
	clk.advance(100 * time.Millisecond)
	e.Touch(1, PhaseDown, 500, 250, 0)
	e.Touch(1, PhaseUp, 500, 250, 0)
	eq(t, s.take(), "key SPACE down m0", "key SPACE up m0", "key SPACE down m0")
	clk.advance(5 * time.Second)
	eq(t, s.take()) // still held
	e.Touch(1, PhaseDown, 500, 250, 0)
	e.Touch(1, PhaseUp, 500, 250, 0)
	eq(t, s.take(), "key SPACE up m0")
}

func TestTurboRepeatsUntilRelease(t *testing.T) {
	l := btn([]string{"Z"}, ModeTurbo)
	l.Controls[0].RateMs = 100
	e, s, clk := setup(t, l)
	e.Touch(1, PhaseDown, 500, 250, 0)
	clk.advance(250 * time.Millisecond)
	e.Touch(1, PhaseUp, 500, 250, 0)
	clk.advance(time.Second)
	got := s.take()
	downs := 0
	for _, g := range got {
		if g == "key Z down m0" {
			downs++
		}
	}
	if downs != 3 || got[len(got)-1] != "key Z up m0" {
		t.Fatalf("turbo events %q", got)
	}
}

func joy(diag bool, outer string) Layout {
	return Layout{Controls: []Control{{ID: "j", Type: TypeJoystick, X: 0.1, Y: 0.5, Size: 100,
		Keys: []string{"W", "A", "S", "D"}, Diag: diag, Outer: outer}}}
}

func TestJoystickDirectionsAndRelease(t *testing.T) {
	e, s, _ := setup(t, joy(true, ""))
	// centre (100,250), radius 50
	e.Touch(1, PhaseDown, 100, 250, 0)
	eq(t, s.take())
	e.Touch(1, PhaseMove, 100, 210, 0) // up
	eq(t, s.take(), "key W down m0")
	e.Touch(1, PhaseMove, 130, 220, 0) // up-right
	eq(t, s.take(), "key D down m0")
	e.Touch(1, PhaseMove, 140, 250, 0) // right: W released first
	eq(t, s.take(), "key W up m0")
	e.Touch(1, PhaseUp, 140, 250, 0)
	eq(t, s.take(), "key D up m0")
}

func TestJoystickOuterSprint(t *testing.T) {
	e, s, _ := setup(t, joy(true, "SHIFT"))
	e.Touch(1, PhaseDown, 100, 250, 0)
	e.Touch(1, PhaseMove, 100, 220, 0)
	eq(t, s.take(), "key W down m0")
	e.Touch(1, PhaseMove, 100, 190, 0) // past 90%
	eq(t, s.take(), "key SHIFT down m1")
	e.Touch(1, PhaseUp, 100, 190, 0)
	eq(t, s.take(), "key W up m1", "key SHIFT up m0")
}

func TestSharedKeyRefcount(t *testing.T) {
	l := Layout{Controls: []Control{
		{ID: "a", Type: TypeButton, X: 0.2, Y: 0.5, Size: 60, Bind: []string{"SHIFT"}, Mode: ModeHold},
		{ID: "b", Type: TypeButton, X: 0.8, Y: 0.5, Size: 60, Bind: []string{"SHIFT"}, Mode: ModeHold},
	}}
	e, s, _ := setup(t, l)
	e.Touch(1, PhaseDown, 200, 250, 0)
	e.Touch(2, PhaseDown, 800, 250, 1)
	e.Touch(1, PhaseUp, 200, 250, 0)
	eq(t, s.take(), "key SHIFT down m1")
	e.Touch(2, PhaseUp, 800, 250, 1)
	eq(t, s.take(), "key SHIFT up m0")
}

func TestReleaseAllUnsticksEverything(t *testing.T) {
	l := Layout{Controls: []Control{
		{ID: "a", Type: TypeButton, X: 0.2, Y: 0.5, Size: 60, Bind: []string{"SPACE"}, Mode: ModeToggle},
		{ID: "p", Type: TypePadButton, X: 0.8, Y: 0.5, Size: 60, Pad: "A"},
	}}
	e, s, _ := setup(t, l)
	e.Touch(1, PhaseDown, 200, 250, 0)
	e.Touch(2, PhaseDown, 800, 250, 1)
	s.take()
	e.ReleaseAll()
	eq(t, s.take(), "key SPACE up m0", "pad 0 0 0")
}

func TestFreeRMBDrag(t *testing.T) {
	l := Layout{Free: FreeArea{Mode: FreeRMBDrag, Sens: 1}, Controls: []Control{{ID: "m", Type: TypeMenu, X: 0, Y: 0, Size: 10}}}
	e, s, _ := setup(t, l)
	e.Touch(1, PhaseDown, 500, 250, -1)
	e.Touch(1, PhaseUp, 500, 250, -1)
	eq(t, s.take(), "abs 0.50 0.50", "mouse LMB down", "mouse LMB up")
	e.Touch(1, PhaseDown, 500, 250, -1)
	e.Touch(1, PhaseMove, 530, 250, -1)
	e.Touch(1, PhaseUp, 530, 250, -1)
	eq(t, s.take(), "abs 0.50 0.50", "mouse RMB down", "move 30 0", "mouse RMB up")
}

func TestFreePointerLongPressRightClick(t *testing.T) {
	l := Layout{Free: FreeArea{Mode: FreePointer}, Controls: []Control{{ID: "m", Type: TypeMenu, Size: 10}}}
	e, s, clk := setup(t, l)
	e.Touch(1, PhaseDown, 100, 100, -1)
	clk.advance(600 * time.Millisecond)
	e.Touch(1, PhaseUp, 100, 100, -1)
	eq(t, s.take(), "abs 0.10 0.20", "mouse RMB down", "mouse RMB up")
}

func TestPadStick(t *testing.T) {
	l := Layout{Controls: []Control{{ID: "s", Type: TypePadStick, Stick: "L", X: 0.1, Y: 0.5, Size: 100}}}
	e, s, _ := setup(t, l)
	e.Touch(1, PhaseDown, 100, 250, 0)
	e.Touch(1, PhaseMove, 100, 150, 0) // full up
	e.Touch(1, PhaseUp, 100, 150, 0)
	eq(t, s.take(), "pad 0 0 32767", "pad 0 0 0")
}

func TestPresetsValid(t *testing.T) {
	ps := Presets()
	if len(ps) < 6 {
		t.Fatalf("want 6 presets, got %d", len(ps))
	}
	for _, p := range ps {
		raw := 0
		for _, c := range p.Controls {
			if c.Type == TypeButton && len(parseBind(c.Bind)) != len(c.Bind) {
				t.Errorf("%s/%s: unparsable bind %v", p.ID, c.ID, c.Bind)
			}
			raw++
		}
		if raw == 0 {
			t.Errorf("%s: no controls survived Normalize", p.ID)
		}
	}
}

func TestShareCodeRoundTrip(t *testing.T) {
	src := Presets()[0]
	got, err := ParseShareCode(ShareCode(src))
	if err != nil || got.Name != src.Name || len(got.Controls) != len(src.Controls) {
		t.Fatalf("round trip: %v %+v", err, got)
	}
}

func TestGroupLayoutsFoldsVariants(t *testing.T) {
	user := Layout{ID: "user-1", Name: "Metin2 *"}
	gs := GroupLayouts(append([]Layout{user}, Presets()...))
	byName := map[string]Group{}
	for _, g := range gs {
		byName[g.Name] = g
	}
	if g := byName["GTA V"]; len(g.Variants) != 2 || UsesPad(g.Variants[0]) || !UsesPad(g.Variants[1]) {
		t.Fatalf("GTA V group: %+v", g)
	}
	if g := byName["Hollow Knight: Silksong"]; len(g.Variants) != 2 {
		t.Fatalf("Silksong group: %+v", g)
	}
	if gs[0].Name != "Metin2 *" || len(gs[0].Variants) != 1 {
		t.Fatalf("user layout should stay first and alone: %+v", gs[0])
	}
}
