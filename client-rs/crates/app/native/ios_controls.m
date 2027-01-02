// A view over the picture that takes every finger on it and draws the game
// controls, if there are any: GameControls.kt of Android, in UIKit. What the
// fingers do is up to Rust (`usbridge_core::game`). Everything is in points.
#import <UIKit/UIKit.h>
#include <stdlib.h>

enum { DOWN, MOVED, UP, LOST };
// Numbers that Rust tells of a control: lit, the knob's place, and how far its middle moved.
enum { LIT, KNOB_X, KNOB_Y, BASE_X, BASE_Y, MARKS };

// Fills `marks`, which has room for `count` numbers.
extern void us_ios_touched(int finger, int phase, float x, float y, float *marks, int count);

@interface USControlsView : UIView
@end

@implementation USControlsView {
    NSDictionary *_looks;
    NSArray<NSDictionary *> *_controls;
    NSMutableData *_marks;
    NSMutableDictionary<NSValue *, NSNumber *> *_fingers;
}

- (instancetype)initWithFrame:(CGRect)frame {
    if ((self = [super initWithFrame:frame])) {
        self.multipleTouchEnabled = YES;
        self.opaque = NO;
        self.backgroundColor = UIColor.clearColor;
        self.contentMode = UIViewContentModeRedraw;
        // Above the picture, whichever of them came first.
        self.layer.zPosition = 2000;
        _fingers = [NSMutableDictionary new];
    }
    return self;
}

- (void)setLooks:(NSDictionary *)looks {
    _looks = looks;
    _controls = looks[@"controls"];
    _marks = [NSMutableData dataWithLength:_controls.count * MARKS * sizeof(float)];
    // Rust has let go of them, too.
    [_fingers removeAllObjects];
    [self setNeedsDisplay];
}

- (void)tell:(NSSet<UITouch *> *)touches phase:(int)phase {
    for (UITouch *touch in touches) {
        NSValue *key = [NSValue valueWithNonretainedObject:touch];
        if (phase == DOWN) {
            int free = 0;
            while ([_fingers.allValues containsObject:@(free)]) free++;
            _fingers[key] = @(free);
        }
        NSNumber *finger = _fingers[key];
        if (!finger) continue;
        if (phase >= UP) [_fingers removeObjectForKey:key];
        CGPoint at = [touch locationInView:self];
        // The layout may change meanwhile.
        NSMutableData *marks = _marks;
        us_ios_touched(finger.intValue, phase, at.x, at.y, marks.mutableBytes, (int)(marks.length / sizeof(float)));
    }
    if (_controls.count) [self setNeedsDisplay];
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event { [self tell:touches phase:DOWN]; }
- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event { [self tell:touches phase:MOVED]; }
- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event { [self tell:touches phase:UP]; }
- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event { [self tell:touches phase:LOST]; }

- (UIColor *)color:(NSString *)name strength:(CGFloat)strength {
    uint32_t argb = (uint32_t)[_looks[name] intValue];
    CGFloat alpha = MIN(1, (argb >> 24) / 255.0 * strength);
    return [UIColor colorWithRed:(argb >> 16 & 255) / 255.0 green:(argb >> 8 & 255) / 255.0 blue:(argb & 255) / 255.0 alpha:alpha];
}

// All of a control is inside.
static CGFloat middle(CGFloat share, CGFloat size, CGFloat all) {
    return size >= all ? all / 2 : MIN(MAX(share * all, size / 2), all - size / 2);
}

- (void)drawRect:(CGRect)rect {
    const float *marks = _marks.bytes;
    for (NSUInteger i = 0; i < _controls.count; i++) [self draw:_controls[i] mark:marks + i * MARKS];
}

- (void)draw:(NSDictionary *)control mark:(const float *)mark {
    CGFloat width = [control[@"width"] doubleValue], height = [control[@"height"] doubleValue], radius = [control[@"radius"] doubleValue];
    CGFloat strength = [_looks[@"strength"] doubleValue];
    if (mark[LIT]) strength = MAX(1, strength);
    NSString *kind = mark[LIT] ? @"Lit" : [control[@"strong"] boolValue] ? @"Strong" : @"";
    CGFloat x = middle([control[@"x"] doubleValue], width, self.bounds.size.width) + mark[BASE_X];
    CGFloat y = middle([control[@"y"] doubleValue], height, self.bounds.size.height) + mark[BASE_Y];

    UIBezierPath *shape = [UIBezierPath bezierPathWithRoundedRect:CGRectMake(x - width / 2, y - height / 2, width, height) cornerRadius:radius];
    [[self color:[@"fill" stringByAppendingString:kind] strength:strength] setFill];
    [shape fill];
    [[self color:[@"edge" stringByAppendingString:kind] strength:strength] setStroke];
    [shape stroke];
    if ([control[@"shape"] isEqual:@"stick"]) {
        CGFloat knob = width / 2 * 0.42;
        [[self color:@"knob" strength:strength] setFill];
        [[UIBezierPath bezierPathWithOvalInRect:CGRectMake(x + mark[KNOB_X] - knob, y + mark[KNOB_Y] - knob, knob * 2, knob * 2)] fill];
    }
    UIColor *ink = [self color:@"ink" strength:strength];
    NSString *text = control[@"text"];
    if ([control[@"menu"] boolValue]) {
        UIBezierPath *lines = [UIBezierPath bezierPath];
        lines.lineWidth = 1.5;
        lines.lineCapStyle = kCGLineCapRound;
        for (int line = -1; line <= 1; line++) {
            [lines moveToPoint:CGPointMake(x - 6, y + line * 5)];
            [lines addLineToPoint:CGPointMake(x + 6, y + line * 5)];
        }
        [ink setStroke];
        [lines stroke];
    } else if (text.length) {
        CGFloat size = MIN(MAX(height * 0.3, 10), 15), room = width - 6;
        CGFloat wide = [text sizeWithAttributes:@{ NSFontAttributeName: [UIFont boldSystemFontOfSize:size] }].width;
        // A long one such as "CTRL+G" is made to fit.
        if (wide > room) size *= room / wide;
        NSDictionary *look = @{ NSFontAttributeName: [UIFont boldSystemFontOfSize:size], NSForegroundColorAttributeName: ink };
        CGSize taken = [text sizeWithAttributes:look];
        [text drawAtPoint:CGPointMake(x - taken.width / 2, y - taken.height / 2) withAttributes:look];
    }
}
@end

static USControlsView *g_controls;

// Main thread. `layout` is what `pages/game/drawing.rs` writes; the place is
// in pixels of the window.
void us_ios_show_controls(UIWindow *window, const char *layout, int x, int y, int width, int height) {
    NSDictionary *looks = [NSJSONSerialization JSONObjectWithData:[NSData dataWithBytes:layout length:strlen(layout)] options:0 error:nil];
    if (!window || !looks) return;
    CGFloat scale = window.screen.scale;
    if (!g_controls) g_controls = [[USControlsView alloc] initWithFrame:CGRectZero];
    if (g_controls.superview != window) [window addSubview:g_controls];
    g_controls.frame = CGRectMake(x / scale, y / scale, width / scale, height / scale);
    [g_controls setLooks:looks];
}

void us_ios_hide_controls(void) {
    [g_controls removeFromSuperview];
    g_controls = nil;
}
