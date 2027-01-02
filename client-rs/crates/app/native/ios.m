// What the app asks of UIKit; src/platform/ios.rs calls these. Strings come
// back from malloc, for Rust to give to us_ios_free.
#import <AVFoundation/AVFoundation.h>
#import <SafariServices/SafariServices.h>
#import <UIKit/UIKit.h>
#include <stdlib.h>
#include <string.h>

static void on_main(dispatch_block_t block) {
    if ([NSThread isMainThread]) block(); else dispatch_sync(dispatch_get_main_queue(), block);
}

static char *copy_of(NSString *text) {
    if (!text) return NULL;
    const char *utf8 = text.UTF8String;
    return utf8 ? strdup(utf8) : NULL;
}

void us_ios_free(char *text) { free(text); }

void us_ios_copy_text(const char *text) {
    NSString *value = [NSString stringWithUTF8String:text] ?: @"";
    on_main(^{ UIPasteboard.generalPasteboard.string = value; });
}

// iOS asks the user to allow it, so only when they paste.
char *us_ios_read_text(void) {
    __block NSString *text = nil;
    on_main(^{ text = UIPasteboard.generalPasteboard.string; });
    return copy_of(text);
}

// Changes with every copy, without reading what was copied.
long us_ios_pasteboard_stamp(void) {
    __block long stamp = 0;
    on_main(^{ stamp = (long)UIPasteboard.generalPasteboard.changeCount; });
    return stamp;
}

int us_ios_open_url(const char *url) {
    NSURL *link = [NSURL URLWithString:[NSString stringWithUTF8String:url] ?: @""];
    if (!link) return 0;
    dispatch_async(dispatch_get_main_queue(), ^{
        [UIApplication.sharedApplication openURL:link options:@{} completionHandler:nil];
    });
    return 1;
}

// Where the app keeps its files, and where the Files app shows them.
char *us_ios_folder(int documents) {
    NSSearchPathDirectory which = documents ? NSDocumentDirectory : NSApplicationSupportDirectory;
    NSString *path = NSSearchPathForDirectoriesInDomains(which, NSUserDomainMask, YES).firstObject;
    if (path) [NSFileManager.defaultManager createDirectoryAtPath:path withIntermediateDirectories:YES attributes:nil error:nil];
    return copy_of(path);
}

static UIWindow *key_window(void) {
    for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
        if (![scene isKindOfClass:UIWindowScene.class]) continue;
        for (UIWindow *window in ((UIWindowScene *)scene).windows) if (window.isKeyWindow) return window;
    }
    return nil;
}

// A page to sign in on, over the app, so that it can be closed by it.
static __weak SFSafariViewController *g_sign_in;

int us_ios_open_sign_in(const char *url) {
    NSURL *link = [NSURL URLWithString:[NSString stringWithUTF8String:url] ?: @""];
    if (![@[ @"http", @"https" ] containsObject:link.scheme.lowercaseString ?: @""]) return 0;
    dispatch_async(dispatch_get_main_queue(), ^{
        UIViewController *top = key_window().rootViewController;
        while (top.presentedViewController) top = top.presentedViewController;
        SFSafariViewController *page = [[SFSafariViewController alloc] initWithURL:link];
        g_sign_in = page;
        [top presentViewController:page animated:YES completion:nil];
    });
    return 1;
}

void us_ios_close_sign_in(void) {
    dispatch_async(dispatch_get_main_queue(), ^{ [g_sign_in dismissViewControllerAnimated:YES completion:nil]; });
}

void us_ios_buzz(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        [[[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleMedium] impactOccurred];
    });
}

// Turns the screen with the picture, and back to how it is held.
// A tablet has room either way, and stays as it is held.
void us_ios_set_landscape(int on) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (UIDevice.currentDevice.userInterfaceIdiom == UIUserInterfaceIdiomPad) return;
        UIInterfaceOrientationMask how = on || UIDeviceOrientationIsLandscape(UIDevice.currentDevice.orientation) ? UIInterfaceOrientationMaskLandscape : UIInterfaceOrientationMaskPortrait;
        UIWindowSceneGeometryPreferencesIOS *wish = [[UIWindowSceneGeometryPreferencesIOS alloc] initWithInterfaceOrientations:how];
        [key_window().windowScene requestGeometryUpdateWithPreferences:wish errorHandler:^(NSError *error) { NSLog(@"[USBridge] the screen was not turned: %@", error); }];
    });
}

int us_ios_camera_denied(void) {
    AVAuthorizationStatus status = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeVideo];
    return status == AVAuthorizationStatusDenied || status == AVAuthorizationStatusRestricted;
}

void us_ios_show_controls(UIWindow *window, const char *layout, int x, int y, int width, int height);
void us_ios_hide_controls(void);

void us_ios_lay_controls(const char *layout, int x, int y, int width, int height) {
    on_main(^{
        if (layout) us_ios_show_controls(key_window(), layout, x, y, width, height);
        else us_ios_hide_controls();
    });
}
