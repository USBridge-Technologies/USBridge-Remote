//go:build !cgo || android || (!windows && !linux && !darwin)

package platform

// MicDevices lists nothing here: Android records the system's choice of
// microphone.
func MicDevices() []MicDeviceInfo { return nil }
