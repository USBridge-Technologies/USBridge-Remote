// Package benchrender is the streamer benchmark's built-in test content: a
// borderless, topmost window covering one monitor displaying a deterministic
// Retrowave / Outrun 3D/2.5D scene (to stress motion vectors, bitrate, and
// scene-cut I-frame detection) with a top telemetry strip and a full-width
// binary time barcode at the bottom, drawn by the agent executable itself
// (started as "usbridge_agent bench-render ..."). A clean host needs no video
// player for the benchmark any more.
//
// It is built to cost the host next to nothing on the GPU via lightweight
// fixed-function OpenGL (on Windows via opengl32.dll, elsewhere via go-gl/glfw),
// so the benchmark measures the streamer rather than its test content. A row of
// strictly binary black/white cells at the bottom carries the time each frame
// was drawn.
package benchrender

import (
	"flag"
	"fmt"
	"io"
	"log"
	"math"
	"strconv"
	"strings"
	"time"
)

// HelperArg is the first command-line argument that makes the agent
// executable run the renderer instead of the agent.
const HelperArg = "bench-render"

// DefaultFPS is the rate the animation runs at unless a higher one is asked
// for: above most streams' rate, so the content never caps them.
const DefaultFPS = 120

// WindowTitle is the renderer's window title.
const WindowTitle = "USBridge Benchmark"

// Rect is a monitor's area in the desktop's (physical) coordinates.
type Rect struct{ X, Y, W, H int }

// Args builds the command line (after the executable) that starts the
// renderer at fps on r (nil: the primary monitor).
func Args(fps int, r *Rect) []string {
	return ArgsWithPlate(fps, r, "")
}

// ArgsWithPlate builds the command line including an optional license-plate
// label (e.g. the active streamer name).
func ArgsWithPlate(fps int, r *Rect, plate string) []string {
	args := []string{HelperArg, "-fps", strconv.Itoa(fps)}
	if r != nil {
		args = append(args, "-rect", fmt.Sprintf("%d,%d,%d,%d", r.X, r.Y, r.W, r.H))
	}
	if plate != "" {
		args = append(args, "-plate", plate)
	}
	return args
}

// FormatPlate maps a streamer backend name to an uppercase license-plate tag.
func FormatPlate(streamer string) string {
	s := strings.ToLower(strings.TrimSpace(streamer))
	switch {
	case strings.Contains(s, "punkt"):
		return "PUNKTFNK"
	case strings.Contains(s, "vibe"):
		return "VIBEPOLLO"
	case strings.Contains(s, "ruby") || strings.Contains(s, "butter"):
		return "RUBYLIGHT"
	case strings.Contains(s, "sunsh"):
		return "SUNSHINE"
	case strings.Contains(s, "apollo"):
		return "APOLLO"
	case strings.Contains(s, "rust") || strings.Contains(s, "usbrid"):
		return "USBRIDGE"
	case s != "":
		up := strings.ToUpper(s)
		if len(up) > 9 {
			up = up[:9]
		}
		return up
	default:
		return "USBRIDGE"
	}
}

type options struct {
	fps   int
	rect  *Rect
	sync  string
	plate string
}

func parse(args []string) (options, error) {
	fs := flag.NewFlagSet(HelperArg, flag.ContinueOnError)
	fs.SetOutput(io.Discard)
	fps := fs.Int("fps", DefaultFPS, "frames per second")
	rect := fs.String("rect", "", "x,y,w,h of the monitor to cover (default: the primary one)")
	syncURL := fs.String("sync", "", "draw the barcode in this host's clock: a KVM's http://ADDR/api/bench/time")
	plate := fs.String("plate", "USBRIDGE", "streamer tag drawn on the car's license plate")
	if err := fs.Parse(args); err != nil {
		return options{}, err
	}
	o := options{fps: *fps, sync: *syncURL, plate: FormatPlate(*plate)}
	if o.fps <= 0 || o.fps > 1000 {
		return options{}, fmt.Errorf("fps %d out of range", o.fps)
	}
	if *rect != "" {
		parts := strings.Split(*rect, ",")
		if len(parts) != 4 {
			return options{}, fmt.Errorf("rect %q: want x,y,w,h", *rect)
		}
		var v [4]int
		for i, s := range parts {
			n, err := strconv.Atoi(strings.TrimSpace(s))
			if err != nil {
				return options{}, fmt.Errorf("rect %q: %w", *rect, err)
			}
			v[i] = n
		}
		if v[2] <= 0 || v[3] <= 0 {
			return options{}, fmt.Errorf("rect %q: empty", *rect)
		}
		o.rect = &Rect{v[0], v[1], v[2], v[3]}
	}
	return o, nil
}

// Run runs the renderer (args after HelperArg) until its window is closed
// or the process is killed, and returns the exit code.
func Run(args []string) int {
	o, err := parse(args)
	if err != nil {
		log.Printf("[bench-render] %v", err)
		return 2
	}
	inhibitIdle()
	if o.sync != "" {
		startClockSync(o.sync)
	}
	if err := run(o); err != nil {
		log.Printf("[bench-render] %v", err)
		return 1
	}
	return 0
}

// box is a rectangle in window pixels (origin top-left).
type box struct{ x, y, w, h int }

// Layout on the 1920x1080 reference canvas:
//   - Top HUD strip:     y = 0..42
//   - Retrowave scene:   y = 42..964
//   - Telemetry + graph: y = 964..1032
//   - Binary barcode:    y = 1032..1076 (center y = 1054 -> 97.6% height)
//
// The time barcode: a full-width row of strictly binary (#000000 / #FFFFFF)
// cells at the bottom carrying the time this frame was drawn, so the client
// can tell how old the picture it decoded is (service.AnalyzeBenchRun).
// Guard cells 1010, 32 bits of the wall clock in 100 us units (most significant
// first), guard cell 1: the client finds the row by its first and last white
// pixel, so it reads through any scaling or letterboxing.
const (
	topHudHeight     = 42.0
	metaBarY         = 964.0
	metaBarHeight    = 68.0
	barcodeCells     = 37
	barcodeMargin    = 20.0
	barcodeCellWidth = (1920.0 - 2*barcodeMargin) / barcodeCells
	barcodeY         = 1032.0
	barcodeHeight    = 44.0
)

// barcodeBits gives each cell of the barcode for the clock reading t, white = true.
func barcodeBits(t time.Time) (bits [barcodeCells]bool) {
	v := uint32(t.UnixMicro() / 100)
	bits[0], bits[2], bits[barcodeCells-1] = true, true, true
	for i := 0; i < 32; i++ {
		bits[4+i] = v>>(31-i)&1 == 1
	}
	return bits
}

// barcodeBox is cell i's rectangle in a w x h window. Cell edges are computed from
// the canvas, not from a rounded width, so the row stays flush across the width.
func barcodeBox(i, w, h int) box {
	sx, sy := float64(w)/1920, float64(h)/1080
	x0 := int(math.Round((barcodeMargin + float64(i)*barcodeCellWidth) * sx))
	x1 := int(math.Round((barcodeMargin + float64(i+1)*barcodeCellWidth) * sx))
	y0 := int(math.Round(barcodeY * sy))
	y1 := int(math.Round((barcodeY + barcodeHeight) * sy))
	return box{x0, y0, x1 - x0, y1 - y0}
}
