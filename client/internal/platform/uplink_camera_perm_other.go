//go:build (!darwin && !android) || !cgo

package platform

// CameraPermission reports whether the OS allows this app to use the camera.
func CameraPermission() MicAuth { return MicAuthGranted }

// RequestCameraPermission asks the user for camera access.
func RequestCameraPermission(done func(granted bool)) {
	if done != nil {
		done(true)
	}
}
