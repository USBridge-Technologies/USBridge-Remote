#include <TargetConditionals.h>
#if TARGET_OS_IPHONE

#import <UIKit/UIKit.h>

extern void deliverEdgeBackFromObjC(void);

// A round exit button on a window of its own, above the Fyne window, the Metal
// video layer and the game overlay, so none of them can cover it or swallow its
// touches. The window passes every touch outside the button through.

@interface USBExitRootController : UIViewController
@end
@implementation USBExitRootController
- (UIInterfaceOrientationMask)supportedInterfaceOrientations { return UIInterfaceOrientationMaskAll; }
@end

@interface USBExitWindow : UIWindow
@end
@implementation USBExitWindow
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
    UIView *v = [super hitTest:point withEvent:event];
    if (v == self || v == self.rootViewController.view) return nil;
    return v;
}
@end

@interface USBExitTarget : NSObject
- (void)tapped;
@end
@implementation USBExitTarget
- (void)tapped { deliverEdgeBackFromObjC(); }
@end

static USBExitWindow *gExitWindow = nil;
static USBExitTarget *gExitTarget = nil;

static UIWindowScene *USBExitActiveScene(void) {
    if (@available(iOS 13.0, *)) {
        for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
            if ([scene isKindOfClass:[UIWindowScene class]]) return (UIWindowScene *)scene;
        }
    }
    return nil;
}

static void USBExitBuildWindow(void) {
    UIWindow *w = nil;
    UIWindowScene *scene = USBExitActiveScene();
    if (scene) {
        w = [[USBExitWindow alloc] initWithWindowScene:scene];
    } else {
        w = [[USBExitWindow alloc] initWithFrame:[UIScreen mainScreen].bounds];
    }
    w.windowLevel = UIWindowLevelAlert + 1;
    w.backgroundColor = [UIColor clearColor];
    USBExitRootController *vc = [[USBExitRootController alloc] init];
    vc.view.backgroundColor = [UIColor clearColor];
    w.rootViewController = vc;

    gExitTarget = [[USBExitTarget alloc] init];
    UIButton *b = [UIButton buttonWithType:UIButtonTypeCustom];
    b.frame = CGRectMake(12, 12, 44, 44);
    b.autoresizingMask = UIViewAutoresizingFlexibleLeftMargin; // stays at the right edge on rotation
    b.backgroundColor = [UIColor colorWithWhite:0 alpha:0.5];
    b.layer.cornerRadius = 22;
    b.layer.borderWidth = 1;
    b.layer.borderColor = [UIColor colorWithWhite:1 alpha:0.35].CGColor;
    b.tintColor = [UIColor whiteColor];
    b.accessibilityLabel = @"Exit fullscreen";
    UIImage *img = nil;
    if (@available(iOS 13.0, *)) img = [UIImage systemImageNamed:@"arrow.down.right.and.arrow.up.left"];
    if (img) {
        [b setImage:img forState:UIControlStateNormal];
    } else {
        [b setTitle:@"✕" forState:UIControlStateNormal];
        b.titleLabel.font = [UIFont systemFontOfSize:20];
    }
    [b addTarget:gExitTarget action:@selector(tapped) forControlEvents:UIControlEventTouchUpInside];
    b.tag = 1;
    [vc.view addSubview:b];
    gExitWindow = (USBExitWindow *)w;
}

void usbridgeFullscreenExitButton(int on) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!on) {
            gExitWindow.hidden = YES;
            return;
        }
        if (!gExitWindow) USBExitBuildWindow();
        UIView *b = [gExitWindow.rootViewController.view viewWithTag:1];
        CGFloat top = 12;
        if (@available(iOS 11.0, *)) top = MAX(gExitWindow.safeAreaInsets.top, 20) + 8;
        // Top right: the game overlay's controls sit on the left.
        CGFloat width = gExitWindow.rootViewController.view.bounds.size.width;
        if (width <= 0) width = gExitWindow.bounds.size.width;
        b.frame = CGRectMake(width - 12 - 44, top, 44, 44);
        gExitWindow.hidden = NO;
    });
}

#endif // TARGET_OS_IPHONE
