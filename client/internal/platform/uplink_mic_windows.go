//go:build windows && cgo

package platform

/*
#cgo LDFLAGS: -lole32
#define COBJMACROS
#include <windows.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <stdio.h>
#include <stdlib.h>
#include <propsys.h>
#include "uplink_mic_ring.h"

#ifndef AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
#define AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM 0x80000000
#endif
#ifndef AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY
#define AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY 0x08000000
#endif

// Own copies, so nothing depends on which IIDs libuuid carries.
static const GUID kMicCLSID_MMDeviceEnumerator = {0xBCDE0395, 0xE52F, 0x467C, {0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E}};
static const GUID kMicIID_IMMDeviceEnumerator = {0xA95664D2, 0x9614, 0x4F35, {0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6}};
static const GUID kMicIID_IAudioClient = {0x1CB9AD4C, 0xDBFA, 0x4C32, {0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2}};
static const GUID kMicIID_IAudioCaptureClient = {0xC8ADBD64, 0xE71E, 0x48A0, {0xA4, 0xDE, 0x18, 0x5C, 0x39, 0x5C, 0xD3, 0x17}};
static const PROPERTYKEY kMicPKEY_Device_FriendlyName = {{0xA45C254E, 0xDF1C, 0x4EFD, {0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0}}, 14};

// The microphone picked on Devices (an endpoint id), or empty for Auto.
// Set from Go before each open; only the capture goroutine opens.
static WCHAR g_mic_want[512];

static void win_mic_set_want(const char *utf8) {
    g_mic_want[0] = 0;
    if (utf8 && utf8[0]) MultiByteToWideChar(CP_UTF8, 0, utf8, -1, g_mic_want, 512);
}

// win_mic_target is the endpoint to record: the picked one while it's
// present, else the default communications capture device (what Teams and
// Zoom use; Jabra Direct and the like set a headset as only that).
static HRESULT win_mic_target(IMMDeviceEnumerator *en, IMMDevice **dev) {
    if (g_mic_want[0] && SUCCEEDED(IMMDeviceEnumerator_GetDevice(en, g_mic_want, dev))) {
        DWORD state = 0;
        if (SUCCEEDED(IMMDevice_GetState(*dev, &state)) && state == DEVICE_STATE_ACTIVE) return S_OK;
        IMMDevice_Release(*dev);
        *dev = NULL;
    }
    return IMMDeviceEnumerator_GetDefaultAudioEndpoint(en, eCapture, eCommunications, dev);
}

static char *win_mic_utf8(LPCWSTR w) {
    int n = WideCharToMultiByte(CP_UTF8, 0, w, -1, NULL, 0, NULL, NULL);
    char *s = (char *)malloc(n > 0 ? n : 1);
    if (n <= 0) { s[0] = 0; return s; }
    WideCharToMultiByte(CP_UTF8, 0, w, -1, s, n, NULL, NULL);
    return s;
}

// win_mic_list returns the active capture endpoints as "id\x1fname\x1e"
// records (malloc'd, freed by the caller), or NULL.
static char *win_mic_list(void) {
    HRESULT co = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    IMMDeviceEnumerator *en = NULL;
    IMMDeviceCollection *col = NULL;
    char *out = NULL;
    size_t len = 0;
    if (FAILED(CoCreateInstance(&kMicCLSID_MMDeviceEnumerator, NULL, CLSCTX_ALL, &kMicIID_IMMDeviceEnumerator, (void **)&en))) goto done;
    if (FAILED(IMMDeviceEnumerator_EnumAudioEndpoints(en, eCapture, DEVICE_STATE_ACTIVE, &col))) goto done;
    UINT count = 0;
    IMMDeviceCollection_GetCount(col, &count);
    out = (char *)calloc(1, 1);
    for (UINT i = 0; i < count && out; i++) {
        IMMDevice *dev = NULL;
        IPropertyStore *props = NULL;
        LPWSTR id = NULL;
        if (FAILED(IMMDeviceCollection_Item(col, i, &dev))) continue;
        if (SUCCEEDED(IMMDevice_GetId(dev, &id)) && SUCCEEDED(IMMDevice_OpenPropertyStore(dev, STGM_READ, &props))) {
            PROPVARIANT v;
            PropVariantInit(&v);
            if (SUCCEEDED(IPropertyStore_GetValue(props, &kMicPKEY_Device_FriendlyName, &v)) && v.vt == VT_LPWSTR) {
                char *id8 = win_mic_utf8(id), *name8 = win_mic_utf8(v.pwszVal);
                size_t add = strlen(id8) + strlen(name8) + 2;
                char *grown = (char *)realloc(out, len + add + 1);
                if (grown) {
                    out = grown;
                    len += (size_t)snprintf(out + len, add + 1, "%s\x1f%s\x1e", id8, name8);
                }
                free(id8);
                free(name8);
            }
            PropVariantClear(&v);
        }
        if (props) IPropertyStore_Release(props);
        if (id) CoTaskMemFree(id);
        IMMDevice_Release(dev);
    }
done:
    if (col) IMMDeviceCollection_Release(col);
    if (en) IMMDeviceEnumerator_Release(en);
    if (SUCCEEDED(co)) CoUninitialize();
    return out;
}

// The target microphone (win_mic_target) in shared mode, event driven,
// converted by WASAPI itself to 48kHz mono S16 (AUTOCONVERTPCM, Windows 7+),
// on a thread of its own that owns the COM objects. When the target moves
// (a headset plugged in mid-session became the default, or the picked one
// came back) the ring fails like an unplug and StartMicCapture reopens on
// it; staying on the laptop's built-in mic made the far end hear the headset
// user very quietly.
typedef struct {
    mic_ring ring; // first: the mic_ring* handed out is this struct
    HANDLE thread, stop_ev, ready_ev;
    HRESULT init_hr;
    char init_where[64];
} win_mic;

static DWORD WINAPI win_mic_thread(LPVOID arg) {
    win_mic *m = (win_mic *)arg;
    IMMDeviceEnumerator *en = NULL;
    IMMDevice *dev = NULL;
    IAudioClient *client = NULL;
    IAudioCaptureClient *cap = NULL;
    HANDLE buf_ev = CreateEventW(NULL, FALSE, FALSE, NULL);
    LPWSTR dev_id = NULL;
    ULONGLONG checked_ms = GetTickCount64();
    HRESULT hr;
    int started = 0;

    HRESULT co = CoInitializeEx(NULL, COINIT_MULTITHREADED);
#define FAIL(where) do { m->init_hr = hr; snprintf(m->init_where, sizeof(m->init_where), "%s", where); goto out; } while (0)
    hr = CoCreateInstance(&kMicCLSID_MMDeviceEnumerator, NULL, CLSCTX_ALL, &kMicIID_IMMDeviceEnumerator, (void **)&en);
    if (FAILED(hr)) FAIL("MMDeviceEnumerator");
    hr = win_mic_target(en, &dev);
    if (FAILED(hr)) FAIL("no default microphone");
    if (FAILED(IMMDevice_GetId(dev, &dev_id))) dev_id = NULL;
    hr = IMMDevice_Activate(dev, &kMicIID_IAudioClient, CLSCTX_ALL, NULL, (void **)&client);
    if (FAILED(hr)) FAIL("IMMDevice::Activate");
    WAVEFORMATEX wfx = {
        .wFormatTag = WAVE_FORMAT_PCM, .nChannels = 1, .nSamplesPerSec = 48000,
        .wBitsPerSample = 16, .nBlockAlign = 2, .nAvgBytesPerSec = 96000, .cbSize = 0,
    };
    hr = IAudioClient_Initialize(client, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
        200000, 0, &wfx, NULL); // 20 ms
    if (FAILED(hr)) FAIL("IAudioClient::Initialize");
    hr = IAudioClient_SetEventHandle(client, buf_ev);
    if (FAILED(hr)) FAIL("IAudioClient::SetEventHandle");
    hr = IAudioClient_GetService(client, &kMicIID_IAudioCaptureClient, (void **)&cap);
    if (FAILED(hr)) FAIL("IAudioCaptureClient");
    hr = IAudioClient_Start(client);
    if (FAILED(hr)) FAIL("IAudioClient::Start");
#undef FAIL
    started = 1;
    m->init_hr = S_OK;
    SetEvent(m->ready_ev);

    HANDLE waits[2] = {m->stop_ev, buf_ev};
    for (;;) {
        DWORD w = WaitForMultipleObjects(2, waits, FALSE, 200);
        if (w == WAIT_OBJECT_0) break;
        UINT32 packet = 0;
        while (SUCCEEDED(hr = IAudioCaptureClient_GetNextPacketSize(cap, &packet)) && packet > 0) {
            BYTE *data = NULL;
            UINT32 frames = 0;
            DWORD flags = 0;
            hr = IAudioCaptureClient_GetBuffer(cap, &data, &frames, &flags, NULL, NULL);
            if (FAILED(hr)) break;
            mic_ring_push(&m->ring, (flags & AUDCLNT_BUFFERFLAGS_SILENT) ? NULL : (const int16_t *)data, (int)frames);
            IAudioCaptureClient_ReleaseBuffer(cap, frames);
        }
        if (FAILED(hr)) { // e.g. AUDCLNT_E_DEVICE_INVALIDATED: unplugged
            mic_ring_fail(&m->ring);
            break;
        }
        ULONGLONG now = GetTickCount64();
        if (dev_id && now - checked_ms >= 1000) {
            checked_ms = now;
            IMMDevice *def = NULL;
            LPWSTR def_id = NULL;
            int moved = 0;
            if (SUCCEEDED(win_mic_target(en, &def))) {
                if (SUCCEEDED(IMMDevice_GetId(def, &def_id))) {
                    moved = wcscmp(def_id, dev_id) != 0;
                    CoTaskMemFree(def_id);
                }
                IMMDevice_Release(def);
            }
            if (moved) {
                mic_ring_fail(&m->ring);
                break;
            }
        }
    }

out:
    if (!started) SetEvent(m->ready_ev);
    if (client && started) IAudioClient_Stop(client);
    if (cap) IAudioCaptureClient_Release(cap);
    if (client) IAudioClient_Release(client);
    if (dev_id) CoTaskMemFree(dev_id);
    if (dev) IMMDevice_Release(dev);
    if (en) IMMDeviceEnumerator_Release(en);
    CloseHandle(buf_ev);
    if (SUCCEEDED(co)) CoUninitialize();
    return 0;
}

static void win_mic_free(win_mic *m) {
    if (m->thread) { SetEvent(m->stop_ev); WaitForSingleObject(m->thread, INFINITE); CloseHandle(m->thread); }
    if (m->stop_ev) CloseHandle(m->stop_ev);
    if (m->ready_ev) CloseHandle(m->ready_ev);
    mic_ring_destroy(&m->ring);
    free(m);
}

mic_ring *plat_mic_open(char *err, int errlen) {
    win_mic *m = (win_mic *)calloc(1, sizeof(*m));
    if (!m || mic_ring_init(&m->ring, 48000) != 0) { snprintf(err, errlen, "out of memory"); free(m); return NULL; }
    m->stop_ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    m->ready_ev = CreateEventW(NULL, TRUE, FALSE, NULL);
    m->thread = CreateThread(NULL, 0, win_mic_thread, m, 0, NULL);
    if (!m->thread) { snprintf(err, errlen, "CreateThread failed"); win_mic_free(m); return NULL; }
    WaitForSingleObject(m->ready_ev, INFINITE);
    if (FAILED(m->init_hr)) {
        snprintf(err, errlen, "WASAPI: %s (0x%08lx)", m->init_where, (unsigned long)m->init_hr);
        win_mic_free(m);
        return NULL;
    }
    return &m->ring;
}

void plat_mic_close(mic_ring *r) { win_mic_free((win_mic *)r); }
*/
import "C"

import (
	"strings"
	"unsafe"

	"golang.org/x/sys/windows/registry"
)

// MicSupported reports whether StartMicCapture can work in this build.
func MicSupported() bool { return true }

// MicDevices lists the active capture endpoints for the Devices picker.
func MicDevices() []MicDeviceInfo {
	raw := C.win_mic_list()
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

func openMic() (micSource, error) {
	want := C.CString(micDevice())
	C.win_mic_set_want(want)
	C.free(unsafe.Pointer(want))
	src, err := openRingMic()
	if err != nil && micConsentDenied() {
		return nil, ErrMicAccessDenied
	}
	return src, err
}

// micConsentDenied: Settings → Privacy & security → Microphone has
// microphone access (system-wide, this user, or desktop apps) off. WASAPI
// then only says E_ACCESSDENIED.
func micConsentDenied() bool {
	const store = `Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone`
	denied := func(root registry.Key, path string) bool {
		k, err := registry.OpenKey(root, path, registry.QUERY_VALUE)
		if err != nil {
			return false
		}
		defer k.Close()
		v, _, err := k.GetStringValue("Value")
		return err == nil && strings.EqualFold(v, "Deny")
	}
	return denied(registry.LOCAL_MACHINE, store) || denied(registry.CURRENT_USER, store) ||
		denied(registry.CURRENT_USER, store+`\NonPackaged`)
}
