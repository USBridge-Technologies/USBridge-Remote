// What the app asks of UIKit; src/platform/ios.rs calls these. Strings come
// back from malloc, for Rust to give to us_ios_free.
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
