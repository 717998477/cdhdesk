// Only called by the annotation worker. AppKit retains a copy of the paths, not the Rust buffers.
#import <AppKit/AppKit.h>

typedef struct {
    const int32_t (*points)[2];
    size_t count;
    uint32_t color, width;
} AHPath;

@interface AHAnnotationView : NSView
@property (copy) NSArray<NSBezierPath *> *paths;
@property (copy) NSArray<NSColor *> *colors;
@end

@implementation AHAnnotationView
- (BOOL)isFlipped { return YES; }
- (void)drawRect:(NSRect)rect {
    NSRectFillUsingOperation(rect, NSCompositingOperationClear);
    for (NSUInteger i = 0; i < self.paths.count; i++) {
        [self.colors[i] setStroke];
        [self.paths[i] stroke];
    }
}
@end

void *ah_annotation_open(uint32_t display) {
    __block void *result = NULL;
    dispatch_sync(dispatch_get_main_queue(), ^{
        for (NSScreen *screen in NSScreen.screens) {
            if ([screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue] != display) continue;
            NSWindow *w = [[NSWindow alloc] initWithContentRect:screen.frame
                                                      styleMask:NSWindowStyleMaskBorderless
                                                        backing:NSBackingStoreBuffered defer:NO];
            w.releasedWhenClosed = NO;
            w.opaque = NO;
            w.backgroundColor = NSColor.clearColor;
            w.hasShadow = NO;
            w.ignoresMouseEvents = YES;
            w.canHide = NO;
            w.level = NSStatusWindowLevel;
            w.excludedFromWindowsMenu = YES;
            w.animationBehavior = NSWindowAnimationBehaviorNone;
            w.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces | NSWindowCollectionBehaviorStationary |
                                   NSWindowCollectionBehaviorIgnoresCycle | NSWindowCollectionBehaviorFullScreenAuxiliary;
            w.contentView = [[AHAnnotationView alloc] initWithFrame:w.contentView.bounds];
            result = (__bridge_retained void *)w;
            break;
        }
    });
    return result;
}

void ah_annotation_paint(void *window, const AHPath *paths, size_t count, double scale) {
    dispatch_sync(dispatch_get_main_queue(), ^{
        @autoreleasepool {
            NSWindow *w = (__bridge NSWindow *)window;
            AHAnnotationView *view = (AHAnnotationView *)w.contentView;
            NSMutableArray *lines = [NSMutableArray arrayWithCapacity:count];
            NSMutableArray *colors = [NSMutableArray arrayWithCapacity:count];
            for (size_t i = 0; i < count; i++) {
                AHPath p = paths[i];
                NSBezierPath *line = [NSBezierPath bezierPath];
                line.lineWidth = p.width / scale;
                line.lineCapStyle = NSLineCapStyleRound;
                line.lineJoinStyle = NSLineJoinStyleRound;
                for (size_t j = 0; j < p.count; j++) {
                    NSPoint pt = NSMakePoint(p.points[j][0] / scale, p.points[j][1] / scale);
                    if (j == 0) [line moveToPoint:pt]; else [line lineToPoint:pt];
                }
                [lines addObject:line];
                [colors addObject:[NSColor colorWithSRGBRed:((p.color >> 16) & 255) / 255.0
                                                       green:((p.color >> 8) & 255) / 255.0
                                                        blue:(p.color & 255) / 255.0 alpha:1]];
            }
            view.paths = lines;
            view.colors = colors;
            view.needsDisplay = YES;
            [w orderFrontRegardless];
        }
    });
}

void ah_annotation_close(void *window) {
    dispatch_sync(dispatch_get_main_queue(), ^{
        NSWindow *w = (__bridge_transfer NSWindow *)window;
        [w close];
    });
}
