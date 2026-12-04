#include <TargetConditionals.h>
#if TARGET_OS_IPHONE

#import <UIKit/UIKit.h>
#import <QuartzCore/QuartzCore.h>

// Game controls overlay, iOS side (Go: touch_overlay.go, touchctl). A
// transparent UIView on the UIWindow above the Metal video overlay. It owns
// every touch in the video rect and reports each one to Go, which turns
// them into input; this side only hit-tests and draws. Each control is a
// few CALayers moved/recoloured on state changes, so nothing is redrawn
// per frame and the Metal renderer is untouched.

extern void touchOverlayEventFromObjC(int ident, int phase, float x, float y, int ctl, float viewW, float viewH);
extern void touchOverlayMenuFromObjC(void);

// A tap on the menu button folds the controls away; holding it this long
// asks Go for the layout menu instead.
static const NSTimeInterval kMenuLongPress = 0.45;

enum { kPhaseDown = 0, kPhaseMove = 1, kPhaseUp = 2, kPhaseCancel = 3 };
enum { kOwnerFree = -1, kOwnerMenu = -2 };

@interface USBTouchCtl : NSObject
@property (nonatomic, copy) NSString *type;
@property (nonatomic, copy) NSString *label;
@property (nonatomic, copy) NSString *mode;
@property (nonatomic) CGFloat x, y, size, w, h;
@property (nonatomic) BOOL lock2tap, floating, latched;
@property (nonatomic) int pressers;
@property (nonatomic) CFTimeInterval lastDown;
@property (nonatomic) CGPoint base; // floating stick centre while held
@property (nonatomic) BOOL hasBase;
@property (nonatomic, strong) CAShapeLayer *body;
@property (nonatomic, strong) CAShapeLayer *knob;
@property (nonatomic, strong) CATextLayer *text;
@end
@implementation USBTouchCtl
// Built without ARC (cgo shares one CFLAGS per package): release by hand.
- (void)dealloc {
    [_type release]; [_label release]; [_mode release];
    [_body removeFromSuperlayer]; [_body release];
    [_knob removeFromSuperlayer]; [_knob release];
    [_text removeFromSuperlayer]; [_text release];
    [super dealloc];
}
@end

@interface USBTouchOverlayView : UIView
@property (nonatomic, strong) NSArray<USBTouchCtl *> *ctls;
@property (nonatomic) CGFloat opacity;
@property (nonatomic) BOOL minimized;
@property (nonatomic, strong) NSMapTable<UITouch *, NSNumber *> *ids;   // touch -> pointer id
@property (nonatomic, strong) NSMutableDictionary<NSNumber *, NSNumber *> *owner; // id -> control
@property (nonatomic) int nextID;
@property (nonatomic) BOOL menuLongPressed;
@end

@implementation USBTouchOverlayView

- (instancetype)initWithFrame:(CGRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.backgroundColor = UIColor.clearColor;
        self.multipleTouchEnabled = YES;
        self.exclusiveTouch = NO;
        self.opaque = NO;
        _ids = [[NSMapTable weakToStrongObjectsMapTable] retain];
        _owner = [[NSMutableDictionary dictionary] retain];
        _opacity = 0.6;
    }
    return self;
}

static CGFloat num(NSDictionary *d, NSString *k, CGFloat def) {
    id v = d[k];
    return [v isKindOfClass:[NSNumber class]] ? [v doubleValue] : def;
}

static NSString *str(NSDictionary *d, NSString *k) {
    id v = d[k];
    return [v isKindOfClass:[NSString class]] ? v : @"";
}

- (void)setLayoutJSON:(NSString *)json {
    [self cancelAll];
    NSDictionary *o = [NSJSONSerialization JSONObjectWithData:[json dataUsingEncoding:NSUTF8StringEncoding] options:0 error:nil];
    if (![o isKindOfClass:[NSDictionary class]]) { self.ctls = @[]; return; }
    self.opacity = MAX(0.1, MIN(1.0, num(o, @"opacity", 0.6)));
    NSMutableArray *out = [NSMutableArray array];
    for (NSDictionary *d in ([o[@"controls"] isKindOfClass:[NSArray class]] ? o[@"controls"] : @[])) {
        if (![d isKindOfClass:[NSDictionary class]]) continue;
        USBTouchCtl *c = [[USBTouchCtl new] autorelease];
        c.type = str(d, @"type"); c.label = str(d, @"label"); c.mode = str(d, @"mode");
        c.x = num(d, @"x", 0.5); c.y = num(d, @"y", 0.5); c.size = num(d, @"size", 64);
        c.w = num(d, @"w", 0); c.h = num(d, @"h", 0);
        c.lock2tap = [d[@"lock2tap"] boolValue]; c.floating = [d[@"floating"] boolValue];
        c.body = [CAShapeLayer layer];
        c.body.lineWidth = 2;
        [self.layer addSublayer:c.body];
        if ([self isStick:c]) {
            c.knob = [CAShapeLayer layer];
            [self.layer addSublayer:c.knob];
        }
        c.text = [CATextLayer layer];
        c.text.contentsScale = UIScreen.mainScreen.scale;
        c.text.alignmentMode = kCAAlignmentCenter;
        c.text.foregroundColor = UIColor.whiteColor.CGColor;
        [self.layer addSublayer:c.text];
        [out addObject:c];
    }
    self.ctls = out;
    [self relayoutAll];
}

- (BOOL)isStick:(USBTouchCtl *)c {
    return [c.type isEqualToString:@"joystick"] || [c.type isEqualToString:@"pad_stick"];
}

- (CGPoint)centerOf:(USBTouchCtl *)c {
    if (c.hasBase) return c.base;
    return CGPointMake(c.x * self.bounds.size.width, c.y * self.bounds.size.height);
}

- (void)layoutSubviews {
    [super layoutSubviews];
    [self relayoutAll];
}

- (void)relayoutAll {
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    for (USBTouchCtl *c in self.ctls) [self restyle:c knob:CGPointZero];
    [CATransaction commit];
}

// restyle positions and colours one control; knob is the stick offset.
- (void)restyle:(USBTouchCtl *)c knob:(CGPoint)knob {
    BOOL hidden = self.minimized && ![c.type isEqualToString:@"menu"];
    c.body.hidden = hidden; c.knob.hidden = hidden; c.text.hidden = hidden;
    if (hidden) return;
    BOOL active = c.pressers > 0 || c.latched;
    CGFloat a = active ? MIN(1.0, self.opacity + 0.35) : self.opacity;
    CGPoint p = [self centerOf:c];
    CGFloat r = c.size / 2;
    NSString *label = c.label;
    CGFloat textR = r;
    if ([c.type isEqualToString:@"lookpad"]) {
        CGRect rc = CGRectMake(p.x - c.w / 2, p.y - c.h / 2, c.w, c.h);
        c.body.path = [UIBezierPath bezierPathWithRoundedRect:rc cornerRadius:16].CGPath;
        c.body.fillColor = [UIColor colorWithRed:0.08 green:0.08 blue:0.1 alpha:a * 0.25].CGColor;
        c.body.strokeColor = [UIColor colorWithWhite:1 alpha:a * 0.5].CGColor;
        if (label.length == 0) label = @"◎";
        textR = MIN(c.w, c.h) * 0.4;
    } else {
        c.body.path = [UIBezierPath bezierPathWithOvalInRect:CGRectMake(p.x - r, p.y - r, 2 * r, 2 * r)].CGPath;
        c.body.strokeColor = [UIColor colorWithWhite:1 alpha:a].CGColor;
        if ([self isStick:c]) {
            c.body.fillColor = [UIColor colorWithRed:0.08 green:0.08 blue:0.1 alpha:a * 0.4].CGColor;
            CGFloat kr = r * 0.42;
            c.knob.path = [UIBezierPath bezierPathWithOvalInRect:CGRectMake(p.x + knob.x - kr, p.y + knob.y - kr, 2 * kr, 2 * kr)].CGPath;
            c.knob.fillColor = active ? [UIColor colorWithRed:0.35 green:0.67 blue:1 alpha:a].CGColor
                                      : [UIColor colorWithRed:0.78 green:0.78 blue:1 alpha:a].CGColor;
            label = @""; // sticks speak for themselves
        } else {
            c.body.fillColor = active ? [UIColor colorWithRed:0.27 green:0.55 blue:1 alpha:a].CGColor
                                      : [UIColor colorWithRed:0.08 green:0.08 blue:0.1 alpha:a * 0.6].CGColor;
            if ([c.type isEqualToString:@"menu"] && self.minimized) label = @"🎮";
        }
    }
    CGFloat fs = textR * 0.8;
    UIFont *font = [UIFont boldSystemFontOfSize:fs];
    CGFloat tw = [label sizeWithAttributes:@{NSFontAttributeName: font}].width;
    if (tw > textR * 1.7 && tw > 0) { fs *= textR * 1.7 / tw; font = [UIFont boldSystemFontOfSize:fs]; }
    c.text.string = label;
    c.text.font = (__bridge CFTypeRef)font.fontName;
    c.text.fontSize = fs;
    c.text.opacity = MIN(1.0, a + 0.25);
    c.text.frame = CGRectMake(p.x - textR * 1.2, p.y - font.lineHeight / 2, textR * 2.4, font.lineHeight + 2);
}

- (int)hit:(CGPoint)pt {
    for (int i = (int)self.ctls.count - 1; i >= 0; i--) {
        USBTouchCtl *c = self.ctls[i];
        if (self.minimized && ![c.type isEqualToString:@"menu"]) continue;
        CGPoint p = CGPointMake(c.x * self.bounds.size.width, c.y * self.bounds.size.height);
        if ([c.type isEqualToString:@"lookpad"]) {
            if (fabs(pt.x - p.x) <= c.w / 2 && fabs(pt.y - p.y) <= c.h / 2) return i;
            continue;
        }
        // Sticks get a generous zone so a thumb landing off-centre still grabs them.
        CGFloat slack = [self isStick:c] ? 1.4 : 1.15;
        if (hypot(pt.x - p.x, pt.y - p.y) <= c.size / 2 * slack) return i;
    }
    return kOwnerFree;
}

- (void)send:(int)ident phase:(int)phase at:(CGPoint)pt ctl:(int)ctl {
    touchOverlayEventFromObjC(ident, phase, pt.x, pt.y, ctl, self.bounds.size.width, self.bounds.size.height);
}

- (CGPoint)knobFor:(USBTouchCtl *)c at:(CGPoint)pt {
    CGPoint b = [self centerOf:c];
    CGFloat dx = pt.x - b.x, dy = pt.y - b.y, d = hypot(dx, dy), r = c.size / 2;
    if (d > r && d > 0) { dx = dx / d * r; dy = dy / d * r; }
    return CGPointMake(dx, dy);
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    for (UITouch *t in touches) {
        int ident = self.nextID++;
        [self.ids setObject:@(ident) forKey:t];
        CGPoint pt = [t locationInView:self];
        int ci = [self hit:pt];
        if (ci >= 0 && [self.ctls[ci].type isEqualToString:@"menu"]) {
            self.owner[@(ident)] = @(kOwnerMenu);
            self.menuLongPressed = NO;
            [NSObject cancelPreviousPerformRequestsWithTarget:self selector:@selector(menuLongPress) object:nil];
            [self performSelector:@selector(menuLongPress) withObject:nil afterDelay:kMenuLongPress];
            continue;
        }
        self.owner[@(ident)] = @(ci);
        if (ci >= 0) {
            USBTouchCtl *c = self.ctls[ci];
            CFTimeInterval now = CACurrentMediaTime();
            if ([c.mode isEqualToString:@"toggle"]) c.latched = !c.latched;
            else if (c.latched) c.latched = NO; // tap on a locked hold/turbo button unlocks it
            else if (c.lock2tap && now - c.lastDown < 0.3) { c.latched = YES; c.lastDown = 0; }
            else c.lastDown = now;
            c.pressers++;
            if ([self isStick:c] && c.floating) { c.base = pt; c.hasBase = YES; }
            [self restyle:c knob:[self isStick:c] ? [self knobFor:c at:pt] : CGPointZero];
        }
        [self send:ident phase:kPhaseDown at:pt ctl:ci];
    }
    [CATransaction commit];
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    for (UITouch *t in touches) {
        NSNumber *ident = [self.ids objectForKey:t];
        if (!ident) continue;
        int ci = [self.owner[ident] intValue];
        if (ci == kOwnerMenu) continue;
        CGPoint pt = [t locationInView:self];
        if (ci >= 0 && [self isStick:self.ctls[ci]]) [self restyle:self.ctls[ci] knob:[self knobFor:self.ctls[ci] at:pt]];
        [self send:ident.intValue phase:kPhaseMove at:pt ctl:ci];
    }
    [CATransaction commit];
}

- (void)endTouches:(NSSet<UITouch *> *)touches phase:(int)phase {
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    for (UITouch *t in touches) {
        NSNumber *ident = [self.ids objectForKey:t];
        if (!ident) continue;
        [self.ids removeObjectForKey:t];
        int ci = [self.owner[ident] intValue];
        [self.owner removeObjectForKey:ident];
        if (ci == kOwnerMenu) {
            [NSObject cancelPreviousPerformRequestsWithTarget:self selector:@selector(menuLongPress) object:nil];
            if (phase == kPhaseUp && !self.menuLongPressed) { self.minimized = !self.minimized; [self relayoutAll]; }
            continue;
        }
        CGPoint pt = [t locationInView:self];
        if (ci >= 0) {
            USBTouchCtl *c = self.ctls[ci];
            if (c.pressers > 0) c.pressers--;
            if (c.pressers == 0) c.hasBase = NO;
            [self restyle:c knob:CGPointZero];
        }
        [self send:ident.intValue phase:phase at:pt ctl:ci];
    }
    [CATransaction commit];
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event { [self endTouches:touches phase:kPhaseUp]; }
- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event { [self endTouches:touches phase:kPhaseCancel]; }

- (void)menuLongPress {
    self.menuLongPressed = YES;
    if (@available(iOS 10.0, *)) {
        UIImpactFeedbackGenerator *g = [[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleMedium];
        [g impactOccurred];
        [g release];
    }
    touchOverlayMenuFromObjC();
}

// cancelAll ends every pointer (Go releases its own side on hide / layout change).
- (void)cancelAll {
    [NSObject cancelPreviousPerformRequestsWithTarget:self selector:@selector(menuLongPress) object:nil];
    for (NSNumber *ident in self.owner.allKeys) {
        if (self.owner[ident].intValue != kOwnerMenu) [self send:ident.intValue phase:kPhaseCancel at:CGPointZero ctl:kOwnerFree];
    }
    [self.owner removeAllObjects];
    [self.ids removeAllObjects];
    for (USBTouchCtl *c in self.ctls) { c.pressers = 0; c.latched = NO; c.hasBase = NO; }
}

@end

static USBTouchOverlayView *gOverlay;

static UIWindow *usbKeyWindow(void) {
    if (@available(iOS 13.0, *)) {
        for (UIScene *scene in UIApplication.sharedApplication.connectedScenes) {
            if (![scene isKindOfClass:[UIWindowScene class]]) continue;
            for (UIWindow *w in ((UIWindowScene *)scene).windows) {
                if (w.isKeyWindow) return w;
            }
        }
    }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    return UIApplication.sharedApplication.keyWindow;
#pragma clang diagnostic pop
}

void touchOverlayIOSShow(const char *json, float x, float y, float w, float h) {
    NSString *js = [NSString stringWithUTF8String:json];
    dispatch_async(dispatch_get_main_queue(), ^{
        UIWindow *win = usbKeyWindow();
        if (!win) return;
        if (!gOverlay) gOverlay = [[USBTouchOverlayView alloc] initWithFrame:CGRectMake(x, y, w, h)];
        gOverlay.frame = CGRectMake(x, y, w, h);
        if (gOverlay.superview != win) [win addSubview:gOverlay];
        [win bringSubviewToFront:gOverlay];
        [gOverlay setLayoutJSON:js];
    });
}

void touchOverlayIOSSetLayout(const char *json) {
    NSString *js = [NSString stringWithUTF8String:json];
    dispatch_async(dispatch_get_main_queue(), ^{ [gOverlay setLayoutJSON:js]; });
}

void touchOverlayIOSSetRect(float x, float y, float w, float h) {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!gOverlay.superview) return;
        gOverlay.frame = CGRectMake(x, y, w, h);
        // A recreated Metal overlay lands above us: stay on top.
        [gOverlay.superview bringSubviewToFront:gOverlay];
    });
}

void touchOverlayIOSHide(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        [gOverlay cancelAll];
        [gOverlay removeFromSuperview];
    });
}

#endif
