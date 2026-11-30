package view

import "testing"

func TestEndpointCellColors(t *testing.T) {
	uses := []EndpointUse{
		{Kind: "setup_net", In: 2, Out: 1},
		{Kind: "keyboard", In: 1},
		{Kind: "usbaudio", Out: 1},
	}
	in, over := cellColors(uses, 4, true)
	if over || in[0] == nil || in[2] == nil || in[3] != nil {
		t.Errorf("IN cells = %v over=%v, want 3 taken, 1 free", in, over)
	}
	out, _ := cellColors(uses, 4, false)
	if out[1] == nil || out[2] != nil {
		t.Errorf("OUT cells = %v, want 2 taken", out)
	}
	if _, over := cellColors(append(uses, EndpointUse{Kind: "drive", In: 2}), 4, true); !over {
		t.Error("5 IN in 4 cells not flagged as over")
	}
}
