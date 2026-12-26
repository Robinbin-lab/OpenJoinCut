// Validate decoded frames with the macOS playback stack, without writing images.
#import <AVFoundation/AVFoundation.h>
#import <Foundation/Foundation.h>

int ojc_preview_sample(const char *file, double position, double tolerance) {
    @autoreleasepool {
        NSString *path = [NSString stringWithUTF8String:file];
        if (!path) return -1;
        AVURLAsset *asset = [AVURLAsset URLAssetWithURL:[NSURL fileURLWithPath:path] options:nil];
        AVAssetImageGenerator *generator = [[AVAssetImageGenerator alloc] initWithAsset:asset];
        generator.maximumSize = CGSizeMake(96, 96);
        CMTime target = CMTimeMakeWithSeconds(position, 90000);
        generator.requestedTimeToleranceBefore = CMTimeMakeWithSeconds(tolerance, 90000);
        generator.requestedTimeToleranceAfter = generator.requestedTimeToleranceBefore;
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block int result = -1;
        [generator generateCGImageAsynchronouslyForTime:target completionHandler:
            ^(CGImageRef image, CMTime actual, NSError *error) {
                if (image && CMTIME_IS_NUMERIC(actual) &&
                    fabs(CMTimeGetSeconds(actual) - position) <= tolerance + 0.001)
                    result = 0;
                else if (error.code != 0) result = (int)error.code;
                dispatch_semaphore_signal(done);
            }];
        if (dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 15 * NSEC_PER_SEC))) {
            [generator cancelAllCGImageGeneration];
            return -2;
        }
        return result;
    }
}
