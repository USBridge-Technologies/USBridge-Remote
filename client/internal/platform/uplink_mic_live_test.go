//go:build cgo && (windows || darwin || (linux && !android)) && !ios

package platform

import (
	"os"
	"testing"
	"time"
)

// USBRIDGE_MIC_LIVE=1 go test -run TestMicDevicesLive lists the microphones
// the Devices picker would offer, then records 1.5s from Auto and from each
// one picked. USBRIDGE_MIC_LIVE=<id> records only from that device.
func TestMicDevicesLive(t *testing.T) {
	want := os.Getenv("USBRIDGE_MIC_LIVE")
	if want == "" {
		t.Skip("USBRIDGE_MIC_LIVE not set")
	}
	defer SetMicDevice("")
	devs := MicDevices()
	if len(devs) == 0 {
		t.Fatal("MicDevices listed nothing")
	}
	for _, d := range devs {
		t.Logf("microphone %q: %q", d.ID, d.Name)
	}
	record := func(id string) {
		SetMicDevice(id)
		frames := 0
		c, err := StartMicCapture(func([]int16) { frames++ })
		if err != nil {
			t.Errorf("%q: %v", id, err)
			return
		}
		time.Sleep(1500 * time.Millisecond)
		c.Stop()
		// 20ms frames: 75 in 1.5s, less the open time.
		if frames < 40 {
			t.Errorf("%q: %d frames in 1.5s", id, frames)
		}
		t.Logf("%q: %d frames in 1.5s", id, frames)
	}
	if want != "1" {
		record(want)
		return
	}
	record("") // Auto
	for _, d := range devs {
		record(d.ID)
	}
	record("no-such-microphone") // falls back to Auto
}
