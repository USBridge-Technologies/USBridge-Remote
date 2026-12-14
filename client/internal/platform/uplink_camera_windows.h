#ifndef USBRIDGE_UPLINK_CAMERA_WINDOWS_H
#define USBRIDGE_UPLINK_CAMERA_WINDOWS_H

#include <stdint.h>

struct wincam;

// Enumerates Media Foundation video capture devices as "id\tname\n" lines.
// Caller frees the returned string.
char *wincam_list(void);

// Opens the camera by symbolic link id (empty = first available) and an H.264
// MFT encoder at bitrate bits/s; returns NULL with err populated on failure.
struct wincam *wincam_open(const char *id, int bitrate, char *err, int errlen);

void wincam_size(struct wincam *c, int *w, int *h);

// Reads one frame from the camera and encodes it to an H.264 Annex-B access
// unit. Returns byte length (>0, *out valid until next call, *key set on IDR),
// 0 on transient no-frame, or -1 on fatal error / camera disconnect.
int wincam_read_encode(struct wincam *c, int force_key, uint8_t **out, int *key);

void wincam_close(struct wincam *c);

#endif
