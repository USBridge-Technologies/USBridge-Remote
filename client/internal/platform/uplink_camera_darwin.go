//go:build darwin && cgo

package platform

/*
#cgo CFLAGS: -x objective-c -fobjc-arc
#cgo LDFLAGS: -framework AVFoundation -framework CoreVideo -framework CoreMedia -framework VideoToolbox -framework Foundation
#include <stdlib.h>
#include "uplink_camera_darwin.h"
*/
import "C"

import (
	"fmt"
	"strings"
	"sync"
	"sync/atomic"
	"unsafe"

	"github.com/sirupsen/logrus"
)

const cameraBitrate = 6_000_000
const ownCameraName = "USBridge Camera"

//export usbridgeCamPermissionResult
func usbridgeCamPermissionResult(granted C.int) {
	camPermAnswered(granted != 0)
}

// CameraPermission reports whether the OS allows this app to use the camera.
func CameraPermission() MicAuth {
	switch C.avcam_permission_status() {
	case 1:
		return MicAuthGranted
	case 2:
		return MicAuthDenied
	default:
		return MicAuthUndetermined
	}
}

// RequestCameraPermission asks the user for camera access.
func RequestCameraPermission(done func(granted bool)) {
	camPermRequest(done, func() { C.avcam_request_permission() })
}

// CameraSupported reports whether StartCameraCapture can work in this build.
func CameraSupported() bool { return true }

// ListCameras returns the AVFoundation video capture devices.
func ListCameras() []CameraInfo {
	cstr := C.avcam_list()
	if cstr == nil {
		return nil
	}
	raw := C.GoString(cstr)
	C.free(unsafe.Pointer(cstr))

	var out []CameraInfo
	for _, line := range strings.Split(strings.TrimSpace(raw), "\n") {
		if line == "" {
			continue
		}
		id, name, ok := strings.Cut(line, "\t")
		if !ok || id == "" {
			continue
		}
		if strings.HasPrefix(name, ownCameraName) {
			continue
		}
		if name == "" {
			name = id
		}
		out = append(out, CameraInfo{ID: id, Name: name})
	}
	return out
}

type cameraCapture struct {
	stop atomic.Bool
	done chan struct{}
	once sync.Once
}

func (c *cameraCapture) Stop() {
	c.once.Do(func() {
		c.stop.Store(true)
		<-c.done
	})
}

// StartCameraCapture captures the camera id (a ListCameras ID), encodes it to
// H.264 Annex-B via VideoToolbox, and hands each access unit to onFrame.
func StartCameraCapture(id string, onFrame func(au []byte, keyframe bool) bool) (UplinkCapture, error) {
	var errBuf [256]C.char
	cid := C.CString(id)
	cam := C.avcam_open(cid, C.int(cameraBitrate), &errBuf[0], C.int(len(errBuf)))
	C.free(unsafe.Pointer(cid))
	if cam == nil {
		return nil, fmt.Errorf("%s", C.GoString(&errBuf[0]))
	}
	var w, h C.int
	C.avcam_size(cam, &w, &h)
	logrus.Infof("📷 [UPLINK] camera %s: %dx%d (AVFoundation + VideoToolbox H.264)", id, w, h)

	c := &cameraCapture{done: make(chan struct{})}
	go func() {
		defer close(c.done)
		defer C.avcam_close(cam)
		forceKey := true
		hwLogged := false
		for !c.stop.Load() {
			var out *C.uint8_t
			var key C.int
			force := C.int(0)
			if forceKey {
				force = 1
			}
			n := C.avcam_read_encode(cam, force, &out, &key)
			if n < 0 {
				logrus.Warnf("📷 [UPLINK] camera %s stopped delivering pictures", id)
				return
			}
			if n == 0 {
				continue
			}
			if !hwLogged {
				if hw := C.avcam_hw_accel(cam); hw >= 0 {
					hwLogged = true
					mode := "software"
					if hw == 1 {
						mode = "hardware"
					}
					logrus.Infof("📷 [UPLINK] camera %s encoder: VideoToolbox H.264 (%s)", id, mode)
				}
			}
			au := C.GoBytes(unsafe.Pointer(out), n)
			forceKey = false
			if !onFrame(au, key != 0) {
				forceKey = true
			}
		}
	}()
	return c, nil
}
