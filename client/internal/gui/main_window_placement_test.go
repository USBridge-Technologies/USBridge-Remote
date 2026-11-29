package gui

import "testing"

func TestWindowFrameVisibleOnVirtualDesktop(t *testing.T) {
	// Primary 1920x1080 plus a left-hand 1920x1080 monitor at x=-1920.
	vx, vy, vw, vh := -1920, 0, 3840, 1080

	if !windowFrameVisible(windowFrame{X: -1400, Y: 80, W: 960, H: 640}, vx, vy, vw, vh) {
		t.Fatal("window on the left monitor should be visible")
	}
	if !windowFrameVisible(windowFrame{X: 400, Y: 80, W: 960, H: 640}, vx, vy, vw, vh) {
		t.Fatal("window on the primary monitor should be visible")
	}
	if windowFrameVisible(windowFrame{X: 5000, Y: 80, W: 960, H: 640}, vx, vy, vw, vh) {
		t.Fatal("window past the virtual desktop should not be visible")
	}
	if windowFrameVisible(windowFrame{X: 0, Y: 0, W: 0, H: 0}, vx, vy, vw, vh) {
		t.Fatal("empty frame should not be visible")
	}
}

func TestClampWindowFrame(t *testing.T) {
	// Saved on a bigger desktop: title bar above the top edge, taller than the screen.
	got := clampWindowFrame(windowFrame{X: -8, Y: -162, W: 1936, H: 1300}, 0, 0, 1920, 1080)
	if got.Y != 0 || got.H != 1088 || got.X != -8 || got.W != 1936 {
		t.Fatalf("clamped to %+v", got)
	}
	// Already fine: untouched.
	ok := windowFrame{X: 400, Y: 80, W: 960, H: 640}
	if got := clampWindowFrame(ok, 0, 0, 1920, 1080); got != ok {
		t.Fatalf("moved a visible frame to %+v", got)
	}
	// Second monitor on the left: stays there.
	left := windowFrame{X: -1400, Y: 80, W: 960, H: 640}
	if got := clampWindowFrame(left, -1920, 0, 3840, 1080); got != left {
		t.Fatalf("moved a left-monitor frame to %+v", got)
	}
}
