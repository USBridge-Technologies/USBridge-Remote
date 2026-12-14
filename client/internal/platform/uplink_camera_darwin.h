#ifndef USBRIDGE_UPLINK_CAMERA_DARWIN_H
#define USBRIDGE_UPLINK_CAMERA_DARWIN_H

#include <stdint.h>

struct avcam;

// Returns 0 = undetermined, 1 = granted, 2 = denied.
int avcam_permission_status(void);
void avcam_request_permission(void);

// Enumerates cameras as "id\tname\n" lines. Caller frees returned string.
char *avcam_list(void);

struct avcam *avcam_open(const char *id, int bitrate, char *err, int errlen);
void avcam_size(struct avcam *c, int *w, int *h);
// Returns 1 if VideoToolbox is using hardware acceleration, 0 if software, -1 if not yet initialized.
int avcam_hw_accel(struct avcam *c);

// Waits up to 200ms for an encoded H.264 Annex-B access unit.
// Returns >0 on frame (*out valid until next call, *key set on keyframe),
// 0 on timeout, -1 on error/stopped.
int avcam_read_encode(struct avcam *c, int force_key, uint8_t **out, int *key);
void avcam_close(struct avcam *c);

#endif
