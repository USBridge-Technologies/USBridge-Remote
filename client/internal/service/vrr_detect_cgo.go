//go:build cgo && (linux || darwin || windows || android)

package service

/*
#include <stdbool.h>
extern void LiSetVrrRequested(bool vrr);
*/
import "C"

func init() {
	vrrRequestedApplyFn = func(vrr bool) {
		C.LiSetVrrRequested(C.bool(vrr))
	}
}
