//go:build windows && cgo

package platform

/*
#cgo LDFLAGS: -lmf -lmfplat -lmfreadwrite -lmfuuid -lole32
#include <stdlib.h>
#include "uplink_camera_windows.h"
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

const cameraBitrate = 2_500_000
const ownCameraName = "USBridge Camera"

// CameraSupported reports whether StartCameraCapture can work in this build.
func CameraSupported() bool { return true }

// ListCameras returns the Media Foundation video capture devices.
func ListCameras() []CameraInfo {
	cstr := C.wincam_list()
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
// H.264 Annex-B via Media Foundation, and hands each access unit to onFrame.
func StartCameraCapture(id string, onFrame func(au []byte, keyframe bool) bool) (UplinkCapture, error) {
	var errBuf [256]C.char
	cid := C.CString(id)
	cam := C.wincam_open(cid, C.int(cameraBitrate), &errBuf[0], C.int(len(errBuf)))
	C.free(unsafe.Pointer(cid))
	if cam == nil {
		return nil, fmt.Errorf("%s", C.GoString(&errBuf[0]))
	}
	var w, h C.int
	C.wincam_size(cam, &w, &h)
	logrus.Infof("📷 [UPLINK] camera %s: %dx%d (Media Foundation H.264)", id, w, h)

	c := &cameraCapture{done: make(chan struct{})}
	go func() {
		defer close(c.done)
		defer C.wincam_close(cam)
		forceKey := true
		for !c.stop.Load() {
			var out *C.uint8_t
			var key C.int
			force := C.int(0)
			if forceKey {
				force = 1
			}
			n := C.wincam_read_encode(cam, force, &out, &key)
			if n < 0 {
				logrus.Warnf("📷 [UPLINK] camera %s stopped delivering pictures", id)
				return
			}
			if n == 0 {
				continue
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
