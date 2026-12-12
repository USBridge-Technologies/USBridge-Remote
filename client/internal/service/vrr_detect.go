package service

import (
	"os"
	"strings"
)

var vrrRequestedApplyFn func(vrr bool)

func setVrrRequested(vrr bool) {
	if fn := vrrRequestedApplyFn; fn != nil {
		fn(vrr)
	}
}

// DisplaySupportsVRR reports whether the client's display supports Variable
// Refresh Rate (ProMotion/Adaptive-Sync on macOS, DRM vrr_capable on Linux).
// USBRIDGE_CLIENT_VRR=1|0 overrides detection for testing.
// When false, the client falls back to 0x5530 phase synchronization.
func DisplaySupportsVRR() bool {
	switch strings.TrimSpace(os.Getenv("USBRIDGE_CLIENT_VRR")) {
	case "1", "true", "TRUE":
		return true
	case "0", "false", "FALSE":
		return false
	}
	return platformDisplaySupportsVRR()
}
