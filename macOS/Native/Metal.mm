// Bounded, one-submission Metal 4 backend for the new core's raster path.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <algorithm>
#include <cstdint>
#include <cstring>
#include <cstdlib>
#include <cstdio>

#import <AppKit/AppKit.h>
#import <QuartzCore/CAMetalLayer.h>

// Developer preview only. The worker owns a main-thread AppKit window.
// Display availability never gates the guest's simulation clock.
static id<CAMetalDrawable> displayTarget(id<MTLDevice> device,id<MTL4CommandQueue> queue) {
    if (![NSThread isMainThread]) return nil;
    static NSWindow *window;
    static CAMetalLayer *layer;
    if (!window) {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyAccessory];
        [NSApp finishLaunching];
        auto style = NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskResizable |
                     NSWindowStyleMaskMiniaturizable;
        window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,640,480)
                                             styleMask:style backing:NSBackingStoreBuffered defer:NO];
        window.title = @"Cartello · Native Metal Preview";
        window.releasedWhenClosed = NO;
        layer = [CAMetalLayer layer];
        layer.device = device;
        layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
        layer.framebufferOnly = NO;
        layer.allowsNextDrawableTimeout = YES;
        [queue addResidencySet:layer.residencySet];
        window.contentView.wantsLayer = YES;
        window.contentView.layer = layer;
        [window center];
        [window orderFrontRegardless];
    }
    for (NSUInteger i=0; i<64; ++i) {
        NSEvent *event = [NSApp nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate distantPast]
                                               inMode:NSDefaultRunLoopMode dequeue:YES];
        if (!event) break;
        [NSApp sendEvent:event];
    }
    [NSApp updateWindows];
    if (!window.visible || window.miniaturized) return nil;
    NSSize size = [window.contentView convertRectToBacking:window.contentView.bounds].size;
    if (size.width < 1 || size.height < 1) return nil;
    layer.contentsScale = window.backingScaleFactor;
    if (!CGSizeEqualToSize(size, layer.drawableSize)) layer.drawableSize = size;
    id<CAMetalDrawable> drawable = [layer nextDrawable];
    if (drawable) {
        [drawable addPresentedHandler:^(id<MTLDrawable> item) {
            if (item.presentedTime > 0) std::puts("METAL drawable presented");
        }];
    }
    return drawable;
}

struct FillBounds { uint32_t width, height, left, top, right, bottom, fill, size, field, count, mode, tile[24], faces[16][120]; };
static_assert(sizeof(FillBounds) == 7820);

static id<MTLComputePipelineState> pipeline(id<MTL4Compiler> compiler, id<MTLLibrary> library,
                                            NSString *name, NSError **error) {
    auto *function = [MTL4LibraryFunctionDescriptor new];
    function.library = library;
    function.name = name;
    auto *desc = [MTL4ComputePipelineDescriptor new];
    desc.computeFunctionDescriptor = function;
    return [compiler newComputePipelineStateWithDescriptor:desc compilerTaskOptions:nil error:error];
}

@interface Submission : NSObject {
@public
    id<MTL4CommandQueue> queue;
    id<MTL4CommandBuffer> commands;
    id<MTL4CommandAllocator> allocator;
    id<MTL4ArgumentTable> table;
    id<MTLResidencySet> residency;
    id<MTLSharedEvent> signal;
    id<MTLBuffer> surface, rect, pixels;
    id<MTLComputePipelineState> fill, vi;
}
@end
@implementation Submission
@end

extern "C" void *cartello_fill(const char *path, const FillBounds *bounds,
                               const uint32_t *input, size_t words) {
    @autoreleasepool {
        if (!path || !input || !bounds || !bounds->width || !bounds->height ||
            bounds->field > 3 || (bounds->field && (bounds->mode || bounds->count)) ||
            bounds->count > 16 || (bounds->count && !bounds->mode && bounds->size != 3) ||
            bounds->width > 4096 || bounds->height > 4096 ||
            bounds->left > bounds->right || bounds->right > bounds->width ||
            bounds->top > bounds->bottom || bounds->bottom > bounds->height ||
            (bounds->size != 2 && bounds->size != 3)) return nullptr;
        size_t count = size_t(bounds->width) * bounds->height;
        const size_t colors = bounds->size == 2 ? (count + 1)/2 : count;
        if (bounds->mode > 12 || (bounds->mode && bounds->mode < 10 && bounds->mode != 7 && bounds->size != (bounds->mode == 6 ? 2 : 3)))
            return nullptr;
        if (bounds->mode == 7 && (bounds->count || bounds->width != 320 || bounds->height != 242 ||
            bounds->right || bounds->bottom)) return nullptr;
        const size_t outputCount = bounds->mode == 7 ? 640 * (bounds->tile[5] >= 600 ? 288 : 240) : count;
        size_t extra = bounds->mode == 2 || bounds->mode == 6 || bounds->mode == 8 ? count : 0;
        if (bounds->mode == 7 && bounds->size == 2) extra = count / 4;
        if (bounds->mode == 12) {
            if (bounds->width != 640 || (bounds->height != 240 && bounds->height != 288) ||
                bounds->size != 3 || bounds->count || bounds->right || bounds->bottom) return nullptr;
            // The guest pitch can change in horizontal blank. Validate
            // monotonically packed row windows before sending offsets to GPU.
            size_t next = size_t(bounds->height) * 9;
            if (words < next) return nullptr;
            for (size_t y = 0; y < bounds->height; ++y) {
                const auto *record = input + y * 9;
                const auto pitch = record[7];
                if (!pitch) {
                    if (record[8]) return nullptr;
                    continue;
                }
                if (pitch > 4095 || record[8] != next) return nullptr;
                next += 4 * pitch;
                if (next > words) return nullptr;
            }
            if (next != words) return nullptr;
        } else if (bounds->mode >= 10) {
            const uint32_t versions = bounds->tile[1];
            if (bounds->size == 2) extra += count;
            if (!bounds->count || versions > bounds->count || bounds->tile[0] > 1) return nullptr;
            if (bounds->mode == 11) extra += count;
            extra += 1024 * versions;
            for (uint32_t i = 0; i < bounds->count; ++i) {
                const auto *draw = &bounds->faces[i][48];
                const auto levels = draw[61];
                bool texture = draw[59] == 0xe4 || draw[59] == 0xe5 || (draw[59] < 0xd0 && (draw[59] & 2));
                if (draw[22] > 3 || levels > 8 || (levels != 0) != texture || (texture && draw[56] >= versions) ||
                    ((draw[48] & 0x30) && bounds->mode != 11)) return nullptr;
                if (texture && (draw[49] & 0x10000)) {
                    const auto detail = (draw[49] >> 18) & 1u;
                    if (draw[58] > 7 || levels != std::min(8u, 1u + draw[58] + detail)) return nullptr;
                }
                for (uint32_t j = 0; j < levels; ++j) {
                    const auto *tile = draw + 24 + 3*j;
                    uint32_t format = tile[0] & 255, base = (tile[0] >> 8) & 511, pitch = tile[0] >> 17;
                    switch (format) {
                        case 2: case 3: case 6: case 8: case 9:
                        case 10: case 12: case 13: case 14: case 16: case 17: break;
                        default: return nullptr;
                    }
                    uint32_t w = tile[2] & 65535, h = tile[2] >> 16;
                    uint32_t stride = format == 3 ? 4 : format == 6 ? 8 : (16 >> (format & 3));
                    // These are logical views. The shader reduces each address
                    // to its wired 2 KiB or 4 KiB bank before reading TMEM.
                    // Pitch is a 9-bit count of TMEM words. Physical addresses
                    // wrap per texel, independently of the 10-bit clamp window.
                    if (!w || !h || pitch % stride || w > 1024 || h > 1024 ||
                        pitch/stride > 511 || base >= 512) return nullptr;
                    for (int axis = 0; axis < 2; ++axis) {
                        uint32_t mask = (tile[1] >> (axis*10+4)) & 15;
                        if (!(tile[1] & (512u << (axis*10))) && (1u << mask) > (axis ? h : w)) return nullptr;
                    }
                }
            }
        }
        if (bounds->mode != 12 && (words > (8u << 18) || words != colors + extra))
            return nullptr;

        NSError *error = nil;
        // A worker owns one immutable metallib for its lifetime. Share only
        // pipelines and a queue. Submission resources have independent fences.
        static id<MTLDevice> device;
        static id<MTLComputePipelineState> fill, vi;
        static id<MTL4CommandQueue> queue;
        static id<MTLComputePipelineState> show;
        static NSString *loaded;
        static dispatch_once_t once;
        NSString *requested = [NSString stringWithUTF8String:path];
        if (!requested) return nullptr;
        dispatch_once(&once, ^{
            NSError *failure = nil;
            device = MTLCreateSystemDefaultDevice();
            if (![device supportsFamily:MTLGPUFamilyMetal4]) return;
            NSURL *url = [NSURL fileURLWithPath:requested];
            id<MTLLibrary> library = [device newLibraryWithURL:url error:&failure];
            id<MTL4Compiler> compiler = [device newCompilerWithDescriptor:[MTL4CompilerDescriptor new] error:&failure];
            if (!library || !compiler) { NSLog(@"%@", failure); return; }
            fill = pipeline(compiler, library, @"fill_words", &failure);
            vi = pipeline(compiler, library, @"scanout", &failure);
            if (std::getenv("CARTELLO_TEST_PRESENT"))
                show = pipeline(compiler, library, @"show_field", &failure);
            if (!fill || !vi || (std::getenv("CARTELLO_TEST_PRESENT") && !show)) { NSLog(@"%@", failure); return; }
            queue = [device newMTL4CommandQueue];
            loaded = [requested copy];
        });
        if (![loaded isEqualToString:requested]) return nullptr;
        Submission *batch = [Submission new];
        batch->fill = fill;
        batch->vi = vi;
        batch->queue = queue;
        batch->commands = [device newCommandBuffer];
        batch->allocator = [device newCommandAllocator];
        batch->signal = [device newSharedEvent];
        batch->surface = [device newBufferWithBytes:input length:words*4 options:MTLResourceStorageModeShared];
        batch->rect = [device newBufferWithBytes:bounds length:sizeof(FillBounds) options:MTLResourceStorageModeShared];
        batch->pixels = [device newBufferWithLength:outputCount*4 options:MTLResourceStorageModeShared];
        batch->residency = [device newResidencySetWithDescriptor:[MTLResidencySetDescriptor new] error:&error];
        auto *desc = [MTL4ArgumentTableDescriptor new];
        desc.maxBufferBindCount = 3;
        id<CAMetalDrawable> drawable = show && bounds->mode == 12 ? displayTarget(device, queue) : nil;
        if (drawable) desc.maxTextureBindCount = 1;
        batch->table = [device newArgumentTableWithDescriptor:desc error:&error];
        if (!batch->queue || !batch->commands || !batch->allocator || !batch->signal ||
            !batch->surface || !batch->pixels || !batch->rect || !batch->residency || !batch->table)
            return nullptr;
        NSUInteger index = 0;
        for (id<MTLBuffer> buffer in @[batch->surface, batch->rect, batch->pixels]) {
            [batch->residency addAllocation:buffer];
            [batch->table setAddress:buffer.gpuAddress atIndex:index++];
        }
        if (drawable) [batch->table setTexture:drawable.texture.gpuResourceID atIndex:0];
        [batch->residency commit];
        [batch->commands beginCommandBufferWithAllocator:batch->allocator];
        [batch->commands useResidencySet:batch->residency];
        id<MTL4ComputeCommandEncoder> enc = [batch->commands computeCommandEncoder];
        if (!enc) return nullptr;
        [enc setArgumentTable:batch->table];
        if (bounds->right > bounds->left && bounds->bottom > bounds->top) {
            [enc setComputePipelineState:batch->fill];
            [enc dispatchThreads:MTLSizeMake(colors,1,1)
                  threadsPerThreadgroup:MTLSizeMake(batch->fill.threadExecutionWidth,1,1)];
            [enc barrierAfterEncoderStages:MTLStageDispatch beforeEncoderStages:MTLStageDispatch
                         visibilityOptions:MTL4VisibilityOptionDevice];
        }
        [enc setComputePipelineState:batch->vi];
        [enc dispatchThreads:MTLSizeMake(outputCount,1,1)
              threadsPerThreadgroup:MTLSizeMake(batch->vi.threadExecutionWidth,1,1)];
        if (drawable) {
            [enc barrierAfterEncoderStages:MTLStageDispatch beforeEncoderStages:MTLStageDispatch
                         visibilityOptions:MTL4VisibilityOptionDevice];
            [enc setComputePipelineState:show];
            [enc dispatchThreads:MTLSizeMake(drawable.texture.width, drawable.texture.height, 1)
                        threadsPerThreadgroup:MTLSizeMake(8,8,1)];
        }
        [enc endEncoding];
        [batch->commands endCommandBuffer];
        id<MTL4CommandBuffer> command = batch->commands;
        // Test-only back pressure. Hold the first raster submission behind
        // a real queue dependency, without touching the guest's cycle count.
        if (bounds->right > bounds->left && std::getenv("CARTELLO_TEST_GPU_DELAY")) {
            id<MTLSharedEvent> gate = [device newSharedEvent];
            if (!gate) return nullptr;
            [batch->queue waitForEvent:gate value:1];
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_MSEC),
                           dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
                gate.signaledValue = 1;
            });
            std::puts("METAL delayed submission");
        }
        if (drawable) [batch->queue waitForDrawable:drawable];
        [batch->queue commit:&command count:1];
        if (drawable) {
            [batch->queue signalDrawable:drawable];
            [drawable present];
        }
        [batch->queue signalEvent:batch->signal value:1];
        return (__bridge_retained void *)batch;
    }
}

// Consume exactly once, including when abandoning a result on reset.
extern "C" bool cartello_retire(void *handle, uint32_t *words, size_t word_count,
                               uint8_t *rgba, size_t length) {
    @autoreleasepool {
        if (!handle) return false;
        Submission *batch = (__bridge_transfer Submission *)handle;
        if (![batch->signal waitUntilSignaledValue:1 timeoutMS:10000]) {
            // Retain the resources on a hung queue. The isolated probe must exit.
            (void)CFBridgingRetain(batch);
            return false;
        }
        if (!words && !rgba) return true;
        if (!rgba || (words ? word_count != batch->surface.length / 4 : word_count != 0) || length != batch->pixels.length)
            return false;
        if (words) std::memcpy(words, batch->surface.contents, batch->surface.length);
        std::memcpy(rgba, batch->pixels.contents, length);
        return true;
    }
}
