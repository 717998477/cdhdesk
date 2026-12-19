// NSView 只在主线程操作。解码线程独占 AHDecoder，显示线程独占 Metal 资源；
// 跨线程的画面只有持有 +1 引用的只读 CVPixelBuffer，不共享可变的解码器状态。
#import <AppKit/AppKit.h>
#import <Metal/Metal.h>
#import <MetalPerformanceShaders/MetalPerformanceShaders.h>
#import <QuartzCore/CAMetalLayer.h>
#import <QuartzCore/CATransaction.h>
#import <VideoToolbox/VideoToolbox.h>
#include <stdatomic.h>

typedef struct { double x, y, w, h; } AHVideoRect;
typedef struct { const uint8_t *ptr; size_t len; } AHParameter;
typedef struct {
    CMVideoFormatDescriptionRef format;
    VTDecompressionSessionRef session;
} AHDecoder;

// 位号与 airhand_proto::session::Codec 一致。具体 profile / 分辨率仍须通过建会话验证。
uint8_t ah_metal_decoders(void) {
    @autoreleasepool {
        if (!MTLCreateSystemDefaultDevice()) return 0;
        uint8_t codecs = 0;
        if (VTIsHardwareDecodeSupported(kCMVideoCodecType_H264)) codecs |= 1;
        if (VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC)) codecs |= 2;
        if (VTIsHardwareDecodeSupported(kCMVideoCodecType_AV1)) codecs |= 4;
        return codecs;
    }
}

@interface AHMetalPlayer : NSObject {
@public
    __weak NSView *web;
    NSView *back;
    CAMetalLayer *layer;
    CGSize target;

    id<MTLCommandQueue> queue;
    id<MTLRenderPipelineState> pipeline;
    MPSImageLanczosScale *scale;
    id<MTLTexture> intermediate;
    CVMetalTextureCacheRef cache;

    atomic_int_fast64_t presented;
    atomic_bool failed;
}
- (void)place:(AHVideoRect)rect;
- (BOOL)draw:(CVPixelBufferRef)last width:(uint16_t)width height:(uint16_t)height;
@end

@implementation AHMetalPlayer
- (void)place:(AHVideoRect)rect {
    NSView *view = web;
    if (!view || !view.window) {
        atomic_store(&failed, true);
        return;
    }
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    // 与 WKWebView 同父视图，使用其实际 frame（含全屏 overscan），不碰标题栏或事件响应链。
    back.frame = view.frame;
    NSSize size = back.bounds.size;
    NSRect frame = NSMakeRect(rect.x * size.width, (1.0 - rect.y - rect.h) * size.height,
                              rect.w * size.width, rect.h * size.height);
    frame = [back backingAlignedRect:frame options:NSAlignAllEdgesNearest];
    layer.frame = frame;
    target = [back convertRectToBacking:frame].size;
    [CATransaction commit];
}

- (BOOL)draw:(CVPixelBufferRef)last width:(uint16_t)width height:(uint16_t)height {
    if (!last || atomic_load(&failed)) return NO;
    const OSType type = CVPixelBufferGetPixelFormatType(last);
    const BOOL limited = type == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange;
    if ((!limited && type != kCVPixelFormatType_420YpCbCr8BiPlanarFullRange) ||
        CVPixelBufferGetPlaneCount(last) != 2) return NO;
    const NSUInteger w = CVPixelBufferGetWidth(last), h = CVPixelBufferGetHeight(last);
    if (w < width || h < height) return NO;
    // 编码器可能补齐到宏块边界。只显示有效画面，不把填充像素当成桌面的一部分。
    CGRect clean = CVImageBufferGetCleanRect(last);
    if (clean.size.width != width || clean.size.height != height) clean = CGRectMake(0, 0, width, height);
    const float crop[] = {clean.origin.x / w, clean.origin.y / h, clean.size.width / w, clean.size.height / h};
    CFTypeRef matrix = CVBufferCopyAttachment(last, kCVImageBufferYCbCrMatrixKey, NULL);
    float kr = 0.2126f, kb = 0.0722f;
    if (matrix && CFEqual(matrix, kCVImageBufferYCbCrMatrix_ITU_R_601_4)) { kr = 0.299f; kb = 0.114f; }
    if (matrix && CFEqual(matrix, kCVImageBufferYCbCrMatrix_ITU_R_2020)) { kr = 0.2627f; kb = 0.0593f; }
    if (matrix) CFRelease(matrix);
    const float color[] = {kr, kb, limited ? 219.f : 255.f, limited ? 224.f : 255.f};

    // CVMetalTexture 和原像素缓冲都要一直活到 GPU 用完。没有 CPU 映射、回读或逐像素复制。
    CVMetalTextureRef y = NULL, uv = NULL;
    if (CVMetalTextureCacheCreateTextureFromImage(NULL, cache, last, NULL, MTLPixelFormatR8Unorm,
            w, h, 0, &y) != kCVReturnSuccess) return NO;
    if (CVMetalTextureCacheCreateTextureFromImage(NULL, cache, last, NULL, MTLPixelFormatRG8Unorm,
            CVPixelBufferGetWidthOfPlane(last, 1), CVPixelBufferGetHeightOfPlane(last, 1), 1, &uv) != kCVReturnSuccess) {
        CFRelease(y);
        return NO;
    }
    NSArray *keep = @[(__bridge id)last, CFBridgingRelease(y), CFBridgingRelease(uv)];
    const BOOL down = target.width < width || target.height < height;
    CGSize output = down ? target : CGSizeMake(width, height);
    if (output.width < 1 || output.height < 1) return NO;
    if (!CGSizeEqualToSize(layer.drawableSize, output)) {
        [CATransaction begin];
        [CATransaction setDisableActions:YES];
        layer.drawableSize = output;
        [CATransaction commit];
    }
    if (!down) {
        intermediate = nil;
    } else if (!intermediate || intermediate.width != width || intermediate.height != height) {
        // 只在本地缩小时需要额外一遍。避免把文字交给合成器双线性缩小。
        if (!MPSSupportsMTLDevice(layer.device)) return NO;
        if (!scale) scale = [[MPSImageLanczosScale alloc] initWithDevice:layer.device];
        MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:layer.pixelFormat
            width:width height:height mipmapped:NO];
        d.storageMode = MTLStorageModePrivate;
        d.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
        intermediate = [layer.device newTextureWithDescriptor:d];
        if (!intermediate || !scale) return NO;
    }
    id<CAMetalDrawable> drawable = [layer nextDrawable];
    id<MTLCommandBuffer> commands = [queue commandBuffer];
    if (!drawable || !commands) return NO;
    MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = down ? intermediate : drawable.texture;
    pass.colorAttachments[0].loadAction = MTLLoadActionDontCare;
    pass.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> encoder = [commands renderCommandEncoderWithDescriptor:pass];
    if (!encoder) return NO;
    [encoder setRenderPipelineState:pipeline];
    [encoder setFragmentTexture:CVMetalTextureGetTexture(y) atIndex:0];
    [encoder setFragmentTexture:CVMetalTextureGetTexture(uv) atIndex:1];
    [encoder setFragmentBytes:color length:sizeof(color) atIndex:0];
    [encoder setFragmentBytes:crop length:sizeof(crop) atIndex:1];
    [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [encoder endEncoding];
    if (down) [scale encodeToCommandBuffer:commands sourceTexture:intermediate destinationTexture:drawable.texture];
    __weak AHMetalPlayer *weakPlayer = self;
    [commands addCompletedHandler:^(id<MTLCommandBuffer> buffer) {
        (void)keep;
        AHMetalPlayer *p = weakPlayer;
        if (p && buffer.status == MTLCommandBufferStatusError) atomic_store(&p->failed, true);
    }];
    [drawable addPresentedHandler:^(id<MTLDrawable> done) {
        AHMetalPlayer *p = weakPlayer;
        if (p && done.presentedTime > 0) atomic_fetch_add(&p->presented, 1);
    }];
    [commands presentDrawable:drawable];
    [commands commit];
    return YES;
}
@end

// 仅主线程。视图位于 WKWebView 下方；网页首帧就绪前仍有不透明的背景。
void *ah_metal_open(void *webview, AHVideoRect rect) {
    NSView *view = (__bridge NSView *)webview;
    id<MTLDevice> device = MTLCreateSystemDefaultDevice();
    if (!device || !view.window || !view.superview) return NULL;
    AHMetalPlayer *p = [AHMetalPlayer new];
    atomic_init(&p->presented, 0);
    atomic_init(&p->failed, false);
    p->web = view;
    p->back = [[NSView alloc] initWithFrame:view.frame];
    p->back.wantsLayer = YES;
    p->back.layer.backgroundColor = NSColor.blackColor.CGColor;
    p->back.layer.masksToBounds = YES;
    p->layer = [CAMetalLayer layer];
    p->layer.device = device;
    p->layer.opaque = YES;
    p->layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
    CGColorSpaceRef rgb = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    p->layer.colorspace = rgb;
    CGColorSpaceRelease(rgb);
    p->layer.framebufferOnly = NO; // 缩小时 MPS 直接写 drawable
    p->layer.presentsWithTransaction = NO;
    p->layer.displaySyncEnabled = YES;
    p->layer.allowsNextDrawableTimeout = YES;
    [p->back.layer addSublayer:p->layer];
    [view.superview addSubview:p->back positioned:NSWindowBelow relativeTo:view];
    [p place:rect];
    return (__bridge_retained void *)p;
}

bool ah_metal_prepare(void *player, const uint8_t *source, size_t size) {
    @autoreleasepool {
        AHMetalPlayer *p = (__bridge AHMetalPlayer *)player;
        id<MTLDevice> device = p->layer.device;
        p->queue = [device newCommandQueue];
        if (!p->queue || CVMetalTextureCacheCreate(NULL, NULL, device, NULL, &p->cache) != kCVReturnSuccess) return false;
        NSString *code = [[NSString alloc] initWithBytes:source length:size encoding:NSUTF8StringEncoding];
        NSError *error = nil;
        id<MTLLibrary> library = [device newLibraryWithSource:code options:nil error:&error];
        if (library) {
            MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
            d.vertexFunction = [library newFunctionWithName:@"videoVertex"];
            d.fragmentFunction = [library newFunctionWithName:@"videoFragment"];
            d.colorAttachments[0].pixelFormat = p->layer.pixelFormat;
            if (d.vertexFunction && d.fragmentFunction)
                p->pipeline = [device newRenderPipelineStateWithDescriptor:d error:&error];
        }
        if (!p->pipeline) NSLog(@"Airhand Metal pipeline: %@", error);
        return p->pipeline != nil;
    }
}

void ah_metal_layout(void *player, AHVideoRect rect) {
    AHMetalPlayer *p = (__bridge AHMetalPlayer *)player;
    dispatch_sync(dispatch_get_main_queue(), ^{ [p place:rect]; });
}

AHDecoder *ah_vt_open(void) {
    return calloc(1, sizeof(AHDecoder));
}

static void resetDecoder(AHDecoder *p) {
    if (p->session) {
        VTDecompressionSessionInvalidate(p->session);
        CFRelease(p->session);
        p->session = NULL;
    }
    if (p->format) { CFRelease(p->format); p->format = NULL; }
}

void ah_vt_close(AHDecoder *p) {
    @autoreleasepool {
        resetDecoder(p);
        free(p);
    }
}

bool ah_vt_configure(AHDecoder *p, uint8_t codec, uint16_t width, uint16_t height, const AHParameter *params) {
    @autoreleasepool {
        resetDecoder(p);
        if (!width || !height || (uint64_t)width * height > 8192 * 4320) return false;
        const uint8_t *sets[] = {params[0].ptr, params[1].ptr, params[2].ptr};
        const size_t lengths[] = {params[0].len, params[1].len, params[2].len};
        OSStatus result;
        if (codec == 0 && lengths[0] && lengths[1]) {
            result = CMVideoFormatDescriptionCreateFromH264ParameterSets(NULL, 2, sets, lengths, 4, &p->format);
        } else if (codec == 1 && lengths[0] && lengths[1] && lengths[2]) {
            result = CMVideoFormatDescriptionCreateFromHEVCParameterSets(NULL, 3, sets, lengths, 4, NULL, &p->format);
        } else if (codec == 2 && lengths[0]) {
            NSData *av1C = [NSData dataWithBytes:sets[0] length:lengths[0]];
            NSDictionary *ext = @{(__bridge id)kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms: @{@"av1C": av1C}};
            result = CMVideoFormatDescriptionCreate(NULL, kCMVideoCodecType_AV1, width, height,
                                                     (__bridge CFDictionaryRef)ext, &p->format);
        } else {
            return false;
        }
        if (result != noErr || !p->format) return false;
        CMVideoDimensions coded = CMVideoFormatDescriptionGetDimensions(p->format);
        if (coded.width < width || coded.height < height || coded.width > width + 64 || coded.height > height + 64)
            return false;
        NSDictionary *spec = @{(__bridge id)kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder: @YES};
        NSDictionary *attrs = @{
            (__bridge id)kCVPixelBufferIOSurfacePropertiesKey: @{},
            (__bridge id)kCVPixelBufferMetalCompatibilityKey: @YES,
            (__bridge id)kCVPixelBufferPixelFormatTypeKey: @[@(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange),
                                                           @(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange)]
        };
        result = VTDecompressionSessionCreate(NULL, p->format, (__bridge CFDictionaryRef)spec,
                                              (__bridge CFDictionaryRef)attrs, NULL, &p->session);
        if (result != noErr || !p->session) return false;
        VTSessionSetProperty(p->session, kVTDecompressionPropertyKey_RealTime, kCFBooleanTrue);
        return true;
    }
}

CVPixelBufferRef ah_vt_decode(AHDecoder *p, const uint8_t *data, size_t len, int64_t pts) CF_RETURNS_RETAINED {
    @autoreleasepool {
        CMBlockBufferRef block = NULL;
        CMSampleBufferRef sample = NULL;
        OSStatus result = CMBlockBufferCreateWithMemoryBlock(NULL, NULL, len, NULL, NULL, 0, len, 0, &block);
        if (result != noErr) return NULL;
        result = CMBlockBufferReplaceDataBytes(data, block, 0, len);
        CMSampleTimingInfo timing = {kCMTimeInvalid, CMTimeMake(pts, 1000000), kCMTimeInvalid};
        if (result == noErr)
            result = CMSampleBufferCreateReady(NULL, block, p->format, 1, 1, &timing, 1, &len, &sample);
        CFRelease(block);
        if (result != noErr) return NULL;
        // 不允许异步或重排序：回调在函数返回之前完成。Airhand 不发 B 帧。
        __block CVPixelBufferRef image = NULL;
        result = VTDecompressionSessionDecodeFrameWithOutputHandler(p->session, sample, 0, NULL,
            ^(OSStatus status, VTDecodeInfoFlags flags, CVImageBufferRef buffer, CMTime time, CMTime duration) {
                (void)time;
                (void)duration;
                if (status == noErr && buffer && !(flags & kVTDecodeInfo_FrameDropped)) {
                    if (image) CVPixelBufferRelease(image);
                    image = CVPixelBufferRetain(buffer);
                }
            });
        CFRelease(sample);
        if (result != noErr) {
            if (image) CVPixelBufferRelease(image);
            return NULL;
        }
        return image;
    }
}

bool ah_metal_draw(void *player, CVPixelBufferRef image, uint16_t width, uint16_t height) {
    @autoreleasepool { return [(__bridge AHMetalPlayer *)player draw:image width:width height:height]; }
}

int64_t ah_metal_presented(void *player) {
    AHMetalPlayer *p = (__bridge AHMetalPlayer *)player;
    return atomic_load(&p->failed) ? -1 : atomic_load(&p->presented);
}

void ah_metal_close(void *player) {
    @autoreleasepool {
        AHMetalPlayer *p = (__bridge_transfer AHMetalPlayer *)player;
        if (p->cache) { CFRelease(p->cache); p->cache = NULL; }
        dispatch_async(dispatch_get_main_queue(), ^{
            [p->back removeFromSuperview];
            p->back = nil;
        });
    }
}
