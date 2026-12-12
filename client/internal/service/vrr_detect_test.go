package service

import "testing"

func TestDisplaySupportsVRREnvOverride(t *testing.T) {
	t.Setenv("USBRIDGE_CLIENT_VRR", "1")
	if !DisplaySupportsVRR() {
		t.Fatal("expected DisplaySupportsVRR() == true when USBRIDGE_CLIENT_VRR=1")
	}
	t.Setenv("USBRIDGE_CLIENT_VRR", "0")
	if DisplaySupportsVRR() {
		t.Fatal("expected DisplaySupportsVRR() == false when USBRIDGE_CLIENT_VRR=0")
	}
}
