package gui

import (
	"slices"
	"testing"

	"usbridge-client/internal/models"
)

func TestFPSMenuOffersWhatTheHostStreams(t *testing.T) {
	defer models.SetHostMaxFPS(0)
	modes := []models.VideoCaptureMode{{Width: 1280, Height: 720, FPS: []int{60, 120, 240, 480}, PixelFormat: "NV12"}}
	for _, c := range []struct {
		limit int
		want  []int
	}{{0, []int{60, 120}}, {480, []int{60, 120, 240, 480}}} {
		models.SetHostMaxFPS(c.limit)
		if got := captureModeFPS(modes, 1280, 720); !slices.Equal(got, c.want) {
			t.Errorf("limit %d: got %v, want %v", c.limit, got, c.want)
		}
	}
}
