//go:build darwin && cgo

package platform

/*
#cgo LDFLAGS: -framework AudioToolbox -framework CoreFoundation
#cgo ios LDFLAGS: -framework AVFAudio
#cgo darwin,!ios LDFLAGS: -framework CoreAudio
#include <AudioToolbox/AudioToolbox.h>
#include <TargetConditionals.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "uplink_mic_ring.h"
#if TARGET_OS_IPHONE
#include <objc/runtime.h>
#include <objc/message.h>
#else
#include <CoreAudio/CoreAudio.h>
#endif

// The device UID plat_mic_open records from (macOS; "" is the default
// input). Set from Go before each open; only the capture goroutine opens.
static char g_mic_uid[512];

static void apple_mic_set_uid(const char *uid) {
    snprintf(g_mic_uid, sizeof(g_mic_uid), "%s", uid ? uid : "");
}

static char *apple_cfstr(CFStringRef s) {
    if (!s) return strdup("");
    CFIndex n = CFStringGetMaximumSizeForEncoding(CFStringGetLength(s), kCFStringEncodingUTF8) + 1;
    char *out = (char *)malloc((size_t)n);
    if (!out) return NULL;
    if (!CFStringGetCString(s, out, n, kCFStringEncodingUTF8)) out[0] = 0;
    return out;
}

#if TARGET_OS_IPHONE
static char *apple_mic_list(void) { return NULL; }
static char *apple_mic_default_uid(void) { return strdup(""); }
#else
static CFStringRef apple_device_string(AudioObjectID dev, AudioObjectPropertySelector sel) {
    AudioObjectPropertyAddress a = { sel, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
    CFStringRef s = NULL;
    UInt32 size = sizeof(s);
    if (AudioObjectGetPropertyData(dev, &a, 0, NULL, &size, &s) != noErr) return NULL;
    return s;
}

static int apple_device_has_input(AudioObjectID dev) {
    AudioObjectPropertyAddress a = { kAudioDevicePropertyStreams, kAudioObjectPropertyScopeInput, kAudioObjectPropertyElementMain };
    UInt32 size = 0;
    return AudioObjectGetPropertyDataSize(dev, &a, 0, NULL, &size) == noErr && size > 0;
}

// apple_mic_list returns the input devices as "uid\x1fname\x1e" records
// (malloc'd, freed by the caller), or NULL.
static char *apple_mic_list(void) {
    AudioObjectPropertyAddress a = { kAudioHardwarePropertyDevices, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
    UInt32 size = 0;
    if (AudioObjectGetPropertyDataSize(kAudioObjectSystemObject, &a, 0, NULL, &size) != noErr) return NULL;
    AudioObjectID *devs = (AudioObjectID *)malloc(size ? size : 1);
    if (!devs) return NULL;
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &a, 0, NULL, &size, devs) != noErr) { free(devs); return NULL; }
    char *out = (char *)calloc(1, 1);
    size_t len = 0;
    for (UInt32 i = 0; i < size / sizeof(AudioObjectID) && out; i++) {
        if (!apple_device_has_input(devs[i])) continue;
        CFStringRef uid = apple_device_string(devs[i], kAudioDevicePropertyDeviceUID);
        CFStringRef name = apple_device_string(devs[i], kAudioObjectPropertyName);
        char *uid8 = apple_cfstr(uid), *name8 = apple_cfstr(name);
        if (uid) CFRelease(uid);
        if (name) CFRelease(name);
        if (uid8 && name8 && uid8[0]) {
            size_t add = strlen(uid8) + strlen(name8) + 2;
            char *grown = (char *)realloc(out, len + add + 1);
            if (grown) {
                out = grown;
                len += (size_t)snprintf(out + len, add + 1, "%s\x1f%s\x1e", uid8, name8);
            }
        }
        free(uid8);
        free(name8);
    }
    free(devs);
    return out;
}

// apple_mic_default_uid is the system default input's UID (malloc'd).
static char *apple_mic_default_uid(void) {
    AudioObjectPropertyAddress a = { kAudioHardwarePropertyDefaultInputDevice, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
    AudioObjectID dev = kAudioObjectUnknown;
    UInt32 size = sizeof(dev);
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &a, 0, NULL, &size, &dev) != noErr || dev == kAudioObjectUnknown) return strdup("");
    CFStringRef uid = apple_device_string(dev, kAudioDevicePropertyDeviceUID);
    char *out = apple_cfstr(uid);
    if (uid) CFRelease(uid);
    return out;
}
#endif

// One AudioQueue input for macOS and iOS: the queue converts the input
// (g_mic_uid on macOS) to 48kHz mono S16 and calls back on its own thread.
#define MIC_AQ_BUFFERS 3

typedef struct {
    mic_ring ring; // first: the mic_ring* handed out is this struct
    AudioQueueRef q;
    volatile int running;
} apple_mic;

static void apple_mic_cb(void *ud, AudioQueueRef q, AudioQueueBufferRef b,
                         const AudioTimeStamp *t, UInt32 n, const AudioStreamPacketDescription *d) {
    apple_mic *m = (apple_mic *)ud;
    if (!m->running) return;
    mic_ring_push(&m->ring, (const int16_t *)b->mAudioData, (int)(b->mAudioDataByteSize / 2));
    AudioQueueEnqueueBuffer(q, b, 0, NULL);
}

#if TARGET_OS_IPHONE
// iOS records only in a PlayAndRecord audio session. The stream's own audio
// keeps playing through the speaker (DefaultToSpeaker) or a headset; when
// the microphone stops, the session goes back to what it was. The first
// recording asks for the microphone permission (NSMicrophoneUsageDescription)
// unless the Devices screen asked first (RequestMicPermission).
static id ios_saved_category = NULL;
static unsigned long ios_saved_options = 0;

static id ios_audio_session(void) {
    return ((id (*)(id, SEL))objc_msgSend)((id)objc_getClass("AVAudioSession"), sel_registerName("sharedInstance"));
}

static int ios_audio_session_set(id session, id category, unsigned long options) {
    BOOL ok = ((BOOL (*)(id, SEL, id, unsigned long, id *))objc_msgSend)(
        session, sel_registerName("setCategory:withOptions:error:"), category, options, NULL);
    ((BOOL (*)(id, SEL, BOOL, id *))objc_msgSend)(session, sel_registerName("setActive:error:"), YES, NULL);
    return ok ? 1 : 0;
}

static int ios_audio_session_record(int on) {
    id session = ios_audio_session();
    if (!session) return 0;
    if (on) {
        if (!ios_saved_category) {
            id cat = ((id (*)(id, SEL))objc_msgSend)(session, sel_registerName("category"));
            ios_saved_category = cat ? ((id (*)(id, SEL))objc_msgSend)(cat, sel_registerName("retain")) : NULL;
            ios_saved_options = ((unsigned long (*)(id, SEL))objc_msgSend)(session, sel_registerName("categoryOptions"));
        }
        // DefaultToSpeaker 0x8 | AllowBluetooth 0x4 | AllowBluetoothA2DP 0x20 | MixWithOthers 0x1
        return ios_audio_session_set(session, (id)CFSTR("AVAudioSessionCategoryPlayAndRecord"), 0x8 | 0x4 | 0x20 | 0x1);
    }
    if (ios_saved_category) {
        ios_audio_session_set(session, ios_saved_category, ios_saved_options);
        ((void (*)(id, SEL))objc_msgSend)(ios_saved_category, sel_registerName("release"));
        ios_saved_category = NULL;
    }
    return 1;
}
#endif

static void apple_mic_free(apple_mic *m) {
    if (m->q) {
        m->running = 0;
        AudioQueueStop(m->q, true);
        AudioQueueDispose(m->q, true);
    }
    mic_ring_destroy(&m->ring);
    free(m);
#if TARGET_OS_IPHONE
    ios_audio_session_record(0);
#endif
}

mic_ring *plat_mic_open(char *err, int errlen) {
    apple_mic *m = (apple_mic *)calloc(1, sizeof(*m));
    if (!m || mic_ring_init(&m->ring, 48000) != 0) { snprintf(err, errlen, "out of memory"); free(m); return NULL; }
#if TARGET_OS_IPHONE
    if (!ios_audio_session_record(1)) {
        snprintf(err, errlen, "the audio session can't record");
        mic_ring_destroy(&m->ring); free(m);
        return NULL;
    }
#endif
    AudioStreamBasicDescription f = {0};
    f.mSampleRate = 48000;
    f.mFormatID = kAudioFormatLinearPCM;
    f.mFormatFlags = kLinearPCMFormatFlagIsSignedInteger | kLinearPCMFormatFlagIsPacked;
    f.mChannelsPerFrame = 1;
    f.mBitsPerChannel = 16;
    f.mBytesPerFrame = 2;
    f.mFramesPerPacket = 1;
    f.mBytesPerPacket = 2;
    OSStatus st = AudioQueueNewInput(&f, apple_mic_cb, m, NULL, NULL, 0, &m->q);
    if (st != noErr) {
        snprintf(err, errlen, "AudioQueueNewInput: %d", (int)st);
        m->q = NULL; apple_mic_free(m);
        return NULL;
    }
    if (g_mic_uid[0]) {
        CFStringRef uid = CFStringCreateWithCString(NULL, g_mic_uid, kCFStringEncodingUTF8);
        if (uid) {
            st = AudioQueueSetProperty(m->q, kAudioQueueProperty_CurrentDevice, &uid, sizeof(uid));
            CFRelease(uid);
            if (st != noErr) {
                snprintf(err, errlen, "AudioQueue: can't record from %s: %d", g_mic_uid, (int)st);
                apple_mic_free(m);
                return NULL;
            }
        }
    }
    m->running = 1;
    for (int i = 0; i < MIC_AQ_BUFFERS; i++) {
        AudioQueueBufferRef b = NULL;
        if (AudioQueueAllocateBuffer(m->q, 960 * 2, &b) == noErr) AudioQueueEnqueueBuffer(m->q, b, 0, NULL);
    }
    st = AudioQueueStart(m->q, NULL);
    if (st != noErr) {
        // macOS: refused microphone permission (TCC) lands here too.
        snprintf(err, errlen, "AudioQueueStart: %d (microphone permission?)", (int)st);
        apple_mic_free(m);
        return NULL;
    }
    return &m->ring;
}

void plat_mic_close(mic_ring *r) { apple_mic_free((apple_mic *)r); }
*/
import "C"

import (
	"strings"
	"unsafe"
)

// MicSupported reports whether StartMicCapture can work in this build.
func MicSupported() bool { return true }

// MicDevices lists the macOS input devices (by UID) for the Devices picker;
// nil on iOS, where the audio session picks the route.
func MicDevices() []MicDeviceInfo {
	raw := C.apple_mic_list()
	if raw == nil {
		return nil
	}
	defer C.free(unsafe.Pointer(raw))
	var out []MicDeviceInfo
	for _, rec := range strings.Split(C.GoString(raw), "\x1e") {
		if id, name, ok := strings.Cut(rec, "\x1f"); ok && id != "" {
			out = append(out, MicDeviceInfo{ID: id, Name: name})
		}
	}
	return out
}

// appleMicTarget is the input to record: the picked one while it's
// present, else the default input -- by UID, so the queue is pinned to it
// and a new default (a headset plugged in) reopens it there.
func appleMicTarget() string {
	if want := micDevice(); want != "" {
		for _, d := range MicDevices() {
			if d.ID == want {
				return want
			}
		}
	}
	uid := C.apple_mic_default_uid()
	if uid == nil {
		return ""
	}
	defer C.free(unsafe.Pointer(uid))
	return C.GoString(uid)
}

// openMic: with the permission refused, AudioQueue would record silence
// (macOS) or fail with a bare status (iOS); say so instead.
func openMic() (micSource, error) {
	if MicPermission() == MicAuthDenied {
		return nil, ErrMicAccessDenied
	}
	target := appleMicTarget()
	uid := C.CString(target)
	C.apple_mic_set_uid(uid)
	C.free(unsafe.Pointer(uid))
	src, err := openRingMic()
	if err != nil || target == "" {
		return src, err
	}
	return &targetedMic{micSource: src, opened: target, target: appleMicTarget}, nil
}
