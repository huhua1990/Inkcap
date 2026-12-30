#import <AppKit/AppKit.h>
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <Security/Security.h>
#import <Vision/Vision.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

static char *inkcap_strdup_nsstring(NSString *str) {
    if (!str) return NULL;
    const char *utf8 = [str UTF8String];
    if (!utf8) return NULL;
    size_t len = strlen(utf8);
    char *copy = (char *)malloc(len + 1);
    if (!copy) return NULL;
    memcpy(copy, utf8, len + 1);
    return copy;
}

void inkcap_macos_free_str(char *ptr) {
    if (ptr) free(ptr);
}

void inkcap_macos_ensure_edit_menu(bool activate_app) {
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        NSMenu *mainMenu = app.mainMenu;
        if (!mainMenu) {
            mainMenu = [[NSMenu alloc] initWithTitle:@"Main"];
            [app setMainMenu:mainMenu];
        }

        BOOL hasPaste = NO;
        for (NSMenuItem *topItem in mainMenu.itemArray) {
            NSMenu *sub = topItem.submenu;
            if (!sub) continue;
            for (NSMenuItem *subItem in sub.itemArray) {
                if (subItem.action == @selector(paste:)) {
                    hasPaste = YES;
                    break;
                }
            }
            if (hasPaste) break;
        }

        if (!hasPaste) {
            NSMenuItem *editMenuItem = [[NSMenuItem alloc] initWithTitle:@"Edit" action:nil keyEquivalent:@""];
            NSMenu *editMenu = [[NSMenu alloc] initWithTitle:@"Edit"];

            [editMenu addItemWithTitle:@"Undo" action:@selector(undo:) keyEquivalent:@"z"];
            NSMenuItem *redoItem = [editMenu addItemWithTitle:@"Redo" action:@selector(redo:) keyEquivalent:@"Z"];
            redoItem.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagShift;
            [editMenu addItem:[NSMenuItem separatorItem]];
            [editMenu addItemWithTitle:@"Cut" action:@selector(cut:) keyEquivalent:@"x"];
            [editMenu addItemWithTitle:@"Copy" action:@selector(copy:) keyEquivalent:@"c"];
            [editMenu addItemWithTitle:@"Paste" action:@selector(paste:) keyEquivalent:@"v"];
            [editMenu addItemWithTitle:@"Select All" action:@selector(selectAll:) keyEquivalent:@"a"];
            [editMenu addItem:[NSMenuItem separatorItem]];
            [editMenu addItemWithTitle:@"Close Window" action:@selector(performClose:) keyEquivalent:@"w"];

            editMenuItem.submenu = editMenu;
            [mainMenu addItem:editMenuItem];
        }

        if (activate_app) {
            [app activateIgnoringOtherApps:YES];
        }
    }
}

void inkcap_macos_show_error(const char *message) {
    @autoreleasepool {
        NSAlert *alert = [[NSAlert alloc] init];
        alert.messageText = @"Inkcap";
        alert.informativeText = [NSString stringWithUTF8String:message];
        alert.alertStyle = NSAlertStyleCritical;
        alert.window.level = NSScreenSaverWindowLevel + 1;
        [alert runModal];
    }
}

void inkcap_macos_configure_overlay_window(void *ns_window_ptr) {
    if (!ns_window_ptr) return;
    @autoreleasepool {
        NSWindow *win = (__bridge NSWindow *)ns_window_ptr;
        NSWindowCollectionBehavior behavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary |
            NSWindowCollectionBehaviorStationary;
        [win setCollectionBehavior:behavior];
        [win setLevel:NSScreenSaverWindowLevel];
        [win setHasShadow:NO];
        [win setHidesOnDeactivate:NO];
        [win setAcceptsMouseMovedEvents:YES];
    }
}

void inkcap_macos_configure_pin_window(void *ns_window_ptr) {
    if (!ns_window_ptr) return;
    @autoreleasepool {
        NSWindow *win = (__bridge NSWindow *)ns_window_ptr;
        NSWindowCollectionBehavior behavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary;
        [win setCollectionBehavior:behavior];
        [win setLevel:NSFloatingWindowLevel];
        [win setHasShadow:YES];
        [win setHidesOnDeactivate:NO];
    }
}

void inkcap_macos_set_window_alpha(void *ns_window_ptr, double alpha) {
    if (!ns_window_ptr) return;
    @autoreleasepool {
        NSWindow *win = (__bridge NSWindow *)ns_window_ptr;
        double clamped = alpha;
        if (clamped < 0.2) clamped = 0.2;
        if (clamped > 1.0) clamped = 1.0;
        [win setAlphaValue:clamped];
    }
}

void inkcap_macos_configure_editor_window(void *ns_window_ptr) {
    if (!ns_window_ptr) return;
    @autoreleasepool {
        NSWindow *win = (__bridge NSWindow *)ns_window_ptr;
        win.styleMask |= NSWindowStyleMaskFullSizeContentView;
        win.titlebarAppearsTransparent = YES;
        win.titleVisibility = NSWindowTitleHidden;
        [win setHasShadow:YES];
        [win setMovableByWindowBackground:NO];
    }
}

void inkcap_macos_configure_thumbnail_window(void *ns_window_ptr) {
    if (!ns_window_ptr) return;
    @autoreleasepool {
        NSWindow *win = (__bridge NSWindow *)ns_window_ptr;
        NSWindowCollectionBehavior behavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorFullScreenAuxiliary;
        [win setCollectionBehavior:behavior];
        [win setLevel:NSFloatingWindowLevel];
        [win setHasShadow:YES];
        [win setOpaque:NO];
        [win setBackgroundColor:[NSColor clearColor]];
        [win setHidesOnDeactivate:NO];
    }
}

void inkcap_macos_set_window_topmost(void *ns_window_ptr, bool topmost) {
    if (!ns_window_ptr) return;
    @autoreleasepool {
        NSWindow *win = (__bridge NSWindow *)ns_window_ptr;
        [win setLevel:topmost ? NSFloatingWindowLevel : NSNormalWindowLevel];
    }
}

bool inkcap_macos_is_dark_mode(void) {
    @autoreleasepool {
        NSAppearance *appearance = [NSApp effectiveAppearance];
        if (!appearance) return false;
        NSAppearanceName match = [appearance bestMatchFromAppearancesWithNames:@[
            NSAppearanceNameAqua,
            NSAppearanceNameDarkAqua,
        ]];
        return [match isEqualToString:NSAppearanceNameDarkAqua];
    }
}

bool inkcap_macos_preflight_screen_capture(void) {
    return CGPreflightScreenCaptureAccess();
}

bool inkcap_macos_request_screen_capture(void) {
    return CGRequestScreenCaptureAccess();
}

int64_t inkcap_macos_pasteboard_change_count(void) {
    @autoreleasepool {
        return (int64_t)[[NSPasteboard generalPasteboard] changeCount];
    }
}

uint32_t inkcap_macos_cursor_display(void) {
    CGEventRef event = CGEventCreate(NULL);
    if (!event) return CGMainDisplayID();
    CGPoint point = CGEventGetLocation(event);
    CFRelease(event);

    CGDirectDisplayID display = kCGNullDirectDisplay;
    uint32_t count = 0;
    if (CGGetDisplaysWithPoint(point, 1, &display, &count) == kCGErrorSuccess && count) {
        return display;
    }
    return CGMainDisplayID();
}

// Look up the frontmost app's first normal window in a single Z-ordered snapshot.
uint32_t inkcap_macos_active_window(double *logical_width) {
    @autoreleasepool {
        pid_t front = NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier;
        pid_t own = NSProcessInfo.processInfo.processIdentifier;
        NSArray *windows = CFBridgingRelease(CGWindowListCopyWindowInfo(
            kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, kCGNullWindowID));
        for (NSDictionary *window in windows) {
            pid_t pid = [window[(id)kCGWindowOwnerPID] intValue];
            if (pid == own || (front > 0 && front != own && pid != front)) continue;
            if ([window[(id)kCGWindowLayer] intValue] != 0 ||
                [window[(id)kCGWindowAlpha] doubleValue] <= 0) continue;

            CGRect bounds;
            if (!CGRectMakeWithDictionaryRepresentation(
                    (__bridge CFDictionaryRef)window[(id)kCGWindowBounds], &bounds) ||
                bounds.size.width < 24 || bounds.size.height < 24) continue;
            *logical_width = bounds.size.width;
            return [window[(id)kCGWindowNumber] unsignedIntValue];
        }
        return kCGNullWindowID;
    }
}

char *inkcap_macos_vision_ocr(
    const uint8_t *rgba,
    size_t width,
    size_t height,
    const char *primary_lang,
    char **error_out
) {
    if (!rgba || width == 0 || height == 0) {
        if (error_out) *error_out = inkcap_strdup_nsstring(@"invalid image buffer");
        return NULL;
    }

    @autoreleasepool {
        size_t bytes_per_row = width * 4;
        size_t total_bytes = bytes_per_row * height;
        NSData *data = [NSData dataWithBytes:rgba length:total_bytes];
        CGColorSpaceRef color_space = CGColorSpaceCreateDeviceRGB();
        CGDataProviderRef provider = CGDataProviderCreateWithCFData((__bridge CFDataRef)data);
        CGBitmapInfo bitmap_info = (CGBitmapInfo)(kCGBitmapByteOrderDefault | kCGImageAlphaLast);
        CGImageRef cg_image = CGImageCreate(
            width,
            height,
            8,
            32,
            bytes_per_row,
            color_space,
            bitmap_info,
            provider,
            NULL,
            false,
            kCGRenderingIntentDefault
        );

        CGDataProviderRelease(provider);
        CGColorSpaceRelease(color_space);

        if (!cg_image) {
            if (error_out) *error_out = inkcap_strdup_nsstring(@"failed to create CGImage");
            return NULL;
        }

        __block NSMutableArray<NSString *> *lines = [NSMutableArray array];
        __block NSError *req_error = nil;

        VNRecognizeTextRequest *request = [[VNRecognizeTextRequest alloc] initWithCompletionHandler:^(VNRequest *req, NSError *err) {
            if (err) {
                req_error = err;
                return;
            }
            for (VNRecognizedTextObservation *obs in req.results) {
                VNRecognizedText *top = [[obs topCandidates:1] firstObject];
                if (top && top.string.length > 0) {
                    [lines addObject:top.string];
                }
            }
        }];
        request.recognitionLevel = VNRequestTextRecognitionLevelAccurate;
        request.usesLanguageCorrection = YES;
        if (primary_lang && strlen(primary_lang) > 0 && strcmp(primary_lang, "auto") != 0) {
            NSString *first = [NSString stringWithUTF8String:primary_lang];
            NSMutableArray<NSString *> *langs = [NSMutableArray arrayWithObject:first];
            for (NSString *fallback in @[@"zh-Hans", @"zh-Hant", @"en-US", @"ja-JP"]) {
                if (![langs containsObject:fallback]) {
                    [langs addObject:fallback];
                }
            }
            request.recognitionLanguages = langs;
        } else {
            request.recognitionLanguages = @[@"zh-Hans", @"zh-Hant", @"en-US", @"ja-JP"];
        }

        VNImageRequestHandler *handler = [[VNImageRequestHandler alloc] initWithCGImage:cg_image options:@{}];
        NSError *perform_error = nil;
        BOOL ok = [handler performRequests:@[request] error:&perform_error];
        CGImageRelease(cg_image);

        if (!ok || perform_error || req_error) {
            NSError *e = perform_error ? perform_error : req_error;
            if (error_out) {
                *error_out = inkcap_strdup_nsstring(e.localizedDescription ?: @"Vision OCR failed");
            }
            return NULL;
        }

        NSString *joined = [lines componentsJoinedByString:@"\n"];
        return inkcap_strdup_nsstring(joined);
    }
}

static const char *INKCAP_KEYCHAIN_SERVICE = "com.inkcap.ai";

char *inkcap_macos_keychain_get(const char *account, int *status_out) {
    if (!account) {
        if (status_out) *status_out = -1;
        return NULL;
    }
    @autoreleasepool {
        NSString *service = [NSString stringWithUTF8String:INKCAP_KEYCHAIN_SERVICE];
        NSString *acct = [NSString stringWithUTF8String:account];
        NSDictionary *query = @{
            (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService: service,
            (__bridge id)kSecAttrAccount: acct,
            (__bridge id)kSecReturnData: @YES,
            (__bridge id)kSecMatchLimit: (__bridge id)kSecMatchLimitOne,
        };
        CFTypeRef result = NULL;
        OSStatus status = SecItemCopyMatching((__bridge CFDictionaryRef)query, &result);
        if (status_out) *status_out = (int)status;
        if (status != errSecSuccess || !result) {
            return NULL;
        }
        NSData *data = (__bridge_transfer NSData *)result;
        NSString *secret = [[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding];
        return inkcap_strdup_nsstring(secret);
    }
}

int inkcap_macos_keychain_set(const char *account, const char *secret) {
    if (!account || !secret) return -1;
    @autoreleasepool {
        NSString *service = [NSString stringWithUTF8String:INKCAP_KEYCHAIN_SERVICE];
        NSString *acct = [NSString stringWithUTF8String:account];
        NSData *secret_data = [[NSString stringWithUTF8String:secret] dataUsingEncoding:NSUTF8StringEncoding];

        NSDictionary *query = @{
            (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService: service,
            (__bridge id)kSecAttrAccount: acct,
        };
        NSDictionary *changes = @{ (__bridge id)kSecValueData: secret_data };
        OSStatus status = SecItemUpdate((__bridge CFDictionaryRef)query,
                                        (__bridge CFDictionaryRef)changes);
        if (status == errSecItemNotFound) {
            NSMutableDictionary *add_query = [query mutableCopy];
            [add_query addEntriesFromDictionary:changes];
            status = SecItemAdd((__bridge CFDictionaryRef)add_query, NULL);
        }
        return (int)status;
    }
}

int inkcap_macos_keychain_delete(const char *account) {
    if (!account) return -1;
    @autoreleasepool {
        NSString *service = [NSString stringWithUTF8String:INKCAP_KEYCHAIN_SERVICE];
        NSString *acct = [NSString stringWithUTF8String:account];
        NSDictionary *query = @{
            (__bridge id)kSecClass: (__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService: service,
            (__bridge id)kSecAttrAccount: acct,
        };
        OSStatus status = SecItemDelete((__bridge CFDictionaryRef)query);
        if (status == errSecItemNotFound) return 0;
        return (int)status;
    }
}
