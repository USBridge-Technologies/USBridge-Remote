//go:build darwin && cgo

#import <AVFoundation/AVFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#import <VideoToolbox/VideoToolbox.h>
#include <TargetConditionals.h>
#include <pthread.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/time.h>

#include "uplink_camera_darwin.h"

extern void usbridgeCamPermissionResult(int granted);

int avcam_permission_status(void) {
    AVAuthorizationStatus st = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
    if (st == AVAuthorizationStatusAuthorized) return 1;
    if (st == AVAuthorizationStatusDenied || st == AVAuthorizationStatusRestricted) return 2;
    return 0;
}

void avcam_request_permission(void) {
    [AVCaptureDevice requestAccessForMediaType:AVMediaTypeVideo completionHandler:^(BOOL granted) {
        usbridgeCamPermissionResult(granted ? 1 : 0);
    }];
}

char *avcam_list(void) {
    @autoreleasepool {
        NSMutableArray<AVCaptureDeviceType> *types = [NSMutableArray arrayWithObject:AVCaptureDeviceTypeBuiltInWideAngleCamera];
#if !TARGET_OS_IPHONE
        if (@available(macOS 14.0, *)) {
            [types addObject:AVCaptureDeviceTypeExternal];
        } else {
            [types addObject:AVCaptureDeviceTypeExternalUnknown];
        }
#endif
        AVCaptureDeviceDiscoverySession *sess = [AVCaptureDeviceDiscoverySession
            discoverySessionWithDeviceTypes:types
                                  mediaType:AVMediaTypeVideo
                                   position:AVCaptureDevicePositionUnspecified];
        NSMutableString *out = [NSMutableString string];
        for (AVCaptureDevice *dev in sess.devices) {
            NSString *uid = dev.uniqueID ?: @"";
            NSString *name = dev.localizedName ?: uid;
            if (uid.length == 0) continue;
            uid = [uid stringByReplacingOccurrencesOfString:@"\t" withString:@" "];
            uid = [uid stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
            name = [name stringByReplacingOccurrencesOfString:@"\t" withString:@" "];
            name = [name stringByReplacingOccurrencesOfString:@"\n" withString:@" "];
            [out appendFormat:@"%@\t%@\n", uid, name];
        }
        return strdup(out.UTF8String ?: "");
    }
}

struct avcam_frame {
    uint8_t *data;
    int len;
    int key;
    struct avcam_frame *next;
};

struct avcam;

@interface USBridgeCamDelegate : NSObject <AVCaptureVideoDataOutputSampleBufferDelegate>
@property (nonatomic, assign) struct avcam *cam;
@end

struct avcam {
    AVCaptureSession *session;
    USBridgeCamDelegate *delegate;
    dispatch_queue_t queue;
    VTCompressionSessionRef vt;
    int width;
    int height;
    int bitrate;
    int force_next_key;
    int closed;
    int hw_accel;
    int64_t pts_idx;

    pthread_mutex_t mu;
    pthread_cond_t cv;
    struct avcam_frame *head;
    struct avcam_frame *tail;
    int qlen;

    uint8_t *out;
    int outcap;
};

static void seterr(char *err, int errlen, const char *fmt, ...) {
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(err, errlen, fmt, ap);
    va_end(ap);
}

static void append_startcode_and_nalu(NSMutableData *dst, const uint8_t *nalu, size_t len) {
    static const uint8_t sc[4] = {0, 0, 0, 1};
    [dst appendBytes:sc length:4];
    [dst appendBytes:nalu length:len];
}

static void vt_output_cb(void *outputCallbackRefCon,
                         void *sourceFrameRefCon,
                         OSStatus status,
                         VTEncodeInfoFlags infoFlags,
                         CMSampleBufferRef sampleBuffer) {
    (void)sourceFrameRefCon;
    (void)infoFlags;
    if (status != noErr || !sampleBuffer) return;

    struct avcam *c = (struct avcam *)outputCallbackRefCon;
    if (!c) return;

    BOOL isKey = NO;
    CFArrayRef attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, false);
    if (attachments && CFArrayGetCount(attachments) > 0) {
        CFDictionaryRef dict = (CFDictionaryRef)CFArrayGetValueAtIndex(attachments, 0);
        CFBooleanRef notSync = (CFBooleanRef)CFDictionaryGetValue(dict, kCMSampleAttachmentKey_NotSync);
        isKey = (notSync == NULL || !CFBooleanGetValue(notSync));
    }

    @autoreleasepool {
        NSMutableData *au = [NSMutableData data];
        if (isKey) {
            CMFormatDescriptionRef fmt = CMSampleBufferGetFormatDescription(sampleBuffer);
            if (fmt) {
                size_t paramCount = 0;
                int nalHeaderLen = 4;
                if (CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fmt, 0, NULL, NULL, &paramCount, &nalHeaderLen) == noErr) {
                    for (size_t i = 0; i < paramCount; i++) {
                        const uint8_t *ps = NULL;
                        size_t psLen = 0;
                        if (CMVideoFormatDescriptionGetH264ParameterSetAtIndex(fmt, i, &ps, &psLen, NULL, NULL) == noErr && ps && psLen > 0) {
                            append_startcode_and_nalu(au, ps, psLen);
                        }
                    }
                }
            }
        }

        CMBlockBufferRef block = CMSampleBufferGetDataBuffer(sampleBuffer);
        if (!block) return;
        size_t totalLen = 0;
        char *dataPtr = NULL;
        if (CMBlockBufferGetDataPointer(block, 0, NULL, &totalLen, &dataPtr) != kCMBlockBufferNoErr || !dataPtr) {
            return;
        }
        size_t offset = 0;
        while (offset + 4 <= totalLen) {
            uint32_t nalLen = 0;
            memcpy(&nalLen, dataPtr + offset, 4);
            nalLen = CFSwapInt32BigToHost(nalLen);
            offset += 4;
            if (offset + nalLen > totalLen) break;
            append_startcode_and_nalu(au, (const uint8_t *)(dataPtr + offset), nalLen);
            offset += nalLen;
        }
        if (au.length == 0) return;

        struct avcam_frame *f = (struct avcam_frame *)malloc(sizeof(*f));
        if (!f) return;
        f->data = (uint8_t *)malloc(au.length);
        if (!f->data) {
            free(f);
            return;
        }
        memcpy(f->data, au.bytes, au.length);
        f->len = (int)au.length;
        f->key = isKey ? 1 : 0;
        f->next = NULL;

        pthread_mutex_lock(&c->mu);
        if (!c->closed) {
            // Keep latency low: drop older queued frames if consumer is behind.
            while (c->qlen >= 4 && c->head) {
                struct avcam_frame *old = c->head;
                c->head = old->next;
                if (!c->head) c->tail = NULL;
                c->qlen--;
                free(old->data);
                free(old);
            }
            if (c->tail) c->tail->next = f;
            else c->head = f;
            c->tail = f;
            c->qlen++;
            pthread_cond_signal(&c->cv);
        } else {
            free(f->data);
            free(f);
        }
        pthread_mutex_unlock(&c->mu);
    }
}

@implementation USBridgeCamDelegate
- (void)captureOutput:(AVCaptureOutput *)output
didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer
       fromConnection:(AVCaptureConnection *)connection {
    (void)output;
    (void)connection;
    struct avcam *c = self.cam;
    if (!c || c->closed) return;

    CVImageBufferRef img = CMSampleBufferGetImageBuffer(sampleBuffer);
    if (!img) return;

    int w = (int)CVPixelBufferGetWidth(img);
    int h = (int)CVPixelBufferGetHeight(img);
    if (w <= 0 || h <= 0) return;

    if (!c->vt || c->width != w || c->height != h) {
        if (c->vt) {
            VTCompressionSessionInvalidate(c->vt);
            CFRelease(c->vt);
            c->vt = NULL;
        }
        c->width = w;
        c->height = h;
        CFDictionaryRef encoderSpec = NULL;
#if !TARGET_OS_IPHONE
        {
            const void *specKeys[] = {kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder};
            const void *specVals[] = {kCFBooleanTrue};
            encoderSpec = CFDictionaryCreate(NULL, specKeys, specVals, 1,
                                             &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
        }
#endif
        OSStatus st = VTCompressionSessionCreate(
            NULL, w, h, kCMVideoCodecType_H264,
            encoderSpec, NULL, NULL,
            vt_output_cb, c, &c->vt);
        if (encoderSpec) CFRelease(encoderSpec);
        if (st != noErr || !c->vt) {
            c->vt = NULL;
            return;
        }
        VTSessionSetProperty(c->vt, kVTCompressionPropertyKey_RealTime, kCFBooleanTrue);
        VTSessionSetProperty(c->vt, kVTCompressionPropertyKey_AllowFrameReordering, kCFBooleanFalse);
        VTSessionSetProperty(c->vt, kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_H264_High_AutoLevel);
        int maxDelay = 0;
        CFNumberRef maxDelayNum = CFNumberCreate(NULL, kCFNumberIntType, &maxDelay);
        VTSessionSetProperty(c->vt, kVTCompressionPropertyKey_MaxFrameDelayCount, maxDelayNum);
        CFRelease(maxDelayNum);
        int br = c->bitrate;
        CFNumberRef brNum = CFNumberCreate(NULL, kCFNumberIntType, &br);
        VTSessionSetProperty(c->vt, kVTCompressionPropertyKey_AverageBitRate, brNum);
        CFRelease(brNum);
        // Dedicated UDP + RS FEC transport supports full webcam bitrate bursts.
        double bytesPerSec = (double)br / 8.0 * 2.0;
        double oneSec = 1.0;
        CFNumberRef limitBytes = CFNumberCreate(NULL, kCFNumberDoubleType, &bytesPerSec);
        CFNumberRef limitDur = CFNumberCreate(NULL, kCFNumberDoubleType, &oneSec);
        const void *limitVals[] = {limitBytes, limitDur};
        CFArrayRef limits = CFArrayCreate(NULL, limitVals, 2, &kCFTypeArrayCallBacks);
        VTSessionSetProperty(c->vt, kVTCompressionPropertyKey_DataRateLimits, limits);
        CFRelease(limits);
        CFRelease(limitDur);
        CFRelease(limitBytes);
        int fps = 30;
        CFNumberRef fpsNum = CFNumberCreate(NULL, kCFNumberIntType, &fps);
        VTSessionSetProperty(c->vt, kVTCompressionPropertyKey_ExpectedFrameRate, fpsNum);
        CFRelease(fpsNum);
        int gop = 60;
        CFNumberRef gopNum = CFNumberCreate(NULL, kCFNumberIntType, &gop);
        VTSessionSetProperty(c->vt, kVTCompressionPropertyKey_MaxKeyFrameInterval, gopNum);
        CFRelease(gopNum);
        VTCompressionSessionPrepareToEncodeFrames(c->vt);

        int hw = -1;
        CFTypeRef hwProp = NULL;
        if (VTSessionCopyProperty(c->vt, kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder,
                                  kCFAllocatorDefault, &hwProp) == noErr && hwProp) {
            if (CFGetTypeID(hwProp) == CFBooleanGetTypeID()) {
                hw = CFBooleanGetValue((CFBooleanRef)hwProp) ? 1 : 0;
            }
            CFRelease(hwProp);
        }
        pthread_mutex_lock(&c->mu);
        c->hw_accel = hw;
        pthread_mutex_unlock(&c->mu);
    }

    CFDictionaryRef frameProps = NULL;
    pthread_mutex_lock(&c->mu);
    int forceKey = c->force_next_key;
    c->force_next_key = 0;
    pthread_mutex_unlock(&c->mu);

    if (forceKey) {
        const void *keys[] = {kVTEncodeFrameOptionKey_ForceKeyFrame};
        const void *vals[] = {kCFBooleanTrue};
        frameProps = CFDictionaryCreate(NULL, keys, vals, 1, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
    }

    CMTime pts = CMTimeMake(c->pts_idx++, 30);
    CMTime dur = CMTimeMake(1, 30);
    VTCompressionSessionEncodeFrame(c->vt, img, pts, dur, frameProps, NULL, NULL);
    if (frameProps) CFRelease(frameProps);
}
@end

struct avcam *avcam_open(const char *id, int bitrate, char *err, int errlen) {
    @autoreleasepool {
        AVCaptureDevice *dev = nil;
        if (id && *id) {
            dev = [AVCaptureDevice deviceWithUniqueID:[NSString stringWithUTF8String:id]];
        }
        if (!dev) {
            dev = [AVCaptureDevice defaultDeviceWithMediaType:AVMediaTypeVideo];
        }
        if (!dev) {
            seterr(err, errlen, "camera not found");
            return NULL;
        }

        NSError *nsErr = nil;
        AVCaptureDeviceInput *input = [AVCaptureDeviceInput deviceInputWithDevice:dev error:&nsErr];
        if (!input) {
            seterr(err, errlen, "camera input failed: %s", nsErr.localizedDescription.UTF8String ?: "unknown");
            return NULL;
        }

        struct avcam *c = (struct avcam *)calloc(1, sizeof(*c));
        if (!c) {
            seterr(err, errlen, "out of memory");
            return NULL;
        }
        c->bitrate = bitrate;
        c->width = 1920;
        c->height = 1080;
        c->hw_accel = -1;
        pthread_mutex_init(&c->mu, NULL);
        pthread_cond_init(&c->cv, NULL);

        AVCaptureSession *session = [[AVCaptureSession alloc] init];
        if (![session canAddInput:input]) {
            seterr(err, errlen, "cannot add camera input to session");
            pthread_cond_destroy(&c->cv);
            pthread_mutex_destroy(&c->mu);
            free(c);
            return NULL;
        }
        [session addInput:input];

        if ([session canSetSessionPreset:AVCaptureSessionPreset1920x1080] &&
            [dev supportsAVCaptureSessionPreset:AVCaptureSessionPreset1920x1080]) {
            session.sessionPreset = AVCaptureSessionPreset1920x1080;
            c->width = 1920;
            c->height = 1080;
        } else if ([session canSetSessionPreset:AVCaptureSessionPreset1280x720] &&
                   [dev supportsAVCaptureSessionPreset:AVCaptureSessionPreset1280x720]) {
            session.sessionPreset = AVCaptureSessionPreset1280x720;
            c->width = 1280;
            c->height = 720;
        } else if ([session canSetSessionPreset:AVCaptureSessionPreset640x480] &&
                   [dev supportsAVCaptureSessionPreset:AVCaptureSessionPreset640x480]) {
            session.sessionPreset = AVCaptureSessionPreset640x480;
            c->width = 640;
            c->height = 480;
        } else {
            CMVideoDimensions dims = CMVideoFormatDescriptionGetDimensions(dev.activeFormat.formatDescription);
            if (dims.width > 0 && dims.height > 0) {
                c->width = dims.width;
                c->height = dims.height;
            }
        }

        AVCaptureVideoDataOutput *output = [[AVCaptureVideoDataOutput alloc] init];
        output.alwaysDiscardsLateVideoFrames = YES;
        output.videoSettings = @{
            (NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
        };

        USBridgeCamDelegate *del = [[USBridgeCamDelegate alloc] init];
        del.cam = c;
        dispatch_queue_t q = dispatch_queue_create("io.usbridge.cam_uplink", DISPATCH_QUEUE_SERIAL);
        [output setSampleBufferDelegate:del queue:q];

        if (![session canAddOutput:output]) {
            seterr(err, errlen, "cannot add video output to session");
            pthread_cond_destroy(&c->cv);
            pthread_mutex_destroy(&c->mu);
            free(c);
            return NULL;
        }
        [session addOutput:output];

        c->session = session;
        c->delegate = del;
        c->queue = q;
        [session startRunning];
        return c;
    }
}

void avcam_size(struct avcam *c, int *w, int *h) {
    *w = c->width;
    *h = c->height;
}

int avcam_hw_accel(struct avcam *c) {
    if (!c) return -1;
    pthread_mutex_lock(&c->mu);
    int hw = c->hw_accel;
    pthread_mutex_unlock(&c->mu);
    return hw;
}

int avcam_read_encode(struct avcam *c, int force_key, uint8_t **out, int *key) {
    pthread_mutex_lock(&c->mu);
    if (force_key) {
        c->force_next_key = 1;
    }
    if (!c->head && !c->closed) {
        struct timeval tv;
        gettimeofday(&tv, NULL);
        struct timespec ts;
        ts.tv_sec = tv.tv_sec;
        ts.tv_nsec = (tv.tv_usec + 200000L) * 1000L;
        if (ts.tv_nsec >= 1000000000L) {
            ts.tv_sec += 1;
            ts.tv_nsec -= 1000000000L;
        }
        pthread_cond_timedwait(&c->cv, &c->mu, &ts);
    }
    if (c->closed) {
        pthread_mutex_unlock(&c->mu);
        return -1;
    }
    struct avcam_frame *f = c->head;
    if (!f) {
        pthread_mutex_unlock(&c->mu);
        return 0;
    }
    c->head = f->next;
    if (!c->head) c->tail = NULL;
    c->qlen--;
    pthread_mutex_unlock(&c->mu);

    if (f->len > c->outcap) {
        uint8_t *nb = (uint8_t *)realloc(c->out, (size_t)f->len);
        if (!nb) {
            free(f->data);
            free(f);
            return 0;
        }
        c->out = nb;
        c->outcap = f->len;
    }
    memcpy(c->out, f->data, (size_t)f->len);
    *out = c->out;
    *key = f->key;
    int len = f->len;
    free(f->data);
    free(f);
    return len;
}

void avcam_close(struct avcam *c) {
    if (!c) return;
    pthread_mutex_lock(&c->mu);
    c->closed = 1;
    pthread_cond_broadcast(&c->cv);
    pthread_mutex_unlock(&c->mu);

    if (c->session) {
        [c->session stopRunning];
        // A picture may still be on its way through the delegate, which uses c.
        dispatch_sync(c->queue, ^{});
    }
    if (c->vt) {
        VTCompressionSessionCompleteFrames(c->vt, kCMTimeInvalid);
        VTCompressionSessionInvalidate(c->vt);
        CFRelease(c->vt);
        c->vt = NULL;
    }
    c->delegate = nil;
    c->session = nil;
    c->queue = nil;

    while (c->head) {
        struct avcam_frame *f = c->head;
        c->head = f->next;
        free(f->data);
        free(f);
    }
    pthread_cond_destroy(&c->cv);
    pthread_mutex_destroy(&c->mu);
    free(c->out);
    free(c);
}
