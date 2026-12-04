//go:build !cgo || (!windows && !linux && !darwin)

package platform

// MicDevices lists nothing without microphone capture (MicSupported).
func MicDevices() []MicDeviceInfo { return nil }
