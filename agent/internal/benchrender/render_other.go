//go:build !windows

package benchrender

import (
	"fmt"
	"os"
	"runtime"
	"time"

	"github.com/go-gl/gl/v2.1/gl"
	"github.com/go-gl/glfw/v3.4/glfw"
)

// GLFW wants its calls on the main thread (macOS insists).
func init() { runtime.LockOSThread() }

type otherGL struct{}

func (otherGL) BeginFrame(w, h int) {
	gl.Viewport(0, 0, int32(w), int32(h))
	gl.Disable(gl.SCISSOR_TEST)
	gl.Disable(gl.DEPTH_TEST)
	gl.MatrixMode(gl.PROJECTION)
	gl.LoadIdentity()
	gl.Ortho(0, float64(w), float64(h), 0, -1, 1)
	gl.MatrixMode(gl.MODELVIEW)
	gl.LoadIdentity()
}

func (otherGL) SetBlend(enable bool) {
	if enable {
		gl.Enable(gl.BLEND)
		gl.BlendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA)
	} else {
		gl.Disable(gl.BLEND)
	}
}

func (otherGL) LoadTextureRGBA(w, h int, pix []byte) uint32 {
	var tex uint32
	gl.GenTextures(1, &tex)
	gl.BindTexture(gl.TEXTURE_2D, tex)
	gl.TexParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR)
	gl.TexParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR)
	gl.TexParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
	gl.TexParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
	gl.TexImage2D(gl.TEXTURE_2D, 0, gl.RGBA, int32(w), int32(h), 0, gl.RGBA, gl.UNSIGNED_BYTE, gl.Ptr(pix))
	gl.BindTexture(gl.TEXTURE_2D, 0)
	return tex
}

func (otherGL) BindTexture(tex uint32) {
	if tex == 0 {
		gl.Disable(gl.TEXTURE_2D)
		gl.BindTexture(gl.TEXTURE_2D, 0)
	} else {
		gl.Enable(gl.TEXTURE_2D)
		gl.BindTexture(gl.TEXTURE_2D, tex)
	}
}

func (otherGL) BeginQuads()             { gl.Begin(gl.QUADS) }
func (otherGL) BeginTriangles()         { gl.Begin(gl.TRIANGLES) }
func (otherGL) BeginLines()             { gl.Begin(gl.LINES) }
func (otherGL) End()                    { gl.End() }
func (otherGL) Color4(r, g, b, a uint8) { gl.Color4ub(r, g, b, a) }
func (otherGL) TexCoord2(u, v float32)  { gl.TexCoord2f(u, v) }
func (otherGL) Vertex2(x, y int32)      { gl.Vertex2i(x, y) }

// pickMonitor returns the monitor at r's origin, the primary one if none is
// there (or r is nil).
func pickMonitor(r *Rect) *glfw.Monitor {
	if r != nil {
		for _, m := range glfw.GetMonitors() {
			if x, y := m.GetPos(); x == r.X && y == r.Y {
				return m
			}
		}
		for _, m := range glfw.GetMonitors() {
			x, y := m.GetPos()
			mode := m.GetVideoMode()
			if mode != nil && r.X >= x && r.X < x+mode.Width && r.Y >= y && r.Y < y+mode.Height {
				return m
			}
		}
	}
	return glfw.GetPrimaryMonitor()
}

func run(o options) error {
	// GLFW 3.4 would pick native Wayland when it can; the benchmark window
	// stays on X11 / XWayland as before (monitor placement by rect, and the
	// capture side was tuned against it) whenever an X server is there.
	if runtime.GOOS == "linux" && os.Getenv("DISPLAY") != "" {
		glfw.InitHint(glfw.PlatformHint, int(glfw.PlatformX11))
	}
	if err := glfw.Init(); err != nil {
		return fmt.Errorf("glfw: %w", err)
	}
	defer glfw.Terminate()

	mon := pickMonitor(o.rect)
	if mon == nil {
		return fmt.Errorf("no monitor")
	}
	mode := mon.GetVideoMode()
	// Matching the monitor's current mode makes this a borderless
	// fullscreen window rather than a mode switch.
	glfw.WindowHint(glfw.RedBits, mode.RedBits)
	glfw.WindowHint(glfw.GreenBits, mode.GreenBits)
	glfw.WindowHint(glfw.BlueBits, mode.BlueBits)
	glfw.WindowHint(glfw.RefreshRate, mode.RefreshRate)
	glfw.WindowHint(glfw.AutoIconify, glfw.False)
	glfw.WindowHint(glfw.Floating, glfw.True)
	win, err := glfw.CreateWindow(mode.Width, mode.Height, WindowTitle, mon, nil)
	if err != nil {
		return fmt.Errorf("window: %w", err)
	}
	defer win.Destroy()
	win.MakeContextCurrent()
	if err := gl.Init(); err != nil {
		return fmt.Errorf("opengl: %w", err)
	}
	// Paced below, not by the display: the stream may run faster than the
	// monitor this window is on.
	glfw.SwapInterval(0)
	win.SetInputMode(glfw.CursorMode, glfw.CursorHidden)
	win.SetKeyCallback(func(w *glfw.Window, key glfw.Key, _ int, action glfw.Action, _ glfw.ModifierKey) {
		if key == glfw.KeyEscape && action == glfw.Press {
			w.SetShouldClose(true)
		}
	})

	var g otherGL
	scene := newSceneState()
	scene.plate = o.plate
	period := time.Second / time.Duration(o.fps)
	next := time.Now()
	for !win.ShouldClose() {
		fw, fh := win.GetFramebufferSize()
		scene.render(g, fw, fh, o.fps, stampNow())
		win.SwapBuffers()
		glfw.PollEvents()

		next = next.Add(period)
		if d := time.Until(next); d > 0 {
			time.Sleep(d)
		} else if d < -4*period {
			next = time.Now()
		}
	}
	return nil
}
