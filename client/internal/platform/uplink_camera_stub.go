//go:build !cgo || (!linux && !windows && !darwin && !android)

package platform

import "fmt"

// CameraSupported reports whether StartCameraCapture can work in this build.
func CameraSupported() bool { return false }

// ListCameras: see CameraSupported.
func ListCameras() []CameraInfo { return nil }

// StartCameraCapture: see CameraSupported.
func StartCameraCapture(id string, onFrame func(au []byte, keyframe bool) bool) (UplinkCapture, error) {
	return nil, fmt.Errorf("camera capture is not supported on this platform")
}
