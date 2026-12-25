// Asks the compositor to leave its shortcuts (Alt+Tab, the Super key) to our
// window while that has the keyboard: zwp_keyboard_shortcuts_inhibit_v1. The
// keys then reach the window as any other.
//
// Everything is on an event queue of its own, so nothing here is dispatched by
// the UI toolkit, which owns the display.
#include <stdint.h>
#include <string.h>
#include <wayland-client.h>

#include "wl-shortcuts-inhibit-client-protocol.h"

static struct wl_display *k_display;
static struct wl_event_queue *k_queue;
static struct wl_display *k_wrapper;
static struct wl_registry *k_registry;
static struct wl_seat *k_seat;
static struct zwp_keyboard_shortcuts_inhibit_manager_v1 *k_manager;
static struct zwp_keyboard_shortcuts_inhibitor_v1 *k_inhibitor;

static void on_global(void *data, struct wl_registry *registry, uint32_t name, const char *interface, uint32_t version) {
    (void)data; (void)version;
    if (!k_seat && strcmp(interface, wl_seat_interface.name) == 0) {
        k_seat = wl_registry_bind(registry, name, &wl_seat_interface, 1);
    } else if (!k_manager && strcmp(interface, zwp_keyboard_shortcuts_inhibit_manager_v1_interface.name) == 0) {
        k_manager = wl_registry_bind(registry, name, &zwp_keyboard_shortcuts_inhibit_manager_v1_interface, 1);
    }
}
static void on_global_remove(void *data, struct wl_registry *registry, uint32_t name) {
    (void)data; (void)registry; (void)name;
}
static const struct wl_registry_listener k_listener = { on_global, on_global_remove };

void us_wl_keys_release(void) {
    if (k_inhibitor) zwp_keyboard_shortcuts_inhibitor_v1_destroy(k_inhibitor);
    if (k_manager) zwp_keyboard_shortcuts_inhibit_manager_v1_destroy(k_manager);
    if (k_seat) wl_seat_destroy(k_seat);
    if (k_registry) wl_registry_destroy(k_registry);
    if (k_wrapper) wl_proxy_wrapper_destroy(k_wrapper);
    if (k_display) wl_display_flush(k_display);
    if (k_queue) wl_event_queue_destroy(k_queue);
    k_inhibitor = NULL; k_manager = NULL; k_seat = NULL; k_registry = NULL; k_wrapper = NULL; k_queue = NULL; k_display = NULL;
}

int us_wl_keys_grab(uintptr_t display, uintptr_t surface) {
    us_wl_keys_release();
    if (!display || !surface) return 0;
    k_display = (struct wl_display *)display;
    k_queue = wl_display_create_queue(k_display);
    k_wrapper = wl_proxy_create_wrapper(k_display);
    if (!k_queue || !k_wrapper) goto fail;
    wl_proxy_set_queue((struct wl_proxy *)k_wrapper, k_queue);
    k_registry = wl_display_get_registry(k_wrapper);
    wl_registry_add_listener(k_registry, &k_listener, NULL);
    if (wl_display_roundtrip_queue(k_display, k_queue) < 0 || !k_seat || !k_manager) goto fail;
    k_inhibitor = zwp_keyboard_shortcuts_inhibit_manager_v1_inhibit_shortcuts(k_manager, (struct wl_surface *)surface, k_seat);
    wl_display_flush(k_display);
    return 1;
fail:
    us_wl_keys_release();
    return 0;
}
