//go:build cgo && darwin && !ios

package service

/*
#cgo CFLAGS: -x objective-c
#cgo LDFLAGS: -framework AppKit
#import <AppKit/AppKit.h>

static int darwin_display_supports_vrr(void) {
    if (@available(macOS 12.0, *)) {
        NSScreen *screen = [NSScreen mainScreen];
        if (!screen) {
            NSArray<NSScreen *> *screens = [NSScreen screens];
            if (screens.count > 0) screen = screens[0];
        }
        if (screen) {
            NSTimeInterval minI = screen.minimumRefreshInterval;
            NSTimeInterval maxI = screen.maximumRefreshInterval;
            if (minI > 0 && maxI > minI) {
                return 1;
            }
        }
    }
    return 0;
}
*/
import "C"

func platformDisplaySupportsVRR() bool {
	return C.darwin_display_supports_vrr() != 0
}
