#import "../src/screenshot.m"
#include <assert.h>

static uint32_t displayId(NSScreen *screen) {
    return [screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
}

static void verifyCrop(size_t width, size_t height) {
    CGColorSpaceRef rgb = CGColorSpaceCreateDeviceRGB();
    CGContextRef context = CGBitmapContextCreate(NULL, width, height, 8, 0, rgb,
        (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(rgb);
    assert(context);
    CGContextSetRGBFillColor(context, 0, 0, 1, 1);
    CGContextFillRect(context, CGRectMake(0, 0, width, height));
    CGContextSetRGBFillColor(context, 1, 0, 0, 1);
    CGContextFillRect(context, CGRectMake(0, height / 2, width / 2, height / 2));
    CGImageRef frame = CGBitmapContextCreateImage(context);
    CGContextRelease(context);
    NSData *png = cropPng(frame, CGRectMake(0.125, 0.125, 0.25, 0.25));
    CGImageRelease(frame);
    NSBitmapImageRep *image = [NSBitmapImageRep imageRepWithData:png];
    assert(image && image.pixelsWide == (NSInteger)(ceil(width * 0.375) - floor(width * 0.125)));
    assert(image.pixelsHigh == (NSInteger)(ceil(height * 0.375) - floor(height * 0.125)));
    NSColor *color = [[image colorAtX:image.pixelsWide / 2 y:image.pixelsHigh / 2]
        colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    assert(color && color.redComponent > 0.9 && color.blueComponent < 0.1);
}

int main(void) {
    @autoreleasepool {
        [NSApplication.sharedApplication setActivationPolicy:NSApplicationActivationPolicyAccessory];
        NSArray<NSScreen *> *screens = NSScreen.screens;
        bool exercised = false;
        for (NSScreen *initial in screens) {
            NSWindow *window = [[NSWindow alloc]
                initWithContentRect:NSMakeRect(0, 0, 320, 240) styleMask:NSWindowStyleMaskBorderless
                backing:NSBackingStoreBuffered defer:NO];
            void *native = (__bridge void *)window;
            for (NSScreen *target in screens) {
                if (initial.backingScaleFactor == target.backingScaleFactor) continue;
                exercised = true;
                assert(wr_screenshot_place(native, displayId(initial), 780, 610) > 0);
                assert(wr_screenshot_display(native) == displayId(initial));
                assert(wr_screenshot_place(native, displayId(target), 0, 0) == 1);
                assert(wr_screenshot_display(native) == displayId(target));
                assert(NSEqualRects(window.frame, target.frame));
                assert(window.backingScaleFactor == target.backingScaleFactor);

                size_t width, height;
                assert(displayPixelSize(displayId(target), &width, &height));
                NSRect backing = [target convertRectToBacking:target.frame];
                assert(width == (size_t)NSWidth(backing));
                assert(height == (size_t)NSHeight(backing));
                verifyCrop(width, height);

                double zoom = wr_screenshot_place(native, displayId(target), 780, 610);
                assert(zoom > 0 && zoom <= 1);
                assert(NSContainsRect(target.visibleFrame, window.frame));
                assert(fabs(NSMidX(target.visibleFrame) - NSMidX(window.frame)) < 1);
                assert(fabs(NSMidY(target.visibleFrame) - NSMidY(window.frame)) < 1);
                printf("%.0fx to %.0fx: %zux%zu capture pixels, selector and editor bounds verified\n",
                    initial.backingScaleFactor, target.backingScaleFactor, width, height);
            }
            assert(wr_screenshot_place(native, 0, 0, 0) == 0);
        }
        if (!exercised) {
            fputs("Connect displays with different backing scales to run this test.\n", stderr);
            return 1;
        }
        return 0;
    }
}
