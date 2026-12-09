//go:build android

package platform

/*
#include <jni.h>
*/
import "C"

//export Java_io_usbridge_client_DesktopModeBridge_onDesktopModeChanged
func Java_io_usbridge_client_DesktopModeBridge_onDesktopModeChanged(env *C.JNIEnv, clazz C.jclass, on C.jboolean) {
	reportDesktopMode(on != 0)
}
