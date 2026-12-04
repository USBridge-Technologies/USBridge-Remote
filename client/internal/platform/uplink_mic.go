package platform

import (
	"fmt"
	"sync"
	"sync/atomic"
	"time"

	"github.com/sirupsen/logrus"
)

// The microphone half shared by every platform: a platform only opens its
// default microphone as a micSource (48kHz mono S16) -- PulseAudio on Linux
// (uplink_mic_linux.go), WASAPI on Windows, AudioQueue on macOS and iOS,
// AAudio on Android -- and this cuts it into frames. Encoding is the
// caller's (service.StartMicUplink, Opus).

// MicDeviceInfo is a microphone the Devices picker offers (MicDevices).
type MicDeviceInfo struct {
	ID   string
	Name string
}

var micDeviceID atomic.Value // string

// SetMicDevice picks the microphone StartMicCapture records from next time
// it opens one ("": Auto, the system default). Only some platforms list
// microphones (MicDevices); elsewhere this is ignored.
func SetMicDevice(id string) { micDeviceID.Store(id) }

func micDevice() string {
	id, _ := micDeviceID.Load().(string)
	return id
}

// micSource is an open microphone.
type micSource interface {
	// read fills pcm (48kHz mono S16) completely, blocking until it can;
	// ok=false when no full frame came within about a frame's time (read
	// again -- this lets Stop take effect). An error ends the capture.
	read(pcm []int16) (ok bool, err error)
	close()
}

// targetedMic is a microphone opened on a specific device (macOS, Linux):
// target says which one should be recording now -- the picked one while
// it's present, else the default -- and StartMicCapture reopens when that
// is no longer the one open. Windows does this inside its capture thread.
type targetedMic struct {
	micSource
	opened string
	target func() string
}

func (m *targetedMic) moved() bool { return m.target() != m.opened }

type micCapture struct {
	stop atomic.Bool
	done chan struct{}
	once sync.Once
}

func (c *micCapture) Stop() {
	c.once.Do(func() {
		c.stop.Store(true)
		<-c.done
	})
}

// StartMicCapture records the default microphone and hands each 20ms frame
// (MicFrameSamples at 48kHz mono) to onFrame, from its own goroutine; pcm
// is reused after onFrame returns. Stop returns once onFrame no longer runs.
func StartMicCapture(onFrame func(pcm []int16)) (UplinkCapture, error) {
	if !MicSupported() {
		return nil, fmt.Errorf("microphone capture is not supported on this platform")
	}
	src, err := openMic()
	if err != nil {
		return nil, err
	}
	c := &micCapture{done: make(chan struct{})}
	go func() {
		defer close(c.done)
		cur := src
		defer func() {
			if cur != nil {
				cur.close()
			}
		}()
		pcm := make([]int16, MicFrameSamples)
		backoff := time.Second
		checked := time.Now()
		for !c.stop.Load() {
			if cur == nil {
				reopened, err := openMic()
				if err != nil {
					logrus.Debugf("🎤 [UPLINK] microphone reopen failed (retrying in %v): %v", backoff, err)
					for slept := time.Duration(0); slept < backoff && !c.stop.Load(); slept += 100 * time.Millisecond {
						time.Sleep(100 * time.Millisecond)
					}
					if backoff < 3*time.Second {
						backoff += time.Second
					}
					continue
				}
				logrus.Info("🎤 [UPLINK] microphone reconnected")
				cur = reopened
				backoff = time.Second
				checked = time.Now()
			}
			if t, ok := cur.(*targetedMic); ok && time.Since(checked) >= time.Second {
				checked = time.Now()
				if t.moved() {
					logrus.Info("🎤 [UPLINK] microphone device changed — reopening on it")
					cur.close()
					cur = nil
					continue
				}
			}
			ok, err := cur.read(pcm)
			if err != nil {
				logrus.Warnf("🎤 [UPLINK] microphone stream lost (%v) — will auto-reconnect", err)
				cur.close()
				cur = nil
				continue
			}
			if ok && !c.stop.Load() {
				onFrame(pcm)
			}
		}
	}()
	return c, nil
}
