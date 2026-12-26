package models

import "sync/atomic"

// defaultMaxFPS holds for a host that says nothing about its limit. Its
// capture modes can list far higher rates (a virtual display reporting 240)
// than its encoder sustains: asking for those causes multi-hundred-ms
// keyframe stalls and IDR-request storms, and a disconnect/reconnect loop
// that never recovers, since every automatic retry asks for the same again.
const defaultMaxFPS = 120

var hostMaxFPS atomic.Int32

// SetHostMaxFPS takes the "max_fps" of the host's /api/video/info: up to it
// the host streams every rate its capture modes list. 0: it says nothing.
func SetHostMaxFPS(fps int) { hostMaxFPS.Store(int32(fps)) }

// MaxStreamFPS is the highest rate to offer and to ask the host for.
func MaxStreamFPS() int {
	if fps := int(hostMaxFPS.Load()); fps > 0 {
		return fps
	}
	return defaultMaxFPS
}
