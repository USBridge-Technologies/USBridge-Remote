//go:build android && cgo

package platform

/*
#include <jni.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

extern void usbridgeCamPermissionResult(int granted);
extern void usbridgeCameraFrame(int handle, unsigned char *data, int length, int keyframe);
extern jclass usbridge_uplink_bridge_class(JNIEnv *env, jobject ctx);

JNIEXPORT void JNICALL Java_io_usbridge_client_UplinkBridge_nativeCamPermissionResult(JNIEnv *env, jclass cls, jboolean granted) {
    (void)env; (void)cls;
    usbridgeCamPermissionResult(granted ? 1 : 0);
}

JNIEXPORT void JNICALL Java_io_usbridge_client_UplinkBridge_nativeCameraFrame(JNIEnv *env, jclass cls, jint handle, jbyteArray data, jint length, jboolean keyframe) {
    (void)cls;
    if (!data || length <= 0) return;
    jbyte *ptr = (*env)->GetByteArrayElements(env, data, NULL);
    if (!ptr) return;
    usbridgeCameraFrame((int)handle, (unsigned char *)ptr, (int)length, keyframe ? 1 : 0);
    (*env)->ReleaseByteArrayElements(env, data, ptr, JNI_ABORT);
}

static void keep_cam_jni_refs(void) {
    (void)Java_io_usbridge_client_UplinkBridge_nativeCamPermissionResult;
    (void)Java_io_usbridge_client_UplinkBridge_nativeCameraFrame;
}

static int jni_cam_perm(uintptr_t envp, uintptr_t ctxp, int req) {
    keep_cam_jni_refs();
    JNIEnv *env = (JNIEnv *)envp;
    jobject ctx = (jobject)ctxp;
    jclass cls = usbridge_uplink_bridge_class(env, ctx);
    if (!cls) return 0;
    jmethodID m = (*env)->GetStaticMethodID(env, cls, "cameraPermission", "(Landroid/app/Activity;Z)Z");
    jboolean ok = m ? (*env)->CallStaticBooleanMethod(env, cls, m, ctx, (jboolean)(req != 0)) : JNI_FALSE;
    if ((*env)->ExceptionCheck(env)) { (*env)->ExceptionClear(env); ok = JNI_FALSE; }
    (*env)->DeleteLocalRef(env, cls);
    return ok ? 1 : 0;
}

static char *jni_cam_list(uintptr_t envp, uintptr_t ctxp) {
    JNIEnv *env = (JNIEnv *)envp;
    jobject ctx = (jobject)ctxp;
    jclass cls = usbridge_uplink_bridge_class(env, ctx);
    if (!cls) return NULL;
    jmethodID m = (*env)->GetStaticMethodID(env, cls, "listCameras", "(Landroid/content/Context;)Ljava/lang/String;");
    if (!m) { (*env)->DeleteLocalRef(env, cls); return NULL; }
    jstring js = (jstring)(*env)->CallStaticObjectMethod(env, cls, m, ctx);
    if ((*env)->ExceptionCheck(env)) { (*env)->ExceptionClear(env); js = NULL; }
    char *out = NULL;
    if (js) {
        const char *utf = (*env)->GetStringUTFChars(env, js, NULL);
        if (utf) {
            out = strdup(utf);
            (*env)->ReleaseStringUTFChars(env, js, utf);
        }
        (*env)->DeleteLocalRef(env, js);
    }
    (*env)->DeleteLocalRef(env, cls);
    return out;
}

static int jni_cam_open(uintptr_t envp, uintptr_t ctxp, const char *id, int handle, int bitrate) {
    JNIEnv *env = (JNIEnv *)envp;
    jobject ctx = (jobject)ctxp;
    jclass cls = usbridge_uplink_bridge_class(env, ctx);
    if (!cls) return 0;
    jmethodID m = (*env)->GetStaticMethodID(env, cls, "openCamera", "(Landroid/content/Context;Ljava/lang/String;II)Z");
    if (!m) { (*env)->DeleteLocalRef(env, cls); return 0; }
    jstring jid = (*env)->NewStringUTF(env, id ? id : "");
    jboolean ok = (*env)->CallStaticBooleanMethod(env, cls, m, ctx, jid, (jint)handle, (jint)bitrate);
    if ((*env)->ExceptionCheck(env)) { (*env)->ExceptionClear(env); ok = JNI_FALSE; }
    (*env)->DeleteLocalRef(env, jid);
    (*env)->DeleteLocalRef(env, cls);
    return ok ? 1 : 0;
}

static void jni_cam_close(uintptr_t envp, uintptr_t ctxp, int handle) {
    JNIEnv *env = (JNIEnv *)envp;
    jobject ctx = (jobject)ctxp;
    jclass cls = usbridge_uplink_bridge_class(env, ctx);
    if (!cls) return;
    jmethodID m = (*env)->GetStaticMethodID(env, cls, "closeCamera", "(I)V");
    if (m) (*env)->CallStaticVoidMethod(env, cls, m, (jint)handle);
    if ((*env)->ExceptionCheck(env)) (*env)->ExceptionClear(env);
    (*env)->DeleteLocalRef(env, cls);
}

static void jni_cam_force_key(uintptr_t envp, uintptr_t ctxp, int handle) {
    JNIEnv *env = (JNIEnv *)envp;
    jobject ctx = (jobject)ctxp;
    jclass cls = usbridge_uplink_bridge_class(env, ctx);
    if (!cls) return;
    jmethodID m = (*env)->GetStaticMethodID(env, cls, "forceCameraKeyframe", "(I)V");
    if (m) (*env)->CallStaticVoidMethod(env, cls, m, (jint)handle);
    if ((*env)->ExceptionCheck(env)) (*env)->ExceptionClear(env);
    (*env)->DeleteLocalRef(env, cls);
}
*/
import "C"

import (
	"fmt"
	"strings"
	"sync"
	"time"
	"unsafe"
)

const cameraBitrate = 2_500_000

var (
	camSinksMu   sync.Mutex
	camSinks     = map[int]func([]byte, bool) bool{}
	camNext      int
	camListMu    sync.Mutex
	camListAt    time.Time
	camListCache []CameraInfo
)

//export usbridgeCamPermissionResult
func usbridgeCamPermissionResult(granted C.int) {
	camPermAnswered(granted != 0)
}

//export usbridgeCameraFrame
func usbridgeCameraFrame(handle C.int, data *C.uchar, length C.int, keyframe C.int) {
	if length <= 0 || data == nil {
		return
	}
	au := C.GoBytes(unsafe.Pointer(data), length)
	camSinksMu.Lock()
	fn := camSinks[int(handle)]
	camSinksMu.Unlock()
	if fn == nil {
		return
	}
	if !fn(au, keyframe != 0) {
		_ = withJNI(func(env, ctx C.uintptr_t) { C.jni_cam_force_key(env, ctx, C.int(handle)) })
	}
}

// CameraPermission reports whether Android granted CAMERA permission.
func CameraPermission() MicAuth {
	var ok bool
	_ = withJNI(func(env, ctx C.uintptr_t) { ok = C.jni_cam_perm(env, ctx, 0) != 0 })
	if ok {
		return MicAuthGranted
	}
	return MicAuthUndetermined
}

// RequestCameraPermission asks Android for CAMERA permission.
func RequestCameraPermission(done func(granted bool)) {
	camPermRequest(done, func() {
		var ok bool
		_ = withJNI(func(env, ctx C.uintptr_t) { ok = C.jni_cam_perm(env, ctx, 1) != 0 })
		if ok {
			camPermAnswered(true)
		}
	})
}

// CameraSupported reports whether StartCameraCapture can work in this build.
func CameraSupported() bool { return true }

// ListCameras returns the Android Camera2 devices.
func ListCameras() []CameraInfo {
	camListMu.Lock()
	defer camListMu.Unlock()
	if !camListAt.IsZero() && time.Since(camListAt) < 3*time.Second {
		return camListCache
	}
	var cstr *C.char
	_ = withJNI(func(env, ctx C.uintptr_t) { cstr = C.jni_cam_list(env, ctx) })
	if cstr == nil {
		return camListCache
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
		if name == "" {
			name = id
		}
		out = append(out, CameraInfo{ID: id, Name: name})
	}
	camListAt = time.Now()
	camListCache = out
	return out
}

type androidCamCapture struct {
	handle int
	once   sync.Once
}

func (c *androidCamCapture) Stop() {
	c.once.Do(func() {
		camSinksMu.Lock()
		delete(camSinks, c.handle)
		camSinksMu.Unlock()
		_ = withJNI(func(env, ctx C.uintptr_t) { C.jni_cam_close(env, ctx, C.int(c.handle)) })
	})
}

// StartCameraCapture opens Camera2 + MediaCodec H.264 on Android.
func StartCameraCapture(id string, onFrame func(au []byte, keyframe bool) bool) (UplinkCapture, error) {
	camSinksMu.Lock()
	camNext++
	h := camNext
	camSinks[h] = onFrame
	camSinksMu.Unlock()

	cid := C.CString(id)
	var ok bool
	_ = withJNI(func(env, ctx C.uintptr_t) {
		ok = C.jni_cam_open(env, ctx, cid, C.int(h), C.int(cameraBitrate)) != 0
	})
	C.free(unsafe.Pointer(cid))
	if !ok {
		camSinksMu.Lock()
		delete(camSinks, h)
		camSinksMu.Unlock()
		return nil, fmt.Errorf("failed to open camera %s", id)
	}
	return &androidCamCapture{handle: h}, nil
}
