// vk_video_impl_linux.c — Vulkan overlay video renderer for Linux (X11 / XWayland
// and native Wayland).
//
// Architecture:
//   • X11: child X11 Window created directly over the parent Fyne/GLFW window,
//     VkXlibSurfaceKHR on it.
//   • Wayland: a desync wl_subsurface of the Fyne window (vk_video_wl_linux.c),
//     VkWaylandSurfaceKHR on it. Menu holes are drawn transparent into the
//     swapchain image (premultiplied alpha) instead of an X11 shape.
//   • VkSwapchainKHR with IMMEDIATE (or MAILBOX/FIFO fallback) present mode.
//   • Render thread: staging buffer → VkImage (sampled texture) → blit to swapchain.
//   • Frame queue: capacity 1, drop-on-full (always-latest semantics).
//   • Fallback: on VK init failure Go side falls back to GLX renderer.
//
// Thread safety:
//   • vk_video_create / vk_video_destroy / vk_video_update_frame / vk_video_set_hidden
//     — called from CGO goroutines; all X11 calls confined to these (no X11 from render thread).
//   • vk_video_try_submit — called from decoder thread; protected by g_mu.
//   • Render thread: pure Vulkan only, no X11 calls.

#if defined(__linux__) && !defined(__ANDROID__)

#define VK_USE_PLATFORM_XLIB_KHR
#define VK_USE_PLATFORM_WAYLAND_KHR
struct wl_display; struct wl_surface;
extern int  phase_probe_init(struct wl_display *dpy, struct wl_surface *surface);
extern void phase_probe_note_submit(const unsigned char *y, int stride, int w, int h);
extern void phase_probe_before_commit(void);
extern void phase_probe_after_commit(void);
#include <vulkan/vulkan.h>
#include "pyrowave.h"
#include <vulkan/vulkan_xlib.h>
#include <vulkan/vulkan_wayland.h>
#include <wayland-client.h>
#include "vk_video_wl_linux.h"
#include <X11/Xlib.h>
#include <X11/extensions/shape.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <stdatomic.h>
#include <time.h>
#include <math.h>
#include <unistd.h>

#include "shader_arrays.h" // g_ycbcr_crop_vert_spv / g_ycbcr_frag_spv (zero-copy dma-buf path)

// Shape the picture is shown in: the target screen's width/height when the
// client's video source setting names it (vk_video_set_display_aspect), so an
// anamorphic capture mode (the MS2130 stretching a 16:10 monitor into
// 1024x768) still looks right; otherwise the frame's own. The Go side fits
// the absolute-mouse rect with the same aspect (service.VideoDisplayAspect).
static volatile float g_display_aspect = 0.0f;
void vk_video_set_display_aspect(float a) { g_display_aspect = a > 0.0f ? a : 0.0f; }
static float display_aspect(int fw, int fh) {
    float a = g_display_aspect;
    return a > 0.0f ? a : (float)fw / (float)(fh > 0 ? fh : 1);
}

extern void goVKLog(char *msg, int level);

// g_pipe_{r,w} is a self-pipe used purely to wake select() (or break the
// render thread out of it on teardown) -- see gl_video_impl_linux.c's
// identical helper for why write()/read()'s return value is routed through
// a variable instead of discarded directly (both are warn_unused_result).
static void pipe_wake(int fd, char c) {
    ssize_t n = write(fd, &c, 1);
    (void)n;
}
static void pipe_drain(int fd) {
    char buf[64];
    ssize_t n = read(fd, buf, sizeof(buf));
    (void)n;
}

// ─── X11 window state (CGO thread only) ──────────────────────────────────────

static Display *g_dpy        = NULL;
static Window   g_win        = 0;
// Native Wayland host (vk_video_wl_linux.c) instead of the X11 child window.
static int      g_is_wl      = 0;
// Wayland: holes go into the picture as alpha 0 (set when the swapchain got
// premultiplied composite alpha).
static int      g_wl_alpha   = 0;
static volatile float g_wl_scale = 1.0f; // buffer pixels per logical unit
static Window   g_parent_win = 0;

// Desired overlay rect — updated atomically; render thread uses for swapchain recreation.
static atomic_int g_dst_x, g_dst_y, g_dst_w, g_dst_h;
static atomic_int g_video_dx, g_video_dy, g_video_dw, g_video_dh;
static atomic_int g_video_sw, g_video_sh;

static void vk_store_video_dest(int dx, int dy, int dw, int dh, int sw, int sh) {
    atomic_store(&g_video_dx, dx);
    atomic_store(&g_video_dy, dy);
    atomic_store(&g_video_dw, dw);
    atomic_store(&g_video_dh, dh);
    atomic_store(&g_video_sw, sw);
    atomic_store(&g_video_sh, sh);
}

// Hide flag: set by vk_video_set_hidden(); applied in vk_video_update_frame() (CGO thread).
static volatile atomic_int g_hidden;
static int g_win_visible = 1; // tracks current XMapWindow / XUnmapWindow state

// Swapchain uses BGRA byte order — input RGBA pixels need R/B swap before upload.
static int g_tex_is_bgra = 0;

// ─── Vulkan state ─────────────────────────────────────────────────────────────

static VkInstance               g_inst         = VK_NULL_HANDLE;
static VkPhysicalDevice         g_pdev         = VK_NULL_HANDLE;
static VkDevice                 g_dev          = VK_NULL_HANDLE;
static VkQueue                  g_queue        = VK_NULL_HANDLE;
static uint32_t                 g_qfam         = 0;
static VkSurfaceKHR             g_surf         = VK_NULL_HANDLE;
static VkSwapchainKHR           g_swap         = VK_NULL_HANDLE;
static uint32_t                 g_swap_count   = 0;
static VkImage                 *g_swap_imgs    = NULL;
static VkImageView             *g_swap_views   = NULL;
static VkFormat                 g_swap_fmt     = VK_FORMAT_UNDEFINED;
static VkExtent2D               g_swap_ext     = {0, 0};
static int                      g_have_vk13    = 0; // set by vk_create_instance
static int                      g_has_colorspace_ext = 0; // VK_EXT_swapchain_colorspace enabled
static atomic_int               g_hdr_wanted;       // 1 when decoder negotiated a 10-bit HDR10 stream
static int                      g_swap_hdr     = 0; // 1 when current swapchain is HDR10_ST2084
static atomic_int               g_force_recreate;   // set when g_hdr_wanted flips mid-session

// ─── Create infos kept alive for PyroWave ─────────────────────────────────────
// pyrowave_create_device() reads the instance/device create infos (extensions and the
// feature chain) the Vulkan device was created from, and they must stay valid for the
// device's lifetime -- so they are file-static rather than locals of vk_create_*.
static VkApplicationInfo        g_app_keep;
static VkInstanceCreateInfo     g_ici_keep;
static const char              *g_inst_exts_keep[4];
static VkDeviceCreateInfo       g_dci_keep;
static VkDeviceQueueCreateInfo  g_qci_keep;
static const char              *g_dev_exts_keep[8];
static float                    g_qpri_keep = 1.0f;
static VkPhysicalDeviceVulkan11Features g_f11_keep;
static VkPhysicalDeviceVulkan12Features g_f12_keep;
static VkPhysicalDeviceVulkan13Features g_f13_keep;
static VkPhysicalDeviceFeatures2        g_f2_keep;
static int                      g_feats_keep_valid = 0;

// ─── PyroWave GPU decode (zero-copy) ──────────────────────────────────────────
// PyroWave runs on THIS renderer's VkDevice and records its decode dispatches straight into
// the frame's command buffer (pyrowave_device_set_command_buffer), writing a 3-plane
// G8_B8_R8 image that the fragment pass then samples through a YCbCr conversion. No CPU
// readback, no upload, no cross-queue or cross-device sync: one submit per frame.
static pyrowave_device          g_pwdev        = NULL;
static pyrowave_decoder         g_pwdec        = NULL;
static int                      g_pw_gpu_ok    = 0;  // device created and the 3-plane format is usable
static int                      g_pw_w = 0, g_pw_h = 0, g_pw_c444 = 0, g_pw_hdr = 0;
static VkImage                  g_pw_img       = VK_NULL_HANDLE;
static VkDeviceMemory           g_pw_mem       = VK_NULL_HANDLE;
static VkImageView              g_pw_view      = VK_NULL_HANDLE;
static pyrowave_gpu_buffers     g_pw_bufs;
static int                      g_pw_img_inited = 0;
static VkSamplerYcbcrConversion g_y3conv       = VK_NULL_HANDLE;
static VkSampler                g_y3sampler    = VK_NULL_HANDLE;
static VkDescriptorSetLayout    g_y3dsl        = VK_NULL_HANDLE;
static VkPipelineLayout         g_y3playout    = VK_NULL_HANDLE;
static VkDescriptorPool         g_y3dpool      = VK_NULL_HANDLE;
static VkDescriptorSet          g_y3dset       = VK_NULL_HANDLE;
static VkImageView              g_y3dset_bound_view = VK_NULL_HANDLE;
static VkPipeline               g_y3pipeline   = VK_NULL_HANDLE;
static int                      g_y3pipeline_ok = 0;
static int                      g_y3_limited    = 1; // range the 3-plane conversion was built for
static int                      g_y3_c444       = 0;
static int                      g_y3_hdr        = 0;
// Access-unit slot (network bytes only: a PyroWave frame is a few hundred KB): written by the
// decode thread, picked up by the render thread. Capacity 1, newest frame wins.
static uint8_t                 *g_pwau_buf[2];
static size_t                   g_pwau_cap[2];
static size_t                   g_pwau_len[2];
static int                      g_pwau_back = 0;       // decode thread fills this one
static volatile int             g_pwau_ready = 0;      // g_pwau_buf[1 - g_pwau_back] is a fresh frame
static volatile unsigned long long g_pw_frames = 0;
extern void goVTFrame(uint8_t *rgba, int width, int height, int stride);

// Staging buffer (host-visible, coherent).
static VkBuffer                 g_stage_buf    = VK_NULL_HANDLE;
static VkDeviceMemory           g_stage_mem    = VK_NULL_HANDLE;
static void                    *g_stage_ptr    = NULL;
static VkDeviceSize             g_stage_sz     = 0;

// Device-local sampled image (upload target, blit source).
static VkImage                  g_tex          = VK_NULL_HANDLE;
static VkDeviceMemory           g_tex_mem      = VK_NULL_HANDLE;
static int                      g_tex_w        = 0, g_tex_h = 0;

// Synchronisation
static VkCommandPool            g_cmdpool      = VK_NULL_HANDLE;
static VkCommandBuffer          g_cmdbuf       = VK_NULL_HANDLE;
static VkFence                  g_fence        = VK_NULL_HANDLE;
static VkSemaphore              g_img_sem      = VK_NULL_HANDLE;
static VkSemaphore              g_rnd_sem      = VK_NULL_HANDLE;

// ─── Render thread state ──────────────────────────────────────────────────────

static volatile atomic_int g_active;

// Frame slot — capacity 1, drop-on-full.
static uint8_t         *g_buf    = NULL;
static size_t           g_buf_sz = 0;
static int              g_fw = 0, g_fh = 0, g_fs = 0;
static volatile int     g_ready  = 0;

// Zero-copy dma-buf frame slot — parallel to g_buf/g_ready above, capacity 1,
// drop-on-full. Only one of {g_ready, g_dmabuf_ready} is meaningful at a
// time: a session either runs decode entirely in software/unsupported-hw
// (RGBA path, g_ready) or on VAAPI/QSV with a Vulkan-capable device
// (dma-buf path, g_dmabuf_ready) -- see moonlight_cgo_linux.go's
// deliver_frame for which one a given frame takes. fd/release_ctx/
// release_fn ownership transfers to this struct once queued (see
// vk_video_try_submit_dmabuf's doc comment).
typedef struct {
    int      fd;
    uint64_t modifier;
    int      surf_w, surf_h; // VAAPI/QSV surface's allocated (padded) extent
    int      vis_w, vis_h;   // negotiated/visible frame extent (for UV crop)
    uint32_t plane_count;
    uint32_t offset0, pitch0, offset1, pitch1;
    int      is_p010;        // 1 = 10-bit P010 (HDR10), 0 = 8-bit NV12
    void     *release_ctx;
    void    (*release_fn)(void*);
} DmabufFrame;
static DmabufFrame      g_dmabuf_pending;
static volatile int     g_dmabuf_ready = 0;

// NV12 / P010 upload frame slot (see vk_video_try_submit_nv12 / _p010) --
// triple-buffered so neither side copies under g_mu: the decoder fills
// g_nv12_back, then swaps it with g_nv12_pending under the lock; the render
// thread swaps g_nv12_pending with g_nv12_front under the lock and uploads
// from front. Each buffer is tightly packed Y (w*bps*h) followed by
// interleaved UV (cw*2*bps * ch) at nv12_uv_offset().
typedef struct { uint8_t *p; size_t cap; int w, h; int bt709; int is_p010; } Nv12Buf;
static Nv12Buf          g_nv12_bufs[3];
static int              g_nv12_back = 0, g_nv12_pending = 1, g_nv12_front = 2;
static volatile int     g_nv12_ready = 0;

// YCbCr matrix of the NV12 frames being submitted: 0 = BT.601 (the H.26x/AV1 decode
// paths), 1 = BT.709 (PyroWave). Set by the decoder thread before it submits; each
// queued frame carries its own copy so the render thread rebuilds the sampler
// conversion exactly when the stream's matrix changes.
static atomic_int       g_nv12_submit_bt709;

static pthread_mutex_t  g_mu     = PTHREAD_MUTEX_INITIALIZER;
static pthread_t        g_thread = 0;
static int              g_pipe_r = -1, g_pipe_w = -1;

// Stats
static volatile long long g_submitted = 0, g_rendered = 0;
static volatile long long g_fps_n = 0;
static volatile double    g_fps_t0 = 0.0;
static volatile long long g_stat_rendered = 0, g_stat_submitted = 0;
static volatile float     g_stat_fps = 0.0f;
static volatile int       g_stat_fps_ready = 0, g_stat_first = 0;
static volatile int       g_stat_fw = 0, g_stat_fh = 0;
static volatile float     g_stat_max_gap_ms = 0.0f;
static volatile double    g_last_blit_ts = 0.0;

// Diagnostics
static volatile long long g_render_hb    = 0;
static volatile int       g_render_stage = 0;

// ─── helpers ──────────────────────────────────────────────────────────────────

static double mono_sec(void) {
    struct timespec ts;
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return (double)ts.tv_sec + (double)ts.tv_nsec * 1e-9;
}

static uint32_t vk_find_mem(VkPhysicalDeviceMemoryProperties *mp,
                             uint32_t type_bits, VkMemoryPropertyFlags props) {
    for (uint32_t i = 0; i < mp->memoryTypeCount; i++)
        if ((type_bits & (1u << i)) &&
            (mp->memoryTypes[i].propertyFlags & props) == props)
            return i;
    return UINT32_MAX;
}

// ─── Vulkan init helpers ──────────────────────────────────────────────────────

static int vk_create_instance(void) {
    // Test knob: exercise the GL/EGL fallback on a machine with Vulkan.
    if (getenv("USBRIDGE_VK_DISABLE")) { goVKLog("Vulkan disabled by USBRIDGE_VK_DISABLE", 1); return 0; }
    uint32_t ext_n = 0;
    g_inst_exts_keep[ext_n++] = VK_KHR_SURFACE_EXTENSION_NAME;
    g_inst_exts_keep[ext_n++] = g_is_wl ? VK_KHR_WAYLAND_SURFACE_EXTENSION_NAME
                                        : VK_KHR_XLIB_SURFACE_EXTENSION_NAME;
    // Enable VK_EXT_swapchain_colorspace when available so HDR10_ST2084
    // surface formats are listed by vkGetPhysicalDeviceSurfaceFormatsKHR.
    g_has_colorspace_ext = 0;
    {
        uint32_t navail = 0;
        if (vkEnumerateInstanceExtensionProperties(NULL, &navail, NULL) == VK_SUCCESS && navail > 0) {
            VkExtensionProperties *avail = malloc(navail * sizeof(*avail));
            if (avail) {
                if (vkEnumerateInstanceExtensionProperties(NULL, &navail, avail) == VK_SUCCESS) {
                    for (uint32_t i = 0; i < navail; i++) {
                        if (strcmp(avail[i].extensionName, VK_EXT_SWAPCHAIN_COLOR_SPACE_EXTENSION_NAME) == 0) {
                            g_has_colorspace_ext = 1;
                            g_inst_exts_keep[ext_n++] = VK_EXT_SWAPCHAIN_COLOR_SPACE_EXTENSION_NAME;
                            break;
                        }
                    }
                }
                free(avail);
            }
        }
    }
    // apiVersion 1.3: the zero-copy dma-buf render path needs
    // VkSamplerYcbcrConversion and dynamic rendering (vkCmdBeginRendering),
    // both core since 1.3 -- requesting a plain 1.0 instance (the previous
    // default here) leaves those core entry points/features unavailable per
    // spec even though the underlying driver (checked: Mesa ANV 1.4.x)
    // supports them. PyroWave needs 1.3 as well.
    g_app_keep = (VkApplicationInfo){ VK_STRUCTURE_TYPE_APPLICATION_INFO };
    g_app_keep.apiVersion = VK_API_VERSION_1_3;
    g_ici_keep = (VkInstanceCreateInfo){ VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO };
    g_ici_keep.pApplicationInfo       = &g_app_keep;
    g_ici_keep.enabledExtensionCount   = ext_n;
    g_ici_keep.ppEnabledExtensionNames = g_inst_exts_keep;
    if (vkCreateInstance(&g_ici_keep, NULL, &g_inst) == VK_SUCCESS) {
        g_have_vk13 = 1;
        return 1;
    }
    // Fall back to a plain 1.0 instance on drivers too old for 1.3 --
    // zero-copy dma-buf render stays disabled (vk_ycbcr_ensure_pipeline
    // checks g_have_vk13), the RGBA blit path still works unchanged.
    g_have_vk13 = 0;
    g_ici_keep.pApplicationInfo = NULL;
    return vkCreateInstance(&g_ici_keep, NULL, &g_inst) == VK_SUCCESS;
}

static int vk_select_device(void) {
    uint32_t n = 0;
    vkEnumeratePhysicalDevices(g_inst, &n, NULL);
    if (!n) return 0;
    VkPhysicalDevice *devs = malloc(n * sizeof(VkPhysicalDevice));
    vkEnumeratePhysicalDevices(g_inst, &n, devs);

    VkPhysicalDevice best = VK_NULL_HANDLE;
    int best_score = -1;
    for (uint32_t i = 0; i < n; i++) {
        VkPhysicalDeviceProperties pr;
        vkGetPhysicalDeviceProperties(devs[i], &pr);
        int score = (pr.deviceType == VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU)   ? 2
                  : (pr.deviceType == VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU) ? 1 : 0;
        uint32_t qn = 0;
        vkGetPhysicalDeviceQueueFamilyProperties(devs[i], &qn, NULL);
        VkQueueFamilyProperties *qp = malloc(qn * sizeof(*qp));
        vkGetPhysicalDeviceQueueFamilyProperties(devs[i], &qn, qp);
        int has_gfx = 0;
        for (uint32_t j = 0; j < qn; j++)
            if (qp[j].queueFlags & VK_QUEUE_GRAPHICS_BIT) { has_gfx = 1; break; }
        free(qp);
        if (!has_gfx) continue;
        if (score > best_score) { best_score = score; best = devs[i]; }
    }
    free(devs);
    if (best == VK_NULL_HANDLE) return 0;
    g_pdev = best;

    uint32_t qn = 0;
    vkGetPhysicalDeviceQueueFamilyProperties(g_pdev, &qn, NULL);
    VkQueueFamilyProperties *qp = malloc(qn * sizeof(*qp));
    vkGetPhysicalDeviceQueueFamilyProperties(g_pdev, &qn, qp);
    for (uint32_t j = 0; j < qn; j++)
        if (qp[j].queueFlags & VK_QUEUE_GRAPHICS_BIT) { g_qfam = j; break; }
    free(qp);
    return 1;
}

// Extensions needed by the zero-copy VAAPI/QSV dma-buf render path (see
// vk_ycbcr_ensure_pipeline / vk_render_frame_dmabuf below). Enabled only if
// the device actually reports them and the instance is 1.3+ (for core
// VkSamplerYcbcrConversion + dynamic rendering) -- on a driver missing any
// of these, g_zerocopy_supported stays 0 and frames just take the existing
// RGBA blit path, same as before this feature existed.
static const char *kZeroCopyExts[] = {
    VK_EXT_IMAGE_DRM_FORMAT_MODIFIER_EXTENSION_NAME,
    VK_KHR_EXTERNAL_MEMORY_FD_EXTENSION_NAME,
    VK_EXT_EXTERNAL_MEMORY_DMA_BUF_EXTENSION_NAME,
    VK_EXT_QUEUE_FAMILY_FOREIGN_EXTENSION_NAME,
};
#define N_ZEROCOPY_EXTS (int)(sizeof(kZeroCopyExts)/sizeof(kZeroCopyExts[0]))
static int g_zerocopy_supported = 0;
static int g_ycbcr_supported = 0;    // samplerYcbcrConversion + dynamicRendering enabled on g_dev
static int g_nv12_supported = 0;     // NV12 upload path usable (see vk_render_frame_nv12)
static int g_p010_supported = 0;     // P010 (10-bit HDR10) upload path usable

static int vk_create_device(void) {
    uint32_t navail = 0;
    vkEnumerateDeviceExtensionProperties(g_pdev, NULL, &navail, NULL);
    VkExtensionProperties *avail = malloc(navail * sizeof(*avail));
    vkEnumerateDeviceExtensionProperties(g_pdev, NULL, &navail, avail);

    const char *dev_exts[1 + N_ZEROCOPY_EXTS];
    uint32_t next = 0;
    dev_exts[next++] = VK_KHR_SWAPCHAIN_EXTENSION_NAME;

    int have_all_zc = g_have_vk13 ? 1 : 0;
    for (int i = 0; i < N_ZEROCOPY_EXTS && have_all_zc; i++) {
        int found = 0;
        for (uint32_t j = 0; j < navail; j++)
            if (strcmp(avail[j].extensionName, kZeroCopyExts[i]) == 0) { found = 1; break; }
        if (!found) have_all_zc = 0;
    }
    if (have_all_zc) {
        for (int i = 0; i < N_ZEROCOPY_EXTS; i++) dev_exts[next++] = kZeroCopyExts[i];
    }
    free(avail);
    g_zerocopy_supported = have_all_zc;

    // VkSamplerYcbcrConversion and dynamic rendering are core 1.3 but are
    // still *features* that must be explicitly enabled at device creation.
    // PyroWave's decoder (sharing this device) needs more of the same family: subgroup size
    // control, 8/16-bit storage, shaderInt16, timeline semaphores... -- so the chain enables
    // everything the GPU supports (robustBufferAccess excepted: it only costs speed), kept
    // file-static because pyrowave_create_device reads it.
    int ycbcr_ok = 0;
    g_feats_keep_valid = 0;
    if (g_have_vk13) {
        VkPhysicalDeviceProperties pr;
        vkGetPhysicalDeviceProperties(g_pdev, &pr);
        if (pr.apiVersion >= VK_API_VERSION_1_3) {
            memset(&g_f11_keep, 0, sizeof(g_f11_keep)); g_f11_keep.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_1_FEATURES; g_f11_keep.pNext = &g_f12_keep;
            memset(&g_f12_keep, 0, sizeof(g_f12_keep)); g_f12_keep.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_FEATURES; g_f12_keep.pNext = &g_f13_keep;
            memset(&g_f13_keep, 0, sizeof(g_f13_keep)); g_f13_keep.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES;
            memset(&g_f2_keep, 0, sizeof(g_f2_keep));   g_f2_keep.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2; g_f2_keep.pNext = &g_f11_keep;
            vkGetPhysicalDeviceFeatures2(g_pdev, &g_f2_keep);
            g_f2_keep.features.robustBufferAccess = VK_FALSE;
            ycbcr_ok = g_f11_keep.samplerYcbcrConversion && g_f13_keep.dynamicRendering;
            g_feats_keep_valid = ycbcr_ok;
        }
    }
    g_ycbcr_supported = ycbcr_ok;
    if (!ycbcr_ok) g_zerocopy_supported = 0;
    if (ycbcr_ok) {
        VkFormatProperties fp;
        vkGetPhysicalDeviceFormatProperties(g_pdev, VK_FORMAT_G8_B8R8_2PLANE_420_UNORM, &fp);
        VkFormatFeatureFlags need = VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT | VK_FORMAT_FEATURE_TRANSFER_DST_BIT |
                                    VK_FORMAT_FEATURE_COSITED_CHROMA_SAMPLES_BIT |
                                    VK_FORMAT_FEATURE_SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER_BIT;
        g_nv12_supported = (fp.optimalTilingFeatures & need) == need;

        VkFormatProperties fp10;
        vkGetPhysicalDeviceFormatProperties(g_pdev, VK_FORMAT_G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16, &fp10);
        g_p010_supported = (fp10.optimalTilingFeatures & need) == need;
    }
    if (getenv("USBRIDGE_VK_NO_NV12")) { g_nv12_supported = 0; g_p010_supported = 0; }

    for (uint32_t i = 0; i < next && i < 8; i++) g_dev_exts_keep[i] = dev_exts[i];
    g_qci_keep = (VkDeviceQueueCreateInfo){ VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO };
    g_qci_keep.queueFamilyIndex = g_qfam;
    g_qci_keep.queueCount       = 1;
    g_qci_keep.pQueuePriorities = &g_qpri_keep;
    g_dci_keep = (VkDeviceCreateInfo){ VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO };
    g_dci_keep.queueCreateInfoCount    = 1;
    g_dci_keep.pQueueCreateInfos       = &g_qci_keep;
    g_dci_keep.enabledExtensionCount   = next;
    g_dci_keep.ppEnabledExtensionNames = g_dev_exts_keep;
    if (ycbcr_ok) g_dci_keep.pNext = &g_f2_keep;
    if (vkCreateDevice(g_pdev, &g_dci_keep, NULL, &g_dev) != VK_SUCCESS) return 0;
    vkGetDeviceQueue(g_dev, g_qfam, 0, &g_queue);

    char msg[96];
    snprintf(msg, sizeof(msg), "zero-copy dma-buf render path: %s",
             g_zerocopy_supported ? "available" : "unavailable (falling back to RGBA blit)");
    goVKLog(msg, 0);
    snprintf(msg, sizeof(msg), "NV12 upload render path (GPU YCbCr): %s",
             g_nv12_supported ? "available" : "unavailable");
    goVKLog(msg, 0);
    return 1;
}

static int vk_create_swapchain(int w, int h) {
    VkSurfaceCapabilitiesKHR caps;
    vkGetPhysicalDeviceSurfaceCapabilitiesKHR(g_pdev, g_surf, &caps);

    uint32_t nfmt = 0;
    vkGetPhysicalDeviceSurfaceFormatsKHR(g_pdev, g_surf, &nfmt, NULL);
    VkSurfaceFormatKHR *fmts = malloc(nfmt * sizeof(*fmts));
    vkGetPhysicalDeviceSurfaceFormatsKHR(g_pdev, g_surf, &nfmt, fmts);
    g_swap_fmt = fmts[0].format;
    VkColorSpaceKHR csp = fmts[0].colorSpace;
    g_swap_hdr = 0;
    if (atomic_load(&g_hdr_wanted) && g_has_colorspace_ext) {
        for (uint32_t i = 0; i < nfmt; i++) {
            if (fmts[i].colorSpace == VK_COLOR_SPACE_HDR10_ST2084_EXT &&
                (fmts[i].format == VK_FORMAT_A2B10G10R10_UNORM_PACK32 ||
                 fmts[i].format == VK_FORMAT_A2R10G10B10_UNORM_PACK32)) {
                g_swap_fmt = fmts[i].format;
                csp = fmts[i].colorSpace;
                g_swap_hdr = 1;
                break;
            }
        }
        if (!g_swap_hdr) {
            goVKLog("HDR10 requested but the surface offers no HDR10_ST2084 format -- presenting as SDR", 1);
        }
    }
    // Prefer RGBA_UNORM (matches our RGBA input — no channel swap needed).
    // Fall back to BGRA_UNORM (common on Linux/Mesa); BGRA_SRGB is last resort
    // because it applies gamma correction which washes out the image.
    int best = 0;
    for (uint32_t i = 0; i < nfmt && !g_swap_hdr; i++) {
        if (fmts[i].colorSpace != VK_COLOR_SPACE_SRGB_NONLINEAR_KHR) continue;
        int rank = 0;
        if (fmts[i].format == VK_FORMAT_R8G8B8A8_UNORM) rank = 3;
        else if (fmts[i].format == VK_FORMAT_R8G8B8A8_SRGB) rank = 2;
        else if (fmts[i].format == VK_FORMAT_B8G8R8A8_UNORM) rank = 1;
        if (rank > best) { best = rank; g_swap_fmt = fmts[i].format; csp = fmts[i].colorSpace; }
    }
    // BGRA_SRGB (rank 0) stays as fallback only if nothing better found.
    g_tex_is_bgra = (g_swap_fmt == VK_FORMAT_B8G8R8A8_UNORM ||
                     g_swap_fmt == VK_FORMAT_B8G8R8A8_SRGB);
    {
        const char *fn = (g_swap_fmt == VK_FORMAT_A2B10G10R10_UNORM_PACK32) ? "A2B10G10R10_UNORM"
                       : (g_swap_fmt == VK_FORMAT_A2R10G10B10_UNORM_PACK32) ? "A2R10G10B10_UNORM"
                       : (g_swap_fmt == VK_FORMAT_R8G8B8A8_UNORM) ? "R8G8B8A8_UNORM"
                       : (g_swap_fmt == VK_FORMAT_R8G8B8A8_SRGB)  ? "R8G8B8A8_SRGB"
                       : (g_swap_fmt == VK_FORMAT_B8G8R8A8_UNORM) ? "B8G8R8A8_UNORM"
                       : (g_swap_fmt == VK_FORMAT_B8G8R8A8_SRGB)  ? "B8G8R8A8_SRGB"
                       : "other";
        char msg[128]; snprintf(msg, sizeof(msg), "swapchain format: %s%s bgra_swap=%d",
                                fn, g_swap_hdr ? " (HDR10_ST2084)" : "", g_tex_is_bgra);
        goVKLog(msg, 0);
    }
    free(fmts);

    // Present mode: prefer IMMEDIATE (no compositor blocking) → MAILBOX → FIFO_RELAXED → FIFO.
    uint32_t npm = 0;
    vkGetPhysicalDeviceSurfacePresentModesKHR(g_pdev, g_surf, &npm, NULL);
    VkPresentModeKHR *pms = malloc(npm * sizeof(*pms));
    vkGetPhysicalDeviceSurfacePresentModesKHR(g_pdev, g_surf, &npm, pms);
    VkPresentModeKHR pm = VK_PRESENT_MODE_FIFO_KHR;
    for (uint32_t i = 0; i < npm; i++)
        if (pms[i] == VK_PRESENT_MODE_IMMEDIATE_KHR) { pm = pms[i]; break; }
    if (pm != VK_PRESENT_MODE_IMMEDIATE_KHR) {
        for (uint32_t i = 0; i < npm; i++) {
            if (pms[i] == VK_PRESENT_MODE_MAILBOX_KHR)      { pm = pms[i]; break; }
            if (pms[i] == VK_PRESENT_MODE_FIFO_RELAXED_KHR) { pm = pms[i]; }
        }
    }
    free(pms);

    g_swap_ext.width  = (uint32_t)(w > 0 ? w : (int)caps.currentExtent.width);
    g_swap_ext.height = (uint32_t)(h > 0 ? h : (int)caps.currentExtent.height);
    if (g_swap_ext.width  == 0) g_swap_ext.width  = 1;
    if (g_swap_ext.height == 0) g_swap_ext.height = 1;

    uint32_t imgCount = caps.minImageCount + 1;
    if (imgCount < 3) imgCount = 3;
    if (caps.maxImageCount && imgCount > caps.maxImageCount) imgCount = caps.maxImageCount;

    VkSwapchainCreateInfoKHR sci = { VK_STRUCTURE_TYPE_SWAPCHAIN_CREATE_INFO_KHR };
    sci.surface          = g_surf;
    sci.minImageCount    = imgCount;
    sci.imageFormat      = g_swap_fmt;
    sci.imageColorSpace  = csp;
    sci.imageExtent      = g_swap_ext;
    sci.imageArrayLayers = 1;
    sci.imageUsage       = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT;
    sci.imageSharingMode = VK_SHARING_MODE_EXCLUSIVE;
    sci.preTransform     = caps.currentTransform;
    sci.compositeAlpha   = VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR;
    g_wl_alpha = 0;
    if (g_is_wl && (caps.supportedCompositeAlpha & VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR)) {
        // Every pixel is drawn with alpha 1 except menu holes (alpha 0);
        // the opaque region (vk_wl_set_holes) keeps the compositor from
        // blending anything else.
        sci.compositeAlpha = VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR;
        g_wl_alpha = 1;
    }
    sci.presentMode      = pm;
    sci.clipped          = VK_TRUE;

    {
        const char *pm_name = (pm == VK_PRESENT_MODE_IMMEDIATE_KHR)    ? "IMMEDIATE"
                            : (pm == VK_PRESENT_MODE_MAILBOX_KHR)      ? "MAILBOX"
                            : (pm == VK_PRESENT_MODE_FIFO_RELAXED_KHR) ? "FIFO_RELAXED"
                                                                        : "FIFO";
        char msg[80];
        snprintf(msg, sizeof(msg), "swapchain present mode: %s (%d images)", pm_name, (int)imgCount);
        goVKLog(msg, 0);
    }
    if (vkCreateSwapchainKHR(g_dev, &sci, NULL, &g_swap) != VK_SUCCESS) return 0;

    vkGetSwapchainImagesKHR(g_dev, g_swap, &g_swap_count, NULL);
    g_swap_imgs  = malloc(g_swap_count * sizeof(VkImage));
    g_swap_views = malloc(g_swap_count * sizeof(VkImageView));
    vkGetSwapchainImagesKHR(g_dev, g_swap, &g_swap_count, g_swap_imgs);
    for (uint32_t i = 0; i < g_swap_count; i++) {
        VkImageViewCreateInfo vci = { VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO };
        vci.image    = g_swap_imgs[i];
        vci.viewType = VK_IMAGE_VIEW_TYPE_2D;
        vci.format   = g_swap_fmt;
        vci.subresourceRange.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
        vci.subresourceRange.levelCount = 1;
        vci.subresourceRange.layerCount = 1;
        vkCreateImageView(g_dev, &vci, NULL, &g_swap_views[i]);
    }
    return 1;
}

static void vk_destroy_swapchain(void) {
    if (g_swap_views) {
        for (uint32_t i = 0; i < g_swap_count; i++)
            if (g_swap_views[i]) vkDestroyImageView(g_dev, g_swap_views[i], NULL);
        free(g_swap_views); g_swap_views = NULL;
    }
    if (g_swap_imgs) { free(g_swap_imgs); g_swap_imgs = NULL; }
    if (g_swap != VK_NULL_HANDLE) { vkDestroySwapchainKHR(g_dev, g_swap, NULL); g_swap = VK_NULL_HANDLE; }
    g_swap_count = 0;
}

static void vk_nv12_destroy_image(void);
static void vk_ycbcr_destroy_pipeline(void);
static void vk_ycbcr3_destroy_pipeline(void);
static void vk_hud_destroy(void);

static int vk_recreate_swapchain(void) {
    if (!g_dev || !g_surf) return 0;
    vkDeviceWaitIdle(g_dev);
    VkFormat old_fmt = g_swap_fmt;
    vk_destroy_swapchain();
    int w = atomic_load(&g_dst_w);
    int h = atomic_load(&g_dst_h);
    if (w <= 0) w = 1;
    if (h <= 0) h = 1;
    char msg[80];
    snprintf(msg, sizeof(msg), "vk: recreating swapchain %dx%d", w, h);
    goVKLog(msg, 0);
    int ok = vk_create_swapchain(w, h);
    if (!ok) {
        goVKLog("vk: swapchain recreation failed", 2);
        return 0;
    }
    // Dynamic-rendering pipelines bake g_swap_fmt into VkPipelineRenderingCreateInfo;
    // when HDR10 <-> SDR switches swapchain formats, rebuild them lazily on the next frame.
    if (old_fmt != g_swap_fmt) {
        vk_nv12_destroy_image();
        vk_ycbcr_destroy_pipeline();
        vk_ycbcr3_destroy_pipeline();
        vk_hud_destroy();
    }
    return ok;
}

static int vk_ensure_tex(int w, int h) {
    if (g_tex != VK_NULL_HANDLE && g_tex_w == w && g_tex_h == h) return 1;
    if (g_tex != VK_NULL_HANDLE) {
        vkDeviceWaitIdle(g_dev);
        vkFreeMemory(g_dev, g_tex_mem, NULL); g_tex_mem = VK_NULL_HANDLE;
        vkDestroyImage(g_dev, g_tex, NULL);   g_tex     = VK_NULL_HANDLE;
    }
    VkImageCreateInfo ici = { VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO };
    ici.imageType   = VK_IMAGE_TYPE_2D;
    // Match texture format to swapchain channel order to avoid blit mis-interpretation.
    ici.format      = g_tex_is_bgra ? VK_FORMAT_B8G8R8A8_UNORM : VK_FORMAT_R8G8B8A8_UNORM;
    ici.extent      = (VkExtent3D){(uint32_t)w, (uint32_t)h, 1};
    ici.mipLevels   = 1;
    ici.arrayLayers = 1;
    ici.samples     = VK_SAMPLE_COUNT_1_BIT;
    ici.tiling      = VK_IMAGE_TILING_OPTIMAL;
    ici.usage       = VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
    ici.initialLayout = VK_IMAGE_LAYOUT_UNDEFINED;
    if (vkCreateImage(g_dev, &ici, NULL, &g_tex) != VK_SUCCESS) return 0;
    VkMemoryRequirements mr;
    vkGetImageMemoryRequirements(g_dev, g_tex, &mr);
    VkPhysicalDeviceMemoryProperties mp;
    vkGetPhysicalDeviceMemoryProperties(g_pdev, &mp);
    uint32_t mi = vk_find_mem(&mp, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
    if (mi == UINT32_MAX) return 0;
    VkMemoryAllocateInfo mai = { VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO };
    mai.allocationSize  = mr.size;
    mai.memoryTypeIndex = mi;
    if (vkAllocateMemory(g_dev, &mai, NULL, &g_tex_mem) != VK_SUCCESS) return 0;
    vkBindImageMemory(g_dev, g_tex, g_tex_mem, 0);
    g_tex_w = w; g_tex_h = h;
    return 1;
}

static int vk_ensure_staging(size_t sz) {
    if (g_stage_buf != VK_NULL_HANDLE && g_stage_sz >= sz) return 1;
    if (g_stage_buf != VK_NULL_HANDLE) {
        vkUnmapMemory(g_dev, g_stage_mem);
        vkFreeMemory(g_dev, g_stage_mem, NULL); g_stage_mem = VK_NULL_HANDLE;
        vkDestroyBuffer(g_dev, g_stage_buf, NULL); g_stage_buf = VK_NULL_HANDLE;
        g_stage_ptr = NULL; g_stage_sz = 0;
    }
    VkBufferCreateInfo bci = { VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO };
    bci.size        = sz;
    bci.usage       = VK_BUFFER_USAGE_TRANSFER_SRC_BIT;
    bci.sharingMode = VK_SHARING_MODE_EXCLUSIVE;
    if (vkCreateBuffer(g_dev, &bci, NULL, &g_stage_buf) != VK_SUCCESS) return 0;
    VkMemoryRequirements mr;
    vkGetBufferMemoryRequirements(g_dev, g_stage_buf, &mr);
    VkPhysicalDeviceMemoryProperties mp;
    vkGetPhysicalDeviceMemoryProperties(g_pdev, &mp);
    uint32_t mi = vk_find_mem(&mp, mr.memoryTypeBits,
        VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT);
    if (mi == UINT32_MAX) return 0;
    VkMemoryAllocateInfo mai = { VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO };
    mai.allocationSize  = mr.size;
    mai.memoryTypeIndex = mi;
    if (vkAllocateMemory(g_dev, &mai, NULL, &g_stage_mem) != VK_SUCCESS) return 0;
    vkBindBufferMemory(g_dev, g_stage_buf, g_stage_mem, 0);
    vkMapMemory(g_dev, g_stage_mem, 0, VK_WHOLE_SIZE, 0, &g_stage_ptr);
    g_stage_sz = sz;
    return 1;
}

static void vk_image_barrier(VkCommandBuffer cb, VkImage img,
                              VkImageLayout old_l, VkImageLayout new_l,
                              VkAccessFlags src_acc, VkAccessFlags dst_acc,
                              VkPipelineStageFlags src_st, VkPipelineStageFlags dst_st) {
    VkImageMemoryBarrier b = { VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER };
    b.oldLayout = old_l; b.newLayout = new_l;
    b.srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
    b.dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
    b.image = img;
    b.subresourceRange.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
    b.subresourceRange.levelCount = 1;
    b.subresourceRange.layerCount = 1;
    b.srcAccessMask = src_acc;
    b.dstAccessMask = dst_acc;
    vkCmdPipelineBarrier(cb, src_st, dst_st, 0, 0, NULL, 0, NULL, 1, &b);
}

// ─── zero-copy VAAPI/QSV dma-buf render path ─────────────────────────────────
// moonlight_cgo_linux.go's deliver_frame maps a decoded QSV/VAAPI frame to
// its underlying VASurfaceID and exports that surface as a dma-buf (see
// vaExportSurfaceHandle) without ever touching the pixels on the CPU. This
// path imports that dma-buf directly as a VkImage (NV12, multi-planar) and
// samples it into the swapchain through a real VkSamplerYcbcrConversion --
// the GPU does the YCbCr->RGB conversion during sampling, so decode output
// never leaves GPU memory. Falls back to the RGBA blit path above whenever
// g_zerocopy_supported is 0 (older driver/instance) or a given frame's
// surface can't be exported/imported for any reason (see deliver_frame's
// fallback branch in moonlight_cgo_linux.go).
//
// Verified feasible end-to-end on this exact Intel ADL iGPU (Mesa ANV)
// before writing this: h264_qsv decode -> av_hwframe_map to a VAAPI-derived
// frames ctx -> vaExportSurfaceHandle (NV12, Y-tiled modifier
// 0x0100000000000002) -> vkCreateImage with
// VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT + that exact modifier ->
// vkAllocateMemory importing the dma-buf fd -> vkBindImageMemory, all
// VK_SUCCESS. ANV's vkGetPhysicalDeviceFormatProperties2 for
// VK_FORMAT_G8_B8R8_2PLANE_420_UNORM confirmed that modifier is one of the
// ones it advertises support for, so this isn't relying on undefined
// driver behavior.
//
// Sync note: VAAPI decode and this Vulkan device are different APIs with no
// shared timeline, so instead of a semaphore we sync on the CPU --
// moonlight_cgo_linux.go calls vaSyncSurface() (which blocks until the
// VAAPI decode job has retired) before exporting the dma-buf, so by the
// time Vulkan ever touches the imported memory, decode is unconditionally
// finished. No memory is copied by this wait, only synchronized.

static VkSamplerYcbcrConversion g_yconv        = VK_NULL_HANDLE;
static VkSampler                g_ysampler     = VK_NULL_HANDLE;
static VkDescriptorSetLayout    g_ydsl         = VK_NULL_HANDLE;
static VkPipelineLayout         g_yplayout     = VK_NULL_HANDLE;
static VkPipeline               g_ypipeline    = VK_NULL_HANDLE;
static VkDescriptorPool         g_ydpool       = VK_NULL_HANDLE;
static VkDescriptorSet          g_ydset        = VK_NULL_HANDLE;
static VkImageView              g_ydset_bound_view = VK_NULL_HANDLE; // NV12 path's view g_ydset currently points at (NULL = something else)
static int                      g_ypipeline_ok = 0; // 0=not tried, 1=ready, -1=failed (don't retry)
static int                      g_yconv_model  = 0; // 0=BT.601, 1=BT.709, 2=BT.2020
static int                      g_yconv_p010   = 0; // 0=NV12 8-bit, 1=P010 10-bit

// Previous zero-copy frame's per-frame resources (fresh VkImage/VkDeviceMemory
// /VkImageView every frame, since the underlying VASurfaceID's contents
// change every frame -- unlike the RGBA path's reused g_tex, there is no
// benefit to keeping these around). Torn down (and release_fn called) once
// the NEXT frame's fence wait below confirms this GPU work has retired --
// same deferred-release timing as vk_video_impl_windows.c's
// g_vkf_prev_release_ctx/fn.
static VkImage        g_dmabuf_prev_img  = VK_NULL_HANDLE;
static VkDeviceMemory g_dmabuf_prev_mem  = VK_NULL_HANDLE;
static VkImageView    g_dmabuf_prev_view = VK_NULL_HANDLE;
static void           *g_dmabuf_prev_release_ctx = NULL;
static void          (*g_dmabuf_prev_release_fn)(void*) = NULL;

static VkShaderModule vk_shader_from_spv(const uint32_t *code, size_t code_size) {
    VkShaderModuleCreateInfo ci = { VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO };
    ci.codeSize = code_size;
    ci.pCode    = code;
    VkShaderModule mod = VK_NULL_HANDLE;
    vkCreateShaderModule(g_dev, &ci, NULL, &mod);
    return mod;
}

// vk_ycbcr_ensure_pipeline lazily creates the fixed NV12 sampler-conversion
// pipeline (single format, single descriptor set reused/repointed every
// frame via vkUpdateDescriptorSets -- unlike Windows' vk_video_impl, our
// source VkImage is freshly created every frame anyway, so there is no
// image-handle cache worth keeping). Returns 1 once ready, 0 on failure
// (permanent -- doesn't retry).
static int vk_ycbcr_ensure_pipeline(void) {
    if (g_ypipeline_ok) return g_ypipeline_ok > 0;
    g_ypipeline_ok = -1; // assume failure; flipped to 1 at the end on success

    VkSamplerYcbcrConversionCreateInfo convCI = { VK_STRUCTURE_TYPE_SAMPLER_YCBCR_CONVERSION_CREATE_INFO };
    convCI.format = g_yconv_p010 ? VK_FORMAT_G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16
                                 : VK_FORMAT_G8_B8R8_2PLANE_420_UNORM;
    convCI.ycbcrModel = (g_yconv_model == 2) ? VK_SAMPLER_YCBCR_MODEL_CONVERSION_YCBCR_2020
                      : (g_yconv_model == 1) ? VK_SAMPLER_YCBCR_MODEL_CONVERSION_YCBCR_709
                                             : VK_SAMPLER_YCBCR_MODEL_CONVERSION_YCBCR_601;
    convCI.ycbcrRange = VK_SAMPLER_YCBCR_RANGE_ITU_NARROW;
    convCI.components.r = VK_COMPONENT_SWIZZLE_IDENTITY;
    convCI.components.g = VK_COMPONENT_SWIZZLE_IDENTITY;
    convCI.components.b = VK_COMPONENT_SWIZZLE_IDENTITY;
    convCI.components.a = VK_COMPONENT_SWIZZLE_IDENTITY;
    VkFormatProperties fp3;
    vkGetPhysicalDeviceFormatProperties(g_pdev, convCI.format, &fp3);
    convCI.xChromaOffset = VK_CHROMA_LOCATION_COSITED_EVEN;
    convCI.yChromaOffset = VK_CHROMA_LOCATION_COSITED_EVEN;
    convCI.chromaFilter = (fp3.optimalTilingFeatures & VK_FORMAT_FEATURE_SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER_BIT)
                        ? VK_FILTER_LINEAR : VK_FILTER_NEAREST;
    if (vkCreateSamplerYcbcrConversion(g_dev, &convCI, NULL, &g_yconv) != VK_SUCCESS) {
        goVKLog("vk_ycbcr_ensure_pipeline: vkCreateSamplerYcbcrConversion failed", 2);
        return 0;
    }

    VkSamplerYcbcrConversionInfo convInfo = { VK_STRUCTURE_TYPE_SAMPLER_YCBCR_CONVERSION_INFO };
    convInfo.conversion = g_yconv;
    VkSamplerCreateInfo sampCI = { VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, &convInfo };
    sampCI.magFilter = VK_FILTER_LINEAR;
    sampCI.minFilter = VK_FILTER_LINEAR;
    sampCI.addressModeU = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
    sampCI.addressModeV = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
    sampCI.addressModeW = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
    if (vkCreateSampler(g_dev, &sampCI, NULL, &g_ysampler) != VK_SUCCESS) {
        goVKLog("vk_ycbcr_ensure_pipeline: vkCreateSampler failed", 2);
        return 0;
    }

    VkDescriptorSetLayoutBinding binding = {0};
    binding.binding = 0;
    binding.descriptorType = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER;
    binding.descriptorCount = 1;
    binding.stageFlags = VK_SHADER_STAGE_FRAGMENT_BIT;
    binding.pImmutableSamplers = &g_ysampler;
    VkDescriptorSetLayoutCreateInfo dslCI = { VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO };
    dslCI.bindingCount = 1; dslCI.pBindings = &binding;
    if (vkCreateDescriptorSetLayout(g_dev, &dslCI, NULL, &g_ydsl) != VK_SUCCESS) {
        goVKLog("vk_ycbcr_ensure_pipeline: vkCreateDescriptorSetLayout failed", 2);
        return 0;
    }

    VkPushConstantRange pcr = { VK_SHADER_STAGE_VERTEX_BIT, 0, sizeof(float) * 2 };
    VkPipelineLayoutCreateInfo plCI = { VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO };
    plCI.setLayoutCount = 1; plCI.pSetLayouts = &g_ydsl;
    plCI.pushConstantRangeCount = 1; plCI.pPushConstantRanges = &pcr;
    if (vkCreatePipelineLayout(g_dev, &plCI, NULL, &g_yplayout) != VK_SUCCESS) {
        goVKLog("vk_ycbcr_ensure_pipeline: vkCreatePipelineLayout failed", 2);
        return 0;
    }

    VkDescriptorPoolSize poolSize = { VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1 };
    VkDescriptorPoolCreateInfo poolCI = { VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO };
    poolCI.maxSets = 1; poolCI.poolSizeCount = 1; poolCI.pPoolSizes = &poolSize;
    if (vkCreateDescriptorPool(g_dev, &poolCI, NULL, &g_ydpool) != VK_SUCCESS) {
        goVKLog("vk_ycbcr_ensure_pipeline: vkCreateDescriptorPool failed", 2);
        return 0;
    }
    VkDescriptorSetAllocateInfo dsai = { VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO };
    dsai.descriptorPool = g_ydpool; dsai.descriptorSetCount = 1; dsai.pSetLayouts = &g_ydsl;
    if (vkAllocateDescriptorSets(g_dev, &dsai, &g_ydset) != VK_SUCCESS) {
        goVKLog("vk_ycbcr_ensure_pipeline: vkAllocateDescriptorSets failed", 2);
        return 0;
    }

    VkShaderModule vs = vk_shader_from_spv(g_ycbcr_crop_vert_spv, sizeof(g_ycbcr_crop_vert_spv));
    VkShaderModule fs = vk_shader_from_spv(g_ycbcr_frag_spv, sizeof(g_ycbcr_frag_spv));
    if (!vs || !fs) {
        if (vs) vkDestroyShaderModule(g_dev, vs, NULL);
        if (fs) vkDestroyShaderModule(g_dev, fs, NULL);
        goVKLog("vk_ycbcr_ensure_pipeline: shader module creation failed", 2);
        return 0;
    }
    VkPipelineShaderStageCreateInfo stages[2] = {0};
    stages[0].sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO;
    stages[0].stage = VK_SHADER_STAGE_VERTEX_BIT; stages[0].module = vs; stages[0].pName = "main";
    stages[1].sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO;
    stages[1].stage = VK_SHADER_STAGE_FRAGMENT_BIT; stages[1].module = fs; stages[1].pName = "main";

    VkPipelineVertexInputStateCreateInfo vi = { VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO };
    VkPipelineInputAssemblyStateCreateInfo ia = { VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO };
    ia.topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST;
    VkPipelineViewportStateCreateInfo vpState = { VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO };
    vpState.viewportCount = 1; vpState.scissorCount = 1; // dynamic
    VkDynamicState dynStates[2] = { VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR };
    VkPipelineDynamicStateCreateInfo dynCI = { VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO };
    dynCI.dynamicStateCount = 2; dynCI.pDynamicStates = dynStates;
    VkPipelineRasterizationStateCreateInfo rs = { VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO };
    rs.polygonMode = VK_POLYGON_MODE_FILL; rs.cullMode = VK_CULL_MODE_NONE; rs.lineWidth = 1.0f;
    VkPipelineMultisampleStateCreateInfo ms = { VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO };
    ms.rasterizationSamples = VK_SAMPLE_COUNT_1_BIT;
    VkPipelineColorBlendAttachmentState cba = {0};
    cba.colorWriteMask = VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT | VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT;
    VkPipelineColorBlendStateCreateInfo cb = { VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO };
    cb.attachmentCount = 1; cb.pAttachments = &cba;

    VkPipelineRenderingCreateInfo renderingCI = { VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO };
    renderingCI.colorAttachmentCount = 1; renderingCI.pColorAttachmentFormats = &g_swap_fmt;

    VkGraphicsPipelineCreateInfo pipeCI = { VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, &renderingCI };
    pipeCI.stageCount = 2; pipeCI.pStages = stages;
    pipeCI.pVertexInputState = &vi; pipeCI.pInputAssemblyState = &ia;
    pipeCI.pViewportState = &vpState; pipeCI.pRasterizationState = &rs;
    pipeCI.pMultisampleState = &ms; pipeCI.pColorBlendState = &cb;
    pipeCI.pDynamicState = &dynCI;
    pipeCI.layout = g_yplayout;
    VkResult pr = vkCreateGraphicsPipelines(g_dev, VK_NULL_HANDLE, 1, &pipeCI, NULL, &g_ypipeline);
    vkDestroyShaderModule(g_dev, vs, NULL);
    vkDestroyShaderModule(g_dev, fs, NULL);
    if (pr != VK_SUCCESS) {
        goVKLog("vk_ycbcr_ensure_pipeline: vkCreateGraphicsPipelines failed", 2);
        return 0;
    }

    g_ypipeline_ok = 1;
    goVKLog(g_yconv_p010 ? "vk: YCbCr P010 (10-bit BT.2020) pipeline ready"
                         : "vk: zero-copy dma-buf NV12 pipeline ready", 0);
    return 1;
}

static void vk_pw_destroy_decoder(void);
static void vk_ycbcr3_destroy_pipeline(void);

static VkFormat vk_pw_format(int c444, int hdr) {
    if (hdr) return c444 ? VK_FORMAT_G16_B16_R16_3PLANE_444_UNORM : VK_FORMAT_G16_B16_R16_3PLANE_420_UNORM;
    return c444 ? VK_FORMAT_G8_B8_R8_3PLANE_444_UNORM : VK_FORMAT_G8_B8_R8_3PLANE_420_UNORM;
}

static int vk_ycbcr3_ensure_pipeline(int limited, int c444, int hdr) {
    if (g_y3pipeline_ok > 0 && (g_y3_limited != limited || g_y3_c444 != c444 || g_y3_hdr != hdr)) {
        // The range / format / color model live in the immutable sampler conversion: rebuild it (and the ring views).
        vkDeviceWaitIdle(g_dev);
        vk_pw_destroy_decoder();
        vk_ycbcr3_destroy_pipeline();
    }
    g_y3_limited = limited;
    g_y3_c444 = c444;
    g_y3_hdr = hdr;
    if (g_y3pipeline_ok) return g_y3pipeline_ok > 0;
    g_y3pipeline_ok = -1; // assume failure; flipped to 1 at the end on success

    VkSamplerYcbcrConversionCreateInfo convCI = { VK_STRUCTURE_TYPE_SAMPLER_YCBCR_CONVERSION_CREATE_INFO };
    convCI.format = vk_pw_format(c444, hdr);
    convCI.ycbcrModel = hdr ? VK_SAMPLER_YCBCR_MODEL_CONVERSION_YCBCR_2020
                            : VK_SAMPLER_YCBCR_MODEL_CONVERSION_YCBCR_709;
    convCI.ycbcrRange = limited ? VK_SAMPLER_YCBCR_RANGE_ITU_NARROW : VK_SAMPLER_YCBCR_RANGE_ITU_FULL;
    convCI.components.r = VK_COMPONENT_SWIZZLE_IDENTITY;
    convCI.components.g = VK_COMPONENT_SWIZZLE_IDENTITY;
    convCI.components.b = VK_COMPONENT_SWIZZLE_IDENTITY;
    convCI.components.a = VK_COMPONENT_SWIZZLE_IDENTITY;
    VkFormatProperties fp3;
    vkGetPhysicalDeviceFormatProperties(g_pdev, convCI.format, &fp3);
    convCI.xChromaOffset = VK_CHROMA_LOCATION_COSITED_EVEN;
    convCI.yChromaOffset = VK_CHROMA_LOCATION_COSITED_EVEN;
    convCI.chromaFilter = (fp3.optimalTilingFeatures & VK_FORMAT_FEATURE_SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER_BIT)
                        ? VK_FILTER_LINEAR : VK_FILTER_NEAREST;
    if (vkCreateSamplerYcbcrConversion(g_dev, &convCI, NULL, &g_y3conv) != VK_SUCCESS) {
        goVKLog("vk_ycbcr3_ensure_pipeline: vkCreateSamplerYcbcrConversion failed", 2);
        return 0;
    }

    VkSamplerYcbcrConversionInfo convInfo = { VK_STRUCTURE_TYPE_SAMPLER_YCBCR_CONVERSION_INFO };
    convInfo.conversion = g_y3conv;
    VkSamplerCreateInfo sampCI = { VK_STRUCTURE_TYPE_SAMPLER_CREATE_INFO, &convInfo };
    sampCI.magFilter = VK_FILTER_LINEAR;
    sampCI.minFilter = VK_FILTER_LINEAR;
    sampCI.addressModeU = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
    sampCI.addressModeV = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
    sampCI.addressModeW = VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE;
    if (vkCreateSampler(g_dev, &sampCI, NULL, &g_y3sampler) != VK_SUCCESS) {
        goVKLog("vk_ycbcr3_ensure_pipeline: vkCreateSampler failed", 2);
        return 0;
    }

    VkDescriptorSetLayoutBinding binding = {0};
    binding.binding = 0;
    binding.descriptorType = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER;
    binding.descriptorCount = 1;
    binding.stageFlags = VK_SHADER_STAGE_FRAGMENT_BIT;
    binding.pImmutableSamplers = &g_y3sampler;
    VkDescriptorSetLayoutCreateInfo dslCI = { VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO };
    dslCI.bindingCount = 1; dslCI.pBindings = &binding;
    if (vkCreateDescriptorSetLayout(g_dev, &dslCI, NULL, &g_y3dsl) != VK_SUCCESS) {
        goVKLog("vk_ycbcr3_ensure_pipeline: vkCreateDescriptorSetLayout failed", 2);
        return 0;
    }

    VkPushConstantRange pcr = { VK_SHADER_STAGE_VERTEX_BIT, 0, sizeof(float) * 2 };
    VkPipelineLayoutCreateInfo plCI = { VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO };
    plCI.setLayoutCount = 1; plCI.pSetLayouts = &g_y3dsl;
    plCI.pushConstantRangeCount = 1; plCI.pPushConstantRanges = &pcr;
    if (vkCreatePipelineLayout(g_dev, &plCI, NULL, &g_y3playout) != VK_SUCCESS) {
        goVKLog("vk_ycbcr3_ensure_pipeline: vkCreatePipelineLayout failed", 2);
        return 0;
    }

    VkDescriptorPoolSize poolSize = { VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER, 1 };
    VkDescriptorPoolCreateInfo poolCI = { VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO };
    poolCI.maxSets = 1; poolCI.poolSizeCount = 1; poolCI.pPoolSizes = &poolSize;
    if (vkCreateDescriptorPool(g_dev, &poolCI, NULL, &g_y3dpool) != VK_SUCCESS) {
        goVKLog("vk_ycbcr3_ensure_pipeline: vkCreateDescriptorPool failed", 2);
        return 0;
    }
    VkDescriptorSetAllocateInfo dsai = { VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO };
    dsai.descriptorPool = g_y3dpool; dsai.descriptorSetCount = 1; dsai.pSetLayouts = &g_y3dsl;
    if (vkAllocateDescriptorSets(g_dev, &dsai, &g_y3dset) != VK_SUCCESS) {
        goVKLog("vk_ycbcr3_ensure_pipeline: vkAllocateDescriptorSets failed", 2);
        return 0;
    }

    VkShaderModule vs = vk_shader_from_spv(g_ycbcr_crop_vert_spv, sizeof(g_ycbcr_crop_vert_spv));
    VkShaderModule fs = vk_shader_from_spv(g_ycbcr_frag_spv, sizeof(g_ycbcr_frag_spv));
    if (!vs || !fs) {
        if (vs) vkDestroyShaderModule(g_dev, vs, NULL);
        if (fs) vkDestroyShaderModule(g_dev, fs, NULL);
        goVKLog("vk_ycbcr3_ensure_pipeline: shader module creation failed", 2);
        return 0;
    }
    VkPipelineShaderStageCreateInfo stages[2] = {0};
    stages[0].sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO;
    stages[0].stage = VK_SHADER_STAGE_VERTEX_BIT; stages[0].module = vs; stages[0].pName = "main";
    stages[1].sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO;
    stages[1].stage = VK_SHADER_STAGE_FRAGMENT_BIT; stages[1].module = fs; stages[1].pName = "main";

    VkPipelineVertexInputStateCreateInfo vi = { VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_STATE_CREATE_INFO };
    VkPipelineInputAssemblyStateCreateInfo ia = { VK_STRUCTURE_TYPE_PIPELINE_INPUT_ASSEMBLY_STATE_CREATE_INFO };
    ia.topology = VK_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST;
    VkPipelineViewportStateCreateInfo vpState = { VK_STRUCTURE_TYPE_PIPELINE_VIEWPORT_STATE_CREATE_INFO };
    vpState.viewportCount = 1; vpState.scissorCount = 1; // dynamic
    VkDynamicState dynStates[2] = { VK_DYNAMIC_STATE_VIEWPORT, VK_DYNAMIC_STATE_SCISSOR };
    VkPipelineDynamicStateCreateInfo dynCI = { VK_STRUCTURE_TYPE_PIPELINE_DYNAMIC_STATE_CREATE_INFO };
    dynCI.dynamicStateCount = 2; dynCI.pDynamicStates = dynStates;
    VkPipelineRasterizationStateCreateInfo rs = { VK_STRUCTURE_TYPE_PIPELINE_RASTERIZATION_STATE_CREATE_INFO };
    rs.polygonMode = VK_POLYGON_MODE_FILL; rs.cullMode = VK_CULL_MODE_NONE; rs.lineWidth = 1.0f;
    VkPipelineMultisampleStateCreateInfo ms = { VK_STRUCTURE_TYPE_PIPELINE_MULTISAMPLE_STATE_CREATE_INFO };
    ms.rasterizationSamples = VK_SAMPLE_COUNT_1_BIT;
    VkPipelineColorBlendAttachmentState cba = {0};
    cba.colorWriteMask = VK_COLOR_COMPONENT_R_BIT | VK_COLOR_COMPONENT_G_BIT | VK_COLOR_COMPONENT_B_BIT | VK_COLOR_COMPONENT_A_BIT;
    VkPipelineColorBlendStateCreateInfo cb = { VK_STRUCTURE_TYPE_PIPELINE_COLOR_BLEND_STATE_CREATE_INFO };
    cb.attachmentCount = 1; cb.pAttachments = &cba;

    VkPipelineRenderingCreateInfo renderingCI = { VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO };
    renderingCI.colorAttachmentCount = 1; renderingCI.pColorAttachmentFormats = &g_swap_fmt;

    VkGraphicsPipelineCreateInfo pipeCI = { VK_STRUCTURE_TYPE_GRAPHICS_PIPELINE_CREATE_INFO, &renderingCI };
    pipeCI.stageCount = 2; pipeCI.pStages = stages;
    pipeCI.pVertexInputState = &vi; pipeCI.pInputAssemblyState = &ia;
    pipeCI.pViewportState = &vpState; pipeCI.pRasterizationState = &rs;
    pipeCI.pMultisampleState = &ms; pipeCI.pColorBlendState = &cb;
    pipeCI.pDynamicState = &dynCI;
    pipeCI.layout = g_y3playout;
    VkResult pr = vkCreateGraphicsPipelines(g_dev, VK_NULL_HANDLE, 1, &pipeCI, NULL, &g_y3pipeline);
    vkDestroyShaderModule(g_dev, vs, NULL);
    vkDestroyShaderModule(g_dev, fs, NULL);
    if (pr != VK_SUCCESS) {
        goVKLog("vk_ycbcr3_ensure_pipeline: vkCreateGraphicsPipelines failed", 2);
        return 0;
    }

    g_y3pipeline_ok = 1;
    goVKLog("vk: PyroWave 3-plane pipeline ready", 0);
    return 1;
}

// vk_ycbcr_destroy_pipeline tears down everything vk_ycbcr_ensure_pipeline built, so
// the next call rebuilds it. The caller must have waited g_fence and destroyed every
// image view created against g_yconv.
static void vk_ycbcr_destroy_pipeline(void) {
    if (g_ydset)     { /* freed with pool below */ g_ydset = VK_NULL_HANDLE; }
    if (g_ydpool)    { vkDestroyDescriptorPool(g_dev, g_ydpool, NULL); g_ydpool = VK_NULL_HANDLE; }
    if (g_ypipeline) { vkDestroyPipeline(g_dev, g_ypipeline, NULL); g_ypipeline = VK_NULL_HANDLE; }
    if (g_yplayout)  { vkDestroyPipelineLayout(g_dev, g_yplayout, NULL); g_yplayout = VK_NULL_HANDLE; }
    if (g_ydsl)      { vkDestroyDescriptorSetLayout(g_dev, g_ydsl, NULL); g_ydsl = VK_NULL_HANDLE; }
    if (g_ysampler)  { vkDestroySampler(g_dev, g_ysampler, NULL); g_ysampler = VK_NULL_HANDLE; }
    if (g_yconv)     { vkDestroySamplerYcbcrConversion(g_dev, g_yconv, NULL); g_yconv = VK_NULL_HANDLE; }
    g_ydset_bound_view = VK_NULL_HANDLE;
    g_ypipeline_ok = 0;
}

// vk_dmabuf_release_prev tears down the previous zero-copy frame's VkImage/
// memory/view and calls its release_fn (freeing the decoder's AVFrame ref,
// letting VAAPI reclaim that surface). Safe to call once the caller has
// confirmed (via fence wait) that no in-flight command buffer references
// these anymore -- see the call site in vk_render_frame_dmabuf.
static void vk_dmabuf_release_prev(void) {
    if (g_dmabuf_prev_view) { vkDestroyImageView(g_dev, g_dmabuf_prev_view, NULL); g_dmabuf_prev_view = VK_NULL_HANDLE; }
    if (g_dmabuf_prev_img)  { vkDestroyImage(g_dev, g_dmabuf_prev_img, NULL);       g_dmabuf_prev_img  = VK_NULL_HANDLE; }
    if (g_dmabuf_prev_mem)  { vkFreeMemory(g_dev, g_dmabuf_prev_mem, NULL);         g_dmabuf_prev_mem  = VK_NULL_HANDLE; }
    if (g_dmabuf_prev_release_fn) {
        g_dmabuf_prev_release_fn(g_dmabuf_prev_release_ctx);
        g_dmabuf_prev_release_fn  = NULL;
        g_dmabuf_prev_release_ctx = NULL;
    }
}

#define VKOV_MUTEX_DECL static pthread_mutex_t g_hud_mu = PTHREAD_MUTEX_INITIALIZER;
#define VKOV_LOCK()     pthread_mutex_lock(&g_hud_mu)
#define VKOV_UNLOCK()   pthread_mutex_unlock(&g_hud_mu)
#include "vk_overlay_common.h"

// ─── Wayland menu holes ───────────────────────────────────────────────────────
// X11 cuts menus out of the child window's shape; a Wayland subsurface has no
// shape, so the holes are cleared to transparent black in the swapchain image
// (premultiplied alpha). Swapchain pixels; written by the CGO thread
// (vk_video_set_holes), read by the render thread.
#define VK_WL_MAX_HOLES 1024
static pthread_mutex_t g_wlh_mu = PTHREAD_MUTEX_INITIALIZER;
static VkClearRect     g_wlh[VK_WL_MAX_HOLES];
static int             g_wlh_n = 0;

static int vk_wl_holes_drawable(void) { return g_is_wl && g_wl_alpha && g_ycbcr_supported; }

// Records the hole clears; must be called inside dynamic rendering on the
// swapchain image.
static void vk_wl_record_holes(VkCommandBuffer cb) {
    if (!vk_wl_holes_drawable()) return;
    static VkClearRect rects[VK_WL_MAX_HOLES]; // render thread only
    int n = 0;
    pthread_mutex_lock(&g_wlh_mu);
    int sw = (int)g_swap_ext.width, sh = (int)g_swap_ext.height;
    for (int i = 0; i < g_wlh_n; i++) {
        // vkCmdClearAttachments rects must lie inside the render area.
        int x0 = g_wlh[i].rect.offset.x, y0 = g_wlh[i].rect.offset.y;
        int x1 = x0 + (int)g_wlh[i].rect.extent.width, y1 = y0 + (int)g_wlh[i].rect.extent.height;
        if (x0 < 0) x0 = 0;
        if (y0 < 0) y0 = 0;
        if (x1 > sw) x1 = sw;
        if (y1 > sh) y1 = sh;
        if (x1 <= x0 || y1 <= y0) continue;
        rects[n].rect = (VkRect2D){ {x0, y0}, {(uint32_t)(x1 - x0), (uint32_t)(y1 - y0)} };
        rects[n].baseArrayLayer = 0;
        rects[n].layerCount = 1;
        n++;
    }
    pthread_mutex_unlock(&g_wlh_mu);
    if (n == 0) return;
    VkClearAttachment ca = { VK_IMAGE_ASPECT_COLOR_BIT, 0, { .color = {{0, 0, 0, 0}} } };
    vkCmdClearAttachments(cb, 1, &ca, (uint32_t)n, rects);
}

static int vk_wl_has_holes(void) {
    pthread_mutex_lock(&g_wlh_mu);
    int n = g_wlh_n;
    pthread_mutex_unlock(&g_wlh_mu);
    return n > 0;
}

// vk_render_frame_dmabuf — zero-copy counterpart to vk_render_frame: imports
// the caller's dma-buf as a VkImage and samples it directly into the
// swapchain instead of blitting an uploaded RGBA staging texture. Takes
// ownership of f->fd and f->release_ctx/release_fn regardless of outcome
// (matches vk_video_try_submit_dmabuf's contract) -- callers must not touch
// either afterward.
static int vk_render_frame_dmabuf(DmabufFrame *f) {
    if (!g_dev || !g_swap) { close(f->fd); if (f->release_fn) f->release_fn(f->release_ctx); return 0; }
    int want_model = f->is_p010 ? 2 : (atomic_load(&g_nv12_submit_bt709) ? 1 : 0);
    if (g_ypipeline_ok > 0 && (g_yconv_p010 != f->is_p010 || g_yconv_model != want_model)) {
        vkDeviceWaitIdle(g_dev);
        vk_nv12_destroy_image();
        vk_ycbcr_destroy_pipeline();
    }
    if (!g_ypipeline_ok) {
        g_yconv_p010 = f->is_p010;
        g_yconv_model = want_model;
    }
    if (!vk_ycbcr_ensure_pipeline()) {
        // Pipeline creation failed for a reason vk_create_device's
        // extension check couldn't catch (e.g. an unexpected format/
        // modifier combination on some other GPU) -- disable the
        // zero-copy path for the rest of this session so deliver_frame
        // falls back to the CPU path on every subsequent frame instead of
        // silently dropping frames forever (vk_video_zerocopy_supported()
        // is what it checks before ever calling here again).
        g_zerocopy_supported = 0;
        close(f->fd); if (f->release_fn) f->release_fn(f->release_ctx);
        return 0;
    }
    char dbg[128];

    uint32_t img_idx = 0;
    g_render_stage = 3;
    VkResult res = vkAcquireNextImageKHR(g_dev, g_swap, 3000000000ULL,
                                          g_img_sem, VK_NULL_HANDLE, &img_idx);
    if (res == VK_ERROR_OUT_OF_DATE_KHR) {
        g_render_stage = 7; vk_recreate_swapchain(); g_render_stage = 1;
        close(f->fd); if (f->release_fn) f->release_fn(f->release_ctx);
        return 0;
    }
    if (res != VK_SUCCESS && res != VK_SUBOPTIMAL_KHR) {
        snprintf(dbg, sizeof(dbg), "AcquireNextImage (dmabuf) failed res=%d", (int)res);
        goVKLog(dbg, 2);
        g_render_stage = 1;
        close(f->fd); if (f->release_fn) f->release_fn(f->release_ctx);
        return 0;
    }

    g_render_stage = 4;
    VkResult fence_res = vkWaitForFences(g_dev, 1, &g_fence, VK_TRUE, 2000000000ULL);
    if (fence_res == VK_TIMEOUT) {
        goVKLog("WaitForFences TIMEOUT 2s (dmabuf path) — GPU hang?", 2);
        vkResetFences(g_dev, 1, &g_fence);
        g_render_stage = 1;
        close(f->fd); if (f->release_fn) f->release_fn(f->release_ctx);
        return 0;
    }
    vkResetFences(g_dev, 1, &g_fence);

    // The fence wait above just confirmed the PREVIOUS zero-copy frame's
    // GPU read has fully retired -- safe to tear it down now (this frame's
    // own resources become "prev" further down, released on the call after
    // this one).
    vk_dmabuf_release_prev();

    // ---- import this frame's dma-buf as a VkImage ----
    VkFormat fmt = f->is_p010 ? VK_FORMAT_G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16
                              : VK_FORMAT_G8_B8R8_2PLANE_420_UNORM;
    VkSubresourceLayout planeLayouts[2] = {0};
    planeLayouts[0].offset = f->offset0; planeLayouts[0].rowPitch = f->pitch0;
    planeLayouts[1].offset = f->offset1; planeLayouts[1].rowPitch = f->pitch1;

    VkImageDrmFormatModifierExplicitCreateInfoEXT explicitInfo = {
        VK_STRUCTURE_TYPE_IMAGE_DRM_FORMAT_MODIFIER_EXPLICIT_CREATE_INFO_EXT
    };
    explicitInfo.drmFormatModifier = f->modifier;
    explicitInfo.drmFormatModifierPlaneCount = f->plane_count;
    explicitInfo.pPlaneLayouts = planeLayouts;

    VkExternalMemoryImageCreateInfo extMemImgInfo = {
        VK_STRUCTURE_TYPE_EXTERNAL_MEMORY_IMAGE_CREATE_INFO, &explicitInfo
    };
    extMemImgInfo.handleTypes = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT;

    VkImageCreateInfo ici = { VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO, &extMemImgInfo };
    ici.imageType = VK_IMAGE_TYPE_2D;
    ici.format = fmt;
    ici.extent = (VkExtent3D){ (uint32_t)f->surf_w, (uint32_t)f->surf_h, 1 };
    ici.mipLevels = 1; ici.arrayLayers = 1;
    ici.samples = VK_SAMPLE_COUNT_1_BIT;
    ici.tiling = VK_IMAGE_TILING_DRM_FORMAT_MODIFIER_EXT;
    ici.usage = VK_IMAGE_USAGE_SAMPLED_BIT;
    ici.sharingMode = VK_SHARING_MODE_EXCLUSIVE;
    ici.initialLayout = VK_IMAGE_LAYOUT_UNDEFINED;

    VkImage img = VK_NULL_HANDLE;
    if (vkCreateImage(g_dev, &ici, NULL, &img) != VK_SUCCESS) {
        goVKLog("vk_render_frame_dmabuf: vkCreateImage failed", 2);
        close(f->fd); if (f->release_fn) f->release_fn(f->release_ctx);
        g_render_stage = 1; return 0;
    }

    VkMemoryRequirements mr;
    vkGetImageMemoryRequirements(g_dev, img, &mr);
    VkPhysicalDeviceMemoryProperties mp;
    vkGetPhysicalDeviceMemoryProperties(g_pdev, &mp);
    uint32_t memType = vk_find_mem(&mp, mr.memoryTypeBits, 0);
    if (memType == UINT32_MAX) {
        goVKLog("vk_render_frame_dmabuf: no compatible memory type", 2);
        vkDestroyImage(g_dev, img, NULL);
        close(f->fd); if (f->release_fn) f->release_fn(f->release_ctx);
        g_render_stage = 1; return 0;
    }

    VkImportMemoryFdInfoKHR importInfo = { VK_STRUCTURE_TYPE_IMPORT_MEMORY_FD_INFO_KHR };
    importInfo.handleType = VK_EXTERNAL_MEMORY_HANDLE_TYPE_DMA_BUF_BIT_EXT;
    importInfo.fd = f->fd;
    VkMemoryDedicatedAllocateInfo dedicated = { VK_STRUCTURE_TYPE_MEMORY_DEDICATED_ALLOCATE_INFO, &importInfo };
    dedicated.image = img;
    VkMemoryAllocateInfo mai = { VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, &dedicated };
    mai.allocationSize = mr.size;
    mai.memoryTypeIndex = memType;

    VkDeviceMemory mem = VK_NULL_HANDLE;
    VkResult mres = vkAllocateMemory(g_dev, &mai, NULL, &mem);
    if (mres != VK_SUCCESS) {
        // Import failed -- per VkImportMemoryFdInfoKHR semantics ownership
        // only transfers on success, so we still own f->fd here.
        snprintf(dbg, sizeof(dbg), "vk_render_frame_dmabuf: vkAllocateMemory (import) failed res=%d", (int)mres);
        goVKLog(dbg, 2);
        vkDestroyImage(g_dev, img, NULL);
        close(f->fd); if (f->release_fn) f->release_fn(f->release_ctx);
        g_render_stage = 1; return 0;
    }
    // Import succeeded: the driver now owns f->fd (spec: "the application
    // must not perform any operations on the file descriptor after a
    // successful import") -- do not close it ourselves from here on.

    if (vkBindImageMemory(g_dev, img, mem, 0) != VK_SUCCESS) {
        goVKLog("vk_render_frame_dmabuf: vkBindImageMemory failed", 2);
        vkFreeMemory(g_dev, mem, NULL);
        vkDestroyImage(g_dev, img, NULL);
        if (f->release_fn) f->release_fn(f->release_ctx);
        g_render_stage = 1; return 0;
    }

    VkSamplerYcbcrConversionInfo convInfo = { VK_STRUCTURE_TYPE_SAMPLER_YCBCR_CONVERSION_INFO };
    convInfo.conversion = g_yconv;
    VkImageViewCreateInfo viewCI = { VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, &convInfo };
    viewCI.image = img;
    viewCI.viewType = VK_IMAGE_VIEW_TYPE_2D;
    viewCI.format = fmt;
    viewCI.subresourceRange.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
    viewCI.subresourceRange.levelCount = 1;
    viewCI.subresourceRange.layerCount = 1;
    VkImageView view = VK_NULL_HANDLE;
    if (vkCreateImageView(g_dev, &viewCI, NULL, &view) != VK_SUCCESS) {
        goVKLog("vk_render_frame_dmabuf: vkCreateImageView failed", 2);
        vkFreeMemory(g_dev, mem, NULL);
        vkDestroyImage(g_dev, img, NULL);
        if (f->release_fn) f->release_fn(f->release_ctx);
        g_render_stage = 1; return 0;
    }

    VkDescriptorImageInfo imgInfo = { VK_NULL_HANDLE, view, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL };
    VkWriteDescriptorSet write = { VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET };
    write.dstSet = g_ydset; write.dstBinding = 0; write.descriptorCount = 1;
    write.descriptorType = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER;
    write.pImageInfo = &imgInfo;
    vkUpdateDescriptorSets(g_dev, 1, &write, 0, NULL);
    g_ydset_bound_view = VK_NULL_HANDLE; // NV12 path must re-point g_ydset

    // ---- record + submit + present ----
    vkResetCommandBuffer(g_cmdbuf, 0);
    VkCommandBufferBeginInfo bi = { VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO };
    bi.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
    vkBeginCommandBuffer(g_cmdbuf, &bi);

    // Queue-family-ownership acquire: this image was produced entirely
    // outside Vulkan (VAAPI), so it starts life owned by
    // VK_QUEUE_FAMILY_FOREIGN_EXT and must be formally transferred to our
    // queue family before use -- a barrier-only operation, no semaphore
    // needed (the actual GPU-work sync already happened via vaSyncSurface
    // on the CPU before this fd ever reached us).
    {
        VkImageMemoryBarrier b = { VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER };
        b.oldLayout = VK_IMAGE_LAYOUT_UNDEFINED;
        b.newLayout = VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL;
        b.srcQueueFamilyIndex = VK_QUEUE_FAMILY_FOREIGN_EXT;
        b.dstQueueFamilyIndex = g_qfam;
        b.image = img;
        b.subresourceRange.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
        b.subresourceRange.levelCount = 1;
        b.subresourceRange.layerCount = 1;
        b.srcAccessMask = 0;
        b.dstAccessMask = VK_ACCESS_SHADER_READ_BIT;
        vkCmdPipelineBarrier(g_cmdbuf, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT,
                              0, 0, NULL, 0, NULL, 1, &b);
    }

    // Overlay textures (Net Graph HUD) upload here: transfers are not valid
    // inside the rendering pass below.
    int draw_hud = vk_hud_maybe_upload_cmds(g_cmdbuf);
    vk_aivision_maybe_upload_cmds(g_cmdbuf);

    vk_image_barrier(g_cmdbuf, g_swap_imgs[img_idx],
        VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL,
        0, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
        VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT);

    int sw = (int)g_swap_ext.width, sh = (int)g_swap_ext.height;
    int fw = f->vis_w, fh = f->vis_h;
    float fa = display_aspect(fw, fh);
    float wa = (float)sw / (float)(sh ? sh : 1);
    int dx = 0, dy = 0, dw = sw, dh = sh;
    if (fa > wa) { dh = (int)(sw / fa + 0.5f); dy = (sh - dh) / 2; }
    else         { dw = (int)(sh * fa + 0.5f); dx = (sw - dw) / 2; }

    VkRenderingAttachmentInfo colorAtt = { VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO };
    colorAtt.imageView = g_swap_views[img_idx];
    colorAtt.imageLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
    colorAtt.loadOp = VK_ATTACHMENT_LOAD_OP_CLEAR;
    colorAtt.storeOp = VK_ATTACHMENT_STORE_OP_STORE;
    colorAtt.clearValue.color = (VkClearColorValue){{0,0,0,1}};

    VkRenderingInfo renderInfo = { VK_STRUCTURE_TYPE_RENDERING_INFO };
    renderInfo.renderArea = (VkRect2D){ {0,0}, g_swap_ext };
    renderInfo.layerCount = 1;
    renderInfo.colorAttachmentCount = 1;
    renderInfo.pColorAttachments = &colorAtt;
    vkCmdBeginRendering(g_cmdbuf, &renderInfo);

    VkViewport vp = { (float)dx, (float)dy, (float)dw, (float)dh, 0.0f, 1.0f };
    VkRect2D scissor = { {dx, dy}, {(uint32_t)dw, (uint32_t)dh} };
    vkCmdSetViewport(g_cmdbuf, 0, 1, &vp);
    vkCmdSetScissor(g_cmdbuf, 0, 1, &scissor);

    vkCmdBindPipeline(g_cmdbuf, VK_PIPELINE_BIND_POINT_GRAPHICS, g_ypipeline);
    vkCmdBindDescriptorSets(g_cmdbuf, VK_PIPELINE_BIND_POINT_GRAPHICS, g_yplayout, 0, 1, &g_ydset, 0, NULL);
    float uvScale[2] = {
        f->surf_w > 0 ? (float)f->vis_w / (float)f->surf_w : 1.0f,
        f->surf_h > 0 ? (float)f->vis_h / (float)f->surf_h : 1.0f,
    };
    vkCmdPushConstants(g_cmdbuf, g_yplayout, VK_SHADER_STAGE_VERTEX_BIT, 0, sizeof(uvScale), uvScale);
    vkCmdDraw(g_cmdbuf, 3, 1, 0, 0);

    vk_aivision_record_draw(g_cmdbuf, f->vis_w, f->vis_h);
    if (draw_hud) vk_hud_record_draw(g_cmdbuf, f->vis_w, f->vis_h);

    vk_wl_record_holes(g_cmdbuf);
    vkCmdEndRendering(g_cmdbuf);

    vk_image_barrier(g_cmdbuf, g_swap_imgs[img_idx],
        VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
        VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, 0,
        VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT);

    vkEndCommandBuffer(g_cmdbuf);

    VkPipelineStageFlags wait_stage = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
    VkSubmitInfo si = { VK_STRUCTURE_TYPE_SUBMIT_INFO };
    si.waitSemaphoreCount = 1; si.pWaitSemaphores = &g_img_sem; si.pWaitDstStageMask = &wait_stage;
    si.commandBufferCount = 1; si.pCommandBuffers = &g_cmdbuf;
    si.signalSemaphoreCount = 1; si.pSignalSemaphores = &g_rnd_sem;
    g_render_stage = 5;
    vkQueueSubmit(g_queue, 1, &si, g_fence);

    // This frame's resources become "prev" -- released on the NEXT call's
    // fence wait, once we know this submission has retired.
    g_dmabuf_prev_img  = img;
    g_dmabuf_prev_mem  = mem;
    g_dmabuf_prev_view = view;
    g_dmabuf_prev_release_ctx = f->release_ctx;
    g_dmabuf_prev_release_fn  = f->release_fn;

    VkPresentInfoKHR pi = { VK_STRUCTURE_TYPE_PRESENT_INFO_KHR };
    pi.waitSemaphoreCount = 1; pi.pWaitSemaphores = &g_rnd_sem;
    pi.swapchainCount = 1; pi.pSwapchains = &g_swap; pi.pImageIndices = &img_idx;
    g_render_stage = 6;
    phase_probe_before_commit();
    res = vkQueuePresentKHR(g_queue, &pi);
    phase_probe_after_commit();
    g_render_stage = 1;
    if (res == VK_ERROR_OUT_OF_DATE_KHR || res == VK_SUBOPTIMAL_KHR) {
        g_render_stage = 7; vk_recreate_swapchain(); g_render_stage = 1;
        return 1;
    }
    if (res != VK_SUCCESS) {
        snprintf(dbg, sizeof(dbg), "QueuePresent (dmabuf) failed res=%d", (int)res);
        goVKLog(dbg, 2);
    }
    return (res == VK_SUCCESS) ? 1 : 0;
}

// vk_video_try_submit_dmabuf — zero-copy counterpart to vk_video_try_submit.
// On success (return 1), ownership of `fd` and of (release_ctx, release_fn)
// transfers to this module: it will eventually either import `fd` into a
// VkImage (closing it per vkAllocateMemory's dma-buf-import contract) or
// close it directly on a fallback/drop path, and will call
// release_fn(release_ctx) exactly once, once the corresponding GPU read (if
// any) has retired. On failure (return 0, e.g. renderer not active), the
// caller keeps ownership of both and must release them itself.
int vk_video_try_submit_dmabuf_fmt(int fd, uint64_t modifier, int surf_w, int surf_h,
                                    int vis_w, int vis_h, uint32_t plane_count,
                                    uint32_t offset0, uint32_t pitch0,
                                    uint32_t offset1, uint32_t pitch1,
                                    int is_p010,
                                    void *release_ctx, void (*release_fn)(void*)) {
    if (!atomic_load(&g_active)) return 0;
    pthread_mutex_lock(&g_mu);
    if (!atomic_load(&g_active)) { pthread_mutex_unlock(&g_mu); return 0; }

    // Drop-on-full: a previous zero-copy frame the render thread hasn't
    // picked up yet gets released right here instead of leaking its fd/ref.
    if (g_dmabuf_ready) {
        close(g_dmabuf_pending.fd);
        if (g_dmabuf_pending.release_fn) g_dmabuf_pending.release_fn(g_dmabuf_pending.release_ctx);
    }
    g_ready = 0; // only one of {RGBA, dma-buf, NV12} frame modes is live at a time
    g_nv12_ready = 0;

    g_dmabuf_pending.fd          = fd;
    g_dmabuf_pending.modifier    = modifier;
    g_dmabuf_pending.surf_w      = surf_w;
    g_dmabuf_pending.surf_h      = surf_h;
    g_dmabuf_pending.vis_w       = vis_w;
    g_dmabuf_pending.vis_h       = vis_h;
    g_dmabuf_pending.plane_count = plane_count;
    g_dmabuf_pending.offset0     = offset0;
    g_dmabuf_pending.pitch0      = pitch0;
    g_dmabuf_pending.offset1     = offset1;
    g_dmabuf_pending.pitch1      = pitch1;
    g_dmabuf_pending.is_p010     = is_p010 ? 1 : 0;
    g_dmabuf_pending.release_ctx = release_ctx;
    g_dmabuf_pending.release_fn  = release_fn;
    g_dmabuf_ready = 1;
    g_submitted++;
    pthread_mutex_unlock(&g_mu);
    if (g_pipe_w >= 0) pipe_wake(g_pipe_w, 1);
    return 1;
}

int vk_video_try_submit_dmabuf(int fd, uint64_t modifier, int surf_w, int surf_h,
                                int vis_w, int vis_h, uint32_t plane_count,
                                uint32_t offset0, uint32_t pitch0,
                                uint32_t offset1, uint32_t pitch1,
                                void *release_ctx, void (*release_fn)(void*)) {
    return vk_video_try_submit_dmabuf_fmt(fd, modifier, surf_w, surf_h, vis_w, vis_h,
                                          plane_count, offset0, pitch0, offset1, pitch1,
                                          0, release_ctx, release_fn);
}

// vk_video_zerocopy_supported lets moonlight_cgo_linux.go check, before
// doing any VAAPI mapping/export work, whether this renderer's device/
// instance actually support the zero-copy path (see vk_create_device) --
// avoids wasted vaExportSurfaceHandle calls when it doesn't.
int vk_video_zerocopy_supported(void) { return g_zerocopy_supported; }

// ─── NV12 upload render path ─────────────────────────────────────────────────
// For frames that aren't dma-buf exportable (NVDEC/CUDA on NVIDIA, software
// decode): the decoder hands over system-memory NV12, we copy it into the
// staging buffer, vkCmdCopyBufferToImage into a persistent multi-planar
// NV12 image, and sample that through the same VkSamplerYcbcrConversion
// pipeline as the dma-buf path -- YCbCr->RGB, scaling and letterboxing all
// on the GPU. Compared with the RGBA path this skips sws_scale NV12->RGBA on
// the CPU (~13ms/frame at 2560x1600), the per-pixel R/B swizzle loop, and
// moves 2.7x less data per frame (12 vs 32 bits/pixel).

static VkImage        g_nv12_img  = VK_NULL_HANDLE;
static VkDeviceMemory g_nv12_mem  = VK_NULL_HANDLE;
static VkImageView    g_nv12_view = VK_NULL_HANDLE;
static int            g_nv12_img_w = 0, g_nv12_img_h = 0, g_nv12_img_p010 = 0;

static size_t nv12_uv_offset(int w, int h, int bps) {
    return ((size_t)w * (size_t)bps * (size_t)h + 15) & ~(size_t)15;
}
static size_t nv12_total_size(int w, int h, int bps) {
    size_t cw = (size_t)(w + 1) / 2, ch = (size_t)(h + 1) / 2;
    return nv12_uv_offset(w, h, bps) + cw * 2 * (size_t)bps * ch;
}

static void vk_nv12_destroy_image(void) {
    if (g_nv12_view) { vkDestroyImageView(g_dev, g_nv12_view, NULL); g_nv12_view = VK_NULL_HANDLE; }
    if (g_nv12_img)  { vkDestroyImage(g_dev, g_nv12_img, NULL);     g_nv12_img  = VK_NULL_HANDLE; }
    if (g_nv12_mem)  { vkFreeMemory(g_dev, g_nv12_mem, NULL);       g_nv12_mem  = VK_NULL_HANDLE; }
    g_nv12_img_w = g_nv12_img_h = g_nv12_img_p010 = 0;
    g_ydset_bound_view = VK_NULL_HANDLE;
}

// Caller must have waited g_fence (no in-flight work references the old image).
static int vk_nv12_ensure_image(int w, int h, int is_p010) {
    if (g_nv12_img && g_nv12_img_w == w && g_nv12_img_h == h && g_nv12_img_p010 == is_p010) return 1;
    vk_nv12_destroy_image();

    VkFormat fmt = is_p010 ? VK_FORMAT_G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16
                           : VK_FORMAT_G8_B8R8_2PLANE_420_UNORM;
    VkImageCreateInfo ici = { VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO };
    ici.imageType = VK_IMAGE_TYPE_2D;
    ici.format = fmt;
    // 4:2:0 multi-planar images need even extents; the padding row/col is
    // cropped off by the draw's UV scale.
    ici.extent = (VkExtent3D){ (uint32_t)((w + 1) & ~1), (uint32_t)((h + 1) & ~1), 1 };
    ici.mipLevels = 1; ici.arrayLayers = 1;
    ici.samples = VK_SAMPLE_COUNT_1_BIT;
    ici.tiling = VK_IMAGE_TILING_OPTIMAL;
    ici.usage = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT;
    ici.sharingMode = VK_SHARING_MODE_EXCLUSIVE;
    ici.initialLayout = VK_IMAGE_LAYOUT_UNDEFINED;
    if (vkCreateImage(g_dev, &ici, NULL, &g_nv12_img) != VK_SUCCESS) {
        goVKLog("vk_nv12_ensure_image: vkCreateImage failed", 2);
        g_nv12_img = VK_NULL_HANDLE; return 0;
    }
    VkMemoryRequirements mr;
    vkGetImageMemoryRequirements(g_dev, g_nv12_img, &mr);
    VkPhysicalDeviceMemoryProperties mp;
    vkGetPhysicalDeviceMemoryProperties(g_pdev, &mp);
    uint32_t mi = vk_find_mem(&mp, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
    if (mi == UINT32_MAX) { vk_nv12_destroy_image(); return 0; }
    VkMemoryAllocateInfo mai = { VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO };
    mai.allocationSize = mr.size; mai.memoryTypeIndex = mi;
    if (vkAllocateMemory(g_dev, &mai, NULL, &g_nv12_mem) != VK_SUCCESS) {
        g_nv12_mem = VK_NULL_HANDLE; vk_nv12_destroy_image(); return 0;
    }
    if (vkBindImageMemory(g_dev, g_nv12_img, g_nv12_mem, 0) != VK_SUCCESS) { vk_nv12_destroy_image(); return 0; }

    VkSamplerYcbcrConversionInfo convInfo = { VK_STRUCTURE_TYPE_SAMPLER_YCBCR_CONVERSION_INFO };
    convInfo.conversion = g_yconv;
    VkImageViewCreateInfo viewCI = { VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, &convInfo };
    viewCI.image = g_nv12_img;
    viewCI.viewType = VK_IMAGE_VIEW_TYPE_2D;
    viewCI.format = fmt;
    viewCI.subresourceRange.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
    viewCI.subresourceRange.levelCount = 1;
    viewCI.subresourceRange.layerCount = 1;
    if (vkCreateImageView(g_dev, &viewCI, NULL, &g_nv12_view) != VK_SUCCESS) {
        g_nv12_view = VK_NULL_HANDLE; vk_nv12_destroy_image(); return 0;
    }
    g_nv12_img_w = w; g_nv12_img_h = h; g_nv12_img_p010 = is_p010;
    char msg[96];
    snprintf(msg, sizeof(msg), "vk: %s upload image ready %dx%d", is_p010 ? "P010" : "NV12", w, h);
    goVKLog(msg, 0);
    return 1;
}

static int vk_render_frame_nv12(const Nv12Buf *fb) {
    if (!g_dev || !g_swap) return 0;
    char dbg[128];
    int fw = fb->w, fh = fb->h;
    int bps = fb->is_p010 ? 2 : 1;
    size_t total = nv12_total_size(fw, fh, bps);

    // Wait for the previous submission FIRST: it may still be reading the
    // staging buffer / NV12 image / descriptor set we're about to touch.
    g_render_stage = 4;
    if (vkWaitForFences(g_dev, 1, &g_fence, VK_TRUE, 2000000000ULL) == VK_TIMEOUT) {
        goVKLog("WaitForFences TIMEOUT 2s (nv12 path) — GPU hang?", 2);
        g_render_stage = 1; return 0;
    }
    // Any dma-buf frame deferred from a previous mode switch is retired now.
    vk_dmabuf_release_prev();

    // A stream with a different YCbCr matrix or bit depth than the pipeline was
    // built for (P010 is BT.2020, PyroWave BT.709, 8-bit H.26x/AV1 BT.601):
    // rebuild the conversion. Nothing is in flight after the fence wait above.
    int want_model = fb->is_p010 ? 2 : (fb->bt709 ? 1 : 0);
    if (g_ypipeline_ok > 0 && (g_yconv_p010 != fb->is_p010 || g_yconv_model != want_model)) {
        vk_nv12_destroy_image();
        vk_ycbcr_destroy_pipeline();
    }
    if (!g_ypipeline_ok) {
        g_yconv_p010 = fb->is_p010;
        g_yconv_model = want_model;
    }
    if (!vk_ycbcr_ensure_pipeline()) {
        if (fb->is_p010) g_p010_supported = 0; else g_nv12_supported = 0;
        g_render_stage = 1; return 0;
    }

    g_render_stage = 2;
    if (!vk_ensure_staging(total))                  { g_render_stage = 1; return 0; }
    if (!vk_nv12_ensure_image(fw, fh, fb->is_p010)) { g_render_stage = 1; return 0; }
    memcpy(g_stage_ptr, fb->p, total);

    // The dma-buf path repoints g_ydset every frame; re-point it here
    // whenever it isn't already at our persistent view.
    if (g_ydset_bound_view != g_nv12_view) {
        VkDescriptorImageInfo imgInfo = { VK_NULL_HANDLE, g_nv12_view, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL };
        VkWriteDescriptorSet write = { VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET };
        write.dstSet = g_ydset; write.dstBinding = 0; write.descriptorCount = 1;
        write.descriptorType = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER;
        write.pImageInfo = &imgInfo;
        vkUpdateDescriptorSets(g_dev, 1, &write, 0, NULL);
        g_ydset_bound_view = g_nv12_view;
    }

    uint32_t img_idx = 0;
    g_render_stage = 3;
    double t0 = mono_sec();
    VkResult res = vkAcquireNextImageKHR(g_dev, g_swap, 3000000000ULL, g_img_sem, VK_NULL_HANDLE, &img_idx);
    double dt = mono_sec() - t0;
    if (dt > 0.1) {
        snprintf(dbg, sizeof(dbg), "SLOW AcquireNextImage (nv12) %.0f ms res=%d", dt * 1000.0, (int)res);
        goVKLog(dbg, 1);
    }
    if (res == VK_ERROR_OUT_OF_DATE_KHR) {
        g_render_stage = 7; vk_recreate_swapchain(); g_render_stage = 1; return 0;
    }
    if (res != VK_SUCCESS && res != VK_SUBOPTIMAL_KHR) {
        snprintf(dbg, sizeof(dbg), "AcquireNextImage (nv12) failed res=%d", (int)res);
        goVKLog(dbg, 2);
        g_render_stage = 1; return 0;
    }
    // Reset only once we're certain to submit (an early return above must
    // leave the fence signaled, or the next wait would hang for 2s).
    vkResetFences(g_dev, 1, &g_fence);

    vkResetCommandBuffer(g_cmdbuf, 0);
    VkCommandBufferBeginInfo bi = { VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO };
    bi.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
    vkBeginCommandBuffer(g_cmdbuf, &bi);

    // Whole image is overwritten -- UNDEFINED discards the old contents.
    vk_image_barrier(g_cmdbuf, g_nv12_img,
        VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        0, VK_ACCESS_TRANSFER_WRITE_BIT,
        VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT);
    VkBufferImageCopy bic[2];
    memset(bic, 0, sizeof(bic));
    bic[0].bufferOffset = 0;
    bic[0].bufferRowLength = (uint32_t)fw;
    bic[0].bufferImageHeight = (uint32_t)fh;
    bic[0].imageSubresource.aspectMask = VK_IMAGE_ASPECT_PLANE_0_BIT;
    bic[0].imageSubresource.layerCount = 1;
    bic[0].imageExtent = (VkExtent3D){ (uint32_t)fw, (uint32_t)fh, 1 };
    uint32_t cw = (uint32_t)(fw + 1) / 2, ch = (uint32_t)(fh + 1) / 2;
    bic[1].bufferOffset = nv12_uv_offset(fw, fh, bps);
    bic[1].bufferRowLength = cw;   // in R8G8 (NV12) or R16G16 (P010) texels
    bic[1].bufferImageHeight = ch;
    bic[1].imageSubresource.aspectMask = VK_IMAGE_ASPECT_PLANE_1_BIT;
    bic[1].imageSubresource.layerCount = 1;
    bic[1].imageExtent = (VkExtent3D){ cw, ch, 1 };
    vkCmdCopyBufferToImage(g_cmdbuf, g_stage_buf, g_nv12_img, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 2, bic);
    vk_image_barrier(g_cmdbuf, g_nv12_img,
        VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL,
        VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT,
        VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT);

    // Overlay textures (Net Graph HUD, AI Vision) upload outside the pass.
    int draw_hud = vk_hud_maybe_upload_cmds(g_cmdbuf);
    vk_aivision_maybe_upload_cmds(g_cmdbuf);

    vk_image_barrier(g_cmdbuf, g_swap_imgs[img_idx],
        VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL,
        0, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
        VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT);

    int sw = (int)g_swap_ext.width, sh = (int)g_swap_ext.height;
    float fa = display_aspect(fw, fh);
    float wa = (float)sw / (float)(sh ? sh : 1);
    int dx = 0, dy = 0, dw = sw, dh = sh;
    if (fa > wa) { dh = (int)(sw / fa + 0.5f); dy = (sh - dh) / 2; }
    else         { dw = (int)(sh * fa + 0.5f); dx = (sw - dw) / 2; }
    vk_store_video_dest(dx, dy, dw, dh, sw, sh);

    VkRenderingAttachmentInfo colorAtt = { VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO };
    colorAtt.imageView = g_swap_views[img_idx];
    colorAtt.imageLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
    colorAtt.loadOp = VK_ATTACHMENT_LOAD_OP_CLEAR;
    colorAtt.storeOp = VK_ATTACHMENT_STORE_OP_STORE;
    colorAtt.clearValue.color = (VkClearColorValue){{0,0,0,1}};
    VkRenderingInfo renderInfo = { VK_STRUCTURE_TYPE_RENDERING_INFO };
    renderInfo.renderArea = (VkRect2D){ {0,0}, g_swap_ext };
    renderInfo.layerCount = 1;
    renderInfo.colorAttachmentCount = 1;
    renderInfo.pColorAttachments = &colorAtt;
    vkCmdBeginRendering(g_cmdbuf, &renderInfo);

    VkViewport vp = { (float)dx, (float)dy, (float)dw, (float)dh, 0.0f, 1.0f };
    VkRect2D scissor = { {dx, dy}, {(uint32_t)dw, (uint32_t)dh} };
    vkCmdSetViewport(g_cmdbuf, 0, 1, &vp);
    vkCmdSetScissor(g_cmdbuf, 0, 1, &scissor);
    vkCmdBindPipeline(g_cmdbuf, VK_PIPELINE_BIND_POINT_GRAPHICS, g_ypipeline);
    vkCmdBindDescriptorSets(g_cmdbuf, VK_PIPELINE_BIND_POINT_GRAPHICS, g_yplayout, 0, 1, &g_ydset, 0, NULL);
    float uvScale[2] = {
        (float)fw / (float)((fw + 1) & ~1),
        (float)fh / (float)((fh + 1) & ~1),
    };
    vkCmdPushConstants(g_cmdbuf, g_yplayout, VK_SHADER_STAGE_VERTEX_BIT, 0, sizeof(uvScale), uvScale);
    vkCmdDraw(g_cmdbuf, 3, 1, 0, 0);
    vk_aivision_record_draw(g_cmdbuf, fw, fh);
    if (draw_hud) vk_hud_record_draw(g_cmdbuf, fw, fh);
    vk_wl_record_holes(g_cmdbuf);
    vkCmdEndRendering(g_cmdbuf);

    vk_image_barrier(g_cmdbuf, g_swap_imgs[img_idx],
        VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
        VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, 0,
        VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT);
    vkEndCommandBuffer(g_cmdbuf);

    VkPipelineStageFlags wait_stage = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
    VkSubmitInfo si = { VK_STRUCTURE_TYPE_SUBMIT_INFO };
    si.waitSemaphoreCount = 1; si.pWaitSemaphores = &g_img_sem; si.pWaitDstStageMask = &wait_stage;
    si.commandBufferCount = 1; si.pCommandBuffers = &g_cmdbuf;
    si.signalSemaphoreCount = 1; si.pSignalSemaphores = &g_rnd_sem;
    g_render_stage = 5;
    vkQueueSubmit(g_queue, 1, &si, g_fence);

    VkPresentInfoKHR pi = { VK_STRUCTURE_TYPE_PRESENT_INFO_KHR };
    pi.waitSemaphoreCount = 1; pi.pWaitSemaphores = &g_rnd_sem;
    pi.swapchainCount = 1; pi.pSwapchains = &g_swap; pi.pImageIndices = &img_idx;
    g_render_stage = 6;
    t0 = mono_sec();
    phase_probe_before_commit();
    res = vkQueuePresentKHR(g_queue, &pi);
    phase_probe_after_commit();
    dt = mono_sec() - t0;
    if (dt > 0.1) {
        snprintf(dbg, sizeof(dbg), "SLOW QueuePresent (nv12) %.0f ms res=%d", dt * 1000.0, (int)res);
        goVKLog(dbg, 1);
    }
    g_render_stage = 1;
    if (res == VK_ERROR_OUT_OF_DATE_KHR || res == VK_SUBOPTIMAL_KHR) {
        g_render_stage = 7; vk_recreate_swapchain(); g_render_stage = 1;
        return 1;
    }
    if (res != VK_SUCCESS) {
        snprintf(dbg, sizeof(dbg), "QueuePresent (nv12) failed res=%d", (int)res);
        goVKLog(dbg, 2);
    }
    return (res == VK_SUCCESS) ? 1 : 0;
}

static void vk_ycbcr3_destroy_pipeline(void) {
    if (g_y3dpool)    { vkDestroyDescriptorPool(g_dev, g_y3dpool, NULL); g_y3dpool = VK_NULL_HANDLE; g_y3dset = VK_NULL_HANDLE; }
    if (g_y3pipeline) { vkDestroyPipeline(g_dev, g_y3pipeline, NULL); g_y3pipeline = VK_NULL_HANDLE; }
    if (g_y3playout)  { vkDestroyPipelineLayout(g_dev, g_y3playout, NULL); g_y3playout = VK_NULL_HANDLE; }
    if (g_y3dsl)      { vkDestroyDescriptorSetLayout(g_dev, g_y3dsl, NULL); g_y3dsl = VK_NULL_HANDLE; }
    if (g_y3sampler)  { vkDestroySampler(g_dev, g_y3sampler, NULL); g_y3sampler = VK_NULL_HANDLE; }
    if (g_y3conv)     { vkDestroySamplerYcbcrConversion(g_dev, g_y3conv, NULL); g_y3conv = VK_NULL_HANDLE; }
    g_y3dset_bound_view = VK_NULL_HANDLE;
    g_y3pipeline_ok = 0;
}

// ─── PyroWave GPU decode: device, decoder, ring image ────────────────────────

static void vk_pw_destroy_image(void) {
    if (g_pw_view) { vkDestroyImageView(g_dev, g_pw_view, NULL); g_pw_view = VK_NULL_HANDLE; }
    if (g_pw_img)  { vkDestroyImage(g_dev, g_pw_img, NULL);      g_pw_img  = VK_NULL_HANDLE; }
    if (g_pw_mem)  { vkFreeMemory(g_dev, g_pw_mem, NULL);        g_pw_mem  = VK_NULL_HANDLE; }
    g_y3dset_bound_view = VK_NULL_HANDLE;
    g_pw_img_inited = 0;
}

static void vk_pw_destroy_decoder(void) {
    if (g_pwdec) { pyrowave_decoder_destroy(g_pwdec); g_pwdec = NULL; }
    vk_pw_destroy_image();
    g_pw_w = g_pw_h = g_pw_c444 = g_pw_hdr = 0;
}

// vk_pw_init_device creates PyroWave's device on the renderer's VkDevice. Called once from
// vk_video_create after the device exists. Sets g_pw_gpu_ok.
static void vk_pw_init_device(void) {
    if (g_pwdev) return;
    g_pw_gpu_ok = 0;
    if (!g_feats_keep_valid || !g_ycbcr_supported) return;
    if (getenv("USBRIDGE_PYROWAVE_CPU")) return; // force the CPU-readback path
    VkFormatProperties fp;
    vkGetPhysicalDeviceFormatProperties(g_pdev, VK_FORMAT_G8_B8_R8_3PLANE_420_UNORM, &fp);
    VkFormatFeatureFlags need = VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT |
                                VK_FORMAT_FEATURE_COSITED_CHROMA_SAMPLES_BIT |
                                VK_FORMAT_FEATURE_SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER_BIT;
    if ((fp.optimalTilingFeatures & need) != need) return;
    VkImageFormatProperties ifp;
    if (vkGetPhysicalDeviceImageFormatProperties(g_pdev, VK_FORMAT_G8_B8_R8_3PLANE_420_UNORM, VK_IMAGE_TYPE_2D,
            VK_IMAGE_TILING_OPTIMAL, VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_STORAGE_BIT,
            VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT | VK_IMAGE_CREATE_EXTENDED_USAGE_BIT, &ifp) != VK_SUCCESS) return;

    static pyrowave_device_create_queue_info pq;
    pq = (pyrowave_device_create_queue_info){ g_queue, g_qfam, 0 };
    pyrowave_device_create_info pci;
    memset(&pci, 0, sizeof(pci));
    pci.GetInstanceProcAddr = vkGetInstanceProcAddr;
    pci.instance = g_inst;
    pci.physical_device = g_pdev;
    pci.device = g_dev;
    pci.instance_create_info = &g_ici_keep;
    pci.device_create_info = &g_dci_keep;
    pci.queue_info = &pq;
    pci.queue_info_count = 1;
    // PyroWave only records into the frame's command buffer from the render thread (and its own
    // creation-time uploads run there too); no other thread submits on the queue.
    pyrowave_result r = pyrowave_create_device(&pci, &g_pwdev);
    if (r != PYROWAVE_SUCCESS || !g_pwdev) {
        char msg[128];
        snprintf(msg, sizeof(msg), "pyrowave: pyrowave_create_device on the renderer's device failed (%d) -- CPU readback path", (int)r);
        goVKLog(msg, 1);
        g_pwdev = NULL;
        return;
    }
    pyrowave_device_set_queue_type(g_pwdev, VK_QUEUE_GRAPHICS_BIT);
    g_pw_gpu_ok = 1;
    goVKLog("pyrowave: GPU decode on the renderer's device (zero-copy)", 0);
}

// vk_pw_ensure (re)creates the decoder and the ring image for a stream size/format. Render thread only,
// after the previous frame's fence was waited.
static int vk_pw_ensure(int w, int h, int c444, int hdr) {
    if (g_pwdec && g_pw_w == w && g_pw_h == h && g_pw_c444 == c444 && g_pw_hdr == hdr) return 1;
    vk_pw_destroy_decoder();

    VkFormat img_fmt = vk_pw_format(c444, hdr);
    VkFormat plane_fmt = hdr ? VK_FORMAT_R16_UNORM : VK_FORMAT_R8_UNORM;

    pyrowave_decoder_create_info info;
    memset(&info, 0, sizeof(info));
    info.device = g_pwdev;
    info.width = w;
    info.height = h;
    info.chroma = c444 ? PYROWAVE_CHROMA_SUBSAMPLING_444 : PYROWAVE_CHROMA_SUBSAMPLING_420;
    info.fragment_path = false;
    if (pyrowave_decoder_create(&info, &g_pwdec) != PYROWAVE_SUCCESS || !g_pwdec) {
        g_pwdec = NULL;
        goVKLog("pyrowave: decoder create failed", 2);
        return 0;
    }

    VkImageCreateInfo ici = { VK_STRUCTURE_TYPE_IMAGE_CREATE_INFO };
    ici.flags = VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT | VK_IMAGE_CREATE_EXTENDED_USAGE_BIT;
    ici.imageType = VK_IMAGE_TYPE_2D;
    ici.format = img_fmt;
    ici.extent = (VkExtent3D){ (uint32_t)w, (uint32_t)h, 1 };
    ici.mipLevels = 1; ici.arrayLayers = 1; ici.samples = VK_SAMPLE_COUNT_1_BIT;
    ici.tiling = VK_IMAGE_TILING_OPTIMAL;
    ici.usage = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_STORAGE_BIT;
    ici.sharingMode = VK_SHARING_MODE_EXCLUSIVE;
    ici.initialLayout = VK_IMAGE_LAYOUT_UNDEFINED;
    if (vkCreateImage(g_dev, &ici, NULL, &g_pw_img) != VK_SUCCESS) { g_pw_img = VK_NULL_HANDLE; goto fail; }
    VkMemoryRequirements mr;
    vkGetImageMemoryRequirements(g_dev, g_pw_img, &mr);
    VkPhysicalDeviceMemoryProperties mp;
    vkGetPhysicalDeviceMemoryProperties(g_pdev, &mp);
    uint32_t mi = vk_find_mem(&mp, mr.memoryTypeBits, VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT);
    if (mi == UINT32_MAX) goto fail;
    VkMemoryAllocateInfo mai = { VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO };
    mai.allocationSize = mr.size; mai.memoryTypeIndex = mi;
    if (vkAllocateMemory(g_dev, &mai, NULL, &g_pw_mem) != VK_SUCCESS) { g_pw_mem = VK_NULL_HANDLE; goto fail; }
    if (vkBindImageMemory(g_dev, g_pw_img, g_pw_mem, 0) != VK_SUCCESS) goto fail;

    // Sampling view: the YCbCr conversion; usage restricted to SAMPLED (the image also has STORAGE).
    VkSamplerYcbcrConversionInfo convInfo = { VK_STRUCTURE_TYPE_SAMPLER_YCBCR_CONVERSION_INFO };
    convInfo.conversion = g_y3conv;
    VkImageViewUsageCreateInfo uci = { VK_STRUCTURE_TYPE_IMAGE_VIEW_USAGE_CREATE_INFO, &convInfo };
    uci.usage = VK_IMAGE_USAGE_SAMPLED_BIT;
    VkImageViewCreateInfo vci = { VK_STRUCTURE_TYPE_IMAGE_VIEW_CREATE_INFO, &uci };
    vci.image = g_pw_img;
    vci.viewType = VK_IMAGE_VIEW_TYPE_2D;
    vci.format = img_fmt;
    vci.subresourceRange.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
    vci.subresourceRange.levelCount = 1; vci.subresourceRange.layerCount = 1;
    if (vkCreateImageView(g_dev, &vci, NULL, &g_pw_view) != VK_SUCCESS) { g_pw_view = VK_NULL_HANDLE; goto fail; }

    for (int pl = 0; pl < 3; pl++) {
        pyrowave_image_view *v = &g_pw_bufs.planes[pl];
        memset(v, 0, sizeof(*v));
        v->image = g_pw_img;
        v->width = (uint32_t)w; v->height = (uint32_t)h;
        v->image_format = img_fmt;
        v->view_format = plane_fmt;
        v->aspect = (VkImageAspectFlagBits)(VK_IMAGE_ASPECT_PLANE_0_BIT << pl);
        v->swizzle = VK_COMPONENT_SWIZZLE_IDENTITY;
        v->layout = VK_IMAGE_LAYOUT_GENERAL;
    }
    g_pw_w = w; g_pw_h = h; g_pw_c444 = c444; g_pw_hdr = hdr;
    {
        char msg[128];
        snprintf(msg, sizeof(msg), "pyrowave: GPU decoder ready %dx%d %s%s (zero-copy)",
                 w, h, c444 ? "4:4:4" : "4:2:0", hdr ? " HDR10" : "");
        goVKLog(msg, 0);
    }
    return 1;
fail:
    goVKLog("pyrowave: ring image creation failed", 2);
    vk_pw_destroy_decoder();
    return 0;
}

static int vk_render_frame_pyrowave(const uint8_t *au, size_t aulen) {
    if (!g_dev || !g_swap || !g_pwdev) return 0;
    char dbg[160];

    // Wait for the previous submission FIRST: it may still be sampling the ring image.
    g_render_stage = 4;
    if (vkWaitForFences(g_dev, 1, &g_fence, VK_TRUE, 2000000000ULL) == VK_TIMEOUT) {
        goVKLog("WaitForFences TIMEOUT 2s (pyrowave path) -- GPU hang?", 2);
        g_render_stage = 1; return 0;
    }
    vk_dmabuf_release_prev();

    // BitstreamSequenceHeader (pyrowave_common.hpp): width-1 in bits 0..13, height-1 in 14..27,
    // `extended` in bit 31 of word 0; word 1: bit 26 = 4:4:4, bit 28 = PQ (HDR10), bit 30 = limited range.
    if (aulen < 8) { goVKLog("pyrowave: access unit too short", 1); g_render_stage = 1; return 0; }
    uint32_t w0 = (uint32_t)au[0] | (uint32_t)au[1] << 8 | (uint32_t)au[2] << 16 | (uint32_t)au[3] << 24;
    uint32_t w1 = (uint32_t)au[4] | (uint32_t)au[5] << 8 | (uint32_t)au[6] << 16 | (uint32_t)au[7] << 24;
    if (!(w0 >> 31)) { goVKLog("pyrowave: no sequence header", 1); g_render_stage = 1; return 0; }
    int fw = (int)(w0 & 0x3fff) + 1, fh = (int)((w0 >> 14) & 0x3fff) + 1;
    int c444 = (int)((w1 >> 26) & 1);
    int hdr  = (int)((w1 >> 28) & 1);
    int limited = (int)((w1 >> 30) & 1);
    if (!c444 && ((fw | fh) & 1)) { g_render_stage = 1; return 0; }

    if (!vk_ycbcr3_ensure_pipeline(limited, c444, hdr)) { g_pw_gpu_ok = 0; g_render_stage = 1; return 0; }
    g_render_stage = 2;
    if (!vk_pw_ensure(fw, fh, c444, hdr)) { g_render_stage = 1; return 0; }

    pyrowave_decoder_clear(g_pwdec); // anything queued belongs to a frame that never completed
    if (pyrowave_decoder_push_packet(g_pwdec, au, aulen) != PYROWAVE_SUCCESS) { g_render_stage = 1; return 0; }
    if (!pyrowave_decoder_decode_is_ready(g_pwdec, false)) { g_render_stage = 1; return 0; }

    if (g_y3dset_bound_view != g_pw_view) {
        VkDescriptorImageInfo imgInfo = { VK_NULL_HANDLE, g_pw_view, VK_IMAGE_LAYOUT_GENERAL };
        VkWriteDescriptorSet write = { VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET };
        write.dstSet = g_y3dset; write.dstBinding = 0; write.descriptorCount = 1;
        write.descriptorType = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER;
        write.pImageInfo = &imgInfo;
        vkUpdateDescriptorSets(g_dev, 1, &write, 0, NULL);
        g_y3dset_bound_view = g_pw_view;
    }

    uint32_t img_idx = 0;
    g_render_stage = 3;
    double t0 = mono_sec();
    VkResult res = vkAcquireNextImageKHR(g_dev, g_swap, 3000000000ULL, g_img_sem, VK_NULL_HANDLE, &img_idx);
    double dt = mono_sec() - t0;
    if (dt > 0.1) {
        snprintf(dbg, sizeof(dbg), "SLOW AcquireNextImage (pyrowave) %.0f ms res=%d", dt * 1000.0, (int)res);
        goVKLog(dbg, 1);
    }
    if (res == VK_ERROR_OUT_OF_DATE_KHR) {
        g_render_stage = 7; vk_recreate_swapchain(); g_render_stage = 1; return 0;
    }
    if (res != VK_SUCCESS && res != VK_SUBOPTIMAL_KHR) {
        snprintf(dbg, sizeof(dbg), "AcquireNextImage (pyrowave) failed res=%d", (int)res);
        goVKLog(dbg, 2);
        g_render_stage = 1; return 0;
    }
    // Reset only once we're certain to submit (an early return above must
    // leave the fence signaled, or the next wait would hang for 2s).
    vkResetFences(g_dev, 1, &g_fence);

    vkResetCommandBuffer(g_cmdbuf, 0);
    VkCommandBufferBeginInfo bi = { VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO };
    bi.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
    vkBeginCommandBuffer(g_cmdbuf, &bi);

    // PyroWave records its decode dispatches into this very command buffer.
    if (!g_pw_img_inited) {
        VkImageMemoryBarrier ib = { VK_STRUCTURE_TYPE_IMAGE_MEMORY_BARRIER };
        ib.oldLayout = VK_IMAGE_LAYOUT_UNDEFINED; ib.newLayout = VK_IMAGE_LAYOUT_GENERAL;
        ib.srcQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED; ib.dstQueueFamilyIndex = VK_QUEUE_FAMILY_IGNORED;
        ib.image = g_pw_img;
        ib.subresourceRange.aspectMask = VK_IMAGE_ASPECT_PLANE_0_BIT | VK_IMAGE_ASPECT_PLANE_1_BIT | VK_IMAGE_ASPECT_PLANE_2_BIT;
        ib.subresourceRange.levelCount = 1; ib.subresourceRange.layerCount = 1;
        ib.dstAccessMask = VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_SHADER_WRITE_BIT;
        vkCmdPipelineBarrier(g_cmdbuf, VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,
                             0, 0, NULL, 0, NULL, 1, &ib);
        g_pw_img_inited = 1;
    }
    pyrowave_device_set_command_buffer(g_pwdev, g_cmdbuf);
    pyrowave_result dr = pyrowave_decoder_decode_gpu_buffer(g_pwdec, NULL, NULL, &g_pw_bufs);
    pyrowave_device_set_command_buffer(g_pwdev, VK_NULL_HANDLE);
    if (dr != PYROWAVE_SUCCESS) {
        // Nothing useful was recorded; submit an empty command buffer so the fence still signals.
        snprintf(dbg, sizeof(dbg), "pyrowave: GPU decode failed (%d)", (int)dr);
        goVKLog(dbg, 1);
    }
    {
        // Decode (compute) writes -> the fragment pass samples.
        VkMemoryBarrier mb = { VK_STRUCTURE_TYPE_MEMORY_BARRIER };
        mb.srcAccessMask = VK_ACCESS_SHADER_WRITE_BIT;
        mb.dstAccessMask = VK_ACCESS_SHADER_READ_BIT;
        vkCmdPipelineBarrier(g_cmdbuf, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT,
                             0, 1, &mb, 0, NULL, 0, NULL);
    }

    // Overlay textures (Net Graph HUD, AI Vision) upload outside the pass.
    int draw_hud = vk_hud_maybe_upload_cmds(g_cmdbuf);
    vk_aivision_maybe_upload_cmds(g_cmdbuf);

    vk_image_barrier(g_cmdbuf, g_swap_imgs[img_idx],
        VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL,
        0, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
        VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT);

    int sw = (int)g_swap_ext.width, sh = (int)g_swap_ext.height;
    float fa = display_aspect(fw, fh);
    float wa = (float)sw / (float)(sh ? sh : 1);
    int dx = 0, dy = 0, dw = sw, dh = sh;
    if (fa > wa) { dh = (int)(sw / fa + 0.5f); dy = (sh - dh) / 2; }
    else         { dw = (int)(sh * fa + 0.5f); dx = (sw - dw) / 2; }
    vk_store_video_dest(dx, dy, dw, dh, sw, sh);

    VkRenderingAttachmentInfo colorAtt = { VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO };
    colorAtt.imageView = g_swap_views[img_idx];
    colorAtt.imageLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
    colorAtt.loadOp = VK_ATTACHMENT_LOAD_OP_CLEAR;
    colorAtt.storeOp = VK_ATTACHMENT_STORE_OP_STORE;
    colorAtt.clearValue.color = (VkClearColorValue){{0,0,0,1}};
    VkRenderingInfo renderInfo = { VK_STRUCTURE_TYPE_RENDERING_INFO };
    renderInfo.renderArea = (VkRect2D){ {0,0}, g_swap_ext };
    renderInfo.layerCount = 1;
    renderInfo.colorAttachmentCount = 1;
    renderInfo.pColorAttachments = &colorAtt;
    vkCmdBeginRendering(g_cmdbuf, &renderInfo);

    VkViewport vp = { (float)dx, (float)dy, (float)dw, (float)dh, 0.0f, 1.0f };
    VkRect2D scissor = { {dx, dy}, {(uint32_t)dw, (uint32_t)dh} };
    vkCmdSetViewport(g_cmdbuf, 0, 1, &vp);
    vkCmdSetScissor(g_cmdbuf, 0, 1, &scissor);
    vkCmdBindPipeline(g_cmdbuf, VK_PIPELINE_BIND_POINT_GRAPHICS, g_y3pipeline);
    vkCmdBindDescriptorSets(g_cmdbuf, VK_PIPELINE_BIND_POINT_GRAPHICS, g_y3playout, 0, 1, &g_y3dset, 0, NULL);
    float uvScale[2] = { 1.0f, 1.0f };
    vkCmdPushConstants(g_cmdbuf, g_y3playout, VK_SHADER_STAGE_VERTEX_BIT, 0, sizeof(uvScale), uvScale);
    vkCmdDraw(g_cmdbuf, 3, 1, 0, 0);
    vk_aivision_record_draw(g_cmdbuf, fw, fh);
    if (draw_hud) vk_hud_record_draw(g_cmdbuf, fw, fh);
    vk_wl_record_holes(g_cmdbuf);
    vkCmdEndRendering(g_cmdbuf);

    vk_image_barrier(g_cmdbuf, g_swap_imgs[img_idx],
        VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
        VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, 0,
        VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT);
    vkEndCommandBuffer(g_cmdbuf);

    VkPipelineStageFlags wait_stage = VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT;
    VkSubmitInfo si = { VK_STRUCTURE_TYPE_SUBMIT_INFO };
    si.waitSemaphoreCount = 1; si.pWaitSemaphores = &g_img_sem; si.pWaitDstStageMask = &wait_stage;
    si.commandBufferCount = 1; si.pCommandBuffers = &g_cmdbuf;
    si.signalSemaphoreCount = 1; si.pSignalSemaphores = &g_rnd_sem;
    g_render_stage = 5;
    vkQueueSubmit(g_queue, 1, &si, g_fence);

    VkPresentInfoKHR pi = { VK_STRUCTURE_TYPE_PRESENT_INFO_KHR };
    pi.waitSemaphoreCount = 1; pi.pWaitSemaphores = &g_rnd_sem;
    pi.swapchainCount = 1; pi.pSwapchains = &g_swap; pi.pImageIndices = &img_idx;
    g_render_stage = 6;
    t0 = mono_sec();
    phase_probe_before_commit();
    res = vkQueuePresentKHR(g_queue, &pi);
    phase_probe_after_commit();
    dt = mono_sec() - t0;
    if (dt > 0.1) {
        snprintf(dbg, sizeof(dbg), "SLOW QueuePresent (pyrowave) %.0f ms res=%d", dt * 1000.0, (int)res);
        goVKLog(dbg, 1);
    }
    g_render_stage = 1;
    if (res == VK_ERROR_OUT_OF_DATE_KHR || res == VK_SUBOPTIMAL_KHR) {
        g_render_stage = 7; vk_recreate_swapchain(); g_render_stage = 1;
        return 1;
    }
    if (res != VK_SUCCESS) {
        snprintf(dbg, sizeof(dbg), "QueuePresent (pyrowave) failed res=%d", (int)res);
        goVKLog(dbg, 2);
    }
    if (res == VK_SUCCESS) {
        g_pw_frames++;
        goVTFrame(NULL, fw, fh, 0);
    }
    return (res == VK_SUCCESS) ? 1 : 0;
}


int vk_video_nv12_supported(void) { return g_nv12_supported; }

// vk_video_pyrowave_gpu reports whether PyroWave frames can be decoded on the renderer's GPU
// (the caller then submits access units with vk_video_try_submit_pyrowave instead of decoding on
// the CPU side and uploading).
int vk_video_pyrowave_gpu(void) { return atomic_load(&g_active) && g_pw_gpu_ok; }

unsigned long long vk_video_pyrowave_frames(void) { return g_pw_frames; }

// vk_video_try_submit_pyrowave queues one dense PyroWave access unit for the render thread, which
// decodes it on the GPU and presents it. Only the network bytes are copied here. Decoder thread.
int vk_video_try_submit_pyrowave(const uint8_t *au, size_t len) {
    if (!atomic_load(&g_active) || !g_pw_gpu_ok || len < 8) return 0;
    pthread_mutex_lock(&g_mu);
    if (!atomic_load(&g_active)) { pthread_mutex_unlock(&g_mu); return 0; }
    int b = g_pwau_back;
    if (g_pwau_cap[b] < len) {
        free(g_pwau_buf[b]);
        g_pwau_buf[b] = malloc(len);
        g_pwau_cap[b] = g_pwau_buf[b] ? len : 0;
        if (!g_pwau_buf[b]) { pthread_mutex_unlock(&g_mu); return 0; }
    }
    memcpy(g_pwau_buf[b], au, len);
    g_pwau_len[b] = len;
    g_pwau_back = 1 - b; // the filled one is now the "ready" one; the render thread consumes it
    g_pwau_ready = 1;
    // Only one frame mode is live at a time -- drop stale frames of the others.
    if (g_dmabuf_ready) {
        close(g_dmabuf_pending.fd);
        if (g_dmabuf_pending.release_fn) g_dmabuf_pending.release_fn(g_dmabuf_pending.release_ctx);
        g_dmabuf_ready = 0;
    }
    g_ready = 0;
    g_nv12_ready = 0;
    g_submitted++;
    pthread_mutex_unlock(&g_mu);
    if (g_pipe_w >= 0) pipe_wake(g_pipe_w, 1);
    return 1;
}



// vk_video_set_nv12_bt709 selects the YCbCr matrix of the NV12 frames submitted from
// now on (see g_nv12_submit_bt709). Called by the decoder thread.
void vk_video_set_nv12_bt709(int bt709) { atomic_store(&g_nv12_submit_bt709, bt709 ? 1 : 0); }

// vk_video_try_submit_nv12 queues one NV12 frame (arbitrary strides) for the
// render thread. The copy into the back buffer happens outside g_mu.
// Must only be called from the (single) decoder thread.
static int vk_video_try_submit_planar(const uint8_t *y, int y_stride,
                                      const uint8_t *uv, int uv_stride,
                                      int width, int height, int is_p010) {
    if (!atomic_load(&g_active) || width <= 0 || height <= 0) return 0;
    if (is_p010 ? !g_p010_supported : !g_nv12_supported) return 0;
    if (!is_p010) phase_probe_note_submit(y, y_stride, width, height);
    int bps = is_p010 ? 2 : 1;
    Nv12Buf *b = &g_nv12_bufs[g_nv12_back];
    size_t total = nv12_total_size(width, height, bps);
    if (b->cap < total) {
        free(b->p);
        b->p = malloc(total);
        b->cap = b->p ? total : 0;
        if (!b->p) return 0;
    }
    size_t yrow = (size_t)width * (size_t)bps;
    if ((size_t)y_stride == yrow) {
        memcpy(b->p, y, yrow * (size_t)height);
    } else {
        for (int r = 0; r < height; r++)
            memcpy(b->p + (size_t)r * yrow, y + (size_t)r * y_stride, yrow);
    }
    size_t uvrow = (size_t)((width + 1) / 2) * 2 * (size_t)bps;
    int ch = (height + 1) / 2;
    uint8_t *uvdst = b->p + nv12_uv_offset(width, height, bps);
    if ((size_t)uv_stride == uvrow) {
        memcpy(uvdst, uv, uvrow * (size_t)ch);
    } else {
        for (int r = 0; r < ch; r++)
            memcpy(uvdst + (size_t)r * uvrow, uv + (size_t)r * uv_stride, uvrow);
    }
    b->w = width; b->h = height;
    b->bt709 = atomic_load(&g_nv12_submit_bt709);
    b->is_p010 = is_p010 ? 1 : 0;

    pthread_mutex_lock(&g_mu);
    if (!atomic_load(&g_active)) { pthread_mutex_unlock(&g_mu); return 0; }
    // Only one frame mode is live at a time -- drop stale frames of the others.
    if (g_dmabuf_ready) {
        close(g_dmabuf_pending.fd);
        if (g_dmabuf_pending.release_fn) g_dmabuf_pending.release_fn(g_dmabuf_pending.release_ctx);
        g_dmabuf_ready = 0;
    }
    g_ready = 0;
    int t = g_nv12_pending; g_nv12_pending = g_nv12_back; g_nv12_back = t;
    g_nv12_ready = 1;
    g_submitted++;
    pthread_mutex_unlock(&g_mu);
    if (g_pipe_w >= 0) pipe_wake(g_pipe_w, 1);
    return 1;
}

int vk_video_try_submit_nv12(const uint8_t *y, int y_stride,
                             const uint8_t *uv, int uv_stride,
                             int width, int height) {
    return vk_video_try_submit_planar(y, y_stride, uv, uv_stride, width, height, 0);
}

int vk_video_try_submit_p010(const uint8_t *y, int y_stride,
                             const uint8_t *uv, int uv_stride,
                             int width, int height) {
    return vk_video_try_submit_planar(y, y_stride, uv, uv_stride, width, height, 1);
}

int vk_video_p010_supported(void) { return g_p010_supported; }

void vk_video_set_hdr(int on) {
    on = on ? 1 : 0;
    if (atomic_exchange(&g_hdr_wanted, on) != on) {
        atomic_store(&g_force_recreate, 1);
        if (g_pipe_w >= 0) pipe_wake(g_pipe_w, 1);
    }
}

// ─── render one frame ─────────────────────────────────────────────────────────

static int vk_render_frame(uint8_t *pixels, int fw, int fh, int fs) {
    if (!g_dev || !g_swap) return 0;
    char dbg[96];

    size_t frame_sz = (size_t)fh * (size_t)fs;
    g_render_stage = 2;
    if (!vk_ensure_staging(frame_sz)) { g_render_stage = 1; return 0; }
    if (!vk_ensure_tex(fw, fh))       { g_render_stage = 1; return 0; }

    size_t row = (size_t)fw * 4;
    if (!g_tex_is_bgra) {
        // RGBA swapchain: simple copy, no channel reordering needed.
        if ((size_t)fs == row) {
            memcpy(g_stage_ptr, pixels, frame_sz);
        } else {
            uint8_t *dst = (uint8_t *)g_stage_ptr;
            for (int y = 0; y < fh; y++)
                memcpy(dst + (size_t)y * row, pixels + (size_t)y * (size_t)fs, row);
        }
    } else {
        // BGRA swapchain: swap R and B bytes so the blit produces correct colors.
        uint8_t *dst = (uint8_t *)g_stage_ptr;
        for (int y = 0; y < fh; y++) {
            const uint8_t *src = pixels + (size_t)y * (size_t)fs;
            uint8_t *d = dst + (size_t)y * row;
            for (int x = 0; x < fw; x++, src += 4, d += 4) {
                d[0] = src[2]; // B ← R
                d[1] = src[1]; // G ← G
                d[2] = src[0]; // R ← B
                d[3] = src[3]; // A ← A
            }
        }
    }

    uint32_t img_idx = 0;
    g_render_stage = 3;
    double t0 = mono_sec();
    VkResult res = vkAcquireNextImageKHR(g_dev, g_swap, 3000000000ULL,
                                          g_img_sem, VK_NULL_HANDLE, &img_idx);
    double dt = mono_sec() - t0;
    if (dt > 0.1) {
        snprintf(dbg, sizeof(dbg), "SLOW AcquireNextImage %.0f ms res=%d", dt * 1000.0, (int)res);
        goVKLog(dbg, 1);
    }
    if (res == VK_TIMEOUT) {
        goVKLog("AcquireNextImage TIMEOUT 3s", 2);
        g_render_stage = 1; return 0;
    }
    if (res == VK_ERROR_OUT_OF_DATE_KHR) {
        g_render_stage = 7;
        vk_recreate_swapchain();
        g_render_stage = 1; return 0;
    }
    if (res != VK_SUCCESS && res != VK_SUBOPTIMAL_KHR) {
        snprintf(dbg, sizeof(dbg), "AcquireNextImage failed res=%d", (int)res);
        goVKLog(dbg, 2);
        g_render_stage = 1; return 0;
    }

    g_render_stage = 4;
    t0 = mono_sec();
    VkResult fence_res = vkWaitForFences(g_dev, 1, &g_fence, VK_TRUE, 2000000000ULL);
    dt = mono_sec() - t0;
    if (fence_res == VK_TIMEOUT) {
        goVKLog("WaitForFences TIMEOUT 2s — GPU hang?", 2);
        vkResetFences(g_dev, 1, &g_fence);
        g_render_stage = 1; return 0;
    }
    vkResetFences(g_dev, 1, &g_fence);

    vkResetCommandBuffer(g_cmdbuf, 0);
    VkCommandBufferBeginInfo bi = { VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO };
    bi.flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT;
    vkBeginCommandBuffer(g_cmdbuf, &bi);

    vk_image_barrier(g_cmdbuf, g_tex,
        VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        0, VK_ACCESS_TRANSFER_WRITE_BIT,
        VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT);

    VkBufferImageCopy bic = {0};
    bic.bufferRowLength         = (uint32_t)fw;
    bic.bufferImageHeight       = (uint32_t)fh;
    bic.imageSubresource.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
    bic.imageSubresource.layerCount = 1;
    bic.imageExtent = (VkExtent3D){(uint32_t)fw, (uint32_t)fh, 1};
    vkCmdCopyBufferToImage(g_cmdbuf, g_stage_buf, g_tex,
                           VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, 1, &bic);

    vk_image_barrier(g_cmdbuf, g_tex,
        VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
        VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_TRANSFER_READ_BIT,
        VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT);

    vk_image_barrier(g_cmdbuf, g_swap_imgs[img_idx],
        VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        0, VK_ACCESS_TRANSFER_WRITE_BIT,
        VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT);

    int sw = (int)g_swap_ext.width, sh = (int)g_swap_ext.height;
    float fa = display_aspect(fw, fh);
    float wa = (float)sw / (float)(sh ? sh : 1);
    int dx = 0, dy = 0, dw = sw, dh = sh;
    if (fa > wa) { dh = (int)(sw / fa + 0.5f); dy = (sh - dh) / 2; }
    else         { dw = (int)(sh * fa + 0.5f); dx = (sw - dw) / 2; }
    vk_store_video_dest(dx, dy, dw, dh, sw, sh);

    VkClearColorValue black = {0};
    VkImageSubresourceRange full = { VK_IMAGE_ASPECT_COLOR_BIT, 0, 1, 0, 1 };
    vkCmdClearColorImage(g_cmdbuf, g_swap_imgs[img_idx],
                         VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, &black, 1, &full);

    // Sync clear before blit (Write-After-Write hazard in TRANSFER stage)
    vk_image_barrier(g_cmdbuf, g_swap_imgs[img_idx],
        VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_TRANSFER_WRITE_BIT,
        VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_TRANSFER_BIT);

    VkImageBlit blt = {0};
    blt.srcSubresource.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
    blt.srcSubresource.layerCount = 1;
    blt.srcOffsets[1] = (VkOffset3D){fw, fh, 1};
    blt.dstSubresource.aspectMask = VK_IMAGE_ASPECT_COLOR_BIT;
    blt.dstSubresource.layerCount = 1;
    blt.dstOffsets[0] = (VkOffset3D){dx,      dy,      0};
    blt.dstOffsets[1] = (VkOffset3D){dx + dw, dy + dh, 1};
    vkCmdBlitImage(g_cmdbuf,
        g_tex,                VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL,
        g_swap_imgs[img_idx], VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL,
        1, &blt, VK_FILTER_LINEAR);

    if (vk_wl_holes_drawable() && vk_wl_has_holes()) {
        // Wayland menu holes need a (tiny) rendering pass over the blit.
        vk_image_barrier(g_cmdbuf, g_swap_imgs[img_idx],
            VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL,
            VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT,
            VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT);
        VkRenderingAttachmentInfo holeAtt = { VK_STRUCTURE_TYPE_RENDERING_ATTACHMENT_INFO };
        holeAtt.imageView   = g_swap_views[img_idx];
        holeAtt.imageLayout = VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL;
        holeAtt.loadOp      = VK_ATTACHMENT_LOAD_OP_LOAD;
        holeAtt.storeOp     = VK_ATTACHMENT_STORE_OP_STORE;
        VkRenderingInfo holeRI = { VK_STRUCTURE_TYPE_RENDERING_INFO };
        holeRI.renderArea = (VkRect2D){ {0,0}, g_swap_ext };
        holeRI.layerCount = 1;
        holeRI.colorAttachmentCount = 1;
        holeRI.pColorAttachments = &holeAtt;
        vkCmdBeginRendering(g_cmdbuf, &holeRI);
        vk_wl_record_holes(g_cmdbuf);
        vkCmdEndRendering(g_cmdbuf);
        vk_image_barrier(g_cmdbuf, g_swap_imgs[img_idx],
            VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
            VK_ACCESS_COLOR_ATTACHMENT_WRITE_BIT, 0,
            VK_PIPELINE_STAGE_COLOR_ATTACHMENT_OUTPUT_BIT, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT);
    } else {
        vk_image_barrier(g_cmdbuf, g_swap_imgs[img_idx],
            VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL, VK_IMAGE_LAYOUT_PRESENT_SRC_KHR,
            VK_ACCESS_TRANSFER_WRITE_BIT, 0,
            VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT);
    }

    vkEndCommandBuffer(g_cmdbuf);

    VkPipelineStageFlags wait_stage = VK_PIPELINE_STAGE_TRANSFER_BIT;
    VkSubmitInfo si = { VK_STRUCTURE_TYPE_SUBMIT_INFO };
    si.waitSemaphoreCount   = 1;
    si.pWaitSemaphores      = &g_img_sem;
    si.pWaitDstStageMask    = &wait_stage;
    si.commandBufferCount   = 1;
    si.pCommandBuffers      = &g_cmdbuf;
    si.signalSemaphoreCount = 1;
    si.pSignalSemaphores    = &g_rnd_sem;
    g_render_stage = 5;
    vkQueueSubmit(g_queue, 1, &si, g_fence);

    VkPresentInfoKHR pi = { VK_STRUCTURE_TYPE_PRESENT_INFO_KHR };
    pi.waitSemaphoreCount = 1;
    pi.pWaitSemaphores    = &g_rnd_sem;
    pi.swapchainCount     = 1;
    pi.pSwapchains        = &g_swap;
    pi.pImageIndices      = &img_idx;
    g_render_stage = 6;
    t0 = mono_sec();
    phase_probe_before_commit();
    res = vkQueuePresentKHR(g_queue, &pi);
    phase_probe_after_commit();
    dt = mono_sec() - t0;
    if (dt > 0.1) {
        snprintf(dbg, sizeof(dbg), "SLOW QueuePresent %.0f ms res=%d", dt * 1000.0, (int)res);
        goVKLog(dbg, 1);
    }
    g_render_stage = 1;
    if (res == VK_ERROR_OUT_OF_DATE_KHR || res == VK_SUBOPTIMAL_KHR) {
        g_render_stage = 7;
        vk_recreate_swapchain();
        g_render_stage = 1;
        return 1;
    }
    if (res != VK_SUCCESS) {
        snprintf(dbg, sizeof(dbg), "QueuePresent failed res=%d", (int)res);
        goVKLog(dbg, 2);
    }
    return (res == VK_SUCCESS) ? 1 : 0;
}

// ─── render thread ────────────────────────────────────────────────────────────

static void *vk_render_thread(void *unused) {
    (void)unused;
    double hb_log_t = mono_sec();
    long long consec_fail = 0;

    while (atomic_load(&g_active)) {
        g_render_stage = 0;
        struct timeval tv = {0, 8000}; // 8 ms
        fd_set fds; FD_ZERO(&fds); FD_SET(g_pipe_r, &fds);
        select(g_pipe_r + 1, &fds, NULL, NULL, &tv);
        if (FD_ISSET(g_pipe_r, &fds)) {
            pipe_drain(g_pipe_r);
        }
        g_render_hb++;
        if (!atomic_load(&g_active)) break;

        // Periodic heartbeat log.
        double hb_now = mono_sec();
        if (hb_now - hb_log_t >= 10.0) {
            char hbm[96];
            snprintf(hbm, sizeof(hbm), "render thread alive hb=%lld rendered=%lld stage=%d",
                     (long long)g_render_hb, (long long)g_rendered, g_render_stage);
            goVKLog(hbm, 0);
            hb_log_t = hb_now;
        }

        // When hidden, skip rendering.
        if (atomic_load(&g_hidden)) continue;

        uint8_t *tmp = NULL;
        int fw = 0, fh = 0, fs = 0;
        int have_dmabuf = 0;
        DmabufFrame dmaf;
        int have_nv12 = 0;
        int have_pw = 0;
        pthread_mutex_lock(&g_mu);
        if (g_pwau_ready) {
            have_pw = 1;
        } else if (g_nv12_ready) {
            int t = g_nv12_front; g_nv12_front = g_nv12_pending; g_nv12_pending = t;
            g_nv12_ready = 0;
            have_nv12 = 1;
        } else if (g_dmabuf_ready) {
            dmaf = g_dmabuf_pending;
            g_dmabuf_ready = 0;
            have_dmabuf = 1;
        } else if (g_ready && g_buf) {
            fw = g_fw; fh = g_fh; fs = g_fs;
            size_t sz = (size_t)fh * (size_t)fs;
            tmp = malloc(sz);
            if (tmp) memcpy(tmp, g_buf, sz);
            g_ready = 0;
        }
        // A PyroWave access unit is decoded straight out of its slot. The decode thread writes
        // g_pwau_buf[g_pwau_back] and then flips; the ready one is read here, and the render
        // thread finishes with it (decode + record) before it comes back to this loop.
        const uint8_t *pw_au = NULL;
        size_t pw_len = 0;
        if (have_pw) {
            int rdy = 1 - g_pwau_back;
            pw_au = g_pwau_buf[rdy];
            pw_len = g_pwau_len[rdy];
            g_pwau_ready = 0;
        }
        pthread_mutex_unlock(&g_mu);
        if (!tmp && !have_dmabuf && !have_nv12 && !have_pw) continue;

        // A Wayland surface takes whatever size the buffers have, so the
        // swapchain never reports OUT_OF_DATE on a resize: follow the rect.
        // Also recreate if vk_video_set_hdr flipped SDR <-> HDR10 mid-session.
        if (atomic_exchange(&g_force_recreate, 0)) {
            g_render_stage = 7;
            vk_recreate_swapchain();
        } else if (g_is_wl) {
            int ww = atomic_load(&g_dst_w), wh = atomic_load(&g_dst_h);
            if (ww > 0 && wh > 0 && ((uint32_t)ww != g_swap_ext.width || (uint32_t)wh != g_swap_ext.height)) {
                g_render_stage = 7;
                vk_recreate_swapchain();
            }
        }

        g_render_stage = 1;
        int rf;
        if (have_pw) {
            rf = vk_render_frame_pyrowave(pw_au, pw_len);
            fw = g_pw_w; fh = g_pw_h;
        } else if (have_nv12) {
            rf = vk_render_frame_nv12(&g_nv12_bufs[g_nv12_front]);
            fw = g_nv12_bufs[g_nv12_front].w; fh = g_nv12_bufs[g_nv12_front].h;
        } else {
            rf = have_dmabuf ? vk_render_frame_dmabuf(&dmaf) : vk_render_frame(tmp, fw, fh, fs);
            if (have_dmabuf) { fw = dmaf.vis_w; fh = dmaf.vis_h; }
        }
        free(tmp);
        if (!rf) {
            consec_fail++;
            if (consec_fail == 10 || consec_fail == 100 || (consec_fail % 300 == 0)) {
                char fm[80];
                snprintf(fm, sizeof(fm), "vk_render_frame failing consec=%lld rendered=%lld",
                         (long long)consec_fail, (long long)g_rendered);
                goVKLog(fm, 1);
            }
        } else {
            consec_fail = 0;
        }

        g_rendered++;
        g_fps_n++;
        g_stat_rendered  = g_rendered;
        g_stat_submitted = g_submitted;
        double now = mono_sec();
        if (g_rendered == 1) {
            g_stat_first = 1; g_stat_fw = fw; g_stat_fh = fh;
            g_fps_t0 = now; g_fps_n = 0;
        }
        if (now - g_fps_t0 >= 5.0 && g_fps_n > 0) {
            g_stat_fps       = (float)((double)g_fps_n / (now - g_fps_t0));
            g_stat_fps_ready = 1;
            g_fps_t0 = now; g_fps_n = 0;
        }
        if (g_last_blit_ts > 0.0) {
            float gap = (float)((now - g_last_blit_ts) * 1000.0);
            if (gap > g_stat_max_gap_ms) g_stat_max_gap_ms = gap;
        }
        g_last_blit_ts = now;
    }
    return NULL;
}

// ─── Public C API ─────────────────────────────────────────────────────────────

int vk_video_is_active(void) { return atomic_load(&g_active); }

int vk_video_try_submit(uint8_t *rgba, int width, int height, int stride) {
    if (!atomic_load(&g_active)) return 0;
    size_t sz = (size_t)height * (size_t)stride;
    pthread_mutex_lock(&g_mu);
    if (!atomic_load(&g_active)) {
        pthread_mutex_unlock(&g_mu);
        return 0;
    }
    // A session runs either the RGBA path or the dma-buf zero-copy path,
    // never both -- drop any stale pending zero-copy frame the render
    // thread hasn't picked up yet (e.g. right after a codec switch moved
    // this session from hw-dmabuf back to software/RGBA) instead of
    // leaking its fd/AVFrame ref.
    if (g_dmabuf_ready) {
        close(g_dmabuf_pending.fd);
        if (g_dmabuf_pending.release_fn) g_dmabuf_pending.release_fn(g_dmabuf_pending.release_ctx);
        g_dmabuf_ready = 0;
    }
    g_nv12_ready = 0;
    if (!g_buf || g_buf_sz < sz) {
        free(g_buf);
        g_buf    = malloc(sz);
        g_buf_sz = g_buf ? sz : 0;
    }
    if (g_buf) {
        memcpy(g_buf, rgba, sz);
        g_fw = width; g_fh = height; g_fs = stride;
        g_ready = 1; g_submitted++;
    }
    pthread_mutex_unlock(&g_mu);
    if (g_pipe_w >= 0) { pipe_wake(g_pipe_w, 1); }
    return 1;
}

static int g_hole_count, g_shape_w, g_shape_h;
static void vk_apply_holes(void);

// Wayland: hidden by request, or while menus are open on a swapchain that
// cannot draw holes (no premultiplied alpha / no dynamic rendering).
static void vk_wl_apply_visibility(void) {
    int hide = atomic_load(&g_hidden) || (g_hole_count > 0 && !vk_wl_holes_drawable());
    vk_wl_set_hidden(hide);
    g_win_visible = !hide;
}

// vk_video_update_frame — reposition the X11 child window and apply hide/show.
// Called from CGO thread only; safe to call X11 here.
void vk_video_update_frame(int x, int y, int w, int h) {
    if (!atomic_load(&g_active)) return;

    atomic_store(&g_dst_x, x);
    atomic_store(&g_dst_y, y);
    atomic_store(&g_dst_w, w);
    atomic_store(&g_dst_h, h);

    if (g_is_wl) {
        if (w > 0 && h > 0) {
            float sc = g_wl_scale > 0 ? g_wl_scale : 1.0f;
            vk_wl_set_rect((int)lroundf(x / sc), (int)lroundf(y / sc),
                           (int)lroundf(w / sc), (int)lroundf(h / sc));
            if (g_hole_count > 0 && (w != g_shape_w || h != g_shape_h)) vk_apply_holes();
        }
        vk_wl_apply_visibility();
        return;
    }

    if (g_dpy && g_win && w > 0 && h > 0) {
        XMoveResizeWindow(g_dpy, g_win, x, y, (unsigned)w, (unsigned)h);
        // An explicit bounding shape does not grow with the window, so
        // re-cut the holes against the new size.
        if (g_hole_count > 0 && (w != g_shape_w || h != g_shape_h)) vk_apply_holes();
    }

    // Apply visibility (g_hidden may have been updated by vk_video_set_hidden).
    int want_hidden = atomic_load(&g_hidden);
    if (want_hidden && g_win_visible) {
        if (g_dpy && g_win) XUnmapWindow(g_dpy, g_win);
        g_win_visible = 0;
    } else if (!want_hidden && !g_win_visible) {
        if (g_dpy && g_win) XMapWindow(g_dpy, g_win);
        g_win_visible = 1;
    }
    if (g_dpy) XFlush(g_dpy);
}

// Menu holes: rects (child-window pixels; rounded corners arrive as rows) cut out of the overlay's X11
// shape so Fyne menus drawn in the parent GLFW window show through while
// the rest of the video keeps playing. CGO thread only, like the X calls
// above.
#define VK_MAX_HOLES 1024 // rects, not menus: a rounded hole is ~2r+1 of them
static XRectangle g_holes[VK_MAX_HOLES];
static int g_hole_count = 0;
static int g_shape_w = 0, g_shape_h = 0;
static int g_shape_ok = -1; // -1 unknown, 0 no SHAPE extension, 1 available

static void vk_apply_holes(void) {
    if (g_is_wl) {
        int w = atomic_load(&g_dst_w), h = atomic_load(&g_dst_h);
        int n = (w > 0 && h > 0) ? g_hole_count : 0;
        static int xywh[VK_MAX_HOLES * 4];
        pthread_mutex_lock(&g_wlh_mu);
        for (int i = 0; i < n; i++) {
            g_wlh[i].rect = (VkRect2D){ {g_holes[i].x, g_holes[i].y},
                                        {g_holes[i].width, g_holes[i].height} };
            xywh[i*4] = g_holes[i].x; xywh[i*4+1] = g_holes[i].y;
            xywh[i*4+2] = g_holes[i].width; xywh[i*4+3] = g_holes[i].height;
        }
        g_wlh_n = n;
        pthread_mutex_unlock(&g_wlh_mu);
        vk_wl_set_holes(xywh, n, g_wl_scale);
        g_shape_w = n ? w : 0; g_shape_h = n ? h : 0;
        vk_wl_apply_visibility();
        // The render thread only redraws on a new frame; a paused stream
        // would keep showing video over a freshly opened menu.
        if (g_pipe_w >= 0) pipe_wake(g_pipe_w, 1);
        return;
    }
    if (!g_dpy || !g_win) return;
    if (g_shape_ok < 0) {
        int ev, er;
        g_shape_ok = XShapeQueryExtension(g_dpy, &ev, &er) ? 1 : 0;
    }
    if (!g_shape_ok) return;
    int w = atomic_load(&g_dst_w), h = atomic_load(&g_dst_h);
    if (g_hole_count == 0 || w <= 0 || h <= 0) {
        // None restores the default rectangular shape.
        XShapeCombineMask(g_dpy, g_win, ShapeBounding, 0, 0, None, ShapeSet);
        g_shape_w = g_shape_h = 0;
    } else {
        XRectangle full = { 0, 0, (unsigned short)w, (unsigned short)h };
        XShapeCombineRectangles(g_dpy, g_win, ShapeBounding, 0, 0, &full, 1, ShapeSet, Unsorted);
        XShapeCombineRectangles(g_dpy, g_win, ShapeBounding, 0, 0, g_holes, g_hole_count,
                                ShapeSubtract, Unsorted);
        g_shape_w = w; g_shape_h = h;
    }
    XFlush(g_dpy);
}

// vk_video_set_holes replaces the hole list; xywh holds n rects as
// x,y,w,h quadruples. n == 0 clears every hole.
void vk_video_set_holes(const int *xywh, int n) {
    if (n > VK_MAX_HOLES) n = VK_MAX_HOLES;
    int k = 0;
    for (int i = 0; i < n; i++) {
        int x = xywh[i*4], y = xywh[i*4+1], w = xywh[i*4+2], h = xywh[i*4+3];
        if (w <= 0 || h <= 0) continue;
        if (x < -32000) { w += x + 32000; x = -32000; }
        if (y < -32000) { h += y + 32000; y = -32000; }
        if (w > 65535) w = 65535;
        if (h > 65535) h = 65535;
        g_holes[k].x = (short)x; g_holes[k].y = (short)y;
        g_holes[k].width = (unsigned short)w; g_holes[k].height = (unsigned short)h;
        k++;
    }
    if (k == 0 && g_hole_count == 0) return;
    g_hole_count = k;
    vk_apply_holes();
}

// Called from CGO thread — safe to call X11 immediately.
void vk_video_set_hidden(int hidden) {
    atomic_store(&g_hidden, hidden ? 1 : 0);
    if (g_is_wl) { vk_wl_apply_visibility(); return; }
    if (!g_dpy || !g_win) return;
    if (hidden && g_win_visible) {
        XUnmapWindow(g_dpy, g_win);
        XFlush(g_dpy);
        g_win_visible = 0;
    } else if (!hidden && !g_win_visible) {
        XMapWindow(g_dpy, g_win);
        XFlush(g_dpy);
        g_win_visible = 1;
    }
}

static Cursor g_blank_xcursor = None;

void vk_video_set_hide_cursor(int hide) {
    if (g_is_wl || !g_dpy || !g_win) return;
    if (hide) {
        if (g_blank_xcursor == None) {
            char data[1] = {0};
            Pixmap pm = XCreateBitmapFromData(g_dpy, g_win, data, 1, 1);
            if (pm != None) {
                XColor black;
                memset(&black, 0, sizeof(black));
                g_blank_xcursor = XCreatePixmapCursor(g_dpy, pm, pm, &black, &black, 0, 0);
                XFreePixmap(g_dpy, pm);
            }
        }
        if (g_blank_xcursor != None) {
            XDefineCursor(g_dpy, g_win, g_blank_xcursor);
            XFlush(g_dpy);
        }
    } else {
        XUndefineCursor(g_dpy, g_win);
        XFlush(g_dpy);
    }
}

static void vk_full_cleanup(void) {
    atomic_store(&g_active, 0);
    if (g_pipe_w >= 0) { pipe_wake(g_pipe_w, 0); }
    if (g_thread) { pthread_join(g_thread, NULL); g_thread = 0; }
    if (g_pipe_r >= 0) { close(g_pipe_r); g_pipe_r = -1; }
    if (g_pipe_w >= 0) { close(g_pipe_w); g_pipe_w = -1; }

    if (g_dev) {
        vkDeviceWaitIdle(g_dev);
        if (g_stage_ptr && g_stage_mem) { vkUnmapMemory(g_dev, g_stage_mem); g_stage_ptr = NULL; }
        if (g_stage_buf) { vkDestroyBuffer(g_dev, g_stage_buf, NULL); g_stage_buf = VK_NULL_HANDLE; }
        if (g_stage_mem) { vkFreeMemory(g_dev, g_stage_mem, NULL);   g_stage_mem = VK_NULL_HANDLE; }
        g_stage_sz = 0;
        if (g_tex)     { vkDestroyImage(g_dev, g_tex, NULL);   g_tex = VK_NULL_HANDLE; }
        if (g_tex_mem) { vkFreeMemory(g_dev, g_tex_mem, NULL); g_tex_mem = VK_NULL_HANDLE; }
        g_tex_w = 0; g_tex_h = 0;

        // Zero-copy dma-buf path: the render thread is already joined (see
        // above), so nothing else can be touching these -- release whatever
        // frame was in flight (prev, mid-render-defer) or still queued
        // (pending, never picked up) and tear down the fixed NV12 pipeline.
        vk_dmabuf_release_prev();
        vk_nv12_destroy_image();
        // PyroWave's decoder and device go before the VkDevice they were created on.
        vk_pw_destroy_decoder();
        if (g_pwdev) { pyrowave_device_destroy(g_pwdev); g_pwdev = NULL; }
        g_pw_gpu_ok = 0;
        vk_ycbcr3_destroy_pipeline();
        vk_hud_destroy();
        if (g_dmabuf_ready) {
            close(g_dmabuf_pending.fd);
            if (g_dmabuf_pending.release_fn) g_dmabuf_pending.release_fn(g_dmabuf_pending.release_ctx);
            g_dmabuf_ready = 0;
        }
        vk_ycbcr_destroy_pipeline();
        g_yconv_model = 0;
        g_yconv_p010 = 0;
        g_zerocopy_supported = 0;
        g_nv12_supported = 0;
        g_p010_supported = 0;
        g_ycbcr_supported = 0;
        g_swap_hdr = 0;
        g_has_colorspace_ext = 0;
        if (g_img_sem) { vkDestroySemaphore(g_dev, g_img_sem, NULL); g_img_sem = VK_NULL_HANDLE; }
        if (g_rnd_sem) { vkDestroySemaphore(g_dev, g_rnd_sem, NULL); g_rnd_sem = VK_NULL_HANDLE; }
        if (g_fence)   { vkDestroyFence(g_dev, g_fence, NULL);       g_fence   = VK_NULL_HANDLE; }
        if (g_cmdbuf && g_cmdpool) {
            vkFreeCommandBuffers(g_dev, g_cmdpool, 1, &g_cmdbuf); g_cmdbuf = VK_NULL_HANDLE;
        }
        if (g_cmdpool) { vkDestroyCommandPool(g_dev, g_cmdpool, NULL); g_cmdpool = VK_NULL_HANDLE; }
        vk_destroy_swapchain();
        if (g_surf) { vkDestroySurfaceKHR(g_inst, g_surf, NULL); g_surf = VK_NULL_HANDLE; }
        vkDestroyDevice(g_dev, NULL); g_dev = VK_NULL_HANDLE;
    }
    if (g_inst) { vkDestroyInstance(g_inst, NULL); g_inst = VK_NULL_HANDLE; }
    g_pdev = VK_NULL_HANDLE;

    if (g_win && g_dpy)  { XDestroyWindow(g_dpy, g_win); g_win = 0; }
    if (g_is_wl) vk_wl_destroy(); // after vkDestroySurfaceKHR above
    g_is_wl = 0; g_wl_alpha = 0;
    pthread_mutex_lock(&g_wlh_mu); g_wlh_n = 0; pthread_mutex_unlock(&g_wlh_mu);
    g_hole_count = 0; g_shape_w = g_shape_h = 0; g_shape_ok = -1;
    if (g_dpy)           { XCloseDisplay(g_dpy);          g_dpy = NULL; }
    g_parent_win = 0;

    pthread_mutex_lock(&g_mu);
    if (g_buf) { free(g_buf); g_buf = NULL; g_buf_sz = 0; }
    g_ready = 0;
    g_nv12_ready = 0;
    g_pwau_ready = 0;
    for (int i = 0; i < 2; i++) { free(g_pwau_buf[i]); g_pwau_buf[i] = NULL; g_pwau_cap[i] = 0; g_pwau_len[i] = 0; }
    g_pwau_back = 0;
    for (int i = 0; i < 3; i++) { free(g_nv12_bufs[i].p); g_nv12_bufs[i].p = NULL; g_nv12_bufs[i].cap = 0; }
    pthread_mutex_unlock(&g_mu);
    g_ready = 0;
    g_rendered = 0; g_submitted = 0;
    g_win_visible = 1;
}

// vk_video_next_event — drain one pending pointer event from g_dpy.
// Returns 1 if an event was consumed; type values:
//   1 = MotionNotify, 2 = ButtonPress, 3 = ButtonRelease
// Scroll wheel: button 4 = wheel-up, 5 = wheel-down.
// Thread-safe because XInitThreads() is called by GLFW before any Xlib use.
int vk_video_next_event(int *type_out, int *x_out, int *y_out, int *btn_out) {
    *type_out = 0;
    if (!g_dpy || !atomic_load(&g_active)) return 0;
    while (XPending(g_dpy)) {
        XEvent ev;
        XNextEvent(g_dpy, &ev);
        switch (ev.type) {
        case MotionNotify:
            *type_out = 1;
            *x_out    = ev.xmotion.x;
            *y_out    = ev.xmotion.y;
            *btn_out  = 0;
            return 1;
        case ButtonPress:
            *type_out = 2;
            *x_out    = ev.xbutton.x;
            *y_out    = ev.xbutton.y;
            *btn_out  = (int)ev.xbutton.button;
            return 1;
        case ButtonRelease:
            *type_out = 3;
            *x_out    = ev.xbutton.x;
            *y_out    = ev.xbutton.y;
            *btn_out  = (int)ev.xbutton.button;
            return 1;
        default:
            continue;
        }
    }
    return 0;
}

static int vk_video_create_common(int x, int y, int w, int h);

// vk_video_create_wayland — native-Wayland counterpart of vk_video_create:
// display/parent are GLFW's wl_display and the Fyne window's wl_surface;
// x,y,w,h are buffer pixels like on X11, scale = pixels per logical unit.
int vk_video_create_wayland(uintptr_t display, uintptr_t parent_surface,
                            int x, int y, int w, int h, float scale) {
    if (atomic_load(&g_active)) vk_full_cleanup();
    if (scale <= 0) scale = 1;
    g_wl_scale = scale;
    g_is_wl = 1;
    int cw = w > 0 ? w : 1, ch = h > 0 ? h : 1;
    if (!vk_wl_create((void *)display, (void *)parent_surface,
                      (int)lroundf(x / scale), (int)lroundf(y / scale),
                      (int)lroundf(cw / scale), (int)lroundf(ch / scale))) {
        g_is_wl = 0;
        return 0;
    }
    g_win_visible = 1;
    phase_probe_init((struct wl_display *)display, vk_wl_surface());

    if (!vk_create_instance())  { goVKLog("vk_video_create_wayland: vkCreateInstance failed", 2); goto fail; }
    if (!vk_select_device())    { goVKLog("vk_video_create_wayland: no suitable GPU", 2);          goto fail; }
    if (!vk_create_device())    { goVKLog("vk_video_create_wayland: vkCreateDevice failed", 2);    goto fail; }
    {
        VkWaylandSurfaceCreateInfoKHR sci = { VK_STRUCTURE_TYPE_WAYLAND_SURFACE_CREATE_INFO_KHR };
        sci.display = vk_wl_display();
        sci.surface = vk_wl_surface();
        if (vkCreateWaylandSurfaceKHR(g_inst, &sci, NULL, &g_surf) != VK_SUCCESS) {
            goVKLog("vk_video_create_wayland: vkCreateWaylandSurfaceKHR failed", 2); goto fail;
        }
        VkBool32 present_ok = VK_FALSE;
        vkGetPhysicalDeviceSurfaceSupportKHR(g_pdev, g_qfam, g_surf, &present_ok);
        if (!present_ok) { goVKLog("vk_video_create_wayland: queue cannot present to Wayland", 2); goto fail; }
    }
    if (!vk_create_swapchain(cw, ch)) {
        goVKLog("vk_video_create_wayland: swapchain creation failed", 2); goto fail;
    }
    {
        char msg[96];
        snprintf(msg, sizeof(msg), "Wayland subsurface: scale %.2f, menu holes %s", scale,
                 vk_wl_holes_drawable() ? "drawn transparent" : "hide the video");
        goVKLog(msg, 0);
    }
    if (!vk_video_create_common(x, y, w, h)) goto fail;
    return 1;

fail:
    vk_full_cleanup();
    return 0;
}

// vk_video_set_wl_scale — the window moved to an output with another scale.
void vk_video_set_wl_scale(float scale) {
    if (scale > 0) g_wl_scale = scale;
}

int vk_video_create(uintptr_t parent_xwin, int x, int y, int w, int h) {
    if (atomic_load(&g_active)) vk_full_cleanup();
    g_is_wl = 0;

    if (!parent_xwin) { goVKLog("vk_video_create: parent XID is 0", 2); return 0; }
    g_parent_win = (Window)parent_xwin;

    // Open a dedicated Display for this overlay (same pattern as GL impl).
    Display *dpy = XOpenDisplay(NULL);
    if (!dpy) { goVKLog("vk_video_create: XOpenDisplay failed", 2); return 0; }
    g_dpy = dpy;

    int screen = DefaultScreen(dpy);
    int cw = w > 0 ? w : 1, ch = h > 0 ? h : 1;

    XSetWindowAttributes wa = {0};
    wa.background_pixel = BlackPixel(dpy, screen);
    wa.border_pixel     = 0;
    wa.override_redirect = False;
    Window child = XCreateWindow(dpy, (Window)parent_xwin,
                                  x, y, (unsigned)cw, (unsigned)ch,
                                  0, CopyFromParent, InputOutput, CopyFromParent,
                                  CWBackPixel | CWBorderPixel, &wa);
    XMapWindow(dpy, child);
    // Subscribe to pointer events on the overlay window so we can forward them
    // to Go. GLFW receives LeaveNotify when cursor enters this child window and
    // stops delivering mouse events to Fyne — we compensate by reading events
    // here and forwarding them via vk_video_next_event (see video_widget_gl_linux.go).
    // XInitThreads() was already called by GLFW, so concurrent Xlib access is safe.
    XSelectInput(dpy, child,
        PointerMotionMask | ButtonPressMask | ButtonReleaseMask | ButtonMotionMask);
    XFlush(dpy);
    g_win = child;
    g_win_visible = 1;

    // Vulkan init.
    if (!vk_create_instance())  { goVKLog("vk_video_create: vkCreateInstance failed", 2); goto fail; }
    if (!vk_select_device())    { goVKLog("vk_video_create: no suitable GPU", 2);          goto fail; }
    if (!vk_create_device())    { goVKLog("vk_video_create: vkCreateDevice failed", 2);    goto fail; }

    {
        VkXlibSurfaceCreateInfoKHR sci = { VK_STRUCTURE_TYPE_XLIB_SURFACE_CREATE_INFO_KHR };
        sci.dpy    = dpy;
        sci.window = child;
        if (vkCreateXlibSurfaceKHR(g_inst, &sci, NULL, &g_surf) != VK_SUCCESS) {
            goVKLog("vk_video_create: vkCreateXlibSurfaceKHR failed", 2); goto fail;
        }
    }

    if (!vk_create_swapchain(cw, ch)) {
        goVKLog("vk_video_create: swapchain creation failed", 2); goto fail;
    }
    if (!vk_video_create_common(x, y, w, h)) goto fail;
    return 1;

fail:
    vk_full_cleanup();
    return 0;
}

// Command buffers, sync objects and the render thread -- shared by the X11
// and Wayland hosts once g_surf / the swapchain exist. 0 on failure (the
// caller cleans up).
static int vk_video_create_common(int x, int y, int w, int h) {
    {
        VkCommandPoolCreateInfo cpci = { VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO };
        cpci.queueFamilyIndex = g_qfam;
        cpci.flags            = VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT;
        if (vkCreateCommandPool(g_dev, &cpci, NULL, &g_cmdpool) != VK_SUCCESS) goto fail;
        VkCommandBufferAllocateInfo cbai = { VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO };
        cbai.commandPool        = g_cmdpool;
        cbai.level              = VK_COMMAND_BUFFER_LEVEL_PRIMARY;
        cbai.commandBufferCount = 1;
        if (vkAllocateCommandBuffers(g_dev, &cbai, &g_cmdbuf) != VK_SUCCESS) goto fail;
    }
    {
        VkSemaphoreCreateInfo semi = { VK_STRUCTURE_TYPE_SEMAPHORE_CREATE_INFO };
        VkFenceCreateInfo     fci  = { VK_STRUCTURE_TYPE_FENCE_CREATE_INFO };
        fci.flags = VK_FENCE_CREATE_SIGNALED_BIT;
        if (vkCreateSemaphore(g_dev, &semi, NULL, &g_img_sem) != VK_SUCCESS) goto fail;
        if (vkCreateSemaphore(g_dev, &semi, NULL, &g_rnd_sem) != VK_SUCCESS) goto fail;
        if (vkCreateFence(g_dev, &fci,  NULL, &g_fence)       != VK_SUCCESS) goto fail;
    }
    vk_pw_init_device();

    atomic_store(&g_dst_x, x);
    atomic_store(&g_dst_y, y);
    atomic_store(&g_dst_w, w);
    atomic_store(&g_dst_h, h);
    atomic_store(&g_hidden, 0);

    {
        int fds[2];
        if (pipe(fds) != 0) { goVKLog("vk_video_create: pipe failed", 2); goto fail; }
        g_pipe_r = fds[0]; g_pipe_w = fds[1];
    }

    g_submitted = 0; g_rendered = 0; g_fps_n = 0; g_fps_t0 = 0;
    g_ready = 0; g_stat_first = 0;
    g_stat_max_gap_ms = 0; g_last_blit_ts = 0;
    atomic_store(&g_active, 1);

    if (pthread_create(&g_thread, NULL, vk_render_thread, NULL) != 0) {
        atomic_store(&g_active, 0);
        goVKLog("vk_video_create: pthread_create failed", 2);
        goto fail;
    }

    {
        char msg[512];
        VkPhysicalDeviceProperties pr;
        vkGetPhysicalDeviceProperties(g_pdev, &pr);
        snprintf(msg, sizeof(msg),
                 "Vulkan/Linux renderer ready (%s) — GPU=%s rect=(%d,%d,%dx%d)",
                 g_is_wl ? "Wayland" : "X11", pr.deviceName, x, y, w, h);
        goVKLog(msg, 0);
    }
    return 1;

fail:
    return 0;
}

void vk_video_destroy(void) {
    if (!atomic_load(&g_active)) return;
    char msg[192];
    snprintf(msg, sizeof(msg),
             "Vulkan/Linux renderer destroyed — rendered=%lld submitted=%lld",
             g_rendered, g_submitted);
    vk_full_cleanup();
    goVKLog(msg, 0);
}

void vk_video_get_stats(long long *rendered, long long *submitted,
                        float *fps, int *fps_ready,
                        int *first_frame, int *fw, int *fh,
                        float *max_gap_ms) {
    *rendered    = g_stat_rendered;
    *submitted   = g_stat_submitted;
    *fps         = g_stat_fps;
    *fps_ready   = g_stat_fps_ready;
    *first_frame = g_stat_first;
    *fw          = g_stat_fw;
    *fh          = g_stat_fh;
    *max_gap_ms  = g_stat_max_gap_ms;
}

void vk_video_clear_pending_stats(void) {
    g_stat_fps_ready  = 0;
    g_stat_first      = 0;
    g_stat_max_gap_ms = 0.0f;
}

void vk_video_get_diag(long long *hb, int *stage) {
    *hb    = g_render_hb;
    *stage = g_render_stage;
}

// vk_video_get_gpu_name: see vk_video_impl_windows.c's identical function
// for the rationale -- copies the active Vulkan physical device's name into
// out, empty when no device has been selected yet this session.
void vk_video_get_gpu_name(char *out, int out_len) {
    if (!out || out_len <= 0) return;
    out[0] = '\0';
    if (g_pdev == VK_NULL_HANDLE) return;
    VkPhysicalDeviceProperties pr;
    vkGetPhysicalDeviceProperties(g_pdev, &pr);
    snprintf(out, out_len, "%s", pr.deviceName);
}

void vk_video_get_video_dest(int *dx, int *dy, int *dw, int *dh, int *sw, int *sh) {
    if (dx) *dx = atomic_load(&g_video_dx);
    if (dy) *dy = atomic_load(&g_video_dy);
    if (dw) *dw = atomic_load(&g_video_dw);
    if (dh) *dh = atomic_load(&g_video_dh);
    if (sw) *sw = atomic_load(&g_video_sw);
    if (sh) *sh = atomic_load(&g_video_sh);
}

// ─── HDR10 display capability probe ──────────────────────────────────────────

static int vk_pdev_surface_supports_hdr10(VkPhysicalDevice pdev, VkSurfaceKHR surf) {
    VkPhysicalDeviceProperties pr;
    vkGetPhysicalDeviceProperties(pdev, &pr);
    if (pr.apiVersion < VK_API_VERSION_1_3) return 0;

    VkPhysicalDeviceVulkan11Features f11 = { VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_1_FEATURES };
    VkPhysicalDeviceVulkan13Features f13 = { VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES };
    f11.pNext = &f13;
    VkPhysicalDeviceFeatures2 f2 = { VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, &f11 };
    vkGetPhysicalDeviceFeatures2(pdev, &f2);
    if (!f11.samplerYcbcrConversion || !f13.dynamicRendering) return 0;

    VkFormatProperties fp10;
    vkGetPhysicalDeviceFormatProperties(pdev, VK_FORMAT_G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16, &fp10);
    VkFormatFeatureFlags need = VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT |
                                VK_FORMAT_FEATURE_COSITED_CHROMA_SAMPLES_BIT |
                                VK_FORMAT_FEATURE_SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER_BIT;
    if ((fp10.optimalTilingFeatures & need) != need) return 0;

    uint32_t nfmt = 0;
    if (vkGetPhysicalDeviceSurfaceFormatsKHR(pdev, surf, &nfmt, NULL) != VK_SUCCESS || nfmt == 0)
        return 0;
    VkSurfaceFormatKHR *fmts = malloc(nfmt * sizeof(*fmts));
    if (!fmts) return 0;
    int ok = 0;
    if (vkGetPhysicalDeviceSurfaceFormatsKHR(pdev, surf, &nfmt, fmts) == VK_SUCCESS) {
        for (uint32_t i = 0; i < nfmt; i++) {
            if (fmts[i].colorSpace == VK_COLOR_SPACE_HDR10_ST2084_EXT &&
                (fmts[i].format == VK_FORMAT_A2B10G10R10_UNORM_PACK32 ||
                 fmts[i].format == VK_FORMAT_A2R10G10B10_UNORM_PACK32)) {
                ok = 1;
                break;
            }
        }
    }
    free(fmts);
    return ok;
}

typedef struct {
    struct wl_compositor *comp;
} HdrWlProbe;

static void hdr_wl_reg_global(void *data, struct wl_registry *r, uint32_t name,
                              const char *iface, uint32_t version) {
    HdrWlProbe *p = (HdrWlProbe *)data;
    if (strcmp(iface, wl_compositor_interface.name) == 0) {
        p->comp = wl_registry_bind(r, name, &wl_compositor_interface, version < 4 ? version : 4);
    }
}
static void hdr_wl_reg_remove(void *data, struct wl_registry *r, uint32_t name) {
    (void)data; (void)r; (void)name;
}
static const struct wl_registry_listener hdr_wl_reg_listener = { hdr_wl_reg_global, hdr_wl_reg_remove };

// vk_video_hdr_supported reports whether this Linux display + Vulkan driver
// can present an HDR10 (BT.2020 + PQ) swapchain with 10-bit YCbCr sampling.
int vk_video_hdr_supported(void) {
    if (getenv("USBRIDGE_VK_DISABLE")) return 0;

    // Fast path: reuse the active overlay's device & surface.
    if (atomic_load(&g_active) && g_pdev != VK_NULL_HANDLE && g_surf != VK_NULL_HANDLE) {
        return g_has_colorspace_ext && vk_pdev_surface_supports_hdr10(g_pdev, g_surf);
    }

    // Check VK_EXT_swapchain_colorspace availability first.
    int has_csp = 0;
    uint32_t navail = 0;
    if (vkEnumerateInstanceExtensionProperties(NULL, &navail, NULL) != VK_SUCCESS || navail == 0)
        return 0;
    VkExtensionProperties *avail = malloc(navail * sizeof(*avail));
    if (!avail) return 0;
    if (vkEnumerateInstanceExtensionProperties(NULL, &navail, avail) == VK_SUCCESS) {
        for (uint32_t i = 0; i < navail; i++) {
            if (strcmp(avail[i].extensionName, VK_EXT_SWAPCHAIN_COLOR_SPACE_EXTENSION_NAME) == 0) {
                has_csp = 1;
                break;
            }
        }
    }
    free(avail);
    if (!has_csp) return 0;

    const char *wl_env = getenv("WAYLAND_DISPLAY");
    int use_wl = (wl_env && wl_env[0] != '\0');
    const char *exts[3] = {
        VK_KHR_SURFACE_EXTENSION_NAME,
        use_wl ? VK_KHR_WAYLAND_SURFACE_EXTENSION_NAME : VK_KHR_XLIB_SURFACE_EXTENSION_NAME,
        VK_EXT_SWAPCHAIN_COLOR_SPACE_EXTENSION_NAME,
    };
    VkApplicationInfo app = { VK_STRUCTURE_TYPE_APPLICATION_INFO };
    app.apiVersion = VK_API_VERSION_1_3;
    VkInstanceCreateInfo ici = { VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO };
    ici.pApplicationInfo = &app;
    ici.enabledExtensionCount = 3;
    ici.ppEnabledExtensionNames = exts;

    VkInstance inst = VK_NULL_HANDLE;
    if (vkCreateInstance(&ici, NULL, &inst) != VK_SUCCESS) return 0;

    struct wl_display  *w_dpy  = NULL;
    struct wl_registry *w_reg  = NULL;
    HdrWlProbe          w_pr   = {0};
    struct wl_surface  *w_surf = NULL;
    Display            *x_dpy  = NULL;
    Window              x_win  = 0;
    VkSurfaceKHR        surf   = VK_NULL_HANDLE;
    int                 result = 0;

    if (use_wl) {
        w_dpy = wl_display_connect(NULL);
        if (!w_dpy) goto cleanup;
        w_reg = wl_display_get_registry(w_dpy);
        wl_registry_add_listener(w_reg, &hdr_wl_reg_listener, &w_pr);
        wl_display_roundtrip(w_dpy);
        if (!w_pr.comp) goto cleanup;
        w_surf = wl_compositor_create_surface(w_pr.comp);
        if (!w_surf) goto cleanup;
        VkWaylandSurfaceCreateInfoKHR wci = { VK_STRUCTURE_TYPE_WAYLAND_SURFACE_CREATE_INFO_KHR };
        wci.display = w_dpy;
        wci.surface = w_surf;
        if (vkCreateWaylandSurfaceKHR(inst, &wci, NULL, &surf) != VK_SUCCESS) goto cleanup;
    } else {
        x_dpy = XOpenDisplay(NULL);
        if (!x_dpy) goto cleanup;
        int scr = DefaultScreen(x_dpy);
        x_win = XCreateSimpleWindow(x_dpy, RootWindow(x_dpy, scr), 0, 0, 16, 16, 0, 0, 0);
        if (!x_win) goto cleanup;
        VkXlibSurfaceCreateInfoKHR xci = { VK_STRUCTURE_TYPE_XLIB_SURFACE_CREATE_INFO_KHR };
        xci.dpy = x_dpy;
        xci.window = x_win;
        if (vkCreateXlibSurfaceKHR(inst, &xci, NULL, &surf) != VK_SUCCESS) goto cleanup;
    }

    uint32_t ndev = 0;
    if (vkEnumeratePhysicalDevices(inst, &ndev, NULL) == VK_SUCCESS && ndev > 0) {
        VkPhysicalDevice *devs = malloc(ndev * sizeof(*devs));
        if (devs) {
            if (vkEnumeratePhysicalDevices(inst, &ndev, devs) == VK_SUCCESS) {
                for (uint32_t i = 0; i < ndev; i++) {
                    if (vk_pdev_surface_supports_hdr10(devs[i], surf)) {
                        result = 1;
                        break;
                    }
                }
            }
            free(devs);
        }
    }

cleanup:
    if (surf != VK_NULL_HANDLE) vkDestroySurfaceKHR(inst, surf, NULL);
    if (inst != VK_NULL_HANDLE) vkDestroyInstance(inst, NULL);
    if (w_surf) wl_surface_destroy(w_surf);
    if (w_pr.comp) wl_compositor_destroy(w_pr.comp);
    if (w_reg) wl_registry_destroy(w_reg);
    if (w_dpy) wl_display_disconnect(w_dpy);
    if (x_win && x_dpy) XDestroyWindow(x_dpy, x_win);
    if (x_dpy) XCloseDisplay(x_dpy);
    return result;
}

static int vk_pdev_pw_format_supported(VkPhysicalDevice pdev, int c444, int hdr) {
    VkPhysicalDeviceProperties pr;
    vkGetPhysicalDeviceProperties(pdev, &pr);
    if (pr.apiVersion < VK_API_VERSION_1_3) return 0;

    VkPhysicalDeviceVulkan11Features f11 = { VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_1_FEATURES };
    VkPhysicalDeviceVulkan13Features f13 = { VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_3_FEATURES };
    f11.pNext = &f13;
    VkPhysicalDeviceFeatures2 f2 = { VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_FEATURES_2, &f11 };
    vkGetPhysicalDeviceFeatures2(pdev, &f2);
    if (!f11.samplerYcbcrConversion || !f13.dynamicRendering) return 0;

    VkFormat fmt = vk_pw_format(c444, hdr);
    VkFormatProperties fp;
    vkGetPhysicalDeviceFormatProperties(pdev, fmt, &fp);
    if (!(fp.optimalTilingFeatures & VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT)) return 0;

    VkImageFormatProperties ifp;
    return vkGetPhysicalDeviceImageFormatProperties(
        pdev, fmt, VK_IMAGE_TYPE_2D, VK_IMAGE_TILING_OPTIMAL,
        VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_STORAGE_BIT,
        VK_IMAGE_CREATE_MUTABLE_FORMAT_BIT | VK_IMAGE_CREATE_EXTENDED_USAGE_BIT,
        &ifp) == VK_SUCCESS;
}

// vk_video_pyrowave_color_supported reports whether this Linux GPU can decode
// PyroWave 4:4:4 and/or HDR10 (16-bit 3-plane YCbCr) directly on Vulkan.
int vk_video_pyrowave_color_supported(int c444, int hdr) {
    if (getenv("USBRIDGE_VK_DISABLE") || getenv("USBRIDGE_PYROWAVE_CPU")) return 0;
    if (atomic_load(&g_active) && g_pdev != VK_NULL_HANDLE) {
        return vk_pdev_pw_format_supported(g_pdev, c444, hdr);
    }
    VkApplicationInfo app = { VK_STRUCTURE_TYPE_APPLICATION_INFO };
    app.apiVersion = VK_API_VERSION_1_3;
    VkInstanceCreateInfo ici = { VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO };
    ici.pApplicationInfo = &app;
    VkInstance inst = VK_NULL_HANDLE;
    if (vkCreateInstance(&ici, NULL, &inst) != VK_SUCCESS) return 0;

    int ok = 0;
    uint32_t ndev = 0;
    if (vkEnumeratePhysicalDevices(inst, &ndev, NULL) == VK_SUCCESS && ndev > 0) {
        VkPhysicalDevice *devs = malloc(ndev * sizeof(*devs));
        if (devs) {
            if (vkEnumeratePhysicalDevices(inst, &ndev, devs) == VK_SUCCESS) {
                for (uint32_t i = 0; i < ndev; i++) {
                    if (vk_pdev_pw_format_supported(devs[i], c444, hdr)) {
                        ok = 1;
                        break;
                    }
                }
            }
            free(devs);
        }
    }
    vkDestroyInstance(inst, NULL);
    return ok;
}

#endif // defined(__linux__) && !defined(__ANDROID__)
