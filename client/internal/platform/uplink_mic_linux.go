//go:build linux && !android && cgo

package platform

/*
#cgo pkg-config: libpulse-simple libpulse
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <pulse/pulseaudio.h>
#include <pulse/simple.h>
#include <pulse/error.h>

// dev: a source name, or NULL for the default source (which PulseAudio and
// PipeWire move the stream along with).
static pa_simple *pulse_mic_open(const char *dev, char *err, int errlen) {
    int e = 0;
    pa_sample_spec ss = { .format = PA_SAMPLE_S16LE, .rate = 48000, .channels = 1 };
    // Small fragments: a frame is read as soon as it is captured.
    pa_buffer_attr attr = { .maxlength = (uint32_t)-1, .tlength = (uint32_t)-1,
        .prebuf = (uint32_t)-1, .minreq = (uint32_t)-1, .fragsize = 960 * 2 };
    pa_simple *pa = pa_simple_new(NULL, "USBridge", PA_STREAM_RECORD, dev, "Microphone to the remote PC",
                                  &ss, NULL, &attr, &e);
    if (!pa) snprintf(err, errlen, "PulseAudio: %s", pa_strerror(e));
    return pa;
}

static int pulse_mic_read(pa_simple *pa, short *pcm, int samples) {
    int e = 0;
    return pa_simple_read(pa, pcm, (size_t)samples * 2, &e);
}

typedef struct { char *out; size_t len; int done; } pulse_list;

static void pulse_source_cb(pa_context *c, const pa_source_info *i, int eol, void *ud) {
    pulse_list *l = (pulse_list *)ud;
    if (eol) { l->done = 1; return; }
    if (!i || i->monitor_of_sink != PA_INVALID_INDEX || !i->name) return; // a sink's monitor isn't a microphone
    const char *desc = i->description ? i->description : i->name;
    size_t add = strlen(i->name) + strlen(desc) + 2;
    char *grown = (char *)realloc(l->out, l->len + add + 1);
    if (!grown) return;
    l->out = grown;
    l->len += (size_t)snprintf(l->out + l->len, add + 1, "%s\x1f%s\x1e", i->name, desc);
}

// pulse_mic_list returns the capture sources as "name\x1fdescription\x1e"
// records (malloc'd, freed by the caller), or NULL without a server.
static char *pulse_mic_list(void) {
    pulse_list l = { NULL, 0, 0 };
    pa_mainloop *ml = pa_mainloop_new();
    if (!ml) return NULL;
    pa_context *ctx = pa_context_new(pa_mainloop_get_api(ml), "USBridge");
    if (!ctx || pa_context_connect(ctx, NULL, PA_CONTEXT_NOAUTOSPAWN, NULL) < 0) goto done;
    for (;;) {
        pa_context_state_t st = pa_context_get_state(ctx);
        if (st == PA_CONTEXT_READY) break;
        if (!PA_CONTEXT_IS_GOOD(st) || pa_mainloop_iterate(ml, 1, NULL) < 0) goto done;
    }
    l.out = (char *)calloc(1, 1);
    pa_operation *op = pa_context_get_source_info_list(ctx, pulse_source_cb, &l);
    while (op && !l.done && pa_operation_get_state(op) == PA_OPERATION_RUNNING) {
        if (pa_mainloop_iterate(ml, 1, NULL) < 0) break;
    }
    if (op) pa_operation_unref(op);
done:
    if (ctx) { pa_context_disconnect(ctx); pa_context_unref(ctx); }
    pa_mainloop_free(ml);
    return l.out;
}
*/
import "C"

import (
	"fmt"
	"strings"
	"unsafe"
)

// MicSupported reports whether StartMicCapture can work in this build.
func MicSupported() bool { return true }

// MicDevices lists the PulseAudio (or PipeWire-Pulse) capture sources,
// monitors of outputs left out, for the Devices picker.
func MicDevices() []MicDeviceInfo {
	raw := C.pulse_mic_list()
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

// pulseMicTarget is the source to record: the picked one while it's
// listed, else "" (the default; Pulse moves the stream with it, so Auto
// needs no polling).
func pulseMicTarget() string {
	want := micDevice()
	if want == "" {
		return ""
	}
	for _, d := range MicDevices() {
		if d.ID == want {
			return want
		}
	}
	return ""
}

// pulseMic is a microphone through PulseAudio (or PipeWire's Pulse server).
type pulseMic struct{ pa *C.pa_simple }

func openMic() (micSource, error) {
	target := pulseMicTarget()
	var dev *C.char
	if target != "" {
		dev = C.CString(target)
		defer C.free(unsafe.Pointer(dev))
	}
	var errBuf [256]C.char
	pa := C.pulse_mic_open(dev, &errBuf[0], C.int(len(errBuf)))
	if pa == nil {
		return nil, fmt.Errorf("%s", C.GoString(&errBuf[0]))
	}
	return &targetedMic{micSource: &pulseMic{pa: pa}, opened: target, target: pulseMicTarget}, nil
}

// read blocks until a whole frame is captured: never longer than a frame.
func (m *pulseMic) read(pcm []int16) (bool, error) {
	if C.pulse_mic_read(m.pa, (*C.short)(unsafe.Pointer(&pcm[0])), C.int(len(pcm))) < 0 {
		return false, fmt.Errorf("PulseAudio read failed")
	}
	return true, nil
}

func (m *pulseMic) close() { C.pa_simple_free(m.pa) }
