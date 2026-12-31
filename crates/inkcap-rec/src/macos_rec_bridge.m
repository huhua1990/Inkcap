// Native macOS V1.1 hardware screen recording subprocess (`inkcap-rec`).
// Pure AppKit + ScreenCaptureKit + AVFoundation + VideoToolbox + ImageIO (ARC, zero external deps).

#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreAudio/CoreAudio.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreMedia/CoreMedia.h>
#import <CoreVideo/CoreVideo.h>
#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#import <QuartzCore/QuartzCore.h>
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <VideoToolbox/VideoToolbox.h>
#include <math.h>
#include <os/lock.h>
#include <signal.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

typedef struct {
    uint32_t display_id;
    uint32_t window_id;
    double rx;
    double ry;
    double rw;
    double rh;
    double gx;
    double gy;
    double gw;
    double gh;
    double display_scale;
    uint32_t out_w;
    uint32_t out_h;
    uint32_t fps;
    uint32_t target_bitrate;
    bool codec_h264;
    bool retina_2x;
    bool format_gif;
    bool sys_audio;
    bool mic;
    bool countdown;
    bool show_cursor;
    bool copy_after_save;
#ifdef INKCAP_LAN_SHARE
    bool lan_share;
#endif
    const char *raw_mp4_path;
    const char *cache_dir;
    const char *save_dir;
    const char *filename_prefix;
} RecLaunchParams;

// ---------------------------------------------------------------------------
// Helpers: coordinate conversion & formatting
// ---------------------------------------------------------------------------

static CGRect cgRectToCocoa(CGRect cgRect) {
    NSArray<NSScreen *> *screens = [NSScreen screens];
    CGFloat primaryH = screens.count > 0 ? screens.firstObject.frame.size.height : 900.0;
    CGFloat cocoaY = primaryH - (cgRect.origin.y + cgRect.size.height);
    return CGRectMake(cgRect.origin.x, cocoaY, cgRect.size.width, cgRect.size.height);
}

static NSString *formatMMSS(double secs) {
    if (secs < 0) secs = 0;
    int total = (int)floor(secs);
    return [NSString stringWithFormat:@"%02d:%02d", total / 60, total % 60];
}

static NSString *formatMMSSDec(double secs) {
    if (secs < 0) secs = 0;
    int mins = (int)floor(secs / 60.0);
    double rem = secs - mins * 60.0;
    return [NSString stringWithFormat:@"%02d:%04.1f", mins, rem];
}

static NSString *formatBytes(uint64_t bytes) {
    double mb = (double)bytes / (1024.0 * 1024.0);
    if (mb >= 1.0) {
        return [NSString stringWithFormat:@"%.1f MB", mb];
    }
    double kb = (double)bytes / 1024.0;
    return [NSString stringWithFormat:@"%.0f KB", kb];
}

static NSString *timestampFilename(NSString *prefix, NSString *ext) {
    NSDateFormatter *df = [[NSDateFormatter alloc] init];
    df.locale = [NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"];
    df.dateFormat = @"yyyyMMdd-HHmmss";
    NSString *ts = [df stringFromDate:[NSDate date]];
    return [NSString stringWithFormat:@"%@-%@.%@", prefix, ts, ext];
}

// ---------------------------------------------------------------------------
// 1. Click-through Dashed Recording Border Window
// ---------------------------------------------------------------------------

@interface InkcapBorderView : NSView
@property(nonatomic, assign) BOOL paused;
@end

@implementation InkcapBorderView
- (void)drawRect:(NSRect)dirtyRect {
    [super drawRect:dirtyRect];
    NSRect inset = NSInsetRect(self.bounds, 1.5, 1.5);
    NSBezierPath *path = [NSBezierPath bezierPathWithRoundedRect:inset xRadius:3.0 yRadius:3.0];
    path.lineWidth = 2.0;
    CGFloat dash[2] = {7.0, 5.0};
    [path setLineDash:dash count:2 phase:0.0];
    NSColor *col = self.paused
        ? [NSColor colorWithRed:1.0 green:0.62 blue:0.04 alpha:0.95]
        : [NSColor colorWithRed:1.0 green:0.23 blue:0.19 alpha:0.95];
    [col setStroke];
    [path stroke];
}
@end

static NSWindow *createBorderWindow(CGRect cocoaCaptureRect, InkcapBorderView **outView) {
    NSRect frame = NSInsetRect(cocoaCaptureRect, -3.0, -3.0);
    NSWindow *win = [[NSWindow alloc]
        initWithContentRect:frame
                  styleMask:NSWindowStyleMaskBorderless
                    backing:NSBackingStoreBuffered
                      defer:NO];
    win.opaque = NO;
    win.backgroundColor = [NSColor clearColor];
    win.hasShadow = NO;
    win.ignoresMouseEvents = YES;
    win.level = NSFloatingWindowLevel + 2;
    win.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                             NSWindowCollectionBehaviorFullScreenAuxiliary |
                             NSWindowCollectionBehaviorTransient;
    InkcapBorderView *view = [[InkcapBorderView alloc] initWithFrame:NSMakeRect(0, 0, frame.size.width, frame.size.height)];
    win.contentView = view;
    if (outView) *outView = view;
    return win;
}

// ---------------------------------------------------------------------------
// 2. 3-2-1 Countdown Floating Circle
// ---------------------------------------------------------------------------

static NSWindow *createCountdownWindow(CGRect cocoaCaptureRect, NSTextField **outLabel) {
    CGFloat sz = 96.0;
    NSRect frame = NSMakeRect(
        NSMidX(cocoaCaptureRect) - sz * 0.5,
        NSMidY(cocoaCaptureRect) - sz * 0.5,
        sz,
        sz);
    NSWindow *win = [[NSWindow alloc]
        initWithContentRect:frame
                  styleMask:NSWindowStyleMaskBorderless
                    backing:NSBackingStoreBuffered
                      defer:NO];
    win.opaque = NO;
    win.backgroundColor = [NSColor clearColor];
    win.hasShadow = YES;
    win.ignoresMouseEvents = YES;
    win.level = NSFloatingWindowLevel + 4;
    win.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                             NSWindowCollectionBehaviorFullScreenAuxiliary |
                             NSWindowCollectionBehaviorTransient;

    NSVisualEffectView *fx = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, sz, sz)];
    fx.material = NSVisualEffectMaterialHUDWindow;
    fx.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    fx.state = NSVisualEffectStateActive;
    fx.appearance = [NSAppearance appearanceNamed:NSAppearanceNameVibrantDark];
    fx.wantsLayer = YES;
    fx.layer.cornerRadius = sz * 0.5;
    fx.layer.masksToBounds = YES;
    fx.layer.borderWidth = 1.0;
    fx.layer.borderColor = [NSColor colorWithWhite:1.0 alpha:0.22].CGColor;

    NSTextField *lbl = [NSTextField labelWithString:@"3"];
    lbl.font = [NSFont monospacedDigitSystemFontOfSize:46.0 weight:NSFontWeightBold];
    lbl.textColor = [NSColor whiteColor];
    lbl.alignment = NSTextAlignmentCenter;
    lbl.frame = NSMakeRect(0, 18, sz, 60);
    [fx addSubview:lbl];

    win.contentView = fx;
    if (outLabel) *outLabel = lbl;
    return win;
}

// ---------------------------------------------------------------------------
// 3. Stereo Float32 Ring Buffer for optional SysAudio + Mic single-track mix
// ---------------------------------------------------------------------------

typedef struct {
    float *data;
    size_t capacity;
    size_t readPos;
    size_t writePos;
    size_t count;
    os_unfair_lock lock;
} FloatRing;

static void ringInit(FloatRing *r, size_t cap) {
    r->data = (float *)calloc(cap, sizeof(float));
    r->capacity = cap;
    r->readPos = 0;
    r->writePos = 0;
    r->count = 0;
    r->lock = OS_UNFAIR_LOCK_INIT;
}

static void ringFree(FloatRing *r) {
    if (r->data) {
        free(r->data);
        r->data = NULL;
    }
    r->capacity = 0;
    r->count = 0;
}

static void ringPushStereo(FloatRing *r, const float *left, const float *right, size_t frames) {
    if (!r->data || frames == 0) return;
    os_unfair_lock_lock(&r->lock);
    for (size_t i = 0; i < frames; i++) {
        float l = left ? left[i] : 0.0f;
        float ri = right ? right[i] : l;
        if (r->count + 2 > r->capacity) {
            r->readPos = (r->readPos + 2) % r->capacity;
            r->count -= 2;
        }
        r->data[r->writePos] = l;
        r->writePos = (r->writePos + 1) % r->capacity;
        r->data[r->writePos] = ri;
        r->writePos = (r->writePos + 1) % r->capacity;
        r->count += 2;
    }
    os_unfair_lock_unlock(&r->lock);
}

static size_t ringPopStereo(FloatRing *r, float *dstInterleaved, size_t maxFrames) {
    if (!r->data || maxFrames == 0) return 0;
    os_unfair_lock_lock(&r->lock);
    size_t availFrames = r->count / 2;
    size_t toRead = availFrames < maxFrames ? availFrames : maxFrames;
    for (size_t i = 0; i < toRead * 2; i++) {
        dstInterleaved[i] = r->data[r->readPos];
        r->readPos = (r->readPos + 1) % r->capacity;
    }
    r->count -= toRead * 2;
    os_unfair_lock_unlock(&r->lock);
    return toRead;
}

static CMSampleBufferRef createMixedAudioSample(
    CMSampleBufferRef src,
    FloatRing *micMixRing,
    bool sysMuted,
    bool micMuted
) {
    CMFormatDescriptionRef fmt = CMSampleBufferGetFormatDescription(src);
    if (!fmt) return NULL;
    const AudioStreamBasicDescription *asbd = CMAudioFormatDescriptionGetStreamBasicDescription(fmt);
    if (!asbd || asbd->mFormatID != kAudioFormatLinearPCM || !(asbd->mFormatFlags & kAudioFormatFlagIsFloat)) {
        return NULL;
    }
    size_t numSamples = (size_t)CMSampleBufferGetNumSamples(src);
    if (numSamples == 0) return NULL;

    size_t ablSize = 0;
    CMBlockBufferRef srcBlock = NULL;
    OSStatus st = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        src, &ablSize, NULL, 0, NULL, NULL, 0, &srcBlock);
    if (st != noErr || ablSize == 0) {
        if (srcBlock) CFRelease(srcBlock);
        return NULL;
    }
    AudioBufferList *abl = (AudioBufferList *)malloc(ablSize);
    st = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        src, NULL, abl, ablSize, NULL, NULL, 0, &srcBlock);
    if (st != noErr) {
        free(abl);
        if (srcBlock) CFRelease(srcBlock);
        return NULL;
    }

    UInt32 outChannels = 2;
    size_t outBytes = numSamples * outChannels * sizeof(float);
    float *outBuf = (float *)calloc(numSamples * outChannels, sizeof(float));

    BOOL nonInterleaved = (asbd->mFormatFlags & kAudioFormatFlagIsNonInterleaved) != 0;
    if (!sysMuted && abl->mNumberBuffers > 0) {
        if (nonInterleaved) {
            const float *l = (const float *)abl->mBuffers[0].mData;
            const float *r = abl->mNumberBuffers > 1 ? (const float *)abl->mBuffers[1].mData : l;
            for (size_t i = 0; i < numSamples; i++) {
                outBuf[i * 2] = l[i];
                outBuf[i * 2 + 1] = r[i];
            }
        } else {
            const float *inter = (const float *)abl->mBuffers[0].mData;
            UInt32 ch = MAX(1, asbd->mChannelsPerFrame);
            for (size_t i = 0; i < numSamples; i++) {
                outBuf[i * 2] = inter[i * ch];
                outBuf[i * 2 + 1] = ch > 1 ? inter[i * ch + 1] : inter[i * ch];
            }
        }
    }

    if (micMixRing && !micMuted) {
        float *micTmp = (float *)calloc(numSamples * 2, sizeof(float));
        size_t got = ringPopStereo(micMixRing, micTmp, numSamples);
        for (size_t i = 0; i < got * 2; i++) {
            float v = outBuf[i] + micTmp[i];
            if (v > 1.0f) v = 1.0f;
            if (v < -1.0f) v = -1.0f;
            outBuf[i] = v;
        }
        free(micTmp);
    }

    free(abl);
    if (srcBlock) CFRelease(srcBlock);

    AudioStreamBasicDescription outAsbd = {0};
    outAsbd.mSampleRate = asbd->mSampleRate > 0 ? asbd->mSampleRate : 48000.0;
    outAsbd.mFormatID = kAudioFormatLinearPCM;
    outAsbd.mFormatFlags = kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked;
    outAsbd.mChannelsPerFrame = 2;
    outAsbd.mBitsPerChannel = 32;
    outAsbd.mFramesPerPacket = 1;
    outAsbd.mBytesPerFrame = 8;
    outAsbd.mBytesPerPacket = 8;

    CMAudioFormatDescriptionRef outFmt = NULL;
    if (CMAudioFormatDescriptionCreate(kCFAllocatorDefault, &outAsbd, 0, NULL, 0, NULL, NULL, &outFmt) != noErr) {
        free(outBuf);
        return NULL;
    }

    CMBlockBufferRef block = NULL;
    st = CMBlockBufferCreateWithMemoryBlock(
        kCFAllocatorDefault, outBuf, outBytes, kCFAllocatorMalloc, NULL, 0, outBytes, 0, &block);
    if (st != noErr) {
        free(outBuf);
        CFRelease(outFmt);
        return NULL;
    }

    CMSampleTimingInfo timing = {
        .duration = CMTimeMake(1, (int32_t)llround(outAsbd.mSampleRate)),
        .presentationTimeStamp = CMSampleBufferGetPresentationTimeStamp(src),
        .decodeTimeStamp = kCMTimeInvalid,
    };
    size_t sampleSize = outAsbd.mBytesPerFrame;
    CMSampleBufferRef outSample = NULL;
    st = CMSampleBufferCreateReady(
        kCFAllocatorDefault,
        block,
        outFmt,
        (CMItemCount)numSamples,
        1,
        &timing,
        1,
        &sampleSize,
        &outSample);
    CFRelease(block);
    CFRelease(outFmt);
    return (st == noErr) ? outSample : NULL;
}

static void pushMicBufferToRing(CMSampleBufferRef sample, FloatRing *ring) {
    CMFormatDescriptionRef fmt = CMSampleBufferGetFormatDescription(sample);
    if (!fmt) return;
    const AudioStreamBasicDescription *asbd = CMAudioFormatDescriptionGetStreamBasicDescription(fmt);
    if (!asbd || asbd->mFormatID != kAudioFormatLinearPCM || !(asbd->mFormatFlags & kAudioFormatFlagIsFloat)) {
        return;
    }
    size_t frames = (size_t)CMSampleBufferGetNumSamples(sample);
    if (frames == 0) return;

    size_t ablSize = 0;
    CMBlockBufferRef srcBlock = NULL;
    if (CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(sample, &ablSize, NULL, 0, NULL, NULL, 0, &srcBlock) != noErr) {
        if (srcBlock) CFRelease(srcBlock);
        return;
    }
    AudioBufferList *abl = (AudioBufferList *)malloc(ablSize);
    if (CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(sample, NULL, abl, ablSize, NULL, NULL, 0, &srcBlock) == noErr &&
        abl->mNumberBuffers > 0) {
        BOOL nonInterleaved = (asbd->mFormatFlags & kAudioFormatFlagIsNonInterleaved) != 0;
        if (nonInterleaved) {
            const float *l = (const float *)abl->mBuffers[0].mData;
            const float *r = abl->mNumberBuffers > 1 ? (const float *)abl->mBuffers[1].mData : l;
            ringPushStereo(ring, l, r, frames);
        } else {
            const float *inter = (const float *)abl->mBuffers[0].mData;
            UInt32 ch = MAX(1, asbd->mChannelsPerFrame);
            float *l = (float *)malloc(frames * sizeof(float));
            float *r = (float *)malloc(frames * sizeof(float));
            for (size_t i = 0; i < frames; i++) {
                l[i] = inter[i * ch];
                r[i] = ch > 1 ? inter[i * ch + 1] : l[i];
            }
            ringPushStereo(ring, l, r, frames);
            free(l);
            free(r);
        }
    }
    free(abl);
    if (srcBlock) CFRelease(srcBlock);
}

// ---------------------------------------------------------------------------
// 4. Minimal Start/End Trim Timeline View & Export Modal
// ---------------------------------------------------------------------------

@class InkcapTrimTimelineView;
@protocol InkcapTrimTimelineDelegate <NSObject>
- (void)timelineDidChangeTrimStart:(double)startSec end:(double)endSec;
- (void)timelineDidScrubTo:(double)sec;
@end

@interface InkcapTrimTimelineView : NSView
@property(nonatomic, weak) id<InkcapTrimTimelineDelegate> delegate;
@property(nonatomic, strong) NSArray<NSImage *> *thumbnails;
@property(nonatomic, assign) double duration;
@property(nonatomic, assign) double trimStart;
@property(nonatomic, assign) double trimEnd;
@property(nonatomic, assign) double playhead;
@property(nonatomic, assign) int dragMode; // 0=none, 1=left, 2=right, 3=scrub
@end

@implementation InkcapTrimTimelineView

static const CGFloat kHandleW = 12.0;

- (double)timeForX:(CGFloat)x {
    CGFloat usable = MAX(1.0, self.bounds.size.width - kHandleW * 2.0);
    double ratio = (x - kHandleW) / usable;
    if (ratio < 0.0) ratio = 0.0;
    if (ratio > 1.0) ratio = 1.0;
    return ratio * MAX(0.1, self.duration);
}

- (CGFloat)xForTime:(double)t {
    CGFloat usable = MAX(1.0, self.bounds.size.width - kHandleW * 2.0);
    double ratio = t / MAX(0.1, self.duration);
    if (ratio < 0.0) ratio = 0.0;
    if (ratio > 1.0) ratio = 1.0;
    return kHandleW + usable * ratio;
}

- (void)drawRect:(NSRect)dirtyRect {
    [super drawRect:dirtyRect];
    NSRect b = self.bounds;
    NSRect track = NSMakeRect(kHandleW, 4, b.size.width - kHandleW * 2.0, b.size.height - 8);

    NSBezierPath *clip = [NSBezierPath bezierPathWithRoundedRect:track xRadius:6.0 yRadius:6.0];
    [NSGraphicsContext saveGraphicsState];
    [clip addClip];
    [[NSColor colorWithWhite:0.12 alpha:1.0] setFill];
    NSRectFill(track);

    if (self.thumbnails.count > 0) {
        CGFloat tw = track.size.width / self.thumbnails.count;
        for (NSUInteger i = 0; i < self.thumbnails.count; i++) {
            NSImage *img = self.thumbnails[i];
            NSRect cell = NSMakeRect(track.origin.x + i * tw, track.origin.y, tw + 0.5, track.size.height);
            NSSize imgSize = img.size;
            if (imgSize.width > 0 && imgSize.height > 0) {
                CGFloat imgAspect = imgSize.width / imgSize.height;
                CGFloat cellAspect = cell.size.width / MAX(1.0, cell.size.height);
                NSRect srcRect = NSMakeRect(0, 0, imgSize.width, imgSize.height);
                if (imgAspect > cellAspect) {
                    CGFloat cropW = imgSize.height * cellAspect;
                    srcRect.origin.x = (imgSize.width - cropW) * 0.5;
                    srcRect.size.width = cropW;
                } else if (imgAspect < cellAspect) {
                    CGFloat cropH = imgSize.width / cellAspect;
                    srcRect.origin.y = (imgSize.height - cropH) * 0.5;
                    srcRect.size.height = cropH;
                }
                [img drawInRect:cell fromRect:srcRect operation:NSCompositingOperationSourceOver fraction:1.0];
            } else {
                [img drawInRect:cell fromRect:NSZeroRect operation:NSCompositingOperationSourceOver fraction:1.0];
            }
        }
    }

    CGFloat xStart = [self xForTime:self.trimStart];
    CGFloat xEnd = [self xForTime:self.trimEnd];

    // Dim excluded regions outside [trimStart, trimEnd]
    [[NSColor colorWithWhite:0.0 alpha:0.62] setFill];
    if (xStart > track.origin.x) {
        NSRectFill(NSMakeRect(track.origin.x, track.origin.y, xStart - track.origin.x, track.size.height));
    }
    if (xEnd < NSMaxX(track)) {
        NSRectFill(NSMakeRect(xEnd, track.origin.y, NSMaxX(track) - xEnd, track.size.height));
    }
    [NSGraphicsContext restoreGraphicsState];

    // Active blue border frame
    NSColor *accent = [NSColor colorWithRed:0.0 green:0.48 blue:1.0 alpha:1.0];
    [accent setFill];
    NSRect leftHandle = NSMakeRect(xStart - kHandleW, 2, kHandleW, b.size.height - 4);
    NSRect rightHandle = NSMakeRect(xEnd, 2, kHandleW, b.size.height - 4);
    [[NSBezierPath bezierPathWithRoundedRect:leftHandle xRadius:4.0 yRadius:4.0] fill];
    [[NSBezierPath bezierPathWithRoundedRect:rightHandle xRadius:4.0 yRadius:4.0] fill];
    NSRectFill(NSMakeRect(xStart, 2, MAX(0, xEnd - xStart), 3.0));
    NSRectFill(NSMakeRect(xStart, b.size.height - 5.0, MAX(0, xEnd - xStart), 3.0));

    // Tiny white grip bars inside handles
    [[NSColor whiteColor] setFill];
    NSRectFill(NSMakeRect(NSMidX(leftHandle) - 1, NSMidY(leftHandle) - 10, 2, 20));
    NSRectFill(NSMakeRect(NSMidX(rightHandle) - 1, NSMidY(rightHandle) - 10, 2, 20));

    // White playhead needle
    CGFloat px = [self xForTime:self.playhead];
    [[NSColor whiteColor] setFill];
    NSRectFill(NSMakeRect(px - 1.0, 0, 2.0, b.size.height));
}

- (void)mouseDown:(NSEvent *)event {
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    CGFloat xStart = [self xForTime:self.trimStart];
    CGFloat xEnd = [self xForTime:self.trimEnd];
    if (fabs(pt.x - (xStart - kHandleW * 0.5)) <= 12.0) {
        self.dragMode = 1;
    } else if (fabs(pt.x - (xEnd + kHandleW * 0.5)) <= 12.0) {
        self.dragMode = 2;
    } else {
        self.dragMode = 3;
        double t = [self timeForX:pt.x];
        self.playhead = MIN(MAX(t, self.trimStart), self.trimEnd);
        [self.delegate timelineDidScrubTo:self.playhead];
    }
    [self setNeedsDisplay:YES];
}

- (void)mouseDragged:(NSEvent *)event {
    if (self.dragMode == 0) return;
    NSPoint pt = [self convertPoint:event.locationInWindow fromView:nil];
    double t = [self timeForX:pt.x];
    double minSpan = MIN(0.4, MAX(0.1, self.duration));
    if (self.dragMode == 1) {
        self.trimStart = MIN(MAX(0.0, t), self.trimEnd - minSpan);
        self.playhead = self.trimStart;
        [self.delegate timelineDidChangeTrimStart:self.trimStart end:self.trimEnd];
        [self.delegate timelineDidScrubTo:self.playhead];
    } else if (self.dragMode == 2) {
        self.trimEnd = MAX(MIN(self.duration, t), self.trimStart + minSpan);
        self.playhead = self.trimEnd;
        [self.delegate timelineDidChangeTrimStart:self.trimStart end:self.trimEnd];
        [self.delegate timelineDidScrubTo:self.playhead];
    } else {
        self.playhead = MIN(MAX(t, self.trimStart), self.trimEnd);
        [self.delegate timelineDidScrubTo:self.playhead];
    }
    [self setNeedsDisplay:YES];
}

- (void)mouseUp:(NSEvent *)event {
    self.dragMode = 0;
}
@end

// ---------------------------------------------------------------------------
// GIF Exporter (AVAssetReader -> 12fps <=800px + frame-dedup ImageIO GIF)
// ---------------------------------------------------------------------------

static double meanFrameDiff(const uint8_t *a, const uint8_t *b, size_t w, size_t h, size_t bpr) {
    if (!a || !b || w == 0 || h == 0) return 255.0;
    size_t sx = MAX(1, w / 32);
    size_t sy = MAX(1, h / 32);
    uint64_t sum = 0;
    uint64_t cnt = 0;
    for (size_t y = 0; y < h; y += sy) {
        const uint8_t *ra = a + y * bpr;
        const uint8_t *rb = b + y * bpr;
        for (size_t x = 0; x < w; x += sx) {
            size_t o = x * 4;
            sum += (uint64_t)abs((int)ra[o] - (int)rb[o]);
            sum += (uint64_t)abs((int)ra[o + 1] - (int)rb[o + 1]);
            sum += (uint64_t)abs((int)ra[o + 2] - (int)rb[o + 2]);
            cnt += 3;
        }
    }
    return cnt > 0 ? (double)sum / (double)cnt : 255.0;
}

static CGImageRef createScaledCGImageFromBGRA(CVPixelBufferRef pb, size_t maxWidth) {
    CVPixelBufferLockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
    size_t srcW = CVPixelBufferGetWidth(pb);
    size_t srcH = CVPixelBufferGetHeight(pb);
    size_t bpr = CVPixelBufferGetBytesPerRow(pb);
    void *base = CVPixelBufferGetBaseAddress(pb);

    size_t dstW = srcW;
    size_t dstH = srcH;
    if (dstW > maxWidth) {
        double ratio = (double)maxWidth / (double)srcW;
        dstW = maxWidth;
        dstH = MAX(1, (size_t)llround(srcH * ratio));
    }

    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGContextRef srcCtx = CGBitmapContextCreate(
        base, srcW, srcH, 8, bpr, cs,
        kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
    CGImageRef srcImg = srcCtx ? CGBitmapContextCreateImage(srcCtx) : NULL;

    CGImageRef outImg = NULL;
    if (srcImg && (dstW != srcW || dstH != srcH)) {
        CGContextRef dstCtx = CGBitmapContextCreate(
            NULL, dstW, dstH, 8, dstW * 4, cs,
            kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst);
        if (dstCtx) {
            CGContextSetInterpolationQuality(dstCtx, kCGInterpolationMedium);
            CGContextDrawImage(dstCtx, CGRectMake(0, 0, dstW, dstH), srcImg);
            outImg = CGBitmapContextCreateImage(dstCtx);
            CGContextRelease(dstCtx);
        }
        CGImageRelease(srcImg);
    } else {
        outImg = srcImg;
    }

    if (srcCtx) CGContextRelease(srcCtx);
    CGColorSpaceRelease(cs);
    CVPixelBufferUnlockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
    return outImg;
}

static BOOL exportGifFromAsset(
    NSURL *srcURL,
    NSURL *dstURL,
    double startSec,
    double endSec,
    NSError **outError
) {
    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:srcURL options:nil];
    AVAssetTrack *track = [[asset tracksWithMediaType:AVMediaTypeVideo] firstObject];
    if (!track) {
        if (outError) {
            *outError = [NSError errorWithDomain:@"InkcapRec" code:1 userInfo:@{NSLocalizedDescriptionKey: @"视频轨不存在"}];
        }
        return NO;
    }

    AVAssetReader *reader = [[AVAssetReader alloc] initWithAsset:asset error:outError];
    if (!reader) return NO;

    CMTime start = CMTimeMakeWithSeconds(startSec, 600);
    CMTime dur = CMTimeMakeWithSeconds(MAX(0.1, endSec - startSec), 600);
    reader.timeRange = CMTimeRangeMake(start, dur);

    NSDictionary *outSettings = @{
        (NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA),
    };
    AVAssetReaderTrackOutput *output = [[AVAssetReaderTrackOutput alloc] initWithTrack:track outputSettings:outSettings];
    output.alwaysCopiesSampleData = NO;
    if (![reader canAddOutput:output]) return NO;
    [reader addOutput:output];
    if (![reader startReading]) {
        if (outError) *outError = reader.error;
        return NO;
    }

    NSMutableArray *frames = [NSMutableArray array];
    NSMutableArray<NSNumber *> *delays = [NSMutableArray array];

    const double targetInterval = 1.0 / 12.0;
    double lastSampleTime = -1.0;
    double lastEmittedTime = startSec;
    uint8_t *prevBytes = NULL;
    size_t prevSize = 0;

    CMSampleBufferRef sb = NULL;
    while ((sb = [output copyNextSampleBuffer]) != NULL) {
        double pts = CMTimeGetSeconds(CMSampleBufferGetPresentationTimeStamp(sb));
        if (lastSampleTime >= 0 && pts - lastSampleTime < targetInterval * 0.9) {
            CFRelease(sb);
            continue;
        }
        CVPixelBufferRef pb = CMSampleBufferGetImageBuffer(sb);
        if (pb) {
            CVPixelBufferLockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
            size_t w = CVPixelBufferGetWidth(pb);
            size_t h = CVPixelBufferGetHeight(pb);
            size_t bpr = CVPixelBufferGetBytesPerRow(pb);
            const uint8_t *base = (const uint8_t *)CVPixelBufferGetBaseAddress(pb);
            size_t curSize = h * bpr;

            BOOL keep = YES;
            if (prevBytes && prevSize == curSize) {
                double diff = meanFrameDiff(prevBytes, base, w, h, bpr);
                if (diff < 2.2) {
                    keep = NO;
                }
            }
            if (keep) {
                if (delays.count > 0) {
                    double d = MAX(targetInterval, pts - lastEmittedTime);
                    delays[delays.count - 1] = @(d);
                }
                if (!prevBytes || prevSize != curSize) {
                    if (prevBytes) free(prevBytes);
                    prevBytes = (uint8_t *)malloc(curSize);
                    prevSize = curSize;
                }
                memcpy(prevBytes, base, curSize);
                CVPixelBufferUnlockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);

                CGImageRef cgImg = createScaledCGImageFromBGRA(pb, 800);
                if (cgImg) {
                    [frames addObject:CFBridgingRelease(cgImg)];
                    [delays addObject:@(targetInterval)];
                    lastEmittedTime = pts;
                }
            } else {
                CVPixelBufferUnlockBaseAddress(pb, kCVPixelBufferLock_ReadOnly);
            }
            lastSampleTime = pts;
        }
        CFRelease(sb);
    }
    if (prevBytes) free(prevBytes);

    if (frames.count == 0) {
        if (outError) {
            *outError = [NSError errorWithDomain:@"InkcapRec" code:2 userInfo:@{NSLocalizedDescriptionKey: @"未能提取 GIF 帧"}];
        }
        return NO;
    }

    if (delays.count > 0) {
        double tail = MAX(targetInterval, endSec - lastEmittedTime);
        delays[delays.count - 1] = @(tail);
    }

    CGImageDestinationRef dest = CGImageDestinationCreateWithURL(
        (__bridge CFURLRef)dstURL,
        (__bridge CFStringRef)UTTypeGIF.identifier,
        frames.count,
        NULL);
    if (!dest) return NO;

    NSDictionary *fileProps = @{
        (NSString *)kCGImagePropertyGIFDictionary: @{
            (NSString *)kCGImagePropertyGIFLoopCount: @0,
        },
    };
    CGImageDestinationSetProperties(dest, (__bridge CFDictionaryRef)fileProps);

    for (NSUInteger i = 0; i < frames.count; i++) {
        CGImageRef img = (__bridge CGImageRef)frames[i];
        double d = delays[i].doubleValue;
        NSDictionary *frameProps = @{
            (NSString *)kCGImagePropertyGIFDictionary: @{
                (NSString *)kCGImagePropertyGIFUnclampedDelayTime: @(d),
            },
        };
        CGImageDestinationAddImage(dest, img, (__bridge CFDictionaryRef)frameProps);
    }

    BOOL ok = CGImageDestinationFinalize(dest);
    CFRelease(dest);
    return ok;
}

// ---------------------------------------------------------------------------
// 5. Trim & Export Modal Window Controller
// ---------------------------------------------------------------------------

@interface InkcapPlayerView : NSView
@property(nonatomic, strong) AVPlayerLayer *playerLayer;
@property(nonatomic, copy) void (^onTogglePlay)(void);
@end

@implementation InkcapPlayerView
- (void)layout {
    [super layout];
    self.playerLayer.frame = self.bounds;
}
- (void)mouseDown:(NSEvent *)event {
    if (self.onTogglePlay) self.onTogglePlay();
}
@end

@interface InkcapTrimController : NSObject <NSWindowDelegate, InkcapTrimTimelineDelegate>
@property(nonatomic, strong) NSWindow *window;
@property(nonatomic, strong) NSURL *rawURL;
@property(nonatomic, strong) NSString *cacheDir;
@property(nonatomic, strong) NSString *saveDir;
@property(nonatomic, strong) NSString *prefix;
@property(nonatomic, assign) BOOL copyAfterSave;
#ifdef INKCAP_LAN_SHARE
@property(nonatomic, assign) BOOL shareEnabled;
@property(nonatomic, assign) BOOL shareExport;
@property(nonatomic, strong) NSButton *shareBtn;
#endif
@property(nonatomic, assign) BOOL isGif;
@property(nonatomic, assign) double duration;
@property(nonatomic, assign) double trimStart;
@property(nonatomic, assign) double trimEnd;
@property(nonatomic, assign) uint64_t rawBytes;
@property(nonatomic, strong) AVPlayer *player;
@property(nonatomic, strong) id timeObserver;
@property(nonatomic, strong) InkcapTrimTimelineView *timeline;
@property(nonatomic, strong) NSTextField *rangeLabel;
@property(nonatomic, strong) NSTextField *sizeLabel;
@property(nonatomic, strong) NSSegmentedControl *fmtSeg;
@property(nonatomic, strong) NSButton *clipboardBtn;
@property(nonatomic, strong) NSButton *saveBtn;
@property(nonatomic, strong) NSButton *discardBtn;
@property(nonatomic, strong) NSButton *playBtn;
@property(nonatomic, assign) BOOL exporting;
@property(nonatomic, assign) BOOL isPlaying;
@end

@implementation InkcapTrimController

- (void)openWithRawURL:(NSURL *)url
              cacheDir:(NSString *)cacheDir
               saveDir:(NSString *)saveDir
                prefix:(NSString *)prefix
         defaultGifFmt:(BOOL)defaultGif
         copyAfterSave:(BOOL)copyAfterSave {
    self.rawURL = url;
    self.cacheDir = cacheDir;
    self.saveDir = saveDir;
    self.prefix = prefix;
    self.isGif = defaultGif;
    self.copyAfterSave = copyAfterSave;

    struct stat st = {0};
    if (stat(url.fileSystemRepresentation, &st) == 0) {
        self.rawBytes = (uint64_t)st.st_size;
    }

    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:url options:nil];
    double dur = CMTimeGetSeconds(asset.duration);
    if (!isfinite(dur) || dur < 0.2) dur = 0.2;
    self.duration = dur;
    self.trimStart = 0.0;
    self.trimEnd = dur;

    AVAssetTrack *videoTrack = [[asset tracksWithMediaType:AVMediaTypeVideo] firstObject];
    CGFloat videoW = 1280.0;
    CGFloat videoH = 720.0;
    if (videoTrack) {
        CGSize tsz = CGSizeApplyAffineTransform(videoTrack.naturalSize, videoTrack.preferredTransform);
        if (fabs(tsz.width) >= 1.0 && fabs(tsz.height) >= 1.0) {
            videoW = fabs(tsz.width);
            videoH = fabs(tsz.height);
        }
    }
    CGFloat aspect = videoW / MAX(1.0, videoH);
    CGFloat maxW = 720.0;
    CGFloat maxH = 440.0;
    CGFloat previewW = maxW;
    CGFloat previewH = previewW / aspect;
    if (previewH > maxH) {
        previewH = maxH;
        previewW = previewH * aspect;
    }
    if (previewW < 240.0) {
        previewW = 240.0;
        previewH = MIN(maxH, previewW / aspect);
    }
    if (previewH < 160.0) {
        previewH = 160.0;
        previewW = MIN(maxW, previewH * aspect);
    }
    previewW = round(previewW);
    previewH = round(previewH);
    CGFloat winW = MAX(580.0, previewW + 36.0);
#ifdef INKCAP_LAN_SHARE
    if (self.shareEnabled) winW = MAX(winW, 690.0);
#endif
    CGFloat winH = previewH + 178.0;
    CGFloat previewX = round((winW - previewW) * 0.5);

    NSRect frame = NSMakeRect(0, 0, winW, winH);
    NSWindow *win = [[NSWindow alloc]
        initWithContentRect:frame
                  styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable
                    backing:NSBackingStoreBuffered
                      defer:NO];
    win.title = @"Inkcap 录屏快剪";
    win.delegate = self;
    [win center];
    self.window = win;

    NSView *root = [[NSView alloc] initWithFrame:frame];
    win.contentView = root;

    // Aspect-matched preview container (zero pillarbox/letterbox black bars)
    InkcapPlayerView *playerView = [[InkcapPlayerView alloc] initWithFrame:NSMakeRect(previewX, 166, previewW, previewH)];
    playerView.wantsLayer = YES;
    playerView.layer.backgroundColor = [NSColor clearColor].CGColor;
    playerView.layer.cornerRadius = 10.0;
    playerView.layer.masksToBounds = YES;
    playerView.layer.borderWidth = 0.8;
    playerView.layer.borderColor = [NSColor colorWithWhite:0.5 alpha:0.25].CGColor;

    self.player = [AVPlayer playerWithURL:url];
    AVPlayerLayer *pl = [AVPlayerLayer playerLayerWithPlayer:self.player];
    pl.videoGravity = AVLayerVideoGravityResizeAspectFill;
    pl.frame = playerView.bounds;
    [playerView.layer addSublayer:pl];
    playerView.playerLayer = pl;
    __weak typeof(self) weakSelf = self;
    playerView.onTogglePlay = ^{
        [weakSelf togglePlay:nil];
    };
    [root addSubview:playerView];

    // Play/Pause button + range readout row
    self.playBtn = [NSButton buttonWithTitle:@"播放" target:self action:@selector(togglePlay:)];
    self.playBtn.bezelStyle = NSBezelStyleRounded;
    self.playBtn.frame = NSMakeRect(18, 128, 66, 28);
    [root addSubview:self.playBtn];

    self.rangeLabel = [NSTextField labelWithString:@""];
    self.rangeLabel.font = [NSFont monospacedDigitSystemFontOfSize:12.0 weight:NSFontWeightMedium];
    self.rangeLabel.textColor = [NSColor labelColor];
    self.rangeLabel.frame = NSMakeRect(92, 134, MAX(180.0, winW - 310.0), 18);
    [root addSubview:self.rangeLabel];

    self.sizeLabel = [NSTextField labelWithString:@""];
    self.sizeLabel.font = [NSFont systemFontOfSize:12.0 weight:NSFontWeightMedium];
    self.sizeLabel.textColor = [NSColor secondaryLabelColor];
    self.sizeLabel.alignment = NSTextAlignmentRight;
    self.sizeLabel.frame = NSMakeRect(winW - 18.0 - 190.0, 134, 190.0, 18);
    [root addSubview:self.sizeLabel];

    // Timeline filmstrip
    self.timeline = [[InkcapTrimTimelineView alloc] initWithFrame:NSMakeRect(18, 64, winW - 36.0, 54)];
    self.timeline.delegate = self;
    self.timeline.duration = dur;
    self.timeline.trimStart = 0.0;
    self.timeline.trimEnd = dur;
    self.timeline.playhead = 0.0;
    [root addSubview:self.timeline];

    // Bottom action bar
    self.discardBtn = [NSButton buttonWithTitle:@"丢弃" target:self action:@selector(onDiscard:)];
    self.discardBtn.bezelStyle = NSBezelStyleRounded;
    self.discardBtn.frame = NSMakeRect(18, 18, 72, 32);
    [root addSubview:self.discardBtn];

    self.fmtSeg = [NSSegmentedControl segmentedControlWithLabels:@[@"MP4 (无损快剪)", @"GIF (12fps 动图)"]
                                                    trackingMode:NSSegmentSwitchTrackingSelectOne
                                                          target:self
                                                          action:@selector(onFormatChanged:)];
    self.fmtSeg.selectedSegment = defaultGif ? 1 : 0;
    self.fmtSeg.frame = NSMakeRect(102, 20, 232, 28);
    [root addSubview:self.fmtSeg];

    self.clipboardBtn = [NSButton buttonWithTitle:@"复制文件" target:self action:@selector(onCopyFile:)];
    self.clipboardBtn.bezelStyle = NSBezelStyleRounded;
    self.clipboardBtn.frame = NSMakeRect(winW - 18.0 - 108.0 - 8.0 - 96.0, 18, 96, 32);
    [root addSubview:self.clipboardBtn];
#ifdef INKCAP_LAN_SHARE
    if (self.shareEnabled) {
        self.shareBtn = [NSButton buttonWithTitle:@"局域网发送" target:self action:@selector(onShare:)];
        self.shareBtn.bezelStyle = NSBezelStyleRounded;
        self.shareBtn.frame = NSMakeRect(NSMinX(self.clipboardBtn.frame) - 116, 18, 108, 32);
        [root addSubview:self.shareBtn];
    }
#endif

    self.saveBtn = [NSButton buttonWithTitle:@"保存并退出" target:self action:@selector(onSaveAndExit:)];
    self.saveBtn.bezelStyle = NSBezelStyleRounded;
    self.saveBtn.keyEquivalent = @"\r";
    self.saveBtn.bezelColor = [NSColor systemBlueColor];
    self.saveBtn.frame = NSMakeRect(winW - 18.0 - 108.0, 18, 108, 32);
    [root addSubview:self.saveBtn];

    [self updateReadouts];
    [self generateThumbnailsForAsset:asset];

    self.timeObserver = [self.player addPeriodicTimeObserverForInterval:CMTimeMake(1, 20)
                                                                  queue:dispatch_get_main_queue()
                                                             usingBlock:^(CMTime time) {
        InkcapTrimController *s = weakSelf;
        if (!s || !s.isPlaying) return;
        double cur = CMTimeGetSeconds(time);
        if (cur >= s.trimEnd) {
            [s.player seekToTime:CMTimeMakeWithSeconds(s.trimStart, 600) toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
            s.timeline.playhead = s.trimStart;
        } else {
            s.timeline.playhead = cur;
        }
        [s.timeline setNeedsDisplay:YES];
    }];

    [NSApp activateIgnoringOtherApps:YES];
    [win makeKeyAndOrderFront:nil];
}

- (void)generateThumbnailsForAsset:(AVURLAsset *)asset {
    AVAssetImageGenerator *gen = [AVAssetImageGenerator assetImageGeneratorWithAsset:asset];
    gen.appliesPreferredTrackTransform = YES;
    gen.maximumSize = CGSizeMake(160, 120);
    const int count = 10;
    NSMutableArray<NSValue *> *times = [NSMutableArray arrayWithCapacity:count];
    for (int i = 0; i < count; i++) {
        double t = (self.duration * i) / count;
        [times addObject:[NSValue valueWithCMTime:CMTimeMakeWithSeconds(t, 600)]];
    }
    NSMutableArray<NSImage *> *images = [NSMutableArray arrayWithCapacity:count];
    __block int done = 0;
    __weak typeof(self) weakSelf = self;
    [gen generateCGImagesAsynchronouslyForTimes:times
                              completionHandler:^(CMTime requestedTime, CGImageRef image, CMTime actualTime, AVAssetImageGeneratorResult result, NSError *error) {
        (void)requestedTime;
        (void)actualTime;
        (void)error;
        if (result == AVAssetImageGeneratorSucceeded && image) {
            NSImage *nsImg = [[NSImage alloc] initWithCGImage:image size:NSMakeSize(CGImageGetWidth(image), CGImageGetHeight(image))];
            @synchronized (images) {
                [images addObject:nsImg];
            }
        }
        done++;
        if (done == count) {
            dispatch_async(dispatch_get_main_queue(), ^{
                weakSelf.timeline.thumbnails = [images copy];
                [weakSelf.timeline setNeedsDisplay:YES];
            });
        }
    }];
}

- (void)updateReadouts {
    double span = MAX(0.1, self.trimEnd - self.trimStart);
    self.rangeLabel.stringValue = [NSString stringWithFormat:@"%@ – %@  (%.1fs)",
        formatMMSSDec(self.trimStart), formatMMSSDec(self.trimEnd), span];
    if (self.isGif) {
        uint64_t est = (uint64_t)(span * 140.0 * 1024.0);
        self.sizeLabel.stringValue = [NSString stringWithFormat:@"GIF 约 %@", formatBytes(est)];
    } else {
        double ratio = span / MAX(0.1, self.duration);
        uint64_t est = (uint64_t)(self.rawBytes * ratio);
        self.sizeLabel.stringValue = [NSString stringWithFormat:@"MP4 约 %@", formatBytes(est)];
    }
}

- (void)timelineDidChangeTrimStart:(double)startSec end:(double)endSec {
    self.trimStart = startSec;
    self.trimEnd = endSec;
    [self updateReadouts];
}

- (void)timelineDidScrubTo:(double)sec {
    [self.player pause];
    self.isPlaying = NO;
    self.playBtn.title = @"播放";
    [self.player seekToTime:CMTimeMakeWithSeconds(sec, 600) toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
}

- (void)togglePlay:(id)sender {
    if (self.isPlaying) {
        [self.player pause];
        self.isPlaying = NO;
        self.playBtn.title = @"播放";
    } else {
        double cur = CMTimeGetSeconds(self.player.currentTime);
        if (cur < self.trimStart || cur >= self.trimEnd - 0.05) {
            [self.player seekToTime:CMTimeMakeWithSeconds(self.trimStart, 600) toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero];
        }
        [self.player play];
        self.isPlaying = YES;
        self.playBtn.title = @"暂停";
    }
}

- (void)onFormatChanged:(id)sender {
    self.isGif = (self.fmtSeg.selectedSegment == 1);
    [self updateReadouts];
}

- (void)setButtonsEnabled:(BOOL)enabled {
    self.clipboardBtn.enabled = enabled;
#ifdef INKCAP_LAN_SHARE
    self.shareBtn.enabled = enabled;
    if (enabled) self.shareExport = NO;
#endif
    self.saveBtn.enabled = enabled;
    self.discardBtn.enabled = enabled;
    self.fmtSeg.enabled = enabled;
}

- (void)cleanupAndExit {
    if (self.timeObserver && self.player) {
        [self.player removeTimeObserver:self.timeObserver];
        self.timeObserver = nil;
    }
    [self.player pause];
    self.player = nil;
    if (self.rawURL) {
        [[NSFileManager defaultManager] removeItemAtURL:self.rawURL error:nil];
    }
    [NSApp terminate:nil];
}

#ifdef INKCAP_LAN_SHARE
- (void)onShare:(id)sender {
    if (self.exporting || !self.shareEnabled) return;
    self.shareExport = YES;
    [self exportToDirectory:self.saveDir copyToClipboard:NO];
}

- (void)reportSharedExport:(NSURL *)url {
    if (!self.shareExport) return;
    fprintf(stdout, "INKCAP_SHARE:%s%c", url.path.UTF8String, 0);
    fflush(stdout);
}
#endif

- (void)exportFailed:(NSString *)reason {
    self.exporting = NO;
    [self setButtonsEnabled:YES];
    self.sizeLabel.stringValue = reason ?: @"导出失败，请重试";
}

- (void)finishExport:(NSURL *)staged destination:(NSString *)path copyToClipboard:(BOOL)copy {
    NSFileManager *files = [NSFileManager defaultManager];
    NSURL *destination = [NSURL fileURLWithPath:path];
    NSError *error = nil;
    NSUInteger suffix = 1;
    while (![files moveItemAtURL:staged toURL:destination error:&error]) {
        if (![error.domain isEqualToString:NSCocoaErrorDomain] || error.code != NSFileWriteFileExistsError) {
            if (![staged isEqual:self.rawURL]) [files removeItemAtURL:staged error:nil];
            [self exportFailed:error.localizedDescription];
            return;
        }
        NSString *next = [NSString stringWithFormat:@"%@-%lu.%@", path.stringByDeletingPathExtension,
                          (unsigned long)suffix++, path.pathExtension];
        destination = [NSURL fileURLWithPath:next];
        error = nil;
    }
#ifdef INKCAP_LAN_SHARE
    [self reportSharedExport:destination];
#endif
    if (copy) {
        NSPasteboard *pb = [NSPasteboard generalPasteboard];
        [pb clearContents];
        if (![pb writeObjects:@[destination]]) {
            NSAlert *alert = [[NSAlert alloc] init];
            alert.messageText = @"文件已导出，写入剪贴板失败";
            alert.informativeText = destination.path;
            [alert runModal];
        }
    }
    [self cleanupAndExit];
}

- (void)exportToDirectory:(NSString *)targetDir
           copyToClipboard:(BOOL)copyToPb {
    if (self.exporting) return;
    self.exporting = YES;
    [self setButtonsEnabled:NO];
    self.sizeLabel.stringValue = self.isGif ? @"正在生成小体积 GIF…" : @"正在无损导出 MP4…";
    [self.player pause];
    self.isPlaying = NO;

    NSString *ext = self.isGif ? @"gif" : @"mp4";
    NSString *outPath = [targetDir stringByAppendingPathComponent:timestampFilename(self.prefix, ext)];
    NSError *error = nil;
    if (![[NSFileManager defaultManager] createDirectoryAtPath:targetDir withIntermediateDirectories:YES attributes:nil error:&error]) {
        [self exportFailed:error.localizedDescription];
        return;
    }
    double tStart = self.trimStart;
    double tEnd = self.trimEnd;
    NSURL *src = self.rawURL;
    if (!self.isGif && tStart == 0 && tEnd == self.duration) {
        [self finishExport:src destination:outPath copyToClipboard:copyToPb];
        return;
    }

    NSString *temporary = [NSString stringWithFormat:@".inkcap-%@.%@", NSUUID.UUID.UUIDString, ext];
    NSURL *dstURL = [NSURL fileURLWithPath:[targetDir stringByAppendingPathComponent:temporary]];
    void (^complete)(BOOL, NSError *) = ^(BOOL ok, NSError *err) {
        dispatch_async(dispatch_get_main_queue(), ^{
            if (ok) {
                [self finishExport:dstURL destination:outPath copyToClipboard:copyToPb];
            } else {
                [[NSFileManager defaultManager] removeItemAtURL:dstURL error:nil];
                [self exportFailed:err.localizedDescription];
            }
        });
    };
    if (self.isGif) {
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
            NSError *err = nil;
            BOOL ok = exportGifFromAsset(src, dstURL, tStart, tEnd, &err);
            complete(ok, err);
        });
        return;
    }

    AVURLAsset *asset = [AVURLAsset URLAssetWithURL:src options:nil];
    AVAssetExportSession *session = [[AVAssetExportSession alloc] initWithAsset:asset presetName:AVAssetExportPresetPassthrough];
    if (!session) {
        [self exportFailed:@"无法创建裁剪任务，请重试"];
        return;
    }
    session.outputURL = dstURL;
    session.outputFileType = AVFileTypeMPEG4;
    session.shouldOptimizeForNetworkUse = YES;
    session.timeRange = CMTimeRangeFromTimeToTime(CMTimeMakeWithSeconds(tStart, 600), CMTimeMakeWithSeconds(tEnd, 600));
    [session exportAsynchronouslyWithCompletionHandler:^{
        complete(session.status == AVAssetExportSessionStatusCompleted, session.error);
    }];
}

- (BOOL)windowShouldClose:(NSWindow *)sender {
    return !self.exporting;
}

- (void)onCopyFile:(id)sender {
    [self exportToDirectory:self.cacheDir copyToClipboard:YES];
}

- (void)onSaveAndExit:(id)sender {
    [self exportToDirectory:self.saveDir copyToClipboard:self.copyAfterSave];
}

- (void)onDiscard:(id)sender {
    if (!self.exporting) [self cleanupAndExit];
}

- (void)windowWillClose:(NSNotification *)notification {
    if (!self.exporting) {
        [self cleanupAndExit];
    }
}
@end

// ---------------------------------------------------------------------------
// 6. Main Hardware Recorder (ScreenCaptureKit + AVAssetWriter + HUD Capsule)
// ---------------------------------------------------------------------------

@interface InkcapRecorder : NSObject <SCStreamOutput, SCStreamDelegate> {
    RecLaunchParams _params;
    FloatRing _micRing;
    CVPixelBufferRef _lastPixelBuffer;
    CMTime _lastVideoPts;
    CMTime _firstRawPts;
    CMTime _pauseStartRawPts;
    CMTime _totalPaused;
    BOOL _sessionStarted;
    BOOL _hasFirstPts;
    BOOL _paused;
    BOOL _stopping;
    BOOL _sysMuted;
    BOOL _micMuted;
    BOOL _countdownCancelled;
}
@property(nonatomic, strong) SCStream *stream;
@property(nonatomic, strong) AVAssetWriter *writer;
@property(nonatomic, strong) AVAssetWriterInput *videoInput;
@property(nonatomic, strong) AVAssetWriterInputPixelBufferAdaptor *videoAdaptor;
@property(nonatomic, strong) AVAssetWriterInput *audioInput;
@property(nonatomic, strong) dispatch_queue_t sampleQueue;
@property(nonatomic, strong) NSWindow *borderWindow;
@property(nonatomic, strong) InkcapBorderView *borderView;
@property(nonatomic, strong) NSPanel *hudPanel;
@property(nonatomic, strong) NSView *statusDot;
@property(nonatomic, strong) NSTextField *timerLabel;
@property(nonatomic, strong) NSTextField *liveSizeLabel;
@property(nonatomic, strong) NSButton *sysBtn;
@property(nonatomic, strong) NSButton *micBtn;
@property(nonatomic, strong) NSButton *pauseBtn;
@property(nonatomic, strong) NSTimer *uiTimer;
@property(nonatomic, assign) NSTimeInterval elapsedSec;
@property(nonatomic, assign) NSTimeInterval lastTickTime;
@property(nonatomic, strong) InkcapTrimController *trimController;
@property(nonatomic, strong) dispatch_source_t sigusr1Src;
@property(nonatomic, strong) dispatch_source_t sigtermSrc;
@property(nonatomic, strong) id escMonitor;
@end

@implementation InkcapRecorder

- (instancetype)initWithParams:(const RecLaunchParams *)params {
    self = [super init];
    if (self) {
        _params = *params;
        _sampleQueue = dispatch_queue_create("com.inkcap.rec.samples", DISPATCH_QUEUE_SERIAL);
        _totalPaused = kCMTimeZero;
        _firstRawPts = kCMTimeInvalid;
        _lastVideoPts = kCMTimeZero;
        _pauseStartRawPts = kCMTimeInvalid;
        _lastPixelBuffer = NULL;
        if (_params.sys_audio && _params.mic) {
            ringInit(&_micRing, 48000 * 2);
        }
    }
    return self;
}

- (void)dealloc {
    if (_lastPixelBuffer) {
        CVPixelBufferRelease(_lastPixelBuffer);
        _lastPixelBuffer = NULL;
    }
    ringFree(&_micRing);
}

- (void)start {
    [self setupSignals];

    CGRect globalCG = CGRectMake(_params.gx, _params.gy, _params.gw, _params.gh);
    CGRect cocoaCapture = cgRectToCocoa(globalCG);

    InkcapBorderView *bView = nil;
    self.borderWindow = createBorderWindow(cocoaCapture, &bView);
    self.borderView = bView;
    [self.borderWindow orderFrontRegardless];

    if (_params.countdown) {
        [self runCountdownInRect:cocoaCapture completion:^{
            if (!self->_countdownCancelled) {
                [self beginCaptureInCocoaRect:cocoaCapture];
            }
        }];
    } else {
        [self beginCaptureInCocoaRect:cocoaCapture];
    }
}

- (void)setupSignals {
    signal(SIGUSR1, SIG_IGN);
    signal(SIGTERM, SIG_IGN);
    __weak typeof(self) weakSelf = self;
    self.sigusr1Src = dispatch_source_create(DISPATCH_SOURCE_TYPE_SIGNAL, SIGUSR1, 0, dispatch_get_main_queue());
    dispatch_source_set_event_handler(self.sigusr1Src, ^{
        [weakSelf onStopClicked:nil];
    });
    dispatch_resume(self.sigusr1Src);

    self.sigtermSrc = dispatch_source_create(DISPATCH_SOURCE_TYPE_SIGNAL, SIGTERM, 0, dispatch_get_main_queue());
    dispatch_source_set_event_handler(self.sigtermSrc, ^{
        [weakSelf onStopClicked:nil];
    });
    dispatch_resume(self.sigtermSrc);
}

- (void)runCountdownInRect:(CGRect)cocoaCapture completion:(void (^)(void))completion {
    NSTextField *lbl = nil;
    NSWindow *win = createCountdownWindow(cocoaCapture, &lbl);
    [win orderFrontRegardless];

    self.escMonitor = [NSEvent addGlobalMonitorForEventsMatchingMask:NSEventMaskKeyDown handler:^(NSEvent *ev) {
        if (ev.keyCode == 53) { // Esc
            self->_countdownCancelled = YES;
            dispatch_async(dispatch_get_main_queue(), ^{
                [win orderOut:nil];
                [self.borderWindow orderOut:nil];
                [NSApp terminate:nil];
            });
        }
    }];

    [self tickCountdownStep:3 window:win label:lbl completion:completion];
}

- (void)tickCountdownStep:(int)step window:(NSWindow *)win label:(NSTextField *)lbl completion:(void (^)(void))completion {
    if (self->_countdownCancelled) return;
    if (step <= 0) {
        if (self.escMonitor) {
            [NSEvent removeMonitor:self.escMonitor];
            self.escMonitor = nil;
        }
        [win orderOut:nil];
        completion();
        return;
    }
    lbl.stringValue = [NSString stringWithFormat:@"%d", step];
    __weak typeof(self) weakSelf = self;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.75 * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{
        [weakSelf tickCountdownStep:step - 1 window:win label:lbl completion:completion];
    });
}

- (void)buildHudPanelForCaptureRect:(CGRect)cocoaCapture {
    CGFloat w = 368.0;
    CGFloat h = 38.0;
    NSScreen *screen = [NSScreen mainScreen];
    for (NSScreen *sc in [NSScreen screens]) {
        if (NSIntersectsRect(sc.frame, cocoaCapture)) {
            screen = sc;
            break;
        }
    }
    NSRect vf = screen ? screen.visibleFrame : NSMakeRect(0, 0, 1440, 900);
    CGFloat hx = NSMidX(cocoaCapture) - w * 0.5;
    hx = MAX(vf.origin.x + 8.0, MIN(hx, NSMaxX(vf) - w - 8.0));
    CGFloat hy = cocoaCapture.origin.y - h - 12.0;
    if (hy < vf.origin.y + 8.0) {
        hy = NSMaxY(cocoaCapture) + 12.0;
    }
    if (hy + h > NSMaxY(vf) - 8.0) {
        hy = vf.origin.y + 18.0;
    }

    NSPanel *panel = [[NSPanel alloc]
        initWithContentRect:NSMakeRect(hx, hy, w, h)
                  styleMask:NSWindowStyleMaskBorderless | NSWindowStyleMaskNonactivatingPanel
                    backing:NSBackingStoreBuffered
                      defer:NO];
    panel.floatingPanel = YES;
    panel.opaque = NO;
    panel.backgroundColor = [NSColor clearColor];
    panel.hasShadow = YES;
    panel.movableByWindowBackground = YES;
    panel.level = NSFloatingWindowLevel + 3;
    panel.collectionBehavior = NSWindowCollectionBehaviorCanJoinAllSpaces |
                               NSWindowCollectionBehaviorFullScreenAuxiliary |
                               NSWindowCollectionBehaviorTransient;

    NSVisualEffectView *fx = [[NSVisualEffectView alloc] initWithFrame:NSMakeRect(0, 0, w, h)];
    fx.material = NSVisualEffectMaterialHUDWindow;
    fx.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    fx.state = NSVisualEffectStateActive;
    fx.appearance = [NSAppearance appearanceNamed:NSAppearanceNameVibrantDark];
    fx.wantsLayer = YES;
    fx.layer.cornerRadius = 19.0;
    fx.layer.masksToBounds = YES;
    fx.layer.borderWidth = 0.8;
    fx.layer.borderColor = [NSColor colorWithWhite:1.0 alpha:0.18].CGColor;

    // Red status dot
    self.statusDot = [[NSView alloc] initWithFrame:NSMakeRect(14, 15, 8, 8)];
    self.statusDot.wantsLayer = YES;
    self.statusDot.layer.cornerRadius = 4.0;
    self.statusDot.layer.backgroundColor = [NSColor colorWithRed:1.0 green:0.23 blue:0.19 alpha:1.0].CGColor;
    [fx addSubview:self.statusDot];

    // Timer readout
    self.timerLabel = [NSTextField labelWithString:@"00:00"];
    self.timerLabel.font = [NSFont monospacedDigitSystemFontOfSize:13.0 weight:NSFontWeightSemibold];
    self.timerLabel.textColor = [NSColor whiteColor];
    self.timerLabel.frame = NSMakeRect(28, 10, 48, 18);
    [fx addSubview:self.timerLabel];

    // Live file size readout
    self.liveSizeLabel = [NSTextField labelWithString:@"0 KB"];
    self.liveSizeLabel.font = [NSFont monospacedDigitSystemFontOfSize:10.5 weight:NSFontWeightRegular];
    self.liveSizeLabel.textColor = [NSColor colorWithWhite:0.78 alpha:1.0];
    self.liveSizeLabel.frame = NSMakeRect(76, 11, 56, 16);
    [fx addSubview:self.liveSizeLabel];

    // SysAudio toggle button
    self.sysBtn = [NSButton buttonWithTitle:_params.sys_audio ? @"音开" : @"音关" target:self action:@selector(onToggleSysAudio:)];
    self.sysBtn.bezelStyle = NSBezelStyleInline;
    self.sysBtn.font = [NSFont systemFontOfSize:11.0 weight:NSFontWeightMedium];
    self.sysBtn.frame = NSMakeRect(136, 8, 44, 22);
    self.sysBtn.enabled = _params.sys_audio;
    [fx addSubview:self.sysBtn];

    // Mic toggle button
    self.micBtn = [NSButton buttonWithTitle:_params.mic ? @"麦开" : @"麦关" target:self action:@selector(onToggleMic:)];
    self.micBtn.bezelStyle = NSBezelStyleInline;
    self.micBtn.font = [NSFont systemFontOfSize:11.0 weight:NSFontWeightMedium];
    self.micBtn.frame = NSMakeRect(184, 8, 44, 22);
    self.micBtn.enabled = _params.mic;
    [fx addSubview:self.micBtn];

    // Pause / Resume button
    self.pauseBtn = [NSButton buttonWithTitle:@"暂停" target:self action:@selector(onTogglePause:)];
    self.pauseBtn.bezelStyle = NSBezelStyleRounded;
    self.pauseBtn.font = [NSFont systemFontOfSize:11.5 weight:NSFontWeightMedium];
    self.pauseBtn.frame = NSMakeRect(234, 7, 56, 24);
    [fx addSubview:self.pauseBtn];

    // Stop pill button
    NSButton *stopBtn = [NSButton buttonWithTitle:@"停止" target:self action:@selector(onStopClicked:)];
    stopBtn.bezelStyle = NSBezelStyleRounded;
    stopBtn.bezelColor = [NSColor systemRedColor];
    stopBtn.font = [NSFont systemFontOfSize:11.5 weight:NSFontWeightSemibold];
    stopBtn.frame = NSMakeRect(296, 7, 60, 24);
    [fx addSubview:stopBtn];

    panel.contentView = fx;
    [panel orderFrontRegardless];
    self.hudPanel = panel;
}

- (void)failCaptureStart {
    if (_stopping) return;
    _stopping = YES;
    [self.borderWindow orderOut:nil];
    [self.hudPanel orderOut:nil];
    if (self.writer.status == AVAssetWriterStatusWriting) [self.writer cancelWriting];
    NSString *path = [NSString stringWithUTF8String:_params.raw_mp4_path];
    [[NSFileManager defaultManager] removeItemAtPath:path error:nil];
    NSAlert *alert = [[NSAlert alloc] init];
    alert.messageText = @"无法开始录屏";
    alert.informativeText = @"请确认目标窗口或屏幕仍可用，检查录屏权限和磁盘空间后重新选择。";
    [alert runModal];
    [NSApp terminate:nil];
}

- (void)beginCaptureInCocoaRect:(CGRect)cocoaCapture {
    [self buildHudPanelForCaptureRect:cocoaCapture];

    NSURL *rawURL = [NSURL fileURLWithPath:[NSString stringWithUTF8String:_params.raw_mp4_path]];
    [[NSFileManager defaultManager] removeItemAtURL:rawURL error:nil];

    [SCShareableContent getShareableContentExcludingDesktopWindows:NO
                                               onScreenWindowsOnly:YES
                                                 completionHandler:^(SCShareableContent *content, NSError *error) {
        if (error || !content) {
            NSLog(@"inkcap-rec SCShareableContent error: %@", error);
            dispatch_async(dispatch_get_main_queue(), ^{
                [self failCaptureStart];
            });
            return;
        }

        SCDisplay *targetDisp = self->_params.display_id == 0 ? content.displays.firstObject : nil;
        for (SCDisplay *d in content.displays) {
            if (d.displayID == self->_params.display_id) {
                targetDisp = d;
                break;
            }
        }
        if (!targetDisp) {
            dispatch_async(dispatch_get_main_queue(), ^{
                [self failCaptureStart];
            });
            return;
        }

        NSMutableArray<SCRunningApplication *> *selfApps = [NSMutableArray array];
        pid_t myPid = getpid();
        for (SCRunningApplication *app in content.applications) {
            if (app.processID == myPid) {
                [selfApps addObject:app];
            }
        }

        SCContentFilter *filter = nil;
        SCWindow *targetWin = nil;
        BOOL useWindow = NO;
        if (self->_params.window_id != 0) {
            for (SCWindow *w in content.windows) {
                if (w.windowID == self->_params.window_id) {
                    filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:w];
                    targetWin = w;
                    useWindow = YES;
                    break;
                }
            }
            if (!filter) {
                // A desktop crop would include whatever replaced the selected window.
                dispatch_async(dispatch_get_main_queue(), ^{
                    [self failCaptureStart];
                });
                return;
            }
        } else {
            filter = [[SCContentFilter alloc] initWithDisplay:targetDisp excludingApplications:selfApps exceptingWindows:@[]];
        }

        uint32_t actualW = self->_params.out_w;
        uint32_t actualH = self->_params.out_h;
        if (useWindow && targetWin && targetWin.frame.size.width >= 16.0 && targetWin.frame.size.height >= 16.0) {
            double outScale = self->_params.retina_2x ? self->_params.display_scale : 1.0;
            actualW = (uint32_t)(MAX(16, (int)llround(targetWin.frame.size.width * outScale)) & ~1);
            actualH = (uint32_t)(MAX(16, (int)llround(targetWin.frame.size.height * outScale)) & ~1);
        }

        NSError *wErr = nil;
        self.writer = [[AVAssetWriter alloc] initWithURL:rawURL fileType:AVFileTypeMPEG4 error:&wErr];
        if (!self.writer || wErr) {
            NSLog(@"inkcap-rec AVAssetWriter init error: %@", wErr);
            dispatch_async(dispatch_get_main_queue(), ^{
                [self failCaptureStart];
            });
            return;
        }

        NSMutableDictionary *comp = [@{
            AVVideoAverageBitRateKey: @(self->_params.target_bitrate),
            AVVideoMaxKeyFrameIntervalKey: @(self->_params.fps * 5),
            AVVideoExpectedSourceFrameRateKey: @(self->_params.fps),
            AVVideoAllowFrameReorderingKey: @YES,
        } mutableCopy];
        if (self->_params.codec_h264) {
            comp[AVVideoProfileLevelKey] = AVVideoProfileLevelH264HighAutoLevel;
        }

        NSDictionary *videoSettings = @{
            AVVideoCodecKey: self->_params.codec_h264 ? AVVideoCodecTypeH264 : AVVideoCodecTypeHEVC,
            AVVideoWidthKey: @(actualW),
            AVVideoHeightKey: @(actualH),
            AVVideoCompressionPropertiesKey: comp,
        };

        self.videoInput = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:videoSettings];
        self.videoInput.expectsMediaDataInRealTime = YES;

        NSDictionary *pbAttrs = @{
            (NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange),
            (NSString *)kCVPixelBufferWidthKey: @(actualW),
            (NSString *)kCVPixelBufferHeightKey: @(actualH),
        };
        self.videoAdaptor = [AVAssetWriterInputPixelBufferAdaptor assetWriterInputPixelBufferAdaptorWithAssetWriterInput:self.videoInput
                                                                                           sourcePixelBufferAttributes:pbAttrs];
        if (![self.writer canAddInput:self.videoInput]) {
            dispatch_async(dispatch_get_main_queue(), ^{ [self failCaptureStart]; });
            return;
        }
        [self.writer addInput:self.videoInput];

        if (self->_params.sys_audio || self->_params.mic) {
            NSDictionary *audioSettings = @{
                AVFormatIDKey: @(kAudioFormatMPEG4AAC),
                AVSampleRateKey: @48000,
                AVNumberOfChannelsKey: @2,
                AVEncoderBitRateKey: @64000,
            };
            self.audioInput = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:audioSettings];
            self.audioInput.expectsMediaDataInRealTime = YES;
            if (![self.writer canAddInput:self.audioInput]) {
                dispatch_async(dispatch_get_main_queue(), ^{ [self failCaptureStart]; });
                return;
            }
            [self.writer addInput:self.audioInput];
        }

        if (![self.writer startWriting]) {
            NSLog(@"inkcap-rec startWriting failed: %@", self.writer.error);
            dispatch_async(dispatch_get_main_queue(), ^{
                [self failCaptureStart];
            });
            return;
        }

        SCStreamConfiguration *cfg = [[SCStreamConfiguration alloc] init];
        if (!useWindow) {
            cfg.sourceRect = CGRectMake(self->_params.rx, self->_params.ry, self->_params.rw, self->_params.rh);
        }
        cfg.width = actualW;
        cfg.height = actualH;
        cfg.scalesToFit = YES;
        if (@available(macOS 14.0, *)) {
            cfg.preservesAspectRatio = NO;
            cfg.ignoreShadowsSingleWindow = YES;
            cfg.shouldBeOpaque = YES;
        }
        cfg.minimumFrameInterval = CMTimeMake(1, (int32_t)self->_params.fps);
        cfg.pixelFormat = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
        cfg.showsCursor = self->_params.show_cursor;
        cfg.queueDepth = 5;
        cfg.capturesAudio = self->_params.sys_audio;
        if (@available(macOS 15.0, *)) {
            cfg.captureMicrophone = self->_params.mic;
        }

        self.stream = [[SCStream alloc] initWithFilter:filter configuration:cfg delegate:self];
        NSError *addErr = nil;
        BOOL ready = [self.stream addStreamOutput:self type:SCStreamOutputTypeScreen sampleHandlerQueue:self.sampleQueue error:&addErr];
        if (ready && self->_params.sys_audio) {
            ready = [self.stream addStreamOutput:self type:SCStreamOutputTypeAudio sampleHandlerQueue:self.sampleQueue error:&addErr];
        }
        if (@available(macOS 15.0, *)) {
            if (ready && self->_params.mic) {
                ready = [self.stream addStreamOutput:self type:SCStreamOutputTypeMicrophone sampleHandlerQueue:self.sampleQueue error:&addErr];
            }
        }
        if (!ready) {
            NSLog(@"inkcap-rec addStreamOutput failed: %@", addErr);
            dispatch_async(dispatch_get_main_queue(), ^{ [self failCaptureStart]; });
            return;
        }

        [self.stream startCaptureWithCompletionHandler:^(NSError *startErr) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (startErr) {
                    NSLog(@"inkcap-rec startCapture failed: %@", startErr);
                    [self failCaptureStart];
                    return;
                }
                self.lastTickTime = CACurrentMediaTime();
                self.uiTimer = [NSTimer scheduledTimerWithTimeInterval:0.5
                                                                target:self
                                                              selector:@selector(onUiTick:)
                                                              userInfo:nil
                                                               repeats:YES];
            });
        }];
    }];
}

- (void)onUiTick:(NSTimer *)timer {
    if (_stopping) return;
    NSTimeInterval now = CACurrentMediaTime();
    if (!_paused) {
        self.elapsedSec += (now - self.lastTickTime);
    }
    self.lastTickTime = now;
    self.timerLabel.stringValue = formatMMSS(self.elapsedSec);

    struct stat st = {0};
    if (stat(_params.raw_mp4_path, &st) == 0) {
        self.liveSizeLabel.stringValue = formatBytes((uint64_t)st.st_size);
    }

    // Subtle breathing dot
    if (!_paused) {
        CGFloat a = (self.statusDot.layer.opacity < 0.6f) ? 1.0f : 0.35f;
        self.statusDot.layer.opacity = a;
    } else {
        self.statusDot.layer.opacity = 1.0f;
    }
}

- (void)onToggleSysAudio:(id)sender {
    _sysMuted = !_sysMuted;
    self.sysBtn.title = _sysMuted ? @"音关" : @"音开";
}

- (void)onToggleMic:(id)sender {
    _micMuted = !_micMuted;
    self.micBtn.title = _micMuted ? @"麦关" : @"麦开";
}

- (void)onTogglePause:(id)sender {
    if (_stopping) return;
    dispatch_async(self.sampleQueue, ^{
        self->_paused = !self->_paused;
        if (self->_paused) {
            self->_pauseStartRawPts = kCMTimeInvalid;
        } else if (CMTIME_IS_VALID(self->_pauseStartRawPts)) {
            // Actual pause delta will be finalized on next incoming buffer.
        }
        dispatch_async(dispatch_get_main_queue(), ^{
            self.pauseBtn.title = self->_paused ? @"继续" : @"暂停";
            self.borderView.paused = self->_paused;
            [self.borderView setNeedsDisplay:YES];
            NSColor *dotCol = self->_paused
                ? [NSColor colorWithRed:1.0 green:0.62 blue:0.04 alpha:1.0]
                : [NSColor colorWithRed:1.0 green:0.23 blue:0.19 alpha:1.0];
            self.statusDot.layer.backgroundColor = dotCol.CGColor;
        });
    });
}

- (void)onStopClicked:(id)sender {
    if (_stopping) return;
    _stopping = YES;
    [self.uiTimer invalidate];
    self.uiTimer = nil;

    if (!self.stream) {
        [self.borderWindow orderOut:nil];
        [self.hudPanel orderOut:nil];
        [NSApp terminate:nil];
        return;
    }

    [self.stream stopCaptureWithCompletionHandler:^(NSError *error) {
        (void)error;
        dispatch_async(self.sampleQueue, ^{
            // Flush last retained video pixel buffer at current stop PTS so static ending frames keep full duration
            if (self->_sessionStarted && self->_lastPixelBuffer && self.videoInput.isReadyForMoreMediaData) {
                CMTime endPts = CMTimeAdd(self->_lastVideoPts, CMTimeMake(1, (int32_t)MAX(1, self->_params.fps)));
                [self.videoAdaptor appendPixelBuffer:self->_lastPixelBuffer withPresentationTime:endPts];
            }
            if (self.videoInput) [self.videoInput markAsFinished];
            if (self.audioInput) [self.audioInput markAsFinished];

            if (!self->_sessionStarted) {
                dispatch_async(dispatch_get_main_queue(), ^{
                    [self.borderWindow orderOut:nil];
                    [self.hudPanel orderOut:nil];
                    [NSApp terminate:nil];
                });
                return;
            }

            [self.writer finishWritingWithCompletionHandler:^{
                dispatch_async(dispatch_get_main_queue(), ^{
                    [self.borderWindow orderOut:nil];
                    [self.hudPanel orderOut:nil];

                    NSURL *rawURL = [NSURL fileURLWithPath:[NSString stringWithUTF8String:self->_params.raw_mp4_path]];
                    if (self.writer.status != AVAssetWriterStatusCompleted) {
                        NSAlert *alert = [[NSAlert alloc] init];
                        alert.messageText = @"录屏文件写入失败";
                        alert.informativeText = self.writer.error.localizedDescription ?: @"请检查可用磁盘空间";
                        [alert runModal];
                        [NSApp terminate:nil];
                        return;
                    }
                    self.trimController = [[InkcapTrimController alloc] init];
#ifdef INKCAP_LAN_SHARE
                    self.trimController.shareEnabled = self->_params.lan_share;
#endif
                    [self.trimController openWithRawURL:rawURL
                                               cacheDir:[NSString stringWithUTF8String:self->_params.cache_dir]
                                                saveDir:[NSString stringWithUTF8String:self->_params.save_dir]
                                                 prefix:[NSString stringWithUTF8String:self->_params.filename_prefix]
                                          defaultGifFmt:self->_params.format_gif
                                          copyAfterSave:self->_params.copy_after_save];
                });
            }];
        });
    }];
}

- (CMTime)adjustedPtsForRaw:(CMTime)rawPts {
    if (_paused) {
        if (CMTIME_IS_INVALID(_pauseStartRawPts)) {
            _pauseStartRawPts = rawPts;
        }
        return kCMTimeInvalid;
    }
    if (CMTIME_IS_VALID(_pauseStartRawPts)) {
        CMTime delta = CMTimeSubtract(rawPts, _pauseStartRawPts);
        if (CMTIME_COMPARE_INLINE(delta, >, kCMTimeZero)) {
            _totalPaused = CMTimeAdd(_totalPaused, delta);
        }
        _pauseStartRawPts = kCMTimeInvalid;
    }
    if (!_hasFirstPts) {
        _firstRawPts = rawPts;
        _hasFirstPts = YES;
    }
    return CMTimeSubtract(CMTimeSubtract(rawPts, _firstRawPts), _totalPaused);
}

- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer ofType:(SCStreamOutputType)type {
    if (_stopping || !CMSampleBufferDataIsReady(sampleBuffer)) return;

    if (type == SCStreamOutputTypeScreen) {
        CFArrayRef attachments = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, false);
        if (attachments && CFArrayGetCount(attachments) > 0) {
            CFDictionaryRef dict = (CFDictionaryRef)CFArrayGetValueAtIndex(attachments, 0);
            CFNumberRef statusNum = (CFNumberRef)CFDictionaryGetValue(dict, (__bridge const void *)SCStreamFrameInfoStatus);
            if (statusNum) {
                NSInteger status = 0;
                CFNumberGetValue(statusNum, kCFNumberNSIntegerType, &status);
                if (status != SCFrameStatusComplete) return;
            }
        }
        CVImageBufferRef pb = CMSampleBufferGetImageBuffer(sampleBuffer);
        if (!pb) return;

        CMTime rawPts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer);
        CMTime adjPts = [self adjustedPtsForRaw:rawPts];
        if (CMTIME_IS_INVALID(adjPts) || CMTIME_COMPARE_INLINE(adjPts, <, kCMTimeZero)) return;

        if (!_sessionStarted) {
            [self.writer startSessionAtSourceTime:kCMTimeZero];
            _sessionStarted = YES;
        }
        if (self.videoInput.isReadyForMoreMediaData) {
            if (_lastPixelBuffer) CVPixelBufferRelease(_lastPixelBuffer);
            _lastPixelBuffer = CVPixelBufferRetain(pb);
            _lastVideoPts = adjPts;
            [self.videoAdaptor appendPixelBuffer:pb withPresentationTime:adjPts];
        }
        return;
    }

    if (!self.audioInput || !_sessionStarted || _paused) return;

    if (@available(macOS 15.0, *)) {
        if (type == SCStreamOutputTypeMicrophone) {
            if (_params.sys_audio) {
                if (!_micMuted) pushMicBufferToRing(sampleBuffer, &_micRing);
                return;
            }
            if (self.audioInput.isReadyForMoreMediaData) {
                CMSampleBufferRef copy = createMixedAudioSample(sampleBuffer, NULL, _micMuted, true);
                if (copy) {
                    [self.audioInput appendSampleBuffer:copy];
                    CFRelease(copy);
                }
            }
            return;
        }
    }

    if (type == SCStreamOutputTypeAudio && self.audioInput.isReadyForMoreMediaData) {
        FloatRing *mixRing = (_params.sys_audio && _params.mic) ? &_micRing : NULL;
        CMSampleBufferRef mixed = createMixedAudioSample(sampleBuffer, mixRing, _sysMuted, _micMuted);
        if (mixed) {
            [self.audioInput appendSampleBuffer:mixed];
            CFRelease(mixed);
        }
    }
}

- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    NSLog(@"inkcap-rec stream stopped with error: %@", error);
    dispatch_async(dispatch_get_main_queue(), ^{
        [self onStopClicked:nil];
    });
}
@end

// ---------------------------------------------------------------------------
// Entry Point called from Rust
// ---------------------------------------------------------------------------

int32_t inkcap_rec_run_macos(const RecLaunchParams *params) {
    if (!params) return 1;
    @autoreleasepool {
        NSApplication *app = [NSApplication sharedApplication];
        [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
        InkcapRecorder *rec = [[InkcapRecorder alloc] initWithParams:params];
        dispatch_async(dispatch_get_main_queue(), ^{
            [rec start];
        });
        [app run];
        (void)rec;
    }
    return 0;
}
