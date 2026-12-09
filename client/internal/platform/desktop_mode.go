package platform

import (
	"sync"
	"sync/atomic"

	"github.com/sirupsen/logrus"
)

// Desktop mode: the phone drives a monitor with a mouse and keyboard
// (Samsung DeX, Android desktop windowing). Android reports it through
// DesktopModeBridge (desktop_mode_android.go); elsewhere it stays off.

var (
	desktopMode     atomic.Bool
	desktopModeMu   sync.Mutex
	desktopModeHook func(on bool)
)

// DesktopMode reports whether the phone is in a desktop mode.
func DesktopMode() bool { return desktopMode.Load() }

// SetDesktopModeHook sets what runs, on a background goroutine, when the
// desktop mode turns on or off.
func SetDesktopModeHook(hook func(on bool)) {
	desktopModeMu.Lock()
	desktopModeHook = hook
	desktopModeMu.Unlock()
}

func reportDesktopMode(on bool) {
	if desktopMode.Swap(on) == on {
		return
	}
	logrus.Infof("🖥️ Desktop mode (DeX) %v", on)
	desktopModeMu.Lock()
	hook := desktopModeHook
	desktopModeMu.Unlock()
	if hook != nil {
		go hook(on)
	}
}
