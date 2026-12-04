//go:build android

package controller

/*
#include <jni.h>
#include <stdlib.h>
#include <stdint.h>

extern void touchOverlayEventFromJNI(jint id, jint phase, jfloat x, jfloat y, jint ctl, jfloat viewW, jfloat viewH);

__attribute__((used))
JNIEXPORT void JNICALL Java_io_usbridge_client_TouchOverlayBridge_nativeTouch(JNIEnv *env, jclass clazz,
        jint id, jint phase, jfloat x, jfloat y, jint ctl, jfloat viewW, jfloat viewH) {
    touchOverlayEventFromJNI(id, phase, x, y, ctl, viewW, viewH);
}

extern void touchOverlayMenuFromJNI(void);

__attribute__((used))
JNIEXPORT void JNICALL Java_io_usbridge_client_TouchOverlayBridge_nativeMenuLongPress(JNIEnv *env, jclass clazz) {
    touchOverlayMenuFromJNI();
}

void touchOverlayKeepJNISymbols(void) {
    extern void Java_io_usbridge_client_TouchOverlayBridge_nativeTouch(JNIEnv*, jclass, jint, jint, jfloat, jfloat, jint, jfloat, jfloat);
    extern void Java_io_usbridge_client_TouchOverlayBridge_nativeMenuLongPress(JNIEnv*, jclass);
    (void)Java_io_usbridge_client_TouchOverlayBridge_nativeTouch;
    (void)Java_io_usbridge_client_TouchOverlayBridge_nativeMenuLongPress;
}

// tob_class loads TouchOverlayBridge through the activity's class loader
// (a Go thread's FindClass only sees system classes).
static jclass tob_class(JNIEnv *env, jobject ctx) {
    jclass ctxCls = (*env)->GetObjectClass(env, ctx);
    jmethodID getCL = (*env)->GetMethodID(env, ctxCls, "getClassLoader", "()Ljava/lang/ClassLoader;");
    jobject cl = (*env)->CallObjectMethod(env, ctx, getCL);
    jclass clCls = (*env)->FindClass(env, "java/lang/ClassLoader");
    jmethodID loadCls = (*env)->GetMethodID(env, clCls, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;");
    jstring name = (*env)->NewStringUTF(env, "io.usbridge.client.TouchOverlayBridge");
    jclass cls = (jclass)(*env)->CallObjectMethod(env, cl, loadCls, name);
    if ((*env)->ExceptionCheck(env)) { (*env)->ExceptionClear(env); cls = NULL; }
    (*env)->DeleteLocalRef(env, name);
    (*env)->DeleteLocalRef(env, clCls);
    (*env)->DeleteLocalRef(env, cl);
    (*env)->DeleteLocalRef(env, ctxCls);
    return cls;
}

// tob_call invokes TouchOverlayBridge.<method>; json may be NULL for the
// methods that take only ints.
static void tob_call(uintptr_t envp, uintptr_t ctxp, const char *method, const char *sig,
                     const char *json, int x, int y, int w, int h) {
    JNIEnv *env = (JNIEnv *)envp;
    jclass cls = tob_class(env, (jobject)ctxp);
    if (!cls) return;
    jmethodID mid = (*env)->GetStaticMethodID(env, cls, method, sig);
    if (mid) {
        jstring js = json ? (*env)->NewStringUTF(env, json) : NULL;
        if (json && w < 0) {
            (*env)->CallStaticVoidMethod(env, cls, mid, js);
        } else if (json) {
            (*env)->CallStaticVoidMethod(env, cls, mid, js, (jint)x, (jint)y, (jint)w, (jint)h);
        } else if (w >= 0) {
            (*env)->CallStaticVoidMethod(env, cls, mid, (jint)x, (jint)y, (jint)w, (jint)h);
        } else {
            (*env)->CallStaticVoidMethod(env, cls, mid);
        }
        if (js) (*env)->DeleteLocalRef(env, js);
    }
    if ((*env)->ExceptionCheck(env)) (*env)->ExceptionClear(env);
    (*env)->DeleteLocalRef(env, cls);
}
*/
import "C"

import (
	"unsafe"

	"fyne.io/fyne/v2/driver"
	"github.com/sirupsen/logrus"
)

const touchOverlayNativeSupported = true

func init() { C.touchOverlayKeepJNISymbols() }

//export touchOverlayEventFromJNI
func touchOverlayEventFromJNI(id, phase C.jint, x, y C.jfloat, ctl C.jint, viewW, viewH C.jfloat) {
	deliverTouchOverlayEvent(int(id), int(phase), float64(x), float64(y), int(ctl), float64(viewW), float64(viewH))
}

//export touchOverlayMenuFromJNI
func touchOverlayMenuFromJNI() { requestTouchOverlayMenu() }

// tobCall runs TouchOverlayBridge.<method> on a JVM thread. w < 0 selects
// the overloads without the rect.
func tobCall(method, sig string, json *string, x, y, w, h int) {
	cm, cs := C.CString(method), C.CString(sig)
	defer C.free(unsafe.Pointer(cm))
	defer C.free(unsafe.Pointer(cs))
	var cj *C.char
	if json != nil {
		cj = C.CString(*json)
		defer C.free(unsafe.Pointer(cj))
	}
	err := driver.RunNative(func(c any) error {
		if a, ok := c.(*driver.AndroidContext); ok {
			C.tob_call(C.uintptr_t(a.Env), C.uintptr_t(a.Ctx), cm, cs, cj, C.int(x), C.int(y), C.int(w), C.int(h))
		}
		return nil
	})
	if err != nil {
		logrus.Warnf("🎮 [TouchOverlay] %s: %v", method, err)
	}
}

func touchOverlayNativeShow(json string, x, y, w, h int) {
	tobCall("show", "(Ljava/lang/String;IIII)V", &json, x, y, w, h)
}

func touchOverlayNativeSetLayout(json string) {
	tobCall("setLayout", "(Ljava/lang/String;)V", &json, 0, 0, -1, 0)
}

func touchOverlayNativeSetRect(x, y, w, h int) {
	tobCall("setRect", "(IIII)V", nil, x, y, w, h)
}

func touchOverlayNativeHide() {
	tobCall("hide", "()V", nil, 0, 0, -1, 0)
}
