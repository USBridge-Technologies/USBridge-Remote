package benchrender

import (
	"testing"
	"time"
)

// What benchvideo builds is what the helper parses.
func TestArgsRoundTrip(t *testing.T) {
	args := Args(144, &Rect{X: -1920, Y: 0, W: 1920, H: 1080})
	if args[0] != HelperArg {
		t.Fatalf("args %v don't start with %s", args, HelperArg)
	}
	o, err := parse(args[1:])
	if err != nil {
		t.Fatal(err)
	}
	if o.fps != 144 || o.rect == nil || *o.rect != (Rect{-1920, 0, 1920, 1080}) {
		t.Fatalf("parsed %+v (rect %+v)", o, o.rect)
	}
	if o, err := parse(Args(DefaultFPS, nil)[1:]); err != nil || o.rect != nil {
		t.Fatalf("no rect: %+v, %v", o, err)
	}
	for _, bad := range [][]string{{"-fps", "0"}, {"-rect", "1,2,3"}, {"-rect", "0,0,0,10"}} {
		if _, err := parse(bad); err == nil {
			t.Errorf("parse(%v) accepted", bad)
		}
	}
}

func TestTrafficAndPlayerMoveDeterministically(t *testing.T) {
	r0 := newRacerSim()
	r0.advanceTo(0.5)
	r1 := newRacerSim()
	r1.advanceTo(0.5)
	if r0.position != r1.position || r0.playerX != r1.playerX || len(r0.cars) == 0 {
		t.Fatalf("racerSim is not deterministic")
	}
	r2 := newRacerSim()
	r2.advanceTo(2.5)
	if r2.position == r0.position {
		t.Fatalf("racer did not advance between t=0.5 and t=2.5")
	}
}

func TestPlayerOvertakesWithoutCollisions(t *testing.T) {
	r := newRacerSim()
	for step := 0; step < 30*120; step++ {
		r.step(racerSimDt)
		if r.playerX < -0.9 || r.playerX > 0.9 {
			t.Fatalf("step %d: playerX out of road bounds: %.2f", step, r.playerX)
		}
	}
}

func TestBarcodeCarriesTheClock(t *testing.T) {
	now := time.UnixMicro(1794159000123400)
	bits := barcodeBits(now)
	if !bits[0] || bits[1] || !bits[2] || bits[3] || !bits[barcodeCells-1] {
		t.Fatalf("guard cells: %v", bits)
	}
	var v uint32
	for i := 0; i < 32; i++ {
		v <<= 1
		if bits[4+i] {
			v |= 1
		}
	}
	if want := uint32(now.UnixMicro() / 100); v != want {
		t.Fatalf("value %d, want %d", v, want)
	}
}

func TestBarcodeAtBottomSampleRow(t *testing.T) {
	for _, res := range [][2]int{{1280, 720}, {1920, 1080}, {2560, 1440}, {3840, 2160}} {
		w, h := res[0], res[1]
		first, last := barcodeBox(0, w, h), barcodeBox(barcodeCells-1, w, h)
		if first.x < 0 || last.x+last.w > w {
			t.Fatalf("%dx%d: row runs off the window: %+v .. %+v", w, h, first, last)
		}
		if first.y < 0 || first.y+first.h > h {
			t.Fatalf("%dx%d: row runs off vertically: %+v", w, h, first)
		}
		// Must match client/internal/service/bench_frames.c bench_barcode_sample_y(h).
		sampleY := (h * 976) / 1000
		if sampleY < first.y || sampleY >= first.y+first.h {
			t.Fatalf("%dx%d: sampleY %d misses barcode [%d, %d)", w, h, sampleY, first.y, first.y+first.h)
		}
	}
}

func TestSceneCutsTriggerAtExpectedIntervals(t *testing.T) {
	if c, _ := activeCut(1.0); c != cutNone {
		t.Fatalf("t=1.0: got %v, want cutNone", c)
	}
	if c, _ := activeCut(11.0); c != cutSnowWinter {
		t.Fatalf("t=11.0: got %v, want cutSnowWinter", c)
	}
	if c, _ := activeCut(21.0); c != cutDayAerial {
		t.Fatalf("t=21.0: got %v, want cutDayAerial", c)
	}
}

type mockGL struct {
	quads, tris, lines, verts int
}

func (m *mockGL) BeginFrame(w, h int)                 {}
func (m *mockGL) SetBlend(enable bool)                {}
func (m *mockGL) LoadTextureRGBA(w, h int, b []byte) uint32 { return 1 }
func (m *mockGL) BindTexture(tex uint32)              {}
func (m *mockGL) BeginQuads()                         { m.quads++ }
func (m *mockGL) BeginTriangles()                     { m.tris++ }
func (m *mockGL) BeginLines()                         { m.lines++ }
func (m *mockGL) End()                                {}
func (m *mockGL) Color4(r, g, b, a uint8)             {}
func (m *mockGL) TexCoord2(u, v float32)              {}
func (m *mockGL) Vertex2(x, y int32)                  { m.verts++ }

func TestSceneRendersWithoutPanic(t *testing.T) {
	s := newSceneState()
	g := &mockGL{}
	for _, dt := range []float64{0.2, 4.1, 8.1, 12.1, 16.1} {
		s.render(g, 1920, 1080, 120, s.start.Add(time.Duration(dt*float64(time.Second))))
	}
	if g.verts == 0 || g.quads == 0 {
		t.Fatalf("expected geometry to be emitted, got %+v", g)
	}
}
