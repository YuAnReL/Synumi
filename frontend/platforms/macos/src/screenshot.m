#import "native.h"
#import <CoreImage/CoreImage.h>
#import <CoreMedia/CoreMedia.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>

static void onMain(dispatch_block_t block) {
    if (NSThread.isMainThread) block();
    else dispatch_sync(dispatch_get_main_queue(), block);
}

uint32_t wr_screenshot_display(void *raw) {
    return [((__bridge NSWindow *)raw).screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue];
}

double wr_screenshot_place(void *raw, uint32_t displayId, double editorWidth, double editorHeight) {
    NSWindow *window = (__bridge NSWindow *)raw;
    for (NSScreen *screen in NSScreen.screens) {
        if ([screen.deviceDescription[@"NSScreenNumber"] unsignedIntValue] != displayId) continue;
        NSRect frame = screen.frame;
        double zoom = 1.0;
        if (editorWidth > 0 && editorHeight > 0) {
            NSRect available = screen.visibleFrame;
            if (NSIsEmptyRect(available)) return 0;
            zoom = fmin(1.0, fmin(NSWidth(available) / editorWidth, NSHeight(available) / editorHeight));
            double width = editorWidth * zoom;
            double height = editorHeight * zoom;
            frame = NSMakeRect(NSMidX(available) - width / 2, NSMidY(available) - height / 2, width, height);
        }
        // Both rectangles are expressed in global AppKit points, including on a scaled display.
        [window setFrame:frame display:YES animate:NO];
        return zoom;
    }
    return 0;
}

static bool displayPixelSize(uint32_t displayId, size_t *width, size_t *height) {
    CGDisplayModeRef mode = CGDisplayCopyDisplayMode(displayId);
    if (!mode) return false;
    *width = CGDisplayModeGetPixelWidth(mode);
    *height = CGDisplayModeGetPixelHeight(mode);
    CGDisplayModeRelease(mode);
    return *width && *height && *width <= 34000000 / *height;
}

bool wr_screenshot_permission(void) {
    __block BOOL granted = NO;
    onMain(^{ granted = CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess(); });
    return granted;
}

bool wr_screenshot_open_permissions(void) {
    __block BOOL opened = NO;
    onMain(^{ @autoreleasepool {
        NSURL *url = [NSURL URLWithString:@"x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"];
        opened = [NSWorkspace.sharedWorkspace openURL:url];
    }});
    return opened;
}

static NSData *cropPng(CGImageRef frame, CGRect normalized) {
    if (!frame) return nil;
    size_t width = CGImageGetWidth(frame);
    size_t height = CGImageGetHeight(frame);
    CGFloat left = floor(CGRectGetMinX(normalized) * width);
    CGFloat top = floor(CGRectGetMinY(normalized) * height);
    CGFloat right = ceil(CGRectGetMaxX(normalized) * width);
    CGFloat bottom = ceil(CGRectGetMaxY(normalized) * height);
    CGRect area = CGRectIntersection(CGRectMake(left, top, right - left, bottom - top), CGRectMake(0, 0, width, height));
    if (CGRectIsEmpty(area) || area.size.width * area.size.height > 34000000) return nil;
    CGImageRef crop = CGImageCreateWithImageInRect(frame, area);
    if (!crop) return nil;
    NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc] initWithCGImage:crop];
    CGImageRelease(crop);
    return [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
}

@interface WRScreenSample : NSObject <SCStreamOutput, SCStreamDelegate>
@property(nonatomic) CGRect region;
@property(nonatomic, strong) dispatch_semaphore_t ready;
@property(nonatomic, strong) NSData *png;
@property(nonatomic) BOOL completed;
- (void)finish:(NSData *)png;
@end

@implementation WRScreenSample
- (void)finish:(NSData *)png {
    @synchronized(self) {
        if (self.completed) return;
        self.completed = YES;
        self.png = png;
        dispatch_semaphore_signal(self.ready);
    }
}

- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    [self finish:nil];
}

- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sample ofType:(SCStreamOutputType)type {
    if (type != SCStreamOutputTypeScreen || !CMSampleBufferIsValid(sample)) return;
    @synchronized(self) { if (self.completed) return; }
    @autoreleasepool {
        NSArray *attachments = (__bridge NSArray *)CMSampleBufferGetSampleAttachmentsArray(sample, false);
        NSNumber *status = [attachments.firstObject objectForKey:SCStreamFrameInfoStatus];
        if (!status || status.integerValue != SCFrameStatusComplete) return;
        CVImageBufferRef pixels = CMSampleBufferGetImageBuffer(sample);
        if (!pixels) return;
        CIImage *image = [CIImage imageWithCVPixelBuffer:pixels];
        CGImageRef frame = [[CIContext context] createCGImage:image fromRect:image.extent];
        NSData *png = cropPng(frame, self.region);
        if (frame) CGImageRelease(frame);
        [self finish:png];
    }
}
@end

static NSData *singleStreamFrame(SCContentFilter *filter, SCStreamConfiguration *configuration, CGRect region) {
    WRScreenSample *output = [WRScreenSample new];
    output.region = region;
    output.ready = dispatch_semaphore_create(0);
    SCStream *stream = [[SCStream alloc] initWithFilter:filter configuration:configuration delegate:output];
    dispatch_queue_t queue = dispatch_queue_create("Synumi.ScreenCapture", DISPATCH_QUEUE_SERIAL);
    configuration.queueDepth = 3;
    if (![stream addStreamOutput:output type:SCStreamOutputTypeScreen sampleHandlerQueue:queue error:NULL]) return nil;
    [stream startCaptureWithCompletionHandler:^(NSError *error) { if (error) [output finish:nil]; }];
    long result = dispatch_semaphore_wait(output.ready, dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC));
    if (result != 0) [output finish:nil];
    [stream stopCaptureWithCompletionHandler:nil];
    return result == 0 ? output.png : nil;
}

int wr_screenshot_capture(uint32_t displayId, double left, double top, double right, double bottom, size_t limit, WRBytes *out) {
    @autoreleasepool {
        if (!CGPreflightScreenCaptureAccess()) return WRProtected;
        if (!(left >= 0 && top >= 0 && right <= 1 && bottom <= 1 && right > left && bottom > top)) return WRUnavailable;
        CGRect region = CGRectMake(left, top, right - left, bottom - top);
        __block SCShareableContent *content = nil;
        dispatch_semaphore_t found = dispatch_semaphore_create(0);
        [SCShareableContent getShareableContentExcludingDesktopWindows:NO onScreenWindowsOnly:YES
            completionHandler:^(SCShareableContent *value, NSError *error) {
                if (!error) content = value;
                dispatch_semaphore_signal(found);
            }];
        if (dispatch_semaphore_wait(found, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) != 0) return WRUnavailable;
        SCDisplay *display = nil;
        for (SCDisplay *candidate in content.displays) {
            if (candidate.displayID == displayId) { display = candidate; break; }
        }
        if (!display) return WRUnavailable;
        NSMutableArray<SCRunningApplication *> *excluded = [NSMutableArray array];
        for (SCRunningApplication *application in content.applications) {
            if (application.processID == getpid()) [excluded addObject:application];
        }
        SCContentFilter *filter = [[SCContentFilter alloc] initWithDisplay:display excludingApplications:excluded exceptingWindows:@[]];
        size_t width, height;
        if (!displayPixelSize(displayId, &width, &height)) return WRUnavailable;
        SCStreamConfiguration *configuration = [SCStreamConfiguration new];
        configuration.width = width;
        configuration.height = height;
        configuration.pixelFormat = kCVPixelFormatType_32BGRA;
        configuration.showsCursor = NO;
        configuration.capturesAudio = NO;
        NSData *png;
        if (@available(macOS 14.0, *)) {
            __block NSData *image = nil;
            dispatch_semaphore_t captured = dispatch_semaphore_create(0);
            [SCScreenshotManager captureImageWithFilter:filter configuration:configuration
                completionHandler:^(CGImageRef frame, NSError *error) {
                    if (!error) image = cropPng(frame, region);
                    dispatch_semaphore_signal(captured);
                }];
            if (dispatch_semaphore_wait(captured, dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC)) != 0) return WRUnavailable;
            png = image;
        } else {
            png = singleStreamFrame(filter, configuration, region);
        }
        return wr_bytes(png, limit, out) ? 0 : WRUnavailable;
    }
}

int wr_screenshot_save_path(const char *name, WRBytes *path) {
    __block int result = WRUnavailable;
    onMain(^{ @autoreleasepool {
        NSSavePanel *panel;
        if (name) {
            panel = [NSSavePanel savePanel];
            panel.allowedContentTypes = @[UTTypePNG];
            panel.nameFieldStringValue = [NSString stringWithUTF8String:name];
        } else {
            NSOpenPanel *folder = [NSOpenPanel openPanel];
            folder.canChooseDirectories = YES;
            folder.canChooseFiles = NO;
            folder.canCreateDirectories = YES;
            folder.allowsMultipleSelection = NO;
            panel = folder;
        }
        panel.level = NSModalPanelWindowLevel;
        if ([panel runModal] != NSModalResponseOK) return;
        NSData *data = [panel.URL.path dataUsingEncoding:NSUTF8StringEncoding];
        result = wr_bytes(data, 16384, path) ? 0 : WRUnsupported;
    }});
    return result;
}

intptr_t wr_screenshot_copy_png(const uint8_t *bytes, size_t length) {
    __block intptr_t version = -1;
    onMain(^{ @autoreleasepool {
        NSData *png = [NSData dataWithBytes:bytes length:length];
        NSPasteboardItem *item = [NSPasteboardItem new];
        if (![item setData:png forType:NSPasteboardTypePNG]) return;
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        [board clearContents];
        if ([board writeObjects:@[item]]) version = board.changeCount;
    }});
    return version;
}
