#import "native.h"
#import <AVFoundation/AVFoundation.h>
#import <Security/Security.h>
#import <ServiceManagement/ServiceManagement.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <stdatomic.h>

static void onMain(dispatch_block_t block) {
    if (NSThread.isMainThread) block();
    else dispatch_sync(dispatch_get_main_queue(), block);
}

// Called from the recording worker only after an explicit user action.
int wr_microphone_permission(bool request) {
    @autoreleasepool {
        AVAuthorizationStatus state = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
        if (state == AVAuthorizationStatusAuthorized) return 1;
        if (state != AVAuthorizationStatusNotDetermined) return -1;
        if (request) {
            [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio completionHandler:^(BOOL granted) { (void)granted; }];
        }
        return 0;
    }
}

intptr_t wr_frontmost(void) {
    @autoreleasepool { return NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier; }
}

void wr_activate_source(intptr_t origin) {
    onMain(^{ @autoreleasepool {
        NSRunningApplication *application = [NSRunningApplication runningApplicationWithProcessIdentifier:(pid_t)origin];
        [application activateWithOptions:0];
    }});
}

static _Atomic uint64_t activationEpoch;

void wr_track_activations(void) {
    static id observer;
    if (observer) return;
    __block intptr_t lastSource = wr_frontmost();
    observer = [NSWorkspace.sharedWorkspace.notificationCenter addObserverForName:NSWorkspaceDidActivateApplicationNotification
        object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *notice) {
        NSRunningApplication *application = notice.userInfo[NSWorkspaceApplicationKey];
        intptr_t next = application.processIdentifier;
        if (next > 0 && next != getpid() && next != lastSource) {
            lastSource = next;
            atomic_fetch_add(&activationEpoch, 1);
        }
    }];
}

uint64_t wr_activation_epoch(void) { return atomic_load(&activationEpoch); }

bool wr_bounds(CGPoint position, CGSize size, WRBounds *out) {
    if (!isfinite(position.x) || !isfinite(position.y) || !isfinite(size.width) || size.width <= 0 || size.height <= 0) return false;
    CGDirectDisplayID display;
    uint32_t count = 0;
    if (CGGetDisplaysWithPoint(position, 1, &display, &count) != kCGErrorSuccess || count == 0) return false;
    CGDisplayModeRef mode = CGDisplayCopyDisplayMode(display);
    if (!mode) return false;
    double width = CGDisplayModeGetWidth(mode);
    double scale = width > 0 ? CGDisplayModeGetPixelWidth(mode) / width : 1;
    CGDisplayModeRelease(mode);
    *out = (WRBounds){ position.x * scale, position.y * scale, size.width * scale };
    return true;
}

bool wr_bytes(NSData *data, size_t limit, WRBytes *out) {
    if (!data || data.length > limit) return false;
    uint8_t *buffer = malloc(MAX((NSUInteger)1, data.length));
    if (!buffer) return false;
    if (data.length) memcpy(buffer, data.bytes, data.length);
    *out = (WRBytes){buffer, data.length};
    return true;
}

void wr_show_unfocused(void *raw) {
    [(__bridge NSWindow *)raw orderFrontRegardless];
}

bool wr_accessibility_trusted(void) {
    return AXIsProcessTrusted();
}

bool wr_open_accessibility_settings(void) {
    __block bool opened = false;
    onMain(^{ @autoreleasepool {
        NSURL *url = [NSURL URLWithString:@"x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Accessibility"];
        opened = [NSWorkspace.sharedWorkspace openURL:url];
    }});
    return opened;
}

int wr_menu_language(void) {
    @autoreleasepool {
        for (NSString *identifier in NSLocale.preferredLanguages) {
            NSLocale *locale = [NSLocale localeWithLocaleIdentifier:identifier];
            if ([locale.languageCode isEqualToString:@"en"]) return 0;
            if ([locale.languageCode isEqualToString:@"zh"]) {
                if (locale.scriptCode) return [locale.scriptCode isEqualToString:@"Hant"] ? 2 : 1;
                return [@[@"TW", @"HK", @"MO"] containsObject:locale.countryCode ?: @""] ? 2 : 1;
            }
        }
        return 0;
    }
}

intptr_t wr_pasteboard_version(void) {
    __block NSInteger version = -1;
    onMain(^{ @autoreleasepool { version = NSPasteboard.generalPasteboard.changeCount; } });
    return version;
}

static int missingPasteboardData(NSPasteboard *board) {
#if defined(__MAC_15_4) && __MAC_OS_X_VERSION_MAX_ALLOWED >= __MAC_15_4
    if (@available(macOS 15.4, *)) {
        if (board.accessBehavior == NSPasteboardAccessBehaviorAlwaysDeny) return WRProtected;
    }
#endif
    return WRUnsupported;
}

int wr_pasteboard_read(intptr_t expected, size_t limit, WRBytes *bytes) {
    __block int result = WRUnavailable;
    onMain(^{ @autoreleasepool {
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        if (board.changeCount != expected) { result = WRStale; return; }
        NSString *text = [board stringForType:NSPasteboardTypeString];
        if (board.changeCount != expected) { result = WRStale; return; }
        if (!text) { result = missingPasteboardData(board); return; }
        if ([text lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > limit) {
            result = WRWriteUnknown;
            return;
        }
        if (wr_bytes([text dataUsingEncoding:NSUTF8StringEncoding], limit, bytes)) result = 0;
    }});
    return result;
}

int wr_pasteboard_read_image(intptr_t expected, size_t limit, WRBytes *bytes) {
    __block int result = WRUnavailable;
    onMain(^{ @autoreleasepool {
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        if (board.changeCount != expected) { result = WRStale; return; }
        NSData *png = [board dataForType:NSPasteboardTypePNG];
        if (board.changeCount != expected) { result = WRStale; return; }
        if (!png) {
            NSData *tiff = [board dataForType:NSPasteboardTypeTIFF];
            if (board.changeCount != expected) { result = WRStale; return; }
            if (!tiff) { result = missingPasteboardData(board); return; }
            if (tiff.length > limit) { result = WRWriteUnknown; return; }
            NSBitmapImageRep *bitmap = [NSBitmapImageRep imageRepWithData:tiff];
            if (!bitmap) { result = WRUnsupported; return; }
            if ((double)bitmap.pixelsWide * (double)bitmap.pixelsHigh > 16 * 1024 * 1024) {
                result = WRWriteUnknown;
                return;
            }
            png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        }
        if (board.changeCount != expected) { result = WRStale; return; }
        if (png.length > limit) { result = WRWriteUnknown; return; }
        if (wr_bytes(png, limit, bytes)) result = 0;
    }});
    return result;
}

intptr_t wr_pasteboard_write(const uint8_t *bytes, size_t length) {
    __block NSInteger result = -1;
    onMain(^{ @autoreleasepool {
        NSString *text = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
        NSPasteboardItem *item = [NSPasteboardItem new];
        if (!text || ![item setString:text forType:NSPasteboardTypeString]) return;
        NSPasteboard *board = NSPasteboard.generalPasteboard;
        NSInteger version = [board clearContents];
        if ([board writeObjects:@[item]] && board.changeCount == version) result = version;
    }});
    return result;
}

int wr_choose_input_files(bool multiple, const char *extensions, WRBytes *paths) {
    __block int result = 1;
    onMain(^{ @autoreleasepool {
        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.canChooseDirectories = NO;
        panel.allowsMultipleSelection = multiple;
        if (extensions[0]) {
            NSMutableArray<UTType *> *types = [NSMutableArray array];
            NSString *list = [NSString stringWithUTF8String:extensions];
            for (NSString *ext in [list componentsSeparatedByString:@","]) {
                UTType *type = [UTType typeWithFilenameExtension:ext];
                if (type && ![types containsObject:type]) [types addObject:type];
            }
            if (!types.count) {
                result = 2;
                return;
            }
            panel.allowedContentTypes = types;
        }
        if ([panel runModal] == NSModalResponseOK) {
            NSMutableData *selected = [NSMutableData data];
            for (NSURL *url in panel.URLs) {
                NSData *path = [url.path dataUsingEncoding:NSUTF8StringEncoding];
                if (!url.isFileURL || !path.length || path.length > 4096 ||
                    selected.length + path.length + 1 > 65536) {
                    result = 2;
                    return;
                }
                [selected appendData:path];
                [selected appendBytes:"" length:1];
            }
            result = wr_bytes(selected, 65536, paths) ? 0 : 2;
        }
    }});
    return result;
}

int wr_startup(int request) {
    __block int result = -1;
    onMain(^{ @autoreleasepool {
        NSURL *bundle = NSBundle.mainBundle.bundleURL;
        id readOnly = nil;
        if (![bundle.pathExtension isEqualToString:@"app"] ||
            ([bundle getResourceValue:&readOnly forKey:NSURLVolumeIsReadOnlyKey error:NULL] && [readOnly boolValue])) {
            result = -2;
            return;
        }
        SMAppService *service = SMAppService.mainAppService;
        SMAppServiceStatus status = service.status;
        // macOS can report NotFound for the main app before its first registration.
        if (request == 1 && (status == SMAppServiceStatusNotRegistered || status == SMAppServiceStatusNotFound) &&
            ![service registerAndReturnError:NULL]) return;
        if (request == 0 && (status == SMAppServiceStatusEnabled || status == SMAppServiceStatusRequiresApproval) &&
            ![service unregisterAndReturnError:NULL]) return;
        switch (service.status) {
            case SMAppServiceStatusEnabled: result = 1; break;
            case SMAppServiceStatusRequiresApproval: result = 2; break;
            case SMAppServiceStatusNotRegistered:
            case SMAppServiceStatusNotFound: result = request == 1 ? -1 : 0; break;
        }
    }});
    return result;
}

void wr_open_login_items(void) {
    onMain(^{ [SMAppService openSystemSettingsLoginItems]; });
}

static NSDictionary *secretQuery(const char *account) {
    return @{ (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
              (__bridge id)kSecAttrService: @"com.wordrefiner.synumi",
              (__bridge id)kSecAttrAccount: [NSString stringWithUTF8String:account] };
}

int wr_secret_read(const char *account, size_t limit, WRBytes *out) {
    @autoreleasepool {
        NSMutableDictionary *query = [secretQuery(account) mutableCopy];
        query[(__bridge id)kSecReturnData] = @YES;
        query[(__bridge id)kSecMatchLimit] = (__bridge id)kSecMatchLimitOne;
        CFTypeRef raw = NULL;
        OSStatus status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &raw);
        if (status == errSecItemNotFound) return 1;
        if (status != errSecSuccess) return -1;
        id data = CFBridgingRelease(raw);
        return [data isKindOfClass:NSData.class] && wr_bytes(data, limit, out) ? 0 : -1;
    }
}

bool wr_secret_write(const char *account, const uint8_t *bytes, size_t length, bool existing) {
    @autoreleasepool {
        NSDictionary *query = secretQuery(account);
        NSData *data = [NSData dataWithBytes:bytes length:length];
        if (existing) {
            NSDictionary *updated = @{ (__bridge id)kSecValueData: data };
            return SecItemUpdate((__bridge CFDictionaryRef)query, (__bridge CFDictionaryRef)updated) == errSecSuccess;
        }
        NSMutableDictionary *entry = [query mutableCopy];
        entry[(__bridge id)kSecValueData] = data;
        return SecItemAdd((__bridge CFDictionaryRef)entry, NULL) == errSecSuccess;
    }
}

bool wr_random(uint8_t *bytes, size_t length) {
    return SecRandomCopyBytes(kSecRandomDefault, length, bytes) == errSecSuccess;
}

bool wr_verify_rs256(const uint8_t *key, size_t keyLength, const uint8_t *message, size_t messageLength,
                     const uint8_t *signature, size_t signatureLength) {
    @autoreleasepool {
        NSDictionary *attributes = @{ (__bridge id)kSecAttrKeyType: (__bridge id)kSecAttrKeyTypeRSA,
            (__bridge id)kSecAttrKeyClass: (__bridge id)kSecAttrKeyClassPublic };
        NSData *keyData = [NSData dataWithBytes:key length:keyLength];
        SecKeyRef publicKey = SecKeyCreateWithData((__bridge CFDataRef)keyData, (__bridge CFDictionaryRef)attributes, NULL);
        if (!publicKey) return false;
        NSData *input = [NSData dataWithBytes:message length:messageLength];
        NSData *signedData = [NSData dataWithBytes:signature length:signatureLength];
        bool valid = SecKeyVerifySignature(publicKey, kSecKeyAlgorithmRSASignatureMessagePKCS1v15SHA256,
            (__bridge CFDataRef)input, (__bridge CFDataRef)signedData, NULL);
        CFRelease(publicKey);
        return valid;
    }
}

bool wr_test_sign_rs256(const uint8_t *message, size_t length, WRBytes *key, WRBytes *signature) {
    @autoreleasepool {
        NSDictionary *attributes = @{ (__bridge id)kSecAttrKeyType: (__bridge id)kSecAttrKeyTypeRSA,
            (__bridge id)kSecAttrKeySizeInBits: @2048, (__bridge id)kSecAttrIsPermanent: @NO };
        SecKeyRef privateKey = SecKeyCreateRandomKey((__bridge CFDictionaryRef)attributes, NULL);
        if (!privateKey) return false;
        SecKeyRef publicKey = SecKeyCopyPublicKey(privateKey);
        NSData *encoded = publicKey ? CFBridgingRelease(SecKeyCopyExternalRepresentation(publicKey, NULL)) : nil;
        if (publicKey) CFRelease(publicKey);
        NSData *input = [NSData dataWithBytes:message length:length];
        NSData *signedData = CFBridgingRelease(SecKeyCreateSignature(privateKey, kSecKeyAlgorithmRSASignatureMessagePKCS1v15SHA256,
            (__bridge CFDataRef)input, NULL));
        CFRelease(privateKey);
        if (!wr_bytes(encoded, 4096, key)) return false;
        if (wr_bytes(signedData, 4096, signature)) return true;
        free(key->bytes);
        *key = (WRBytes){};
        return false;
    }
}
