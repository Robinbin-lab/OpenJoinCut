#import <Cocoa/Cocoa.h>
#import <objc/runtime.h>

// Tao 0.37 only observes applicationWillTerminate:, which is too late to cancel
// an AppKit Quit request. Route menu/Dock/system termination into Tauri's
// cancellable exit path before AppKit starts tearing down the application.
static void (*request_exit)(void);
static NSApplicationTerminateReply ob_should_terminate(id self, SEL selector, NSApplication *app) {
    (void)self; (void)selector; (void)app;
    if (request_exit) request_exit();
    return NSTerminateCancel;
}

int ob_install_exit_guard(void (*callback)(void)) {
    if (![NSThread isMainThread] || !NSApp.delegate) return 0;
    Class delegate = [NSApp.delegate class];
    if (!class_addMethod(delegate, @selector(applicationShouldTerminate:),
                         (IMP)ob_should_terminate, "Q@:@")) return 0;
    request_exit = callback;
    return 1;
}
