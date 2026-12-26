package models

import "testing"

func TestMaxStreamFPSFollowsTheHost(t *testing.T) {
	defer SetHostMaxFPS(0)
	info, err := ParseVideoInfoData(map[string]any{"max_fps": 480})
	if err != nil || info.MaxFPS != 480 {
		t.Fatalf("max_fps: got %+v, %v", info, err)
	}
	for _, c := range []struct{ said, want int }{{info.MaxFPS, 480}, {60, 60}, {0, 120}} {
		if SetHostMaxFPS(c.said); MaxStreamFPS() != c.want {
			t.Errorf("host says %d: got %d, want %d", c.said, MaxStreamFPS(), c.want)
		}
	}
}
