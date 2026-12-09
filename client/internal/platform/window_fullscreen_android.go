//go:build android

package platform

/*
#include <stdint.h>
#include <jni.h>

// MainActivity.setWindowFullscreen(enter).
static void jni_setWindowFullscreen(uintptr_t env_ptr, uintptr_t ctx_ptr, int enter) {
	JNIEnv *env = (JNIEnv *)env_ptr;
	jobject activity = (jobject)ctx_ptr;
	if (env == NULL || activity == NULL) return;
	jclass cls = (*env)->GetObjectClass(env, activity);
	jmethodID m = (*env)->GetMethodID(env, cls, "setWindowFullscreen", "(Z)V");
	if (m != NULL) {
		(*env)->CallVoidMethod(env, activity, m, enter ? JNI_TRUE : JNI_FALSE);
	}
	if ((*env)->ExceptionCheck(env)) (*env)->ExceptionClear(env);
	(*env)->DeleteLocalRef(env, cls);
}
*/
import "C"

import (
	"sync"

	"fyne.io/fyne/v2/driver"
	"github.com/sirupsen/logrus"
)

var (
	windowFullscreenMu   sync.Mutex
	windowFullscreenHook func(on bool)
)

// SetWindowFullscreenHook sets what runs when the system takes the window
// in or out of fullscreen on its own (the DeX caption button).
func SetWindowFullscreenHook(hook func(on bool)) {
	windowFullscreenMu.Lock()
	windowFullscreenHook = hook
	windowFullscreenMu.Unlock()
}

//export Java_io_usbridge_client_DesktopModeBridge_onWindowFullscreenChanged
func Java_io_usbridge_client_DesktopModeBridge_onWindowFullscreenChanged(env *C.JNIEnv, clazz C.jclass, on C.jboolean) {
	logrus.Infof("🖥️ window fullscreen (system) %v", on != 0)
	windowFullscreenMu.Lock()
	hook := windowFullscreenHook
	windowFullscreenMu.Unlock()
	if hook != nil {
		go hook(on != 0)
	}
}

// SetWindowFullscreen puts the app's own window in or out of fullscreen in
// desktop mode (Samsung DeX): the client's fullscreen otherwise only filled
// the window it had. A phone is fullscreen already; nothing happens there.
func SetWindowFullscreen(on bool) {
	if !DesktopMode() {
		return
	}
	logrus.Infof("🖥️ window fullscreen request %v", on)
	enter := C.int(0)
	if on {
		enter = 1
	}
	err := driver.RunNative(func(ctx any) error {
		if a, ok := ctx.(*driver.AndroidContext); ok && a != nil {
			C.jni_setWindowFullscreen(C.uintptr_t(a.Env), C.uintptr_t(a.Ctx), enter)
		}
		return nil
	})
	if err != nil {
		logrus.Warnf("🖥️ window fullscreen %v: %v", on, err)
	}
}
