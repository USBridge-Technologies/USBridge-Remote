//go:build !(windows && cgo)

package platform

// MicDevices lists nothing here: only Windows picks a microphone so far,
// elsewhere the system default is recorded.
func MicDevices() []MicDeviceInfo { return nil }
