#import "native.h"

static const size_t MaxText = 128 * 1024;

static id attribute(id element, CFStringRef name) {
    if (!element) return nil;
    CFTypeRef value = NULL;
    if (AXUIElementCopyAttributeValue((__bridge AXUIElementRef)element, name, &value) != kAXErrorSuccess) return nil;
    return CFBridgingRelease(value);
}

static id axElement(id value) {
    return value && CFGetTypeID((__bridge CFTypeRef)value) == AXUIElementGetTypeID() ? value : nil;
}

static bool same(id first, id second) {
    return first && second && CFEqual((__bridge CFTypeRef)first, (__bridge CFTypeRef)second);
}

static bool settable(id field, CFStringRef attribute) {
    Boolean writable = false;
    return AXUIElementIsAttributeSettable((__bridge AXUIElementRef)field, attribute, &writable) == kAXErrorSuccess && writable;
}

static NSString *plainText(id field) {
    id role = attribute(field, kAXRoleAttribute);
    if (![role isEqual:(__bridge NSString *)kAXTextFieldRole] && ![role isEqual:(__bridge NSString *)kAXTextAreaRole]) return nil;
    if ([attribute(field, kAXSubroleAttribute) isEqual:(__bridge NSString *)kAXSecureTextFieldSubrole]) return nil;
    if ([attribute(field, kAXEnabledAttribute) isEqual:@NO]) return nil;
    id value = attribute(field, kAXValueAttribute);
    if (![value isKindOfClass:NSString.class] || [value length] > MaxText) return nil;
    NSString *text = value;
    if ([text containsString:@"\ufffc"]) return nil;
    id children = attribute(field, kAXChildrenAttribute);
    if ([children isKindOfClass:NSArray.class] && [children count]) return nil;
    return text;
}

static NSRange selection(id field, NSString *text) {
    id value = attribute(field, kAXSelectedTextRangeAttribute);
    CFRange range = {};
    if (!value || CFGetTypeID((__bridge CFTypeRef)value) != AXValueGetTypeID() ||
        !AXValueGetValue((__bridge AXValueRef)value, kAXValueTypeCFRange, &range) ||
        range.location < 0 || range.length < 0 || (NSUInteger)range.location > text.length ||
        (NSUInteger)range.length > text.length - range.location) return NSMakeRange(NSNotFound, 0);
    NSRange selected = NSMakeRange(range.location, range.length);
    if (selected.length && ![attribute(field, kAXSelectedTextAttribute) isEqual:[text substringWithRange:selected]]) {
        return NSMakeRange(NSNotFound, 0);
    }
    return selected;
}

// Web content can list AX setters which do not edit the field, or replace the whole
// value without preserving undo. A plain selection in it is still useful for Copy.
static bool nativeWindowPath(id field, id window) {
    id current = field;
    for (unsigned depth = 0; current && depth < 24; ++depth) {
        if (same(current, window)) return true;
        if ([attribute(current, kAXRoleAttribute) isEqual:@"AXWebArea"]) return false;
        current = axElement(attribute(current, kAXParentAttribute));
    }
    return false;
}

static bool elementBounds(id element, WRBounds *out) {
    id position = attribute(element, kAXPositionAttribute), size = attribute(element, kAXSizeAttribute);
    CGPoint point = {};
    CGSize extent = {};
    return position && size && CFGetTypeID((__bridge CFTypeRef)position) == AXValueGetTypeID() &&
        CFGetTypeID((__bridge CFTypeRef)size) == AXValueGetTypeID() &&
        AXValueGetValue((__bridge AXValueRef)position, kAXValueTypeCGPoint, &point) &&
        AXValueGetValue((__bridge AXValueRef)size, kAXValueTypeCGSize, &extent) && wr_bounds(point, extent, out);
}

@interface WRCapture : NSObject
@property(nonatomic, strong) NSRunningApplication *application;
@property(nonatomic, strong) id axApp;
@property(nonatomic, strong) id window;
@property(nonatomic, strong) id field;
@property(nonatomic, copy) NSString *text;
@property(nonatomic) NSRange selected;
@property(nonatomic) BOOL writable;
@property(nonatomic) uint64_t activationEpoch;
@end
@implementation WRCapture
@end

static id windowForApp(id application) {
    return axElement(attribute(application, kAXFocusedWindowAttribute));
}

static id focusedField(id application, pid_t pid, bool active) {
    id field = axElement(attribute(application, kAXFocusedUIElementAttribute));
    if (!field && active) {
        id system = CFBridgingRelease(AXUIElementCreateSystemWide());
        field = axElement(attribute(system, kAXFocusedUIElementAttribute));
    }
    pid_t owner = 0;
    if (!field || AXUIElementGetPid((__bridge AXUIElementRef)field, &owner) != kAXErrorSuccess || owner != pid) return nil;
    AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)field, 0.35);
    return field;
}

int wr_input_capture(intptr_t original, void **raw, WRBytes *text, size_t *location, size_t *length,
                     bool *hasSelection, bool *copyOnly, WRBounds *bounds, bool *hasBounds) {
    @autoreleasepool {
        if (!AXIsProcessTrusted()) return WRUnavailable;
        uint64_t epoch = wr_activation_epoch();
        if (original <= 0 || original == getpid() || wr_frontmost() != original) return WRStale;
        NSRunningApplication *running = [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)original];
        if (!running || !running.launchDate) return WRStale;
        id application = CFBridgingRelease(AXUIElementCreateApplication((pid_t)original));
        AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)application, 0.35);
        id window = windowForApp(application);
        id field = focusedField(application, (pid_t)original, true);
        if ([attribute(field, kAXSubroleAttribute) isEqual:(__bridge NSString *)kAXSecureTextFieldSubrole]) return WRProtected;
        NSString *value = plainText(field);
        if (!window || !value || !same(axElement(attribute(field, kAXWindowAttribute)), window)) return WRUnsupported;
        NSRange selected = selection(field, value);
        BOOL writable = selected.location != NSNotFound && nativeWindowPath(field, window) &&
            settable(field, kAXSelectedTextAttribute) && settable(field, kAXSelectedTextRangeAttribute);
        *hasBounds = elementBounds(field, bounds);
        if (epoch != wr_activation_epoch() || wr_frontmost() != original || !same(windowForApp(application), window) ||
            !same(focusedField(application, (pid_t)original, true), field)) return WRStale;
        if (!wr_bytes([value dataUsingEncoding:NSUTF8StringEncoding], MaxText, text)) return WRUnsupported;
        WRCapture *capture = [WRCapture new];
        capture.application = running;
        capture.axApp = application;
        capture.window = window;
        capture.field = field;
        capture.text = value;
        capture.selected = selected;
        capture.writable = writable;
        capture.activationEpoch = epoch;
        *location = selected.location;
        *length = selected.length;
        *hasSelection = selected.location != NSNotFound;
        *copyOnly = !writable;
        *raw = (__bridge_retained void *)capture;
        return 0;
    }
}

void wr_input_release(void *raw) {
    @autoreleasepool { (void)CFBridgingRelease(raw); }
}

bool wr_input_equal(const void *first, const void *second) {
    @autoreleasepool {
        WRCapture *lhs = (__bridge WRCapture *)first, *rhs = (__bridge WRCapture *)second;
        return lhs.application.processIdentifier == rhs.application.processIdentifier &&
            [lhs.application.launchDate isEqual:rhs.application.launchDate] &&
            same(lhs.window, rhs.window) && same(lhs.field, rhs.field);
    }
}

static bool current(WRCapture *capture, intptr_t companion, bool checkSelection) {
    intptr_t foreground = wr_frontmost();
    pid_t pid = capture.application.processIdentifier;
    if (!AXIsProcessTrusted() || capture.application.terminated || capture.activationEpoch != wr_activation_epoch() ||
        (foreground != pid && !(companion == getpid() && foreground == companion))) return false;
    if (!same(windowForApp(capture.axApp), capture.window) ||
        !same(axElement(attribute(capture.field, kAXWindowAttribute)), capture.window)) return false;
    if (foreground == pid && !same(focusedField(capture.axApp, pid, true), capture.field)) return false;
    NSString *value = plainText(capture.field);
    return [value isEqualToString:capture.text] &&
        (!checkSelection || NSEqualRanges(selection(capture.field, value), capture.selected)) &&
        wr_frontmost() == foreground;
}

int wr_input_verify(const void *raw, intptr_t companion) {
    @autoreleasepool {
        return current((__bridge WRCapture *)raw, companion, true) ? 0 : WRStale;
    }
}

static bool selectRange(id field, NSRange range) {
    CFRange selected = CFRangeMake(range.location, range.length);
    AXValueRef value = AXValueCreate(kAXValueTypeCFRange, &selected);
    if (!value) return false;
    AXError result = AXUIElementSetAttributeValue((__bridge AXUIElementRef)field, kAXSelectedTextRangeAttribute, value);
    CFRelease(value);
    return result == kAXErrorSuccess;
}

int wr_input_apply(const void *raw, intptr_t companion, size_t start, size_t length,
                    const uint8_t *bytes, size_t byteLength, bool (*cancelled)(const void *), const void *cancel) {
    @autoreleasepool {
        WRCapture *capture = (__bridge WRCapture *)raw;
        NSString *replacement = [[NSString alloc] initWithBytes:bytes length:byteLength encoding:NSUTF8StringEncoding];
        if (!capture.writable || !replacement || start > capture.text.length || length > capture.text.length - start) return WRUnsupported;
        if (cancelled(cancel) || !current(capture, companion, true)) return WRStale;
        pid_t pid = capture.application.processIdentifier;
        if (wr_frontmost() != pid) {
            if (cancelled(cancel) || wr_frontmost() != companion) return WRStale;
            if (@available(macOS 14.0, *)) {
                [capture.application activateFromApplication:NSRunningApplication.currentApplication options:0];
            } else {
                [capture.application activateWithOptions:NSApplicationActivateIgnoringOtherApps];
            }
            for (unsigned retry = 0; retry < 25; ++retry) {
                intptr_t foreground = wr_frontmost();
                if (foreground == pid) break;
                if (foreground != companion || cancelled(cancel)) return WRStale;
                [NSThread sleepForTimeInterval:0.015];
            }
        }
        if (cancelled(cancel) || wr_frontmost() != pid || !current(capture, 0, true)) return WRStale;
        NSRange range = NSMakeRange(start, length);
        if ([[capture.text substringWithRange:range] isEqualToString:replacement]) return 0;
        if (!nativeWindowPath(capture.field, capture.window) || !settable(capture.field, kAXSelectedTextAttribute)) return WRUnsupported;
        if (!NSEqualRanges(capture.selected, range) && !selectRange(capture.field, range)) return WRUnsupported;
        if (cancelled(cancel) || !current(capture, 0, false) ||
            !NSEqualRanges(selection(capture.field, capture.text), range)) return WRStale;
        if (cancelled(cancel) || wr_frontmost() != pid || capture.activationEpoch != wr_activation_epoch()) return WRStale;
        AXUIElementSetAttributeValue((__bridge AXUIElementRef)capture.field, kAXSelectedTextAttribute, (__bridge CFStringRef)replacement);
        NSString *expected = [capture.text stringByReplacingCharactersInRange:range withString:replacement];
        for (unsigned retry = 0; retry < 20; ++retry) {
            if (cancelled(cancel) || wr_frontmost() != pid || !same(windowForApp(capture.axApp), capture.window) ||
                !same(focusedField(capture.axApp, pid, true), capture.field)) break;
            if ([plainText(capture.field) isEqualToString:expected]) return 0;
            [NSThread sleepForTimeInterval:0.025];
        }
        return WRWriteUnknown;
    }
}

bool wr_source_bounds(intptr_t original, WRBounds *bounds) {
    @autoreleasepool {
        if (!AXIsProcessTrusted() || original <= 0 || wr_frontmost() != original) return false;
        id application = CFBridgingRelease(AXUIElementCreateApplication((pid_t)original));
        AXUIElementSetMessagingTimeout((__bridge AXUIElementRef)application, 0.12);
        WRBounds frame;
        if (!elementBounds(windowForApp(application), &frame)) return false;
        *bounds = (WRBounds){ frame.x + frame.width / 2, frame.y, frame.width / 2 };
        return true;
    }
}
