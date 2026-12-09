//go:build !android

package platform

// SetWindowFullscreen is Android's desktop mode only (see the android file).
func SetWindowFullscreen(bool) {}

// SetWindowFullscreenHook is Android's desktop mode only.
func SetWindowFullscreenHook(func(bool)) {}
