// AppKit surface for libmpv's public OpenGL render API.
// All AppKit/GL work runs on the main thread; mpv control stays on worker threads.
#define GL_SILENCE_DEPRECATION
#import <Cocoa/Cocoa.h>
#import <OpenGL/gl3.h>
#include <dlfcn.h>
#include <mpv/client.h>
#include <mpv/render_gl.h>

static void on_main(dispatch_block_t block) {
    if ([NSThread isMainThread]) block();
    else dispatch_sync(dispatch_get_main_queue(), block);
}

@interface OBPreviewView : NSOpenGLView {
@public
    void *library;
    mpv_render_context *renderer;
    int (*create_renderer)(mpv_render_context **, mpv_handle *, mpv_render_param *);
    void (*free_renderer)(mpv_render_context *);
    void (*set_update)(mpv_render_context *, mpv_render_update_fn, void *);
    uint64_t (*update_renderer)(mpv_render_context *);
    int (*render_frame)(mpv_render_context *, mpv_render_param *);
    uint64_t rendered_frames;
    __weak NSView *coordinate_view;
}
- (void)stopRenderer;
- (BOOL)renderFrame;
@end

static void *get_gl_proc(void *ctx, const char *name) {
    (void)ctx;
    return dlsym(RTLD_DEFAULT, name);
}

static void on_mpv_update(void *context) {
    OBPreviewView *view = (__bridge OBPreviewView *)context;
    // The queued block retains the view until execution. stopRenderer clears
    // renderer before any pending draw, so it cannot use a freed mpv context.
    dispatch_async(dispatch_get_main_queue(), ^{
        // AppKit may defer drawRect indefinitely for occluded/hidden views.
        // mpv still needs render calls to advance a paused seek in that state.
        if (view->renderer) {
            [view renderFrame];
            [view.openGLContext flushBuffer];
        }
    });
}

@implementation OBPreviewView
- (BOOL)isOpaque { return YES; }
- (BOOL)acceptsFirstResponder { return NO; }
- (void)mouseDown:(NSEvent *)event {
    // Keep editing shortcuts routed to the WKWebView rather than stealing focus.
    (void)event;
}
- (void)prepareOpenGL {
    [super prepareOpenGL];
    GLint interval = 1;
    [self.openGLContext setValues:&interval forParameter:NSOpenGLContextParameterSwapInterval];
}
- (void)reshape {
    [super reshape];
    [self.openGLContext update];
    [self setNeedsDisplay:YES];
}
- (BOOL)renderFrame {
    [self.openGLContext makeCurrentContext];
    NSRect pixels = [self convertRectToBacking:self.bounds];
    int width = MAX(1, (int)llround(pixels.size.width));
    int height = MAX(1, (int)llround(pixels.size.height));
    glBindFramebuffer(GL_FRAMEBUFFER, 0);
    glViewport(0, 0, width, height);
    if (!renderer) {
        glClearColor(0, 0, 0, 1);
        glClear(GL_COLOR_BUFFER_BIT);
        return NO;
    }
    update_renderer(renderer);
    mpv_opengl_fbo fbo = { .fbo = 0, .w = width, .h = height, .internal_format = 0 };
    int flip = 1;
    mpv_render_param params[] = {
        { MPV_RENDER_PARAM_OPENGL_FBO, &fbo },
        { MPV_RENDER_PARAM_FLIP_Y, &flip },
        { MPV_RENDER_PARAM_INVALID, NULL }
    };
    int result = render_frame(renderer, params);
    if (result >= 0) rendered_frames++;
    return result >= 0;
}
- (void)drawRect:(NSRect)dirtyRect {
    (void)dirtyRect;
    [self renderFrame];
    [self.openGLContext flushBuffer];
}
- (void)stopRenderer {
    if (renderer) {
        [self.openGLContext makeCurrentContext];
        set_update(renderer, NULL, NULL);
        free_renderer(renderer);
        renderer = NULL;
    }
    if (library) { dlclose(library); library = NULL; }
}
- (void)dealloc { [self stopRenderer]; }
@end

static void set_rect(OBPreviewView *view, double x, double y, double w, double h) {
    NSView *parent = view.superview;
    // CSS coordinates belong to WKWebView's viewport. The window's content
    // view can extend under native titlebar chrome, so use AppKit conversion.
    NSView *reference = view->coordinate_view ?: parent;
    if (view->coordinate_view) {
        // WKWebView automatically insets its document viewport below the
        // native titlebar on current macOS; its NSView frame still covers it.
        NSEdgeInsets insets = reference.safeAreaInsets;
        x += insets.left;
        y += insets.top;
    }
    double top = reference.isFlipped ? y : reference.bounds.size.height - y - h;
    view.frame = [reference convertRect:NSMakeRect(x, top, MAX(1, w), MAX(1, h)) toView:parent];
    [view.openGLContext update];
    [view setNeedsDisplay:YES];
}

static NSView *find_webview(NSView *view) {
    Class webviewClass = NSClassFromString(@"WKWebView");
    if (webviewClass && [view isKindOfClass:webviewClass]) return view;
    for (NSView *child in view.subviews) {
        NSView *match = find_webview(child);
        if (match) return match;
    }
    return nil;
}

void *ob_preview_create(void *parent_ptr, double x, double y, double w, double h) {
    __block void *result = NULL;
    on_main(^{
        NSView *parent = (__bridge NSView *)parent_ptr;
        NSOpenGLPixelFormatAttribute attrs[] = {
            NSOpenGLPFAOpenGLProfile, NSOpenGLProfileVersion3_2Core,
            NSOpenGLPFADoubleBuffer, NSOpenGLPFAAccelerated,
            NSOpenGLPFAColorSize, 24, NSOpenGLPFAAlphaSize, 8, 0
        };
        NSOpenGLPixelFormat *format = [[NSOpenGLPixelFormat alloc] initWithAttributes:attrs];
        if (!format) return;
        OBPreviewView *view = [[OBPreviewView alloc] initWithFrame:NSZeroRect pixelFormat:format];
        if (!view) return;
        view->coordinate_view = find_webview(parent);
        view.wantsBestResolutionOpenGLSurface = YES;
        view.hidden = YES;
        [parent addSubview:view positioned:NSWindowAbove relativeTo:nil];
        set_rect(view, x, y, w, h);
        result = (__bridge_retained void *)view;
    });
    return result;
}

int ob_preview_attach(void *view_ptr, void *mpv, const char *path) {
    __block int result = -1;
    on_main(^{
        OBPreviewView *view = (__bridge OBPreviewView *)view_ptr;
        [view stopRenderer];
        view->library = dlopen(path, RTLD_NOW | RTLD_LOCAL);
        if (!view->library) return;
#define RESOLVE(field, symbol) view->field = dlsym(view->library, symbol); if (!view->field) { [view stopRenderer]; return; }
        RESOLVE(create_renderer, "mpv_render_context_create")
        RESOLVE(free_renderer, "mpv_render_context_free")
        RESOLVE(set_update, "mpv_render_context_set_update_callback")
        RESOLVE(update_renderer, "mpv_render_context_update")
        RESOLVE(render_frame, "mpv_render_context_render")
#undef RESOLVE
        [view.openGLContext makeCurrentContext];
        mpv_opengl_init_params gl_init = { .get_proc_address = get_gl_proc, .get_proc_address_ctx = NULL };
        mpv_render_param params[] = {
            { MPV_RENDER_PARAM_API_TYPE, MPV_RENDER_API_TYPE_OPENGL },
            { MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, &gl_init },
            { MPV_RENDER_PARAM_INVALID, NULL }
        };
        result = view->create_renderer(&view->renderer, mpv, params);
        if (result >= 0) view->set_update(view->renderer, on_mpv_update, (__bridge void *)view);
        else [view stopRenderer];
    });
    return result;
}

void ob_preview_stop(void *view_ptr) {
    on_main(^{ [(__bridge OBPreviewView *)view_ptr stopRenderer]; });
}
void ob_preview_rect(void *view_ptr, double x, double y, double w, double h) {
    on_main(^{ set_rect((__bridge OBPreviewView *)view_ptr, x, y, w, h); });
}
void ob_preview_show(void *view_ptr, int visible) {
    on_main(^{
        OBPreviewView *view = (__bridge OBPreviewView *)view_ptr;
        view.hidden = !visible;
        if (visible) [view setNeedsDisplay:YES];
    });
}
void ob_preview_destroy(void *view_ptr) {
    on_main(^{
        OBPreviewView *view = (__bridge_transfer OBPreviewView *)view_ptr;
        [view stopRenderer];
        [view removeFromSuperview];
    });
}

// Native-surface validation: this reads the rendered GL framebuffer, not an
// independent decode/screenshot from mpv. Used only by the opt-in QA build.
static NSDictionary *describe_view(NSView *view, int depth) {
    NSMutableArray *children = [NSMutableArray array];
    if (depth < 4) for (NSView *child in view.subviews) [children addObject:describe_view(child, depth + 1)];
    return @{@"class": NSStringFromClass(view.class), @"frame": NSStringFromRect(view.frame),
             @"bounds": NSStringFromRect(view.bounds), @"safe_top": @(view.safeAreaInsets.top),
             @"flipped": @(view.isFlipped), @"children": children};
}
int ob_preview_snapshot(void *view_ptr, const char *path, uint64_t *frames, int *visible) {
    __block int result = -1;
    on_main(^{
        OBPreviewView *view = (__bridge OBPreviewView *)view_ptr;
        NSDictionary *geometry = @{@"parent": describe_view(view.superview, 0),
            @"content": describe_view(view.window.contentView, 0),
            @"coordinate_view": view->coordinate_view ? NSStringFromClass(view->coordinate_view.class) : @"none"};
        NSData *data = [NSJSONSerialization dataWithJSONObject:geometry options:NSJSONWritingPrettyPrinted error:nil];
        [data writeToFile:[[NSString stringWithUTF8String:path] stringByAppendingString:@".geometry.json"] atomically:YES];
        *visible = !view.hidden;
        if (![view renderFrame]) return;
        *frames = view->rendered_frames;
        NSRect px = [view convertRectToBacking:view.bounds];
        NSInteger w = MAX(1, (NSInteger)llround(px.size.width));
        NSInteger h = MAX(1, (NSInteger)llround(px.size.height));
        NSBitmapImageRep *bitmap = [[NSBitmapImageRep alloc]
            initWithBitmapDataPlanes:NULL pixelsWide:w pixelsHigh:h bitsPerSample:8
            samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
            bytesPerRow:w * 4 bitsPerPixel:32];
        unsigned char *pixels = malloc(w * h * 4);
        if (!pixels || !bitmap) { free(pixels); return; }
        glReadBuffer(GL_BACK);
        glPixelStorei(GL_PACK_ALIGNMENT, 1);
        glReadPixels(0, 0, (GLsizei)w, (GLsizei)h, GL_RGBA, GL_UNSIGNED_BYTE, pixels);
        for (NSInteger y = 0; y < h; y++) {
            memcpy(bitmap.bitmapData + y * w * 4, pixels + (h - y - 1) * w * 4, w * 4);
        }
        free(pixels);
        NSData *png = [bitmap representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
        result = [png writeToFile:[NSString stringWithUTF8String:path] atomically:YES] ? 0 : -1;
        [view.openGLContext flushBuffer];
    });
    return result;
}
