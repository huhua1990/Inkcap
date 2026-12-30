#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>

void inkcap_pick_share_files(bool folders, void *context, void (*add)(void *, const char *)) {
    @autoreleasepool {
        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.canChooseDirectories = folders;
        panel.canChooseFiles = !folders;
        panel.allowsMultipleSelection = YES;
        panel.prompt = @"添加到互传";
        if ([panel runModal] == NSModalResponseOK) {
            for (NSURL *url in panel.URLs) {
                if (url.fileSystemRepresentation) add(context, url.fileSystemRepresentation);
            }
        }
    }
}

// ImageIO can subsample camera photos (including HEIC) before allocating pixels.
void inkcap_share_thumbnail(const char *path, void *context,
                            void (*output)(void *, const void *, size_t)) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        NSDictionary *options = @{
            (id)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
            (id)kCGImageSourceCreateThumbnailWithTransform: @YES,
            (id)kCGImageSourceThumbnailMaxPixelSize: @240,
            (id)kCGImageSourceShouldCache: @NO
        };
        CGImageSourceRef source = CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL);
        if (!source) return;
        NSDictionary *metadata = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
        double width = [metadata[(id)kCGImagePropertyPixelWidth] doubleValue];
        double height = [metadata[(id)kCGImagePropertyPixelHeight] doubleValue];
        CGImageRef image = NULL;
        if (width > 0 && height > 0 && width * height <= 64000000 && width <= 16384 && height <= 16384) {
            image = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)options);
        }
        CFRelease(source);
        if (!image) return;
        NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:image];
        CGImageRelease(image);
        NSData *data = [rep representationUsingType:NSBitmapImageFileTypeJPEG
                                         properties:@{NSImageCompressionFactor: @0.78}];
        if (data.length) output(context, data.bytes, data.length);
    }
}

bool inkcap_decode_photo(const char *path, size_t maxBytes, void *context,
                         uint8_t *(*allocate)(void *, uint32_t, uint32_t)) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        NSData *data = [NSData dataWithContentsOfURL:url options:NSDataReadingMappedIfSafe error:nil];
        if (!data.length || data.length > maxBytes) return false;
        NSDictionary *options = @{(id)kCGImageSourceShouldCache: @NO};
        CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data,
                                                             (__bridge CFDictionaryRef)options);
        if (!source) return false;
        NSDictionary *info = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
        NSUInteger w = [info[(id)kCGImagePropertyPixelWidth] unsignedIntegerValue];
        NSUInteger h = [info[(id)kCGImagePropertyPixelHeight] unsignedIntegerValue];
        CGImageRef image = NULL;
        if (w && h && w <= 16384 && h <= 16384 && w * h <= 16000000) {
            // Request the full original, applying EXIF rotation and mirroring in ImageIO.
            NSDictionary *transform = @{
                (id)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
                (id)kCGImageSourceCreateThumbnailWithTransform: @YES,
                (id)kCGImageSourceThumbnailMaxPixelSize: @(MAX(w, h)),
                (id)kCGImageSourceShouldCache: @NO
            };
            image = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)transform);
        }
        CFRelease(source);
        if (!image) return false;

        size_t width = CGImageGetWidth(image), height = CGImageGetHeight(image);
        uint8_t *rgba = NULL;
        if ((width == w && height == h) || (width == h && height == w)) {
            rgba = allocate(context, (uint32_t)width, (uint32_t)height);
        }
        if (!rgba) {
            CGImageRelease(image);
            return false;
        }
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGContextRef bitmap = CGBitmapContextCreate(rgba, width, height, 8, width * 4, space,
            kCGBitmapByteOrder32Big | kCGImageAlphaPremultipliedLast);
        CGColorSpaceRelease(space);
        if (bitmap) {
            CGContextSetBlendMode(bitmap, kCGBlendModeCopy);
            CGContextDrawImage(bitmap, CGRectMake(0, 0, width, height), image);
            CGContextRelease(bitmap);
        }
        CGImageRelease(image);
        if (!bitmap) return false;

        // Quartz bitmap contexts require premultiplied alpha. Undo it in place.
        for (size_t i = 0; i < width * height * 4; i += 4) {
            unsigned alpha = rgba[i + 3];
            if (alpha == 255 || alpha == 0) continue;
            for (size_t c = i; c < i + 3; ++c) {
                unsigned value = (rgba[c] * 255u + alpha / 2) / alpha;
                rgba[c] = (uint8_t)MIN(value, 255u);
            }
        }
        return true;
    }
}
