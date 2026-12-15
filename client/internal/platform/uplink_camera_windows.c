//go:build windows && cgo

#define COBJMACROS
#define CINTERFACE
#define WIN32_LEAN_AND_MEAN

#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mferror.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "uplink_camera_windows.h"

static inline HRESULT mf_set_u64_pair(IMFMediaType *mt, const GUID *key, UINT32 hi, UINT32 lo) {
    return IMFMediaType_SetUINT64(mt, key, ((UINT64)hi << 32) | (UINT64)lo);
}

static inline HRESULT mf_get_u64_pair(IMFMediaType *mt, const GUID *key, UINT32 *hi, UINT32 *lo) {
    UINT64 v = 0;
    HRESULT hr = IMFMediaType_GetUINT64(mt, key, &v);
    if (SUCCEEDED(hr)) {
        *hi = (UINT32)(v >> 32);
        *lo = (UINT32)(v & 0xffffffffu);
    }
    return hr;
}

// Local GUIDs so we don't depend on which CodecAPI/MFT GUIDs libuuid exports.
static const GUID kCLSID_CMSH264EncoderMFT = {0x6CA50344, 0x051A, 0x4DED, {0x97, 0x79, 0xA4, 0x33, 0x05, 0x16, 0x5E, 0x35}};
static const GUID kIID_ICodecAPI = {0x901DB4C7, 0x31CE, 0x41A2, {0x85, 0xDC, 0x8F, 0xA0, 0xBF, 0x41, 0xB8, 0xDA}};
static const GUID kCODECAPI_AVEncCommonRateControlMode = {0x1C0608E9, 0x370C, 0x4710, {0x8A, 0x58, 0xCB, 0x61, 0x81, 0xC4, 0x24, 0x23}};
static const GUID kCODECAPI_AVEncCommonMeanBitRate = {0xF7222374, 0x2144, 0x4815, {0xB5, 0x50, 0xA3, 0x7F, 0x8E, 0x12, 0xEE, 0x52}};
static const GUID kCODECAPI_AVEncVideoForceKeyFrame = {0x398C1B98, 0x4853, 0x475A, {0x9E, 0x79, 0xF5, 0xC2, 0xBD, 0xE6, 0xD3, 0x17}};
static const GUID kCODECAPI_AVEncMPVDefaultBPictureCount = {0x8D390AAB, 0xDC5C, 0x4200, {0xB5, 0x7F, 0x81, 0x4D, 0x04, 0xBA, 0xBE, 0x0A}};
static const GUID kCODECAPI_AVLowLatencyMode = {0x9C27891A, 0xED7A, 0x40E1, {0x88, 0xE8, 0xB2, 0x27, 0x27, 0xA0, 0x24, 0xEE}};

#ifndef eAVEncCommonRateControlMode_CBR
#define eAVEncCommonRateControlMode_CBR 0
#endif
#ifndef eAVEncH264VProfile_Main
#define eAVEncH264VProfile_Main 77
#endif

// Minimal ICodecAPI C vtable (inherits IUnknown).
typedef struct ICodecAPI_Local ICodecAPI_Local;
typedef struct ICodecAPI_LocalVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(ICodecAPI_Local *This, REFIID riid, void **ppvObject);
    ULONG   (STDMETHODCALLTYPE *AddRef)(ICodecAPI_Local *This);
    ULONG   (STDMETHODCALLTYPE *Release)(ICodecAPI_Local *This);
    HRESULT (STDMETHODCALLTYPE *IsSupported)(ICodecAPI_Local *This, const GUID *Api);
    HRESULT (STDMETHODCALLTYPE *IsModifiable)(ICodecAPI_Local *This, const GUID *Api);
    HRESULT (STDMETHODCALLTYPE *GetParameterRange)(ICodecAPI_Local *This, const GUID *Api, VARIANT *ValueMin, VARIANT *ValueMax, VARIANT *SteppingDelta);
    HRESULT (STDMETHODCALLTYPE *GetParameterValues)(ICodecAPI_Local *This, const GUID *Api, VARIANT **Values, ULONG *ValuesCount);
    HRESULT (STDMETHODCALLTYPE *GetDefaultValue)(ICodecAPI_Local *This, const GUID *Api, VARIANT *Value);
    HRESULT (STDMETHODCALLTYPE *GetValue)(ICodecAPI_Local *This, const GUID *Api, VARIANT *Value);
    HRESULT (STDMETHODCALLTYPE *SetValue)(ICodecAPI_Local *This, const GUID *Api, VARIANT *Value);
} ICodecAPI_LocalVtbl;

struct ICodecAPI_Local {
    ICodecAPI_LocalVtbl *lpVtbl;
};

struct wincam {
    IMFSourceReader *reader;
    IMFTransform *enc;
    ICodecAPI_Local *codec_api;
    int width;
    int height;
    int64_t pts_hns;
    int com_inited;
    int mf_started;
    uint8_t *out;
    int outcap;
};

static void seterr(char *err, int errlen, const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(err, errlen, fmt, ap);
    va_end(ap);
}

static char *wchar_to_utf8(const WCHAR *ws) {
    if (!ws) return NULL;
    int len = WideCharToMultiByte(CP_UTF8, 0, ws, -1, NULL, 0, NULL, NULL);
    if (len <= 0) return NULL;
    char *s = (char *)malloc((size_t)len);
    if (!s) return NULL;
    WideCharToMultiByte(CP_UTF8, 0, ws, -1, s, len, NULL, NULL);
    return s;
}

static WCHAR *utf8_to_wchar(const char *s) {
    if (!s) return NULL;
    int len = MultiByteToWideChar(CP_UTF8, 0, s, -1, NULL, 0);
    if (len <= 0) return NULL;
    WCHAR *ws = (WCHAR *)malloc((size_t)len * sizeof(WCHAR));
    if (!ws) return NULL;
    MultiByteToWideChar(CP_UTF8, 0, s, -1, ws, len);
    return ws;
}

char *wincam_list(void) {
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    int com_inited = SUCCEEDED(hr);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) {
        return NULL;
    }
    int mf_started = SUCCEEDED(MFStartup(MF_VERSION, MFSTARTUP_LITE));
    if (!mf_started) {
        if (com_inited) CoUninitialize();
        return NULL;
    }

    IMFAttributes *attr = NULL;
    IMFActivate **devs = NULL;
    UINT32 count = 0;
    char *result = NULL;
    size_t res_len = 0, res_cap = 0;

    hr = MFCreateAttributes(&attr, 1);
    if (SUCCEEDED(hr)) {
        hr = IMFAttributes_SetGUID(attr, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID);
    }
    if (SUCCEEDED(hr)) {
        hr = MFEnumDeviceSources(attr, &devs, &count);
    }
    if (SUCCEEDED(hr) && devs != NULL) {
        for (UINT32 i = 0; i < count; i++) {
            WCHAR *wlink = NULL, *wname = NULL;
            UINT32 link_len = 0, name_len = 0;
            IMFActivate_GetAllocatedString(devs[i], &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, &wlink, &link_len);
            IMFActivate_GetAllocatedString(devs[i], &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &wname, &name_len);
            char *link = wchar_to_utf8(wlink);
            char *name = wchar_to_utf8(wname);
            if (link && *link) {
                const char *nm = (name && *name) ? name : link;
                size_t need = strlen(link) + 1 + strlen(nm) + 2;
                if (res_len + need > res_cap) {
                    size_t ncap = (res_cap == 0) ? 1024 : res_cap * 2;
                    while (ncap < res_len + need) ncap *= 2;
                    char *nr = (char *)realloc(result, ncap);
                    if (nr) {
                        result = nr;
                        res_cap = ncap;
                    }
                }
                if (result && res_len + need <= res_cap) {
                    int n = snprintf(result + res_len, res_cap - res_len, "%s\t%s\n", link, nm);
                    if (n > 0) res_len += (size_t)n;
                }
            }
            free(link);
            free(name);
            if (wlink) CoTaskMemFree(wlink);
            if (wname) CoTaskMemFree(wname);
            IMFActivate_Release(devs[i]);
        }
        CoTaskMemFree(devs);
    }
    if (attr) IMFAttributes_Release(attr);
    MFShutdown();
    if (com_inited) CoUninitialize();
    return result;
}

static void codec_set_u32(ICodecAPI_Local *api, const GUID *key, ULONG val) {
    if (!api) return;
    VARIANT v;
    VariantInit(&v);
    v.vt = VT_UI4;
    v.ulVal = val;
    api->lpVtbl->SetValue(api, key, &v);
}

static void codec_set_bool(ICodecAPI_Local *api, const GUID *key, BOOL val) {
    if (!api) return;
    VARIANT v;
    VariantInit(&v);
    v.vt = VT_BOOL;
    v.boolVal = val ? VARIANT_TRUE : VARIANT_FALSE;
    api->lpVtbl->SetValue(api, key, &v);
}

static int has_idr_nalu(const uint8_t *buf, int len) {
    for (int i = 0; i + 4 < len; i++) {
        if (buf[i] == 0 && buf[i + 1] == 0) {
            int start = -1;
            if (buf[i + 2] == 1) start = i + 3;
            else if (buf[i + 2] == 0 && i + 4 < len && buf[i + 3] == 1) start = i + 4;
            if (start >= 0 && start < len) {
                uint8_t nal = buf[start] & 0x1F;
                if (nal == 5) return 1;
            }
        }
    }
    return 0;
}

struct wincam *wincam_open(const char *id, int bitrate, char *err, int errlen) {
    struct wincam *c = (struct wincam *)calloc(1, sizeof(*c));
    if (!c) {
        seterr(err, errlen, "out of memory");
        return NULL;
    }

    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    if (SUCCEEDED(hr)) {
        c->com_inited = 1;
    } else if (hr != RPC_E_CHANGED_MODE) {
        seterr(err, errlen, "CoInitializeEx failed: 0x%08lx", hr);
        free(c);
        return NULL;
    }
    hr = MFStartup(MF_VERSION, MFSTARTUP_LITE);
    if (FAILED(hr)) {
        seterr(err, errlen, "MFStartup failed: 0x%08lx", hr);
        wincam_close(c);
        return NULL;
    }
    c->mf_started = 1;

    // 1. Open the requested video capture device (or first available).
    IMFAttributes *attr = NULL;
    IMFMediaSource *source = NULL;
    if (id && *id) {
        WCHAR *wlink = utf8_to_wchar(id);
        hr = MFCreateAttributes(&attr, 2);
        if (SUCCEEDED(hr)) {
            hr = IMFAttributes_SetGUID(attr, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID);
        }
        if (SUCCEEDED(hr) && wlink) {
            hr = IMFAttributes_SetString(attr, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, wlink);
        }
        if (SUCCEEDED(hr)) {
            hr = MFCreateDeviceSource(attr, &source);
        }
        free(wlink);
        if (attr) IMFAttributes_Release(attr);
    } else {
        IMFActivate **devs = NULL;
        UINT32 count = 0;
        hr = MFCreateAttributes(&attr, 1);
        if (SUCCEEDED(hr)) {
            hr = IMFAttributes_SetGUID(attr, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID);
        }
        if (SUCCEEDED(hr)) {
            hr = MFEnumDeviceSources(attr, &devs, &count);
        }
        if (SUCCEEDED(hr) && count > 0) {
            hr = IMFActivate_ActivateObject(devs[0], &IID_IMFMediaSource, (void **)&source);
        } else if (SUCCEEDED(hr)) {
            hr = E_FAIL;
        }
        if (devs) {
            for (UINT32 i = 0; i < count; i++) IMFActivate_Release(devs[i]);
            CoTaskMemFree(devs);
        }
        if (attr) IMFAttributes_Release(attr);
    }
    if (FAILED(hr) || !source) {
        seterr(err, errlen, "failed to open camera source (0x%08lx)", hr);
        wincam_close(c);
        return NULL;
    }

    IMFAttributes *reader_attr = NULL;
    hr = MFCreateAttributes(&reader_attr, 1);
    if (SUCCEEDED(hr)) {
        IMFAttributes_SetUINT32(reader_attr, &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, TRUE);
    }
    hr = MFCreateSourceReaderFromMediaSource(source, reader_attr, &c->reader);
    if (reader_attr) IMFAttributes_Release(reader_attr);
    IMFMediaSource_Release(source);
    if (FAILED(hr) || !c->reader) {
        seterr(err, errlen, "MFCreateSourceReaderFromMediaSource failed: 0x%08lx", hr);
        wincam_close(c);
        return NULL;
    }

    // Negotiate NV12 at 1920x1080 (fallback 1280x720, then native).
    IMFMediaType *rtype = NULL;
    hr = MFCreateMediaType(&rtype);
    if (SUCCEEDED(hr)) {
        IMFMediaType_SetGUID(rtype, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        IMFMediaType_SetGUID(rtype, &MF_MT_SUBTYPE, &MFVideoFormat_NV12);
        mf_set_u64_pair(rtype, &MF_MT_FRAME_SIZE, 1920, 1080);
        hr = IMFSourceReader_SetCurrentMediaType(c->reader, (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, NULL, rtype);
        if (FAILED(hr)) {
            mf_set_u64_pair(rtype, &MF_MT_FRAME_SIZE, 1280, 720);
            hr = IMFSourceReader_SetCurrentMediaType(c->reader, (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, NULL, rtype);
        }
        IMFMediaType_Release(rtype);
    }
    if (FAILED(hr)) {
        // Fallback: let the camera pick its native size, only ask for NV12.
        IMFMediaType *fallback = NULL;
        if (SUCCEEDED(MFCreateMediaType(&fallback))) {
            IMFMediaType_SetGUID(fallback, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
            IMFMediaType_SetGUID(fallback, &MF_MT_SUBTYPE, &MFVideoFormat_NV12);
            hr = IMFSourceReader_SetCurrentMediaType(c->reader, (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, NULL, fallback);
            IMFMediaType_Release(fallback);
        }
    }
    if (FAILED(hr)) {
        seterr(err, errlen, "failed to set NV12 on camera reader: 0x%08lx", hr);
        wincam_close(c);
        return NULL;
    }

    IMFMediaType *actual = NULL;
    hr = IMFSourceReader_GetCurrentMediaType(c->reader, (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, &actual);
    if (FAILED(hr) || !actual) {
        seterr(err, errlen, "GetCurrentMediaType failed: 0x%08lx", hr);
        wincam_close(c);
        return NULL;
    }
    UINT32 uw = 0, uh = 0;
    mf_get_u64_pair(actual, &MF_MT_FRAME_SIZE, &uw, &uh);
    IMFMediaType_Release(actual);
    if (uw == 0 || uh == 0) {
        uw = 1280;
        uh = 720;
    }
    c->width = (int)(uw & ~1u);
    c->height = (int)(uh & ~1u);

    // 2. Create Microsoft H.264 Encoder MFT.
    hr = CoCreateInstance(&kCLSID_CMSH264EncoderMFT, NULL, CLSCTX_INPROC_SERVER, &IID_IMFTransform, (void **)&c->enc);
    if (FAILED(hr) || !c->enc) {
        seterr(err, errlen, "H.264 MFT create failed: 0x%08lx", hr);
        wincam_close(c);
        return NULL;
    }

    IMFTransform_QueryInterface(c->enc, &kIID_ICodecAPI, (void **)&c->codec_api);
    codec_set_u32(c->codec_api, &kCODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_CBR);
    codec_set_u32(c->codec_api, &kCODECAPI_AVEncCommonMeanBitRate, (ULONG)bitrate);
    codec_set_u32(c->codec_api, &kCODECAPI_AVEncMPVDefaultBPictureCount, 0);
    codec_set_bool(c->codec_api, &kCODECAPI_AVLowLatencyMode, TRUE);

    IMFMediaType *out_type = NULL;
    hr = MFCreateMediaType(&out_type);
    if (SUCCEEDED(hr)) {
        IMFMediaType_SetGUID(out_type, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        IMFMediaType_SetGUID(out_type, &MF_MT_SUBTYPE, &MFVideoFormat_H264);
        IMFMediaType_SetUINT32(out_type, &MF_MT_AVG_BITRATE, (UINT32)bitrate);
        IMFMediaType_SetUINT32(out_type, &MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
        IMFMediaType_SetUINT32(out_type, &MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Main);
        mf_set_u64_pair(out_type, &MF_MT_FRAME_SIZE, (UINT32)c->width, (UINT32)c->height);
        mf_set_u64_pair(out_type, &MF_MT_FRAME_RATE, 30, 1);
        mf_set_u64_pair(out_type, &MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
        hr = IMFTransform_SetOutputType(c->enc, 0, out_type, 0);
        IMFMediaType_Release(out_type);
    }
    if (FAILED(hr)) {
        seterr(err, errlen, "H.264 MFT SetOutputType failed: 0x%08lx", hr);
        wincam_close(c);
        return NULL;
    }

    IMFMediaType *in_type = NULL;
    hr = MFCreateMediaType(&in_type);
    if (SUCCEEDED(hr)) {
        IMFMediaType_SetGUID(in_type, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        IMFMediaType_SetGUID(in_type, &MF_MT_SUBTYPE, &MFVideoFormat_NV12);
        IMFMediaType_SetUINT32(in_type, &MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive);
        mf_set_u64_pair(in_type, &MF_MT_FRAME_SIZE, (UINT32)c->width, (UINT32)c->height);
        mf_set_u64_pair(in_type, &MF_MT_FRAME_RATE, 30, 1);
        mf_set_u64_pair(in_type, &MF_MT_PIXEL_ASPECT_RATIO, 1, 1);
        hr = IMFTransform_SetInputType(c->enc, 0, in_type, 0);
        IMFMediaType_Release(in_type);
    }
    if (FAILED(hr)) {
        seterr(err, errlen, "H.264 MFT SetInputType failed: 0x%08lx", hr);
        wincam_close(c);
        return NULL;
    }

    IMFTransform_ProcessMessage(c->enc, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
    IMFTransform_ProcessMessage(c->enc, MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
    return c;
}

void wincam_size(struct wincam *c, int *w, int *h) {
    *w = c->width;
    *h = c->height;
}

int wincam_read_encode(struct wincam *c, int force_key, uint8_t **out, int *key) {
    DWORD stream_idx = 0, flags = 0;
    LONGLONG ts = 0;
    IMFSample *sample = NULL;
    HRESULT hr = IMFSourceReader_ReadSample(c->reader, (DWORD)MF_SOURCE_READER_FIRST_VIDEO_STREAM, 0, &stream_idx, &flags, &ts, &sample);
    if (FAILED(hr) || (flags & MF_SOURCE_READERF_ENDOFSTREAM)) {
        if (sample) IMFSample_Release(sample);
        return -1;
    }
    if (!sample) {
        return 0;
    }

    if (force_key) {
        codec_set_u32(c->codec_api, &kCODECAPI_AVEncVideoForceKeyFrame, 1);
    }

    IMFSample_SetSampleTime(sample, c->pts_hns);
    IMFSample_SetSampleDuration(sample, 333333);
    c->pts_hns += 333333;

    hr = IMFTransform_ProcessInput(c->enc, 0, sample, 0);
    IMFSample_Release(sample);
    if (FAILED(hr)) {
        return 0;
    }

    MFT_OUTPUT_STREAM_INFO osi;
    memset(&osi, 0, sizeof(osi));
    IMFTransform_GetOutputStreamInfo(c->enc, 0, &osi);

    IMFSample *out_sample = NULL;
    IMFMediaBuffer *out_buf = NULL;
    if (!(osi.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES)) {
        if (FAILED(MFCreateSample(&out_sample))) return 0;
        DWORD bsz = osi.cbSize > 0 ? osi.cbSize : (DWORD)(c->width * c->height * 2);
        if (FAILED(MFCreateMemoryBuffer(bsz, &out_buf))) {
            IMFSample_Release(out_sample);
            return 0;
        }
        IMFSample_AddBuffer(out_sample, out_buf);
    }

    MFT_OUTPUT_DATA_BUFFER odb;
    memset(&odb, 0, sizeof(odb));
    odb.pSample = out_sample;
    DWORD status = 0;
    hr = IMFTransform_ProcessOutput(c->enc, 0, 1, &odb, &status);
    if (odb.pEvents) IMFCollection_Release(odb.pEvents);
    if (hr == MF_E_TRANSFORM_NEED_MORE_INPUT || FAILED(hr) || !odb.pSample) {
        if (out_buf) IMFMediaBuffer_Release(out_buf);
        if (out_sample) IMFSample_Release(out_sample);
        return 0;
    }

    IMFMediaBuffer *mb = NULL;
    int total_len = 0;
    if (SUCCEEDED(IMFSample_ConvertToContiguousBuffer(odb.pSample, &mb)) && mb) {
        BYTE *ptr = NULL;
        DWORD cur_len = 0;
        if (SUCCEEDED(IMFMediaBuffer_Lock(mb, &ptr, NULL, &cur_len)) && ptr && cur_len > 0) {
            if ((int)cur_len > c->outcap) {
                uint8_t *nb = (uint8_t *)realloc(c->out, cur_len);
                if (nb) {
                    c->out = nb;
                    c->outcap = (int)cur_len;
                }
            }
            if (c->out && c->outcap >= (int)cur_len) {
                memcpy(c->out, ptr, cur_len);
                total_len = (int)cur_len;
            }
            IMFMediaBuffer_Unlock(mb);
        }
        IMFMediaBuffer_Release(mb);
    }

    UINT32 clean = 0;
    IMFSample_GetUINT32(odb.pSample, &MFSampleExtension_CleanPoint, &clean);
    *key = (clean != 0 || (total_len > 0 && has_idr_nalu(c->out, total_len))) ? 1 : 0;
    *out = c->out;

    if (out_buf) IMFMediaBuffer_Release(out_buf);
    if (out_sample) IMFSample_Release(out_sample);
    else if (odb.pSample) IMFSample_Release(odb.pSample);
    return total_len;
}

void wincam_close(struct wincam *c) {
    if (!c) return;
    if (c->enc) {
        IMFTransform_ProcessMessage(c->enc, MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
        IMFTransform_ProcessMessage(c->enc, MFT_MESSAGE_COMMAND_DRAIN, 0);
        IMFTransform_Release(c->enc);
    }
    if (c->codec_api) c->codec_api->lpVtbl->Release(c->codec_api);
    if (c->reader) IMFSourceReader_Release(c->reader);
    if (c->mf_started) MFShutdown();
    if (c->com_inited) CoUninitialize();
    free(c->out);
    free(c);
}
